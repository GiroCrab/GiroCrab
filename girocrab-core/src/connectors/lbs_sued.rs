//! LBS Süd (Landesbausparkasse Baden-Württemberg, Bayern, Rheinland-Pfalz):
//! balances and bookings of the building-savings contracts and loans in the
//! "Online-Vertragsauskunft" (`kundenservice.lbs.de/lbs-sued/guiServlet`).
//! The portal is a set of server-rendered HTML pages without an API; the
//! connector sends the same forms as the browser (unofficial, the pages may
//! change at any time). Page structure as of 2026-12.
//!
//!  GET  guiServlet                    -> login form: hidden `REQ_ID`, `CSRF_TOKEN`
//!  POST guiServlet {IN_ID, IN_PIN}    -> overview: one row per contract with a radio
//!                                        `REQ_BO_ID`, contract number, sum, balance, type, tariff
//!  POST guiServlet {REQ_BO_ID, REQ_ID.BSVUMS}
//!                                     -> bookings: date, value date, amount, text (whole history)
//!  GET  guiServlet?REQ_ID=BSVUEB&CSRF_TOKEN=…
//!                                     -> back to the overview
//!  GET  guiServlet?REQ_ID=LOGOFF&CSRF_TOKEN=…
//!
//! Links carry a token of their page; without it the portal refuses them.
//!
//! Read-only: no other button or link of the portal is ever used.

use std::sync::LazyLock;

use async_trait::async_trait;
use regex::Regex;
use zeroize::Zeroizing;

use super::html;
use super::{
    BankConnector, ChallengeResponse, ConnectContext, FetchResult, Phase, RemoteAccount,
    RemoteTransaction,
};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};
use crate::models::AccountKind;

const PORTAL: &str = "https://kundenservice.lbs.de/lbs-sued/guiServlet";
const BANK_NAME: &str = "LBS Süd";
/// Prefix of the account external refs (`lbs-sued-<contract number>`).
const REF_PREFIX: &str = "lbs-sued-";
/// Radio button of a contract in the overview.
const CONTRACT_FIELD: &str = "REQ_BO_ID";
/// "Kontoumsätze anzeigen"
const BOOKINGS_BUTTON: &str = "REQ_ID.BSVUMS";

// ------------------------------------------------------------------ errors

fn auth(message: &str) -> CoreError {
    CoreError::Authentication {
        message: message.into(),
    }
}

fn page_changed() -> CoreError {
    CoreError::protocol(tr(
        "LBS Süd: Seite nicht erkannt. Bitte einmal im Browser bei der Online-Vertragsauskunft anmelden. Bleibt der Fehler, wurde das Portal geändert.",
    ))
}

fn session_ended() -> CoreError {
    auth(tr(
        "LBS Süd: Die Sitzung ist abgelaufen. Bitte erneut abrufen.",
    ))
}

// ------------------------------------------------------------------ pages

static COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<!--.*?-->").unwrap());

/// A page as the browser shows it: without the table rows the portal leaves in
/// comments, and with its `&nbsp` (written without the semicolon in the empty
/// balance of a terminated contract) read as a space.
fn clean(page: &str) -> String {
    COMMENT
        .replace_all(page, "")
        .replace("&nbsp;", " ")
        .replace("&nbsp", " ")
}

/// The page shows the login form (again).
fn is_login_page(page: &str) -> bool {
    html::INPUT
        .captures_iter(page)
        .any(|i| html::attr(&html::attrs(&i[1]), "name") == Some("IN_PIN"))
}

/// The hidden fields of the page's form (`REQ_ID`, `CSRF_TOKEN`).
fn hidden_fields(page: &str) -> Vec<(String, String)> {
    html::INPUT
        .captures_iter(page)
        .filter_map(|i| {
            let a = html::attrs(&i[1]);
            let hidden = html::attr(&a, "type").is_some_and(|t| t.eq_ignore_ascii_case("hidden"));
            let name = html::attr(&a, "name").filter(|n| hidden && !n.is_empty())?;
            Some((
                name.to_string(),
                html::attr(&a, "value").unwrap_or_default().to_string(),
            ))
        })
        .collect()
}

