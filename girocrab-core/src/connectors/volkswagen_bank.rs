//! Volkswagen Bank online banking (`banking.volkswagenbank.de`) with pushTAN.
//! No PSD2 access is wired in.
//!
//! The portal is a single-page app on top of a JSON API at
//! `services.banking.volkswagenbank.de`. The flow below follows a browser
//! network capture of two real pushTAN sign-ins:
//!
//! 1. `POST AuthenticationService/authentication/check` with user name and
//!    password. `SecondFactorAuthenticationRequired` comes with the offered
//!    second factors in the `X-CHALLENGES` header (`PhotoTan`, `PushTan`).
//! 2. `POST TransactionAuthorizationService/pushtan/transaction/authorize`
//!    starts the pushTAN, `…/checkstate` is polled until `TransactionConfirmed`.
//! 3. `POST AuthenticationService/authentication/execute` (header
//!    `X-REQUEST-KEY`) finishes the sign-in.
//! 4. `GET AccountListService/accountlist`, then per account
//!    `POST CashFlowService/cashflow/list/get` for the bookings.
//! 5. PDF account statements: see [`statements`].
//! 6. `POST AuthenticationService/logout` ends the session.
//!
//! Every response carries a fresh `Authorization: bearer …` header; the newest
//! one is sent with the next request. The browser capture hides request
//! headers with credentials, so sending that token back as `Authorization` is
//! an assumption until a live test confirms it.
//!
//! photoTAN is part of the dialogue (`LoginStep::PhotoTan`) but not wired to
//! the portal: the capture only holds pushTAN sign-ins, and the photoTAN
//! graphic is built from `ImageCreationChallenge` by the portal's JavaScript.
//! When pushTAN is offered it is always chosen.
//!
//! Rules that carry over from the other portal connectors: money is `i64`
//! cents, debits are negative, secrets are never logged, and bookings without
//! a stable bank id leave `external_id` empty so `store_fetch` derives a
//! content id.
use std::collections::HashMap;

use async_trait::async_trait;
use jiff::civil::{Date, DateTime, Weekday};
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, ORIGIN, REFERER};
use serde_json::{Value, json};

use super::{
    BankConnector, Challenge, ChallengeKind, ChallengeResponse, ConnectContext, Documents,
    FetchResult, KnownDocuments, MAX_DOC_BYTES, Phase, RemoteAccount, RemoteTransaction,
    http_client_same_host, read_body_limited,
};
use crate::{
    error::{CoreError, CoreResult},
    i18n::{tr, trf},
    models::AccountKind,
    money,
    secret::SecretJson,
};

#[cfg(test)]
mod logout_tests;
#[cfg(test)]
mod start_date_tests;
mod statements;
pub(crate) use statements::{SOURCE_PREFIX, forget_missing, forget_missing_for_logins};

const BASE: &str = "https://banking.volkswagenbank.de";
const API: &str = "https://services.banking.volkswagenbank.de";
/// The fetched data waits for the sign-out: a silent portal must not hold it back.
const LOGOUT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// What the portal answered to a sign-in step.
#[derive(Debug)]
pub(crate) enum LoginStep {
    /// Signed in.
    Authenticated,
    /// The portal wants a photoTAN: scan the image with the photoTAN app and
    /// type the code the app shows. Not produced by [`HttpPortal`] yet.
    #[allow(dead_code)]
    PhotoTan { image: Vec<u8> },
    /// The portal sent a pushTAN: approve it in the banking app.
    PushTan,
    /// pushTAN not approved yet.
    PushPending,
}

