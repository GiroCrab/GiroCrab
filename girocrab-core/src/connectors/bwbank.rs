//! BW-Bank credit cards via "Kartenservice online" (kso.bw-bank.de): balances and
//! booked card bookings through the JSON API of the portal's web app (unofficial,
//! may change at any time; #2084). Login with the 16-digit card number and the
//! portal PIN; no second factor (BW-Secure is only asked for orders).
//!
//! Every request carries `KSO-Mandant: ksobwb` and, after the first, `KSO-Token`:
//!
//!  POST /auth/token                  {} -> { token }
//!  GET  /auth/pinName                -> { pinNames: [name] }
//!  POST /auth/login                  { userId: card number (number), params: [pinName, pin] }
//!                                    -> { kundenData: { pinStatus } }
//!  GET  /kreditkarten/salden/anzeigen
//!                                    -> { kreditkartenSaldenliste: [{ id, kreditkartennummer,
//!                                       bezeichnung, karteninhaber, saldo, unterkarten }] }
//!  GET  /kreditkarten/umsaetze/kartenliste
//!                                    -> { kreditkartenliste: [{ id, kreditkartennummer, unterkarten }] }
//!  POST /kreditkarten/umsaetze/anzeigen  { id, datumVon, datumBis } (YYYY-MM-DD)
//!                                    -> { kreditkartenUmsatzliste: [{ kaufdatum, buchungsTag,
//!                                       kreditkartennummer, verwendungszweck, betrag,
//!                                       betragWaehrung }], weitereUmsaetzeVorhanden }
//!  POST /kreditkarten/umsaetze/blaettern  same body -> the next part of the same query
//!  POST /auth/logout                 { abmeldeGrund }
//!
//! Errors come as `{ messages: { errors: [{ text }] } }`; 403 means "not logged in".
//! One account per main card: its partner cards' bookings go into it (one bill).
//! `betrag` is signed like the portal's CSV export (purchases negative). The
//! bookings carry no id, so the vault derives one from the content. Pending
//! bookings (`kreditkartenVormerkungenliste`) are not read yet.
//! Only `https://kso.bw-bank.de` receives the PIN and the token.

use async_trait::async_trait;
use rust_decimal::Decimal;
use serde_json::{Value, json};

use super::{
    BankConnector, ChallengeResponse, ConnectContext, FetchResult, Phase, RemoteAccount,
    RemoteTransaction,
};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};
use crate::models::AccountKind;
use crate::money::{cents_rounded, loose_decimal};
use crate::secret::SecretString;

const BASE: &str = "https://kso.bw-bank.de/ksoweb-server";
const MANDANT: &str = "ksobwb";
/// Prefix of the account refs: `bwbank-kso:<card number as the portal shows it>`.
const REF_PREFIX: &str = "bwbank-kso:";
/// Stop paging after this many parts instead of looping forever.
const MAX_PAGES: usize = 100;

fn unexpected(status: u16) -> CoreError {
    CoreError::protocol(trf(
        "BW-Bank Kartenservice: Unerwartete Antwort (HTTP {0}).",
        &[&status],
    ))
}

// ------------------------------------------------------------------ parsing

/// The first error text of an answer (`messages.errors[].text`, `violations`,
/// `detail`), if there is one.
fn error_text(v: &Value) -> Option<String> {
    let candidates = [
        &v["messages"]["errors"][0]["text"],
        &v["messages"]["errors"][0]["message"],
        &v["violations"][0]["message"],
        &v["detail"],
        &v[0]["message"],
    ];
    candidates
        .into_iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .find(|s| !s.is_empty())
        .map(str::to_string)
}