/// The query of the page's link for `request` (`REQ_ID=…&CSRF_TOKEN=…`). Only
/// these two values are taken from the page, never the address.
fn link_query(page: &str, request: &str) -> Option<String> {
    html::LINK.captures_iter(page).find_map(|l| {
        let a = html::attrs(&l[1]);
        let (_, query) = html::attr(&a, "href")?.split_once('?')?;
        let value = |name: &str| {
            url::form_urlencoded::parse(query.as_bytes())
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.into_owned())
        };
        if value("REQ_ID").as_deref() != Some(request) {
            return None;
        }
        let mut out = url::form_urlencoded::Serializer::new(String::new());
        out.append_pair("REQ_ID", request);
        if let Some(token) = value("CSRF_TOKEN") {
            out.append_pair("CSRF_TOKEN", &token);
        }
        Some(out.finish())
    })
}

/// Form body in the portal's charset (ISO-8859-1), so umlauts in a PIN or a
/// button arrive as the browser would send them. Wiped when dropped.
fn form_body(fields: &[(&str, &str)]) -> Zeroizing<String> {
    fn push(out: &mut String, s: &str) {
        for c in s.chars() {
            match c {
                'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' | '*' => out.push(c),
                ' ' => out.push('+'),
                _ => match u8::try_from(u32::from(c)) {
                    Ok(b) => out.push_str(&format!("%{b:02X}")),
                    // not in the charset: a browser sends a character reference
                    Err(_) => out.push_str(&format!("%26%23{}%3B", u32::from(c))),
                },
            }
        }
    }
    // never reallocates, so no copy of the PIN stays behind
    let max = fields
        .iter()
        .map(|(n, v)| (n.len() + v.len()) * 16 + 2)
        .sum();
    let mut out = Zeroizing::new(String::with_capacity(max));
    for (name, value) in fields {
        if !out.is_empty() {
            out.push('&');
        }
        push(&mut out, name);
        out.push('=');
        push(&mut out, value);
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
struct Contract {
    /// Value of the contract's radio button, used only with the page it was read from.
    id: String,
    number: String,
    name: String,
    kind: AccountKind,
    /// `None`: the portal shows no balance.
    balance_cents: Option<i64>,
}

impl Contract {
    /// A contract without a reported balance gets a 0 placeholder only so
    /// `RemoteAccount` can carry it; `FetchResult::balances_unknown` marks it as
    /// unknown, and no balance date is invented for it.
    fn account(&self, balance_date: &str) -> RemoteAccount {
        RemoteAccount {
            external_ref: self.account_ref(),
            name: self.name.clone(),
            owner: String::new(),
            iban: String::new(),
            account_number: self.number.clone(),
            currency: "EUR".into(),
            kind: self.kind,
            balance_cents: self.balance_cents.unwrap_or(0),
            balance_date: if self.balance_cents.is_some() {
                balance_date.into()
            } else {
                String::new()
            },
        }
    }

    fn account_ref(&self) -> String {
        format!("{REF_PREFIX}{}", self.number)
    }
}

/// The contracts of the overview. Every row with a radio button or a contract
/// number must be readable: a contract is never left out silently.
fn parse_contracts(page: &str) -> CoreResult<Vec<Contract>> {
    let mut out: Vec<Contract> = Vec::new();
    for row in html::table_cells(page) {
        let Some(id) = row.first().and_then(|cell| {
            html::INPUT.captures_iter(cell).find_map(|i| {
                let a = html::attrs(&i[1]);
                (html::attr(&a, "name") == Some(CONTRACT_FIELD))
                    .then(|| html::attr(&a, "value").unwrap_or_default().to_string())
            })
        }) else {
            if row.get(1).is_some_and(|c| contract_number(c).is_some()) {
                return Err(page_changed());
            }
            continue;
        };
        let [_, number, _sum, balance, kind, tariff] = row.as_slice() else {
            return Err(page_changed());
        };
        let number = contract_number(number).ok_or_else(page_changed)?;
        if id.is_empty() {
            return Err(page_changed());
        }
        let balance_cents = html::parse_amount(balance);
        if balance_cents.is_none() && !html::text(balance).is_empty() {
            return Err(page_changed());
        }
        let loan = html::text(kind).to_lowercase().contains("darlehen");
        let (label, kind) = if loan {
            ("Darlehen", AccountKind::Loan)
        } else {
            ("Bausparvertrag", AccountKind::BuildingSavings)
        };
        if out.iter().any(|c| c.number == number) {
            return Err(page_changed());
        }
        out.push(Contract {
            id,
            number,
            name: format!("{label} {}", html::text(tariff)).trim().to_string(),
            kind,
            balance_cents,
        });
    }
    if out.is_empty() {
        return Err(page_changed());
    }
    Ok(out)
}

/// The contract number of a cell; "1234567890 x": the mark of a footnote follows it.
fn contract_number(cell: &str) -> Option<String> {
    let text = html::text(cell);
    let number = text.split_whitespace().next()?;
    (number.len() >= 6 && number.bytes().all(|b| b.is_ascii_digit())).then(|| number.to_string())
}

/// The day of the balances, from the column title "Kontostand am TT.MM.JJJJ".
fn balance_date(page: &str) -> Option<String> {
    let text = html::text(page);
    let after = text.split("Kontostand").nth(1)?;
    html::parse_date(&after.chars().take(20).collect::<String>())
}

/// The booking page: its title with the contract's details, then the table right below.
static BOOKINGS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<h1\b[^>]*>(.*?)(<table\b.*?</table\s*>)").unwrap());

/// The first cell of a booking row tries to name a date, even when the calendar
/// day is impossible (e.g. `31.02.2026`). A title, column header or summary row
/// has no such leading date.
static DATE_CELL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*\d{1,4}[./-]\d{1,2}[./-]\d{1,4}").unwrap());
/// A date-like fragment anywhere in a cell (weekday prefix, truncated date, date in a later
/// cell), but not a thousands amount such as `1.234` or a number with a leading digit run.
static DATE_FRAGMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[^\d.])(\d{1,4}[./-]\d{1,2})(?:[^\d]|$)").unwrap());

/// The bookings of `contract` from `since` (`YYYY-MM-DD`) on. The page names
/// its contract between title and table: bookings of another one are never taken over,
/// even if one of their texts mentions this contract.
fn parse_bookings(
    page: &str,
    contract: &Contract,
    since: &str,
) -> CoreResult<Vec<RemoteTransaction>> {
    let found = BOOKINGS.captures(page).ok_or_else(page_changed)?;
    if !html::text(&found[1])
        .split(|c: char| !c.is_ascii_digit())
        .any(|n| n == contract.number)
    {
        return Err(page_changed());
    }
    let mut out = Vec::new();
    for row in html::table_texts(&found[2]) {
        let first = row.first().map(String::as_str).unwrap_or_default();
        // Title, column names or a summary row carry at most a bare year. A row
        // with a date fragment (weekday prefix, truncated date, date in a later
        // cell) claims to be a booking and must fail loudly instead of silently
        // losing bookings (Kodus-Review).
        if !DATE_CELL.is_match(first) {
            // A booking-shaped row whose numeric date has no separators (`17112026`) or
            // spaces (`17. 11. 2026`) must fail loudly, not be skipped as a header.
            let date_like = {
                let t = first.trim();
                let digits = t.chars().filter(|c| c.is_ascii_digit()).count();
                digits >= 6
                    && t.chars()
                        .all(|c| c.is_ascii_digit() || matches!(c, '.' | '/' | '-' | ' '))
            };
            // A date fragment in any cell (not just the first) means a booking row whose
            // date moved; skipping it would silently drop bookings.
            // A four-cell row with a parseable amount is booking-shaped even when its
            // first cell uses a month name or an en dash (`17. November 2026`, `17–11–2026`).
            if date_like
                || row.iter().any(|cell| DATE_FRAGMENT.is_match(cell))
                || (row.len() == 4 && html::parse_amount(&row[2]).is_some())
            {
                return Err(page_changed());
            }
            continue;
        }
        let parsed = match row.as_slice() {
            [date, value_date, amount, text] => html::parse_date(date)
                .zip(html::parse_amount(amount))
                .map(|(date, cents)| (date, html::parse_date(value_date), cents, text.clone())),
            _ => None,
        };
        let Some((booking_date, value_date, amount_cents, text)) = parsed else {
            return Err(CoreError::invalid(tr(
                "LBS Süd: Unvollständige Buchung in der Antwort. Es wurden keine Daten übernommen.",
            )));
        };
        if booking_date.as_str() < since {
            continue;
        }
        // no id from the bank: the vault derives one from the content
        out.push(RemoteTransaction {
            account_ref: contract.account_ref(),
            value_date: value_date.unwrap_or_else(|| booking_date.clone()),
            booking_date,
            amount_cents,
            currency: "EUR".into(),
            // the portal has one text; as the name, like a MoneyMoney import has it, a
            // text as short as "VL" still finds its imported booking
            counterparty: text,
            ..Default::default()
        });
    }
    Ok(out)
}

// ------------------------------------------------------------------ connector

pub struct LbsSuedConnector {
    portal: String,
    client: Option<reqwest::Client>,
    /// The page after the login; later overviews are fetched again.
    overview: Option<String>,
    /// The last page with the portal's links, for the way back and the logout.
    links: String,
}

impl Default for LbsSuedConnector {
    fn default() -> Self {
        Self::new()
    }
}

impl LbsSuedConnector {
    pub fn new() -> Self {
        Self {
            portal: PORTAL.into(),
            client: None,
            overview: None,
            links: String::new(),
        }
    }

    #[cfg(test)]
    fn with_portal(portal: String) -> Self {
        Self {
            portal,
            ..Self::new()
        }
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> CoreResult<String> {
        let resp = req.send().await?;
        let status = resp.status();
        // also a redirect to another host, which the client does not follow
        if !status.is_success() {
            return Err(CoreError::Bank {
                code: status.as_u16().to_string(),
                message: trf(
                    "LBS Süd: Unerwartete Antwort (HTTP {0}).",
                    &[&status.as_u16()],
                ),
            });
        }
        Ok(clean(&super::read_text_limited(resp).await?))
    }

    fn http(&self) -> CoreResult<&reqwest::Client> {
        self.client.as_ref().ok_or(CoreError::SessionClosed)
    }

    /// Follows the link for `request` of the last page.
    async fn follow(&mut self, request: &str) -> CoreResult<String> {
        let query = link_query(&self.links, request).ok_or_else(page_changed)?;
        let url = format!("{}?{query}", self.portal);
        let page = self.send(self.http()?.get(url)).await?;
        self.remember(&page);
        Ok(page)
    }

    fn remember(&mut self, page: &str) {
        if link_query(page, "LOGOFF").is_some() {
            self.links = page.to_string();
        }
    }

    /// Submits the form of `page` with `fields` added.
    async fn submit(&self, page: &str, fields: &[(&str, &str)]) -> CoreResult<String> {
        let hidden = hidden_fields(page);
        let all: Vec<(&str, &str)> = hidden
            .iter()
            .map(|(n, v)| (n.as_str(), v.as_str()))
            .chain(fields.iter().copied())
            .collect();
        let body = form_body(&all);
        let req = self
            .http()?
            .post(&self.portal)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(body.as_bytes().to_vec());
        self.send(req).await
    }

    async fn bookings(
        &mut self,
        ctx: &ConnectContext,
        contract: &Contract,
    ) -> CoreResult<Vec<RemoteTransaction>> {
        let overview = match self.overview.take() {
            Some(page) => page,
            None => self.follow("BSVUEB").await?,
        };
        if is_login_page(&overview) {
            return Err(session_ended());
        }
        let listed = parse_contracts(&overview)?;
        let listed = listed
            .iter()
            .find(|c| c.number == contract.number)
            .ok_or_else(page_changed)?;
        if ctx.cancelled.is_set() {
            return Err(CoreError::SessionClosed);
        }
        let page = self
            .submit(
                &overview,
                &[
                    (CONTRACT_FIELD, listed.id.as_str()),
                    (BOOKINGS_BUTTON, "Kontoumsätze anzeigen"),
                ],
            )
            .await?;
        if is_login_page(&page) {
            return Err(session_ended());
        }
        self.remember(&page);
        parse_bookings(&page, contract, ctx.since_for(&contract.account_ref()))
    }
}

#[async_trait]
impl BankConnector for LbsSuedConnector {
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        let login = ctx.login_name.trim();
        if login.is_empty() || ctx.secret.expose().is_empty() {
            return Err(auth(tr(
                "LBS Süd: Online-Identifikation und PIN erforderlich.",
            )));
        }
        self.overview = None;
        self.links = String::new();
        self.client = Some(super::http_client_same_host()?);
        let form = self.send(self.http()?.get(&self.portal)).await?;
        if !is_login_page(&form) {
            return Err(page_changed());
        }
        if ctx.cancelled.is_set() {
            return Err(CoreError::SessionClosed);
        }
        let page = self
            .submit(&form, &[("IN_ID", login), ("IN_PIN", ctx.secret.expose())])
            .await?;
        if is_login_page(&page) {
            return Err(auth(tr(
                "LBS Süd: Anmeldung fehlgeschlagen. Bitte Online-Identifikation und PIN zuerst auf der Seite der LBS prüfen: Mehrere Fehlversuche können den Zugang sperren.",
            )));
        }
        // only a page of a signed-in customer has the logout, not e.g. a maintenance page
        if link_query(&page, "LOGOFF").is_none() {
            return Err(page_changed());
        }
        self.remember(&page);
        self.overview = Some(page);
        Ok(Phase::Ready)
    }

    async fn respond(&mut self, _ctx: &ConnectContext, _r: ChallengeResponse) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }

    async fn fetch(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        let overview = self.overview.clone().ok_or(CoreError::SessionClosed)?;
        let contracts = parse_contracts(&overview)?;
        let date = balance_date(&overview).unwrap_or_else(super::today);
        let mut out = FetchResult {
            bank_name: Some(BANK_NAME.into()),
            // every row was read (`parse_contracts`)
            accounts_complete: true,
            ..Default::default()
        };
        for contract in &contracts {
            let account_ref = contract.account_ref();
            if ctx.only_account.as_ref().is_some_and(|o| *o != account_ref) {
                continue;
            }
            if ctx.cancelled.is_set() {
                return Err(CoreError::SessionClosed);
            }
            // one contract's failed bookings must not cost the others theirs
            match self.bookings(ctx, contract).await {
                Ok(bookings) => out.transactions.extend(bookings),
                Err(e @ (CoreError::Authentication { .. } | CoreError::SessionClosed)) => {
                    return Err(e);
                }
                Err(e) => out.warnings.push(trf(
                    "LBS Süd: Die Umsätze des Vertrags {0} konnten nicht geladen werden ({1}).",
                    &[&account_ref, &e],
                )),
            }
            match contract.balance_cents {
                Some(_) => out.balances_reported.push(account_ref.clone()),
                None => out.balances_unknown.push(account_ref.clone()),
            }
            out.accounts.push(contract.account(&date));
        }
        Ok(out)
    }

    async fn finish(&mut self, _ctx: &ConnectContext) {
        if self.client.is_some() && !self.links.is_empty() {
            let _ = self.follow("LOGOFF").await;
        }
        self.client = None;
        self.overview = None;
        self.links = String::new();
    }
}

#[cfg(test)]
#[path = "lbs_sued/tests.rs"]
mod tests;