/// The bank side of the connector. Everything that needs the portal's
/// endpoints lives behind this trait so the dialogue logic stays testable.
#[async_trait]
pub(crate) trait Portal: Send {
    /// User name + password → first sign-in step. `state` is the connection
    /// state saved by the last sync (unused: the portal asks for a second
    /// factor on every sign-in).
    async fn start_login(
        &mut self,
        user: &str,
        password: &str,
        state: &SecretJson,
    ) -> CoreResult<LoginStep>;
    /// Ask whether the pushTAN was approved.
    async fn poll_push(&mut self) -> CoreResult<LoginStep>;
    /// Send the code typed from the photoTAN app.
    async fn submit_photo_tan(&mut self, tan: &str) -> CoreResult<LoginStep>;
    /// Accounts and bookings since `ctx.since` / `ctx.since_by_account`.
    async fn load(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult>;
    /// Sign out. Best effort.
    async fn logout(&mut self) {}
}

fn bad_response() -> CoreError {
    CoreError::Protocol {
        message: tr("Volkswagen Bank: Unvollständige oder ungültige Portalantwort. Es wurden keine Daten übernommen.").into(),
    }
}

fn rejected(status: &str) -> CoreError {
    CoreError::Authentication {
        message: trf(
            "Volkswagen Bank: Anmeldung abgelehnt (Status: {0}).",
            &[&status],
        ),
    }
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// Talks to `services.banking.volkswagenbank.de`.
#[derive(Default)]
struct HttpPortal {
    client: Option<reqwest::Client>,
    /// Other address than [`API`]: the mock portal of the tests.
    api: Option<String>,
    /// Newest `Authorization` header the portal sent.
    token: Option<String>,
    /// `X-REQUEST-KEY` of the running sign-in, sent with `execute`.
    request_key: Option<String>,
    /// `PushTan.AuthorizationChallengeKey` of the running pushTAN.
    push_key: Option<String>,
}

impl HttpPortal {
    /// The booking list of account `number` from `from` (YYYY-MM-DD) to `today`.
    /// The days go out the way the browser capture shows them: `YYYY-MM-DDZ`.
    async fn cash_flow(&mut self, number: &str, from: &str, today: Date) -> CoreResult<Value> {
        let body = json!({
            "accountNumber": number,
            "dateFrom": format!("{from}Z"),
            "dateTo": format!("{today}Z"),
        });
        let (flow, _) = self
            .call(true, "CashFlowService/cashflow/list/get", Some(body), None)
            .await?;
        // the portal's own refusal (#1043); a missing status is a broken answer
        match text(&flow, "Status") {
            "Success" | "" => Ok(flow),
            status => Err(CoreError::Bank {
                code: status.to_string(),
                message: bad_response().to_string(),
            }),
        }
    }

    fn client(&mut self) -> CoreResult<reqwest::Client> {
        if self.client.is_none() {
            self.client = Some(http_client_same_host()?);
        }
        self.client.clone().ok_or_else(bad_response)
    }

    /// One call to the services API with a JSON answer.
    async fn call(
        &mut self,
        post: bool,
        path: &str,
        body: Option<Value>,
        request_key: Option<&str>,
    ) -> CoreResult<(Value, HeaderMap)> {
        let resp = self.send(post, path, &[], body, request_key).await?;
        let headers = resp.headers().clone();
        let raw = super::read_text_limited(resp).await?;
        let value: Value = serde_json::from_str(&raw).map_err(|_| bad_response())?;
        Ok((value, headers))
    }

    /// One successful request to the services API. `body: None` on a POST
    /// sends an empty body. The newest `Authorization` response header is kept
    /// for the next call.
    async fn send(
        &mut self,
        post: bool,
        path: &str,
        query: &[(&str, String)],
        body: Option<Value>,
        request_key: Option<&str>,
    ) -> CoreResult<reqwest::Response> {
        let client = self.client()?;
        let url = format!("{}/{path}", self.api.as_deref().unwrap_or(API));
        let mut req = if post {
            client.post(url)
        } else {
            client.get(url)
        };
        req = req
            .query(query)
            .header(ACCEPT, "application/json")
            .header(ORIGIN, BASE)
            .header(REFERER, format!("{BASE}/"))
            .header("X-CLIENT-INFO", r#"{"ClientType":"Browser"}"#);
        if let Some(token) = &self.token {
            req = req.header(AUTHORIZATION, token.as_str());
        }
        if let Some(key) = request_key {
            req = req.header("X-REQUEST-KEY", key);
        }
        req = match body {
            Some(b) => req.json(&b),
            None if post => req.header(CONTENT_TYPE, "application/json").body(""),
            None => req.header(CONTENT_TYPE, "application/json"),
        };
        let resp = req.send().await?;
        let status = resp.status();
        let headers = resp.headers().clone();
        if let Some(token) = headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .filter(|t| !t.is_empty())
        {
            self.token = Some(token.to_string());
        }
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(CoreError::Authentication {
                message: trf(
                    "Volkswagen Bank: Zugriff abgelehnt (HTTP {0}).",
                    &[&status.as_u16()],
                ),
            });
        }
        if !status.is_success() {
            let body = super::read_text_limited(resp).await.unwrap_or_default();
            let message = http_error_message(status.as_u16(), path, &body);
            // the bank's refusal: the status is the code, so `start_date_refused`
            // can tell it from a failure
            return Err(if status.is_client_error() {
                CoreError::Bank {
                    code: status.as_u16().to_string(),
                    message,
                }
            } else {
                CoreError::Protocol { message }
            });
        }
        Ok(resp)
    }

    /// Finishes the sign-in after the second factor was confirmed.
    async fn execute(&mut self) -> CoreResult<LoginStep> {
        let key = self.request_key.clone().unwrap_or_default();
        let (body, _) = self
            .call(
                true,
                "AuthenticationService/authentication/execute",
                None,
                Some(&key),
            )
            .await?;
        match text(&body, "Status") {
            "Success" => Ok(LoginStep::Authenticated),
            other => Err(rejected(other)),
        }
    }
}

#[async_trait]
impl Portal for HttpPortal {
    async fn start_login(
        &mut self,
        user: &str,
        password: &str,
        _state: &SecretJson,
    ) -> CoreResult<LoginStep> {
        self.token = None;
        self.request_key = None;
        self.push_key = None;
        let (body, headers) = self
            .call(
                true,
                "AuthenticationService/authentication/check",
                Some(json!({ "UserName": user, "Password": password })),
                None,
            )
            .await?;
        let status = text(&body, "Status");
        if status != "SecondFactorAuthenticationRequired" {
            return Err(rejected(status));
        }
        let challenges: Value = headers
            .get("X-CHALLENGES")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or(Value::Null);
        let Some(key) = challenges
            .pointer("/PushTan/AuthorizationChallengeKey")
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            return Err(CoreError::Protocol {
                message: tr("Volkswagen Bank: photoTAN wird noch nicht unterstützt. Bitte pushTAN in der Volkswagen-Bank-App einrichten.").into(),
            });
        };
        self.request_key = headers
            .get("X-REQUEST-KEY")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
            .or_else(|| Some(key.clone()));
        self.push_key = Some(key.clone());
        let (resp, _) = self
            .call(
                true,
                "TransactionAuthorizationService/pushtan/transaction/authorize",
                Some(json!({ "RequestKey": key, "WaitForUserInteraction": false })),
                None,
            )
            .await?;
        match text(&resp, "Status") {
            "AuthorizationPending" => Ok(LoginStep::PushTan),
            "TransactionConfirmed" => self.execute().await,
            other => Err(rejected(other)),
        }
    }

    async fn poll_push(&mut self) -> CoreResult<LoginStep> {
        let Some(key) = self.push_key.clone() else {
            return Err(CoreError::SessionClosed);
        };
        let (resp, _) = self
            .call(
                true,
                "TransactionAuthorizationService/pushtan/transaction/checkstate",
                Some(json!({ "RequestKey": key })),
                None,
            )
            .await?;
        match text(&resp, "Status") {
            "AuthorizationPending" => Ok(LoginStep::PushPending),
            "TransactionConfirmed" => self.execute().await.map_err(super::after_approval_error),
            other => Err(CoreError::Authentication {
                message: trf(
                    "Volkswagen Bank: Die pushTAN wurde abgelehnt oder ist abgelaufen (Status: {0}).",
                    &[&other],
                ),
            }),
        }
    }

    async fn submit_photo_tan(&mut self, _tan: &str) -> CoreResult<LoginStep> {
        Err(CoreError::Protocol {
            message: tr("Volkswagen Bank: photoTAN wird noch nicht unterstützt. Bitte pushTAN in der Volkswagen-Bank-App einrichten.").into(),
        })
    }

    async fn load(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        let today = berlin_today();
        let (list, _) = self
            .call(false, "AccountListService/accountlist", None, None)
            .await?;
        let accounts = parse_accounts(&list, today)?;
        // account number → external ref of the accounts the statements are for
        let numbers = |refs: &[String]| -> HashMap<String, String> {
            accounts
                .iter()
                .map(|a| &a.remote)
                .filter(|a| refs.contains(&a.external_ref))
                .filter(|a| !ctx.skipped_accounts.contains(&a.external_ref))
                .map(|a| (a.account_number.clone(), a.external_ref.clone()))
                .collect()
        };
        let mut known = KnownDocuments::from_state(&ctx.state);
        if let Documents::StatementsOnly(only) = &ctx.documents {
            let wanted = numbers(std::slice::from_ref(only));
            let fetched = statements::fetch(
                self,
                &wanted,
                &mut known,
                today,
                statements::ALL_YEARS,
                &ctx.cancelled,
            )
            .await?;
            // one account's statements: the login's sync date and catch-up stay
            return Ok(FetchResult {
                single_account: true,
                documents: fetched.documents,
                documents_incomplete: fetched.incomplete,
                warnings: fetched.warnings,
                hints: fetched.hints,
                state: known.to_state(),
                ..Default::default()
            });
        }
        let due = ctx.documents.due_statements();
        let wanted = numbers(due);
        let refs: Vec<String> = accounts
            .iter()
            .map(|a| a.remote.external_ref.clone())
            .collect();
        let only = ctx.only_among(&refs);
        let mut out = FetchResult::default();
        for account in accounts {
            let account_ref = &account.remote.external_ref;
            if account.cash_flow && only.is_none_or(|r| r == account_ref) {
                if ctx.cancelled.is_set() {
                    return Err(CoreError::SessionClosed);
                }
                let number = &account.remote.account_number;
                let from = ctx.since_for(account_ref);
                let flow = match self.cash_flow(number, from, today).await {
                    Ok(flow) => flow,
                    // the bank refused the start date (#1043): once more with 90 days.
                    // Also in an ordinary sync when it says so: an account without
                    // recent bookings would fail every time (#1081).
                    Err(e) => {
                        // not `history::retry_since`: the bank's day counts, like in `dateTo`
                        let days = crate::dates::days(super::history::QUIET_MAX_DAYS);
                        let shorter = crate::dates::iso(today - days);
                        if from >= shorter.as_str() || !start_date_refused(&e, ctx.full_fetch) {
                            return Err(e);
                        }
                        if ctx.cancelled.is_set() {
                            return Err(CoreError::SessionClosed);
                        }
                        let from = shorter;
                        let flow = self.cash_flow(number, &from, today).await?;
                        // nothing is missing when the account's last fetch was within these
                        // days, or when what it brings is not stored
                        let last_fetch = ctx.last_fetch_by_account.get(account_ref);
                        let covered = last_fetch.is_some_and(|day| *day >= from)
                            || ctx.skipped_accounts.contains(account_ref);
                        if ctx.full_fetch || !covered {
                            out.warnings
                                .push(super::history::refused_warning(account_ref, &from));
                        }
                        flow
                    }
                };
                out.transactions.extend(parse_cashflow(&flow, account_ref)?);
            }
            out.accounts.push(account.remote);
        }
        if !wanted.is_empty() {
            // Optional: a failed statement fetch never fails the sync.
            let mut fetched_ids = known.clone();
            // after retrieval was switched on again: back to the day it was switched off
            let years = statements::sync_years(ctx.documents.catchup_since(), today);
            let fetched = statements::fetch(
                self,
                &wanted,
                &mut fetched_ids,
                today,
                years,
                &ctx.cancelled,
            );
            match fetched.await {
                Ok(fetched) => {
                    if !fetched.incomplete {
                        out.statements_fetched = due.to_vec();
                    }
                    out.documents = fetched.documents;
                    out.documents_incomplete = fetched.incomplete;
                    out.warnings.extend(fetched.warnings);
                    out.hints.extend(fetched.hints);
                    out.state = fetched_ids.to_state();
                }
                Err(e) => {
                    out.documents_incomplete = true;
                    out.warnings.push(e.to_string());
                }
            }
        }
        Ok(out)
    }

    /// `POST AuthenticationService/logout` with an empty JSON object (browser
    /// capture in #42). Without a session nothing is sent; errors and a missing
    /// answer are ignored, the sync is over.
    async fn logout(&mut self) {
        if self.token.is_some() || self.request_key.is_some() {
            let request = self.call(true, "AuthenticationService/logout", Some(json!({})), None);
            let _ = tokio::time::timeout(LOGOUT_TIMEOUT, request).await;
        }
        // also drops the client with its session cookies
        *self = Self {
            api: self.api.take(),
            ..Self::default()
        };
    }
}

#[async_trait]
impl statements::Archive for HttpPortal {
    async fn list(&mut self, from: Date, to: Date) -> CoreResult<Value> {
        let query = [
            ("AccountStatementsFrom", format!("{from}T00:00:00.000Z")),
            ("AccountStatementsTo", format!("{to}T23:59:59.000Z")),
            ("GetOnlyAccountStatements", "true".to_string()),
        ];
        let path = "MailboxService/archivedocumentinfos";
        let resp = self.send(false, path, &query, None, None).await?;
        let raw = super::read_text_limited(resp).await?;
        serde_json::from_str(&raw).map_err(|_| bad_response())
    }