/// The 16-digit card number of the login field, spaces removed.
fn card_number(login: &str) -> Option<u64> {
    let digits: String = login.chars().filter(|c| !c.is_whitespace()).collect();
    (digits.len() == 16 && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

/// A card number as the portal shows it, with runs of whitespace collapsed.
fn shown_number(v: &Value) -> String {
    match v {
        Value::String(s) => s.split_whitespace().collect::<Vec<_>>().join(" "),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// A day of the API: an ISO date (with or without time), a German date, or
/// epoch milliseconds (Angular's date pipe takes all three).
fn day(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => {
            let s = s.trim();
            let d = s
                .get(..10)
                .and_then(crate::dates::parse_iso)
                .or_else(|| crate::dates::parse_de_or_iso(s))?;
            Some(crate::dates::iso(d))
        }
        Value::Number(n) => {
            let ts = jiff::Timestamp::from_millisecond(n.as_i64()?).ok()?;
            Some(crate::dates::iso(crate::dates::local_date(ts)))
        }
        _ => None,
    }
}

/// An amount of the API: a JSON number or a decimal string.
fn amount(v: &Value) -> Option<Decimal> {
    match v {
        Value::Number(n) => loose_decimal(&n.to_string()),
        Value::String(s) if !s.trim().is_empty() => loose_decimal(s),
        _ => None,
    }
}

/// A card of a card list with its partner cards: `(id, shown number, partner cards)`.
struct Card {
    id: Value,
    number: String,
    partners: Vec<(Value, String)>,
}

fn cards(list: &Value) -> Option<Vec<Card>> {
    let list = list.as_array()?;
    Some(
        list.iter()
            .map(|c| Card {
                id: c["id"].clone(),
                number: shown_number(&c["kreditkartennummer"]),
                partners: c["unterkarten"]
                    .as_array()
                    .map(|subs| {
                        subs.iter()
                            .map(|s| (s["id"].clone(), shown_number(&s["kreditkartennummer"])))
                            .collect()
                    })
                    .unwrap_or_default(),
            })
            .filter(|c| !c.number.is_empty())
            .collect(),
    )
}

/// One entry of `kreditkartenUmsatzliste`; `None` without a usable booking day or amount.
fn parse_booking(account_ref: &str, t: &Value) -> Option<RemoteTransaction> {
    let booked = day(&t["buchungsTag"])?;
    let bought = day(&t["kaufdatum"]).unwrap_or_else(|| booked.clone());
    let amount_cents = cents_rounded(amount(&t["betrag"])?)?;
    let text = t["verwendungszweck"]
        .as_str()
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    let currency = t["betragWaehrung"]
        .as_str()
        .map(str::trim)
        .filter(|c| c.len() == 3)
        .unwrap_or("EUR");
    Some(RemoteTransaction {
        account_ref: account_ref.into(),
        booking_date: booked,
        value_date: bought,
        amount_cents,
        currency: currency.into(),
        counterparty: text.clone(),
        purpose: text,
        ..Default::default()
    })
}

/// The bookings of one account from the answers of its cards' queries
/// (`(queried card number, rows)`), each booking once. A row that names another
/// card of the login is taken from that card's own query, so a portal that lists
/// partner-card bookings under the main card too does not double them; only when
/// that query brought none of them, the main card's rows stand in for it.
fn account_rows<'a>(answers: &'a [(String, Vec<Value>)], known: &[String]) -> Vec<&'a Value> {
    let names = |t: &Value| shown_number(&t["kreditkartennummer"]);
    let answered_itself = |card: &str| {
        answers
            .iter()
            .any(|(q, rows)| q == card && rows.iter().any(|t| names(t) == card))
    };
    let queried_here = |card: &str| answers.iter().any(|(q, _)| q == card);
    answers
        .iter()
        .flat_map(|(q, rows)| rows.iter().map(move |t| (q, t)))
        .filter(|(q, t)| {
            let n = names(t);
            n.is_empty()
                || n == **q
                || !known.contains(&n)
                || (queried_here(&n) && !answered_itself(&n))
        })
        .map(|(_, t)| t)
        .collect()
}

// ------------------------------------------------------------------ connector

pub struct BwBankCardConnector {
    base: String,
    client: Option<reqwest::Client>,
    token: SecretString,
}

impl Default for BwBankCardConnector {
    fn default() -> Self {
        Self {
            base: BASE.into(),
            client: None,
            token: SecretString::default(),
        }
    }
}

impl BwBankCardConnector {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    fn with_base(base: String) -> Self {
        Self {
            base,
            ..Self::default()
        }
    }

    /// Sends a request with the portal's headers; `Ok` only for 2xx with a JSON body.
    async fn send(&self, req: reqwest::RequestBuilder) -> CoreResult<Value> {
        let mut req = req
            .header("Accept", "application/json")
            .header("KSO-Mandant", MANDANT);
        if !self.token.expose().is_empty() {
            req = req.header("KSO-Token", self.token.expose());
        }
        let resp = req.send().await?;
        let status = resp.status();
        let v = super::read_json_or_null(resp).await;
        if status.as_u16() == 403 {
            return Err(CoreError::Authentication {
                message: error_text(&v).unwrap_or_else(|| {
                    tr("BW-Bank Kartenservice: Sitzung abgelaufen. Bitte erneut abrufen.").into()
                }),
            });
        }
        if status.is_server_error() || status.as_u16() == 429 {
            return Err(CoreError::Network {
                message: trf(
                    "BW-Bank Kartenservice antwortet nicht (HTTP {0}). Bitte später erneut versuchen.",
                    &[&status.as_u16()],
                ),
            });
        }
        if !status.is_success() {
            // the bank's refusal (wrong PIN, a start date too far back): the status is the
            // code, so `history::retry_since` can tell it from a failure
            return Err(CoreError::Bank {
                code: status.as_u16().to_string(),
                message: match error_text(&v) {
                    Some(text) => trf("BW-Bank Kartenservice: {0}", &[&text]),
                    None => trf(
                        "BW-Bank Kartenservice: Unerwartete Antwort (HTTP {0}).",
                        &[&status.as_u16()],
                    ),
                },
            });
        }
        // a truncated or unreadable body must not pass as an empty answer
        if v.is_null() {
            return Err(unexpected(status.as_u16()));
        }
        Ok(v)
    }

    async fn get(&self, path: &str) -> CoreResult<Value> {
        let client = self.client.as_ref().ok_or(CoreError::SessionClosed)?;
        self.send(client.get(format!("{}{path}", self.base))).await
    }

    async fn post(&self, path: &str, body: &Value) -> CoreResult<Value> {
        let client = self.client.as_ref().ok_or(CoreError::SessionClosed)?;
        self.send(client.post(format!("{}{path}", self.base)).json(body))
            .await
    }

    /// All booked bookings of one card from `since` to today.
    async fn card_bookings(&self, card_id: &Value, since: &str) -> CoreResult<Vec<Value>> {
        let body = json!({ "id": card_id, "datumVon": since, "datumBis": super::today() });
        let mut v = self.post("/kreditkarten/umsaetze/anzeigen", &body).await?;
        let mut all = Vec::new();
        for part in 0..MAX_PAGES {
            match &v["kreditkartenUmsatzliste"] {
                Value::Array(items) => all.extend(items.iter().cloned()),
                // no list at all is an empty result only as the first answer: a part the
                // portal announced must bring one, or the list would end short unnoticed
                Value::Null if part == 0 => {}
                _ => return Err(unexpected(200)),
            }
            if v["weitereUmsaetzeVorhanden"].as_bool() != Some(true) {
                return Ok(all);
            }
            v = self.post("/kreditkarten/umsaetze/blaettern", &body).await?;
        }
        Err(CoreError::protocol(tr(
            "BW-Bank Kartenservice: Die Umsatzliste wurde nicht vollständig geliefert. Bitte den Abruf erneut starten.",
        )))
    }

    /// The bookings of one account (main card and partner cards together, all or
    /// none), with the warning of a start date the portal refused.
    async fn account_bookings(
        &self,
        ctx: &ConnectContext,
        card: &Card,
        account_ref: &str,
        known: &[String],
    ) -> CoreResult<(Vec<RemoteTransaction>, Option<String>)> {
        let since = ctx.since_for(account_ref).to_string();
        let (since, answers, warning) = match self.account_answers(card, &since).await {
            Ok(answers) => (since, answers, None),
            // the portal refused the start date (#1043): once more with 90 days
            Err(e) => {
                let since = super::history::retry_since(&since, ctx.full_fetch, e)?;
                let answers = self.account_answers(card, &since).await?;
                let warning = super::history::refused_warning(account_ref, &since);
                (since, answers, Some(warning))
            }
        };
        let mut bookings = Vec::new();
        for t in account_rows(&answers, known) {
            let Some(b) = parse_booking(account_ref, t) else {
                return Err(CoreError::invalid(tr(
                    "BW-Bank Kartenservice: Unvollständige Buchung in der Antwort. Es wurden keine Daten übernommen.",
                )));
            };
            if b.booking_date >= since {
                bookings.push(b);
            }
        }
        Ok((bookings, warning))
    }

    /// The answers of a main card's query and its partner cards' queries.
    async fn account_answers(
        &self,
        card: &Card,
        since: &str,
    ) -> CoreResult<Vec<(String, Vec<Value>)>> {
        let mut answers = vec![(
            card.number.clone(),
            self.card_bookings(&card.id, since).await?,
        )];
        for (id, number) in &card.partners {
            answers.push((number.clone(), self.card_bookings(id, since).await?));
        }
        Ok(answers)
    }
}

#[async_trait]
impl BankConnector for BwBankCardConnector {
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        let (Some(user_id), false) = (card_number(&ctx.login_name), ctx.secret.expose().is_empty())
        else {
            return Err(CoreError::Authentication {
                message: tr(
                    "BW-Bank Kartenservice: 16-stellige Kartennummer und PIN (Passwort) erforderlich.",
                )
                .into(),
            });
        };
        self.client = Some(
            super::client_builder(std::time::Duration::from_secs(60))
                .user_agent(super::BROWSER_UA)
                .redirect(reqwest::redirect::Policy::none())
                .cookie_store(true)
                .build()?,
        );
        self.token = SecretString::default();
        let token = self.post("/auth/token", &json!({})).await?;
        let token = token["token"].as_str().unwrap_or_default();
        if token.is_empty() {
            return Err(unexpected(200));
        }
        self.token = SecretString::new(token.to_string());
        let names = self.get("/auth/pinName").await?;
        let Some(pin_name) = names["pinNames"][0].as_str().map(str::to_string) else {
            return Err(unexpected(200));
        };
        let login = self
            .post(
                "/auth/login",
                &json!({ "userId": user_id, "params": [pin_name, ctx.secret.expose()] }),
            )
            .await
            .map_err(|e| match e {
                CoreError::Bank { message, .. } => CoreError::Authentication { message },
                other => other,
            })?;
        if matches!(
            login["kundenData"]["pinStatus"].as_str(),
            Some("ERST_PIN" | "ZWANGS_PIN")
        ) {
            return Err(CoreError::Authentication {
                message: tr("BW-Bank Kartenservice: Bitte zuerst auf kso.bw-bank.de eine neue PIN vergeben, dann erneut abrufen.").into(),
            });
        }
        Ok(Phase::Ready)
    }

    async fn respond(&mut self, _ctx: &ConnectContext, _r: ChallengeResponse) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }

    async fn fetch(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        let list = self.get("/kreditkarten/umsaetze/kartenliste").await?;
        let cards = cards(&list["kreditkartenliste"]).ok_or_else(|| unexpected(200))?;
        // a card listed without a number has no account here: the list is then no
        // complete inventory, so a stored account missing from it is not taken as closed
        let every_card_read = list["kreditkartenliste"]
            .as_array()
            .is_some_and(|l| l.len() == cards.len());
        // the balances are a page of their own: if it fails, the bookings still come
        let balances = self
            .get("/kreditkarten/salden/anzeigen")
            .await
            .ok()
            .and_then(|v| v["kreditkartenSaldenliste"].as_array().cloned())
            .unwrap_or_default();
        let known: Vec<String> = cards
            .iter()
            .flat_map(|c| {
                std::iter::once(c.number.clone()).chain(c.partners.iter().map(|p| p.1.clone()))
            })
            .collect();

        let mut out = FetchResult::default();
        for card in &cards {
            let account_ref = format!("{REF_PREFIX}{}", card.number);
            // one card's failed bookings must not cost the others theirs; its balance stays.
            // A login or session problem stops the whole fetch
            match self
                .account_bookings(ctx, card, &account_ref, &known)
                .await
            {
                Ok((bookings, warning)) => {
                    out.transactions.extend(bookings);
                    out.warnings.extend(warning);
                }
                Err(e @ CoreError::Authentication { .. }) => return Err(e),
                Err(e) => out.warnings.push(trf(
                    "BW-Bank Kartenservice: Die Umsätze der Karte {0} konnten nicht geladen werden ({1}). Sie lassen sich in den Einstellungen des Zugangs unter „Umsätze“ › „Beim nächsten Abruf“ erneut abrufen.",
                    &[&card.number, &e],
                )),
            }

            let saldo = balances.iter().find(|b| {
                b["id"] == card.id || shown_number(&b["kreditkartennummer"]) == card.number
            });
            let name = saldo
                .and_then(|b| b["bezeichnung"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("BW-Bank Kreditkarte");
            let owner = saldo
                .and_then(|b| b["karteninhaber"].as_str())
                .map(str::trim)
                .unwrap_or_default();
            let balance = saldo
                .and_then(|b| amount(&b["saldo"]))
                .and_then(cents_rounded);
            match balance {
                Some(_) => out.balances_reported.push(account_ref.clone()),
                None => out.balances_unknown.push(account_ref.clone()),
            }
            out.accounts.push(RemoteAccount {
                external_ref: account_ref,
                name: name.into(),
                owner: owner.into(),
                iban: String::new(),
                account_number: card.number.clone(),
                currency: "EUR".into(),
                kind: AccountKind::CreditCard,
                balance_cents: balance.unwrap_or(0),
                balance_date: super::today(),
            });
        }
        out.accounts_complete = every_card_read;
        Ok(out)
    }

    async fn finish(&mut self, _ctx: &ConnectContext) {
        if self.client.is_some() && !self.token.expose().is_empty() {
            let _ = self
                .post("/auth/logout", &json!({ "abmeldeGrund": "USER_LOGOUT" }))
                .await;
        }
        self.client = None;
        self.token = SecretString::default();
    }
}

#[cfg(test)]
#[path = "bwbank/tests.rs"]
mod tests;