    async fn download(&mut self, id: &str) -> CoreResult<Vec<u8>> {
        // The portal sends `SetReadFlag: true`; fetching here must not mark
        // anything as read in the user's mailbox.
        let body = json!({
            "DocumentIds": [id],
            "FileName": "Kontoauszüge.zip",
            "SetReadFlag": false,
        });
        let path = "MailboxService/archivedocuments";
        let resp = self.send(true, path, &[], Some(body), None).await?;
        read_body_limited(resp, MAX_DOC_BYTES).await
    }
}

struct PortalAccount {
    remote: RemoteAccount,
    /// The portal offers a booking list for this account.
    cash_flow: bool,
}

fn account_kind(category: &str) -> AccountKind {
    let c = category.to_ascii_lowercase();
    if c.contains("creditcard") || c.contains("cardaccount") {
        AccountKind::CreditCard
    } else if c.contains("current") || c.contains("giro") || c.contains("checking") {
        AccountKind::Checking
    } else if c.contains("loan") || c.contains("installment") || c.contains("credit") {
        AccountKind::Loan
    } else {
        // CallMoneyAccount (Tagesgeld), SavingAccount (Sparbrief), …
        AccountKind::Savings
    }
}

/// `AccountListService/accountlist` → accounts. Any missing field fails the
/// whole call so a changed portal never imports half a picture.
fn parse_accounts(v: &Value, today: Date) -> CoreResult<Vec<PortalAccount>> {
    let list = v
        .get("Accounts")
        .and_then(Value::as_array)
        .ok_or_else(bad_response)?;
    let mut out = Vec::new();
    for a in list {
        let number = text(a, "AccountNumber").trim();
        let iban = text(a, "Iban").trim();
        if number.is_empty() {
            return Err(bad_response());
        }
        let balance_cents = money::decimal(text(a, "Balance"), '.')
            .and_then(money::cents)
            .ok_or_else(bad_response)?;
        let owner = a
            .get("Owners")
            .and_then(Value::as_array)
            .and_then(|o| o.first())
            .map(|o| {
                format!("{} {}", text(o, "FirstName"), text(o, "LastName"))
                    .trim()
                    .to_string()
            })
            .unwrap_or_default();
        let name = match text(a, "ProductName").trim() {
            "" => text(a, "Description").trim(),
            n => n,
        };
        let currency = match text(a, "Currency").trim() {
            "" => "EUR",
            c => c,
        };
        out.push(PortalAccount {
            remote: RemoteAccount {
                external_ref: if iban.is_empty() { number } else { iban }.to_string(),
                name: name.to_string(),
                owner,
                iban: iban.to_string(),
                account_number: number.to_string(),
                currency: currency.to_string(),
                kind: account_kind(text(a, "Category")),
                balance_cents,
                balance_date: portal_date(text(a, "DateOfAccountBalance"))
                    .unwrap_or(today)
                    .to_string(),
            },
            cash_flow: a
                .pointer("/Features/CashFlow")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        });
    }
    Ok(out)
}

/// `CashFlowService/cashflow/list/get` → bookings of one account.
fn parse_cashflow(v: &Value, account_ref: &str) -> CoreResult<Vec<RemoteTransaction>> {
    if text(v, "Status") != "Success" {
        return Err(bad_response());
    }
    let list = v
        .get("CashflowList")
        .and_then(Value::as_array)
        .ok_or_else(bad_response)?;
    let mut out = Vec::new();
    for it in list {
        let posting = portal_date(text(it, "PostingDate")).ok_or_else(bad_response)?;
        let value = portal_date(text(it, "ValueDate")).unwrap_or(posting);
        let credit = amount_or_zero(text(it, "CreditAmount")).ok_or_else(bad_response)?;
        let debit = amount_or_zero(text(it, "DebitAmount")).ok_or_else(bad_response)?;
        let reference = it.get("ReferenceAccount").unwrap_or(&Value::Null);
        let purpose = it
            .get("PaymentNotes")
            .and_then(Value::as_array)
            .map(|notes| {
                notes
                    .iter()
                    .map(|n| text(n, "Text").trim())
                    .filter(|t| !t.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        out.push(RemoteTransaction {
            account_ref: account_ref.to_string(),
            // `DocumentNumber` can repeat within one document; the content id
            // from `store_fetch` is the safer key.
            external_id: String::new(),
            booking_date: posting.to_string(),
            value_date: value.to_string(),
            amount_cents: credit - debit,
            currency: match text(it, "Currency").trim() {
                "" => "EUR".to_string(),
                c => c.to_string(),
            },
            counterparty: text(reference, "AccountHolder").trim().to_string(),
            counterparty_iban: text(reference, "Iban").trim().to_string(),
            purpose,
            booking_text: text(it, "TransactionTypeDescription").trim().to_string(),
            mandate_id: text(it, "MandateId").trim().to_string(),
            creditor_id: text(it, "UniqueCreditorId").trim().to_string(),
            ..Default::default()
        });
    }
    Ok(out)
}

/// Whether the portal refused the start date: an HTTP error has to name it as the
/// reason. The portal's own `Status` gives none and counts in the full fetch (#1043).
fn start_date_refused(e: &CoreError, full_fetch: bool) -> bool {
    let CoreError::Bank { code, message } = e else {
        return false;
    };
    match code.parse::<u16>() {
        Ok(status) => status == 400 && message.contains("DateFrom is too far in the past"),
        Err(_) => full_fetch,
    }
}

/// The booking list leaves the unused side of credit/debit empty.
fn amount_or_zero(s: &str) -> Option<i64> {
    if s.trim().is_empty() {
        Some(0)
    } else {
        money::decimal(s, '.').and_then(money::cents)
    }
}

fn last_sunday(year: i32, month: u32) -> Option<Date> {
    crate::dates::ymd(year, month, 1)?
        .nth_weekday_of_month(-1, Weekday::Sunday)
        .ok()
}

/// Hours Berlin is ahead of UTC: +2 from the last Sunday of March 01:00 UTC to
/// the last Sunday of October 01:00 UTC, otherwise +1.
fn berlin_offset_hours(utc: DateTime) -> i64 {
    let start = last_sunday(utc.year().into(), 3).map(|d| d.at(1, 0, 0, 0));
    let end = last_sunday(utc.year().into(), 10).map(|d| d.at(1, 0, 0, 0));
    match (start, end) {
        (Some(s), Some(e)) if utc >= s && utc < e => 2,
        _ => 1,
    }
}

/// Portal timestamps are UTC (`2026-10-22T22:00:00.0000000Z`) but mark a
/// Berlin calendar day (that one is 23 October), so convert before cutting
/// off the time.
fn portal_date(s: &str) -> Option<Date> {
    let utc = jiff::civil::DateTime::strptime("%Y-%m-%dT%H:%M:%S", s.get(..19)?).ok()?;
    // Portals write 9999-12-31T23:00:00Z for "no date": checked, it is past jiff's range.
    let berlin = utc.checked_add(jiff::Span::new().hours(berlin_offset_hours(utc)));
    Some(berlin.ok()?.date())
}

fn berlin_today() -> Date {
    let now = crate::dates::now_utc();
    (now + jiff::Span::new().hours(berlin_offset_hours(now))).date()
}

/// The message of a refused call: the endpoint and the first 200 characters
/// of the error body on one line (the portal usually says what it did not
/// like). Never the request: it can hold the password. The answer can echo
/// account numbers or IBANs, so IBANs (also grouped) are cut to their first
/// and last four characters and long digit runs are masked before cutting
/// (a cut must not leave the tail of a number behind). This is no full
/// masking of the body: names and free text stay as the portal wrote them.
/// Public reports go through `sanitize_report_text` separately.
fn http_error_message(status: u16, path: &str, body: &str) -> String {
    let ibans = crate::sync_log::replace_ibans(body, |compact| {
        let n = compact.chars().count();
        format!(
            "{}…{}",
            compact.chars().take(4).collect::<String>(),
            compact.chars().skip(n - 4).collect::<String>()
        )
    });
    let detail = mask_digit_runs(&ibans)
        .chars()
        .take(200)
        .collect::<String>()
        .replace(['\n', '\r'], " ");
    format!(
        "{} [{path}] {}",
        trf(
            "Volkswagen Bank: Unerwartete Antwort (HTTP {0}).",
            &[&status],
        ),
        detail.trim_end()
    )
    .trim_end()
    .to_string()
}

/// Runs of 8 or more digits (account numbers, IBAN tails) become `…`;
/// shorter ones (codes, date parts, HTTP statuses) stay.
fn mask_digit_runs(s: &str) -> String {
    fn flush(out: &mut String, run: &mut String) {
        if run.len() >= 8 {
            out.push('…');
        } else {
            out.push_str(run);
        }
        run.clear();
    }
    let mut out = String::with_capacity(s.len());
    let mut run = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            run.push(c);
        } else {
            flush(&mut out, &mut run);
            out.push(c);
        }
    }
    flush(&mut out, &mut run);
    out
}

fn photo_tan_challenge(image: Vec<u8>) -> Challenge {
    Challenge {
        kind: ChallengeKind::ImageCode,
        title: "Volkswagen Bank photoTAN".into(),
        message: tr(
            "Bitte die Grafik mit der photoTAN-App scannen und den angezeigten Code eingeben.",
        )
        .into(),
        method_name: "photoTAN".into(),
        redirect_url: None,
        image: Some(image),
        expires_in_seconds: None,
        poll_interval_seconds: 0,
    }
}

fn push_tan_challenge() -> Challenge {
    Challenge {
        kind: ChallengeKind::DecoupledPush,
        title: "Volkswagen Bank pushTAN".into(),
        message: tr("Bitte den Auftrag in der Volkswagen-Bank-App per pushTAN freigeben.").into(),
        method_name: "pushTAN".into(),
        redirect_url: None,
        image: None,
        expires_in_seconds: None,
        poll_interval_seconds: 3,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    AwaitingPhotoTan,
    AwaitingPush,
    Ready,
}

pub struct VolkswagenBankConnector {
    portal: Box<dyn Portal>,
    stage: Stage,
}

impl VolkswagenBankConnector {
    pub fn new() -> Self {
        Self::with_portal(Box::<HttpPortal>::default())
    }

    fn with_portal(portal: Box<dyn Portal>) -> Self {
        Self {
            portal,
            stage: Stage::Idle,
        }
    }

    /// Moves the dialogue forward and tells the app what to show next.
    fn advance(&mut self, step: LoginStep) -> Phase {
        match step {
            LoginStep::Authenticated => {
                self.stage = Stage::Ready;
                Phase::Ready
            }
            LoginStep::PhotoTan { image } => {
                self.stage = Stage::AwaitingPhotoTan;
                Phase::Challenge(photo_tan_challenge(image))
            }
            LoginStep::PushTan => {
                self.stage = Stage::AwaitingPush;
                Phase::Challenge(push_tan_challenge())
            }
            LoginStep::PushPending => {
                self.stage = Stage::AwaitingPush;
                Phase::Pending(push_tan_challenge())
            }
        }
    }
}

impl Default for VolkswagenBankConnector {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl BankConnector for VolkswagenBankConnector {
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        if ctx.login_name.trim().is_empty() || ctx.secret.expose().is_empty() {
            return Err(CoreError::Authentication {
                message: tr("Benutzername und Passwort erforderlich").into(),
            });
        }
        self.stage = Stage::Idle;
        let step = self
            .portal
            .start_login(ctx.login_name.trim(), ctx.secret.expose(), &ctx.state)
            .await?;
        Ok(self.advance(step))
    }

    async fn respond(
        &mut self,
        _ctx: &ConnectContext,
        response: ChallengeResponse,
    ) -> CoreResult<Phase> {
        let step = match (self.stage, response) {
            (Stage::AwaitingPush, ChallengeResponse::Poll) => self.portal.poll_push().await?,
            (Stage::AwaitingPhotoTan, ChallengeResponse::Code(tan)) => {
                let tan = tan.expose().trim().to_string();
                if tan.is_empty() {
                    return Err(CoreError::InvalidInput {
                        message: tr("Bitte die photoTAN eingeben.").into(),
                    });
                }
                self.portal.submit_photo_tan(&tan).await?
            }
            _ => {
                return Err(CoreError::InvalidInput {
                    message: tr("Volkswagen Bank: Unerwartete Antwort auf die TAN-Abfrage.").into(),
                });
            }
        };
        Ok(self.advance(step))
    }

    async fn fetch(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        if self.stage != Stage::Ready {
            return Err(CoreError::SessionClosed);
        }
        self.portal.load(ctx).await
    }

    async fn finish(&mut self, _ctx: &ConnectContext) {
        self.portal.logout().await;
        self.stage = Stage::Idle;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::secret::SecretString;

    /// Answers each call with the next scripted step.
    struct Scripted {
        steps: VecDeque<LoginStep>,
        loaded: bool,
        logged_out: bool,
    }

    impl Scripted {
        fn new(steps: Vec<LoginStep>) -> Self {
            Self {
                steps: steps.into(),
                loaded: false,
                logged_out: false,
            }
        }
        fn next(&mut self) -> CoreResult<LoginStep> {
            self.steps.pop_front().ok_or(CoreError::SessionClosed)
        }
    }

    #[async_trait]
    impl Portal for Scripted {
        async fn start_login(
            &mut self,
            _user: &str,
            _password: &str,
            _state: &SecretJson,
        ) -> CoreResult<LoginStep> {
            self.next()
        }
        async fn poll_push(&mut self) -> CoreResult<LoginStep> {
            self.next()
        }
        async fn submit_photo_tan(&mut self, tan: &str) -> CoreResult<LoginStep> {
            if tan == "000000" {
                return Err(CoreError::Authentication {
                    message: "wrong tan".into(),
                });
            }
            self.next()
        }
        async fn load(&mut self, _ctx: &ConnectContext) -> CoreResult<FetchResult> {
            self.loaded = true;
            Ok(FetchResult::default())
        }
        async fn logout(&mut self) {
            self.logged_out = true;
        }
    }

    fn ctx(user: &str, password: &str) -> ConnectContext {
        ConnectContext {
            connection_id: 1,
            login_name: user.into(),
            secret: SecretString::new(password.into()),
            since: "2026-01-01".into(),
            ..Default::default()
        }
    }

    fn connector(steps: Vec<LoginStep>) -> VolkswagenBankConnector {
        VolkswagenBankConnector::with_portal(Box::new(Scripted::new(steps)))
    }

    #[tokio::test]
    async fn photo_tan_flow_shows_the_image_then_accepts_the_code() {
        let mut c = connector(vec![
            LoginStep::PhotoTan {
                image: vec![1, 2, 3],
            },
            LoginStep::Authenticated,
        ]);
        let ctx = ctx("demo", "geheim");
        let Phase::Challenge(ch) = c.begin(&ctx).await.unwrap() else {
            panic!("expected a challenge");
        };
        assert_eq!(ch.kind, ChallengeKind::ImageCode);
        assert_eq!(ch.image, Some(vec![1, 2, 3]));
        assert_eq!(ch.method_name, "photoTAN");
        let done = c
            .respond(
                &ctx,
                ChallengeResponse::Code(SecretString::new(" 123456 ".into())),
            )
            .await
            .unwrap();
        assert!(matches!(done, Phase::Ready));
        assert!(c.fetch(&ctx).await.is_ok());
    }

    #[tokio::test]
    async fn push_tan_flow_polls_until_approved() {
        let mut c = connector(vec![
            LoginStep::PushTan,
            LoginStep::PushPending,
            LoginStep::Authenticated,
        ]);
        let ctx = ctx("demo", "geheim");
        let Phase::Challenge(ch) = c.begin(&ctx).await.unwrap() else {
            panic!("expected a challenge");
        };
        assert_eq!(ch.kind, ChallengeKind::DecoupledPush);
        assert!(ch.image.is_none() && ch.poll_interval_seconds > 0);
        assert!(matches!(
            c.respond(&ctx, ChallengeResponse::Poll).await.unwrap(),
            Phase::Pending(_)
        ));
        assert!(matches!(
            c.respond(&ctx, ChallengeResponse::Poll).await.unwrap(),
            Phase::Ready
        ));
    }

    #[tokio::test]
    async fn trusted_device_skips_the_second_factor() {
        let mut c = connector(vec![LoginStep::Authenticated]);
        let ctx = ctx("demo", "geheim");
        assert!(matches!(c.begin(&ctx).await.unwrap(), Phase::Ready));
        assert!(c.fetch(&ctx).await.is_ok());
    }

    #[tokio::test]
    async fn rejects_missing_credentials_and_wrong_answers() {
        let mut c = connector(vec![]);
        for (u, p) in [("", "x"), ("  ", "x"), ("demo", "")] {
            assert!(matches!(
                c.begin(&ctx(u, p)).await,
                Err(CoreError::Authentication { .. })
            ));
        }
        let ctx = ctx("demo", "geheim");
        // answering before a challenge exists
        assert!(matches!(
            c.respond(&ctx, ChallengeResponse::Poll).await,
            Err(CoreError::InvalidInput { .. })
        ));
        // a photoTAN challenge cannot be polled; an empty or wrong code fails
        let mut c = connector(vec![LoginStep::PhotoTan { image: vec![0] }]);
        c.begin(&ctx).await.unwrap();
        assert!(matches!(
            c.respond(&ctx, ChallengeResponse::Poll).await,
            Err(CoreError::InvalidInput { .. })
        ));
        assert!(matches!(
            c.respond(
                &ctx,
                ChallengeResponse::Code(SecretString::new("  ".into()))
            )
            .await,
            Err(CoreError::InvalidInput { .. })
        ));
        assert!(matches!(
            c.respond(
                &ctx,
                ChallengeResponse::Code(SecretString::new("000000".into()))
            )
            .await,
            Err(CoreError::Authentication { .. })
        ));
    }

    #[tokio::test]
    async fn fetch_needs_a_finished_login_and_finish_signs_out() {
        let mut c = connector(vec![LoginStep::PushTan]);
        let ctx = ctx("demo", "geheim");
        assert!(matches!(c.fetch(&ctx).await, Err(CoreError::SessionClosed)));
        c.begin(&ctx).await.unwrap();
        assert!(matches!(c.fetch(&ctx).await, Err(CoreError::SessionClosed)));
        c.finish(&ctx).await;
        assert_eq!(c.stage, Stage::Idle);
    }

    #[test]
    fn decimal_strings_become_cents() {
        assert_eq!(amount_or_zero("71.01"), Some(7101));
        assert_eq!(amount_or_zero("-0.31"), Some(-31));
        assert_eq!(amount_or_zero(""), Some(0));
        assert_eq!(amount_or_zero(" "), Some(0));
        for bad in ["x", "1,00", "1.005"] {
            assert_eq!(amount_or_zero(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn portal_timestamps_are_converted_to_the_berlin_day() {
        let day = |s: &str| portal_date(s).map(|d| d.to_string());
        // 22:00/23:00 UTC is already the next day in Berlin.
        assert_eq!(
            day("2026-10-22T22:00:00.0000000Z").as_deref(),
            Some("2026-10-23")
        );
        assert_eq!(
            day("2026-10-24T22:00:00.0000000Z").as_deref(),
            Some("2026-10-25")
        );
        assert_eq!(
            day("2026-02-10T23:00:00.0000000Z").as_deref(),
            Some("2026-02-11")
        );
        assert_eq!(
            day("2026-11-16T09:17:30.0000000Z").as_deref(),
            Some("2026-11-16")
        );
        // Daylight saving switches: 29 March 2026 and 25 October 2026, 01:00 UTC.
        assert_eq!(day("2026-03-28T23:30:00Z").as_deref(), Some("2026-03-29"));
        assert_eq!(day("2026-03-29T22:30:00Z").as_deref(), Some("2026-03-30"));
        assert_eq!(day("2026-10-25T00:30:00Z").as_deref(), Some("2026-10-25"));
        assert_eq!(day("2026-10-25T23:30:00Z").as_deref(), Some("2026-10-26"));
        assert_eq!(day("x"), None);
        assert_eq!(day(""), None);
    }

    #[test]
    fn refused_calls_name_the_endpoint_and_the_start_of_the_answer() {
        let path = "CashFlowService/cashflow/list/get";
        let msg = http_error_message(400, path, "{\"Message\":\n\"dateFrom invalid\"}\r\n");
        assert!(msg.contains("HTTP 400"), "{msg}");
        assert!(msg.contains("[CashFlowService/cashflow/list/get]"), "{msg}");
        assert!(msg.contains("dateFrom invalid"), "{msg}");
        assert!(!msg.contains(['\n', '\r']), "{msg}");
        assert!(!msg.ends_with(' '), "{msg:?}");

        // Cut after 200 characters (not bytes: no panic on umlauts), nothing after it.
        let long = format!("{}TAIL", "ä".repeat(300));
        let msg = http_error_message(500, path, &long);
        assert_eq!(msg.matches('ä').count(), 200, "{msg}");
        assert!(!msg.contains("TAIL"), "{msg}");

        // An empty body leaves just status and endpoint.
        let msg = http_error_message(502, path, "");
        assert!(
            msg.ends_with("[CashFlowService/cashflow/list/get]"),
            "{msg:?}"
        );

        // Echoed account numbers and IBANs are masked; short codes and dates stay.
        let msg = http_error_message(
            400,
            path,
            "{\"accountNumber\":\"1234567890\",\"Iban\":\"DE89370400440532013000\",\"Code\":\"E4711\",\"dateFrom\":\"2026-10-23Z\"}",
        );
        assert!(!msg.contains("1234567890"), "{msg}");
        assert!(!msg.contains("370400440532013000"), "{msg}");
        assert!(!msg.contains("89370400"), "{msg}");
        assert!(msg.contains("\"accountNumber\":\"…\""), "{msg}");
        assert!(msg.contains("E4711"), "{msg}");
        assert!(msg.contains("2026-10-23Z"), "{msg}");

        // A grouped IBAN (every digit group is short) is cut to first/last four.
        let msg = http_error_message(
            400,
            path,
            "{\"Message\":\"IBAN DE89 3704 0044 0532 0130 00 unbekannt\"}",
        );
        assert!(!msg.contains("3704 0044"), "{msg}");
        assert!(!msg.contains("0532"), "{msg}");
        assert!(msg.contains("DE89…3000"), "{msg}");
        assert!(msg.contains("unbekannt"), "{msg}");

        // A number at the 200-character cut is masked as a whole, no tail left.
        let msg = http_error_message(400, path, &format!("{}1234567890", "x".repeat(195)));
        assert!(!msg.contains("12345"), "{msg}");
        assert!(msg.ends_with('…'), "{msg:?}");
    }

    #[test]
    fn account_categories_map_to_kinds() {
        assert!(matches!(
            account_kind("CallMoneyAccount"),
            AccountKind::Savings
        ));
        assert!(matches!(
            account_kind("SavingAccount"),
            AccountKind::Savings
        ));
        assert!(matches!(
            account_kind("CurrentAccount"),
            AccountKind::Checking
        ));
        assert!(matches!(
            account_kind("CreditCardAccount"),
            AccountKind::CreditCard
        ));
        assert!(matches!(account_kind("InstallmentLoan"), AccountKind::Loan));
    }

    #[test]
    fn account_list_is_parsed_strictly() {
        let today = jiff::civil::date(2026, 11, 16);
        let v = json!({"Accounts": [
            {"AccountNumber": "123", "Iban": "DE00123", "Balance": "71.01",
             "ProductName": "Plus Konto online", "Currency": "EUR",
             "Category": "CallMoneyAccount",
             "Owners": [{"FirstName": "Erika", "LastName": "Mustermann"}],
             "DateOfAccountBalance": "2026-11-16T09:17:30.0000000Z",
             "Features": {"CashFlow": true}},
            {"AccountNumber": "456", "Iban": "", "Balance": "1000.00",
             "ProductName": "", "Description": "Sparbrief",
             "Category": "SavingAccount", "Features": {"CashFlow": false}},
        ]});
        let accounts = parse_accounts(&v, today).unwrap();
        assert_eq!(accounts.len(), 2);
        let a = &accounts[0];
        assert_eq!(a.remote.external_ref, "DE00123");
        assert_eq!(a.remote.account_number, "123");
        assert_eq!(a.remote.name, "Plus Konto online");
        assert_eq!(a.remote.owner, "Erika Mustermann");
        assert_eq!(a.remote.balance_cents, 7101);
        assert_eq!(a.remote.balance_date, "2026-11-16");
        assert!(a.cash_flow);
        let b = &accounts[1];
        assert_eq!(b.remote.external_ref, "456");
        assert_eq!(b.remote.name, "Sparbrief");
        assert_eq!(b.remote.currency, "EUR");
        assert_eq!(b.remote.balance_date, "2026-11-16");
        assert!(!b.cash_flow);

        assert!(parse_accounts(&json!({}), today).is_err());
        let no_balance = json!({"Accounts": [{"AccountNumber": "1", "Features": {}}]});
        assert!(parse_accounts(&no_balance, today).is_err());
        let no_number = json!({"Accounts": [{"Balance": "1.00"}]});
        assert!(parse_accounts(&no_number, today).is_err());
    }

    #[test]
    fn cash_flow_becomes_signed_bookings() {
        let v = json!({"Status": "Success", "CashflowList": [
            {"PostingDate": "2026-10-22T22:00:00.0000000Z",
             "ValueDate": "2026-10-24T22:00:00.0000000Z",
             "TransactionTypeDescription": "Habenzinsen",
             "ReferenceAccount": {"AccountHolder": "", "Iban": ""},
             "PaymentNotes": [{"Text": "25.09.26 - 25.10.26"}, {"Text": "Zinssatz 2,5 %"}],
             "CreditAmount": "156.92", "DebitAmount": "", "Currency": "EUR"},
            {"PostingDate": "2026-02-10T23:00:00.0000000Z",
             "ValueDate": "2026-02-10T23:00:00.0000000Z",
             "TransactionTypeDescription": "Lastschrift",
             "ReferenceAccount": {"AccountHolder": "Muster GmbH", "Iban": "DE99"},
             "MandateId": "M-1", "UniqueCreditorId": "DE98ZZZ0",
             "PaymentNotes": [], "CreditAmount": "", "DebitAmount": "5.66"},
        ]});
        let tx = parse_cashflow(&v, "DE00123").unwrap();
        assert_eq!(tx.len(), 2);
        assert_eq!(tx[0].account_ref, "DE00123");
        assert_eq!(tx[0].amount_cents, 15_692);
        assert_eq!(tx[0].booking_date, "2026-10-23");
        assert_eq!(tx[0].value_date, "2026-10-25");
        assert_eq!(tx[0].purpose, "25.09.26 - 25.10.26 Zinssatz 2,5 %");
        assert_eq!(tx[0].booking_text, "Habenzinsen");
        assert_eq!(tx[0].currency, "EUR");
        assert!(tx[0].external_id.is_empty());
        assert_eq!(tx[1].amount_cents, -566);
        assert_eq!(tx[1].booking_date, "2026-02-11");
        assert_eq!(tx[1].counterparty, "Muster GmbH");
        assert_eq!(tx[1].counterparty_iban, "DE99");
        assert_eq!(tx[1].mandate_id, "M-1");
        assert_eq!(tx[1].creditor_id, "DE98ZZZ0");

        assert!(parse_cashflow(&json!({"Status": "Error"}), "x").is_err());
        assert!(parse_cashflow(&json!({"Status": "Success"}), "x").is_err());
        let bad_amount = json!({"Status": "Success", "CashflowList": [
            {"PostingDate": "2026-02-10T23:00:00Z", "CreditAmount": "1,00"}]});
        assert!(parse_cashflow(&bad_amount, "x").is_err());
        let no_date = json!({"Status": "Success", "CashflowList": [{"CreditAmount": "1.00"}]});
        assert!(parse_cashflow(&no_date, "x").is_err());
    }
}
