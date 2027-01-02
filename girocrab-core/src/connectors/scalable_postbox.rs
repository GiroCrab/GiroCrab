//! Scalable Capital web mailbox and broker transaction PDFs (#4543).
//!
//! The official CLI GraphQL endpoint used by [`super::scalable::ScalableConnector`] does not
//! expose PDF documents. [`ScalablePostbox`] is an optional [`PostboxSource`] (off by default)
//! that uses a web session established by the user in an in-app browser window
//! (cookies stored encrypted in the vault until Scalable rejects them or the user clears the
//! session, never in a persistent WebKit store on disk) to fetch:
//!
//! 1. Mailbox PDFs (`documentMailbox`) for the user's active Scalable accounts (broker,
//!    overnight savings, fixed-term savings, wealth) as well as customer-wide Scalable notices.
//!    Baader Bank documents and portfolios that do not belong to an active Scalable account
//!    are skipped (Baader Bank is tracked separately in #4490).
//! 2. Broker transaction PDFs (`moreTransactions` on `/broker/api/data`), linked to their
//!    corresponding cash booking (`sc:<tx_id>`) while filed at the brokerage depot
//!    (`sc:depot:<pid>`). Ex-ante order cost disclosures (`Kosteninformation`) are skipped by
//!    default unless opted in.
//!
//! The interface is unofficial.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Duration;

use async_trait::async_trait;
use reqwest::Url;
use serde_json::{Value, json};
use zeroize::Zeroize;

use super::comdirect_postbox::PostboxSource;
use super::{
    BROWSER_UA, ChallengeResponse, ConnectContext, MAX_DOC_BYTES, Phase, RemoteAccount,
    client_builder, read_body_limited,
};
use crate::documents::{RemoteDocument, account_document_type};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};
use crate::secret::SecretString;

/// `bank_connections.connector` key of Scalable Capital logins.
pub(crate) const SCALABLE_KEY: &str = "scalable";
/// Stable `source_url` prefix of Scalable Capital documents (rule 3).
pub(crate) const SOURCE_PREFIX: &str = "scalable:doc:";

const WEB_HOST: &str = "de.scalable.capital";
const COCKPIT_URL: &str = "https://de.scalable.capital/cockpit/";
const COCKPIT_GRAPHQL_URL: &str = "https://de.scalable.capital/cockpit/graphql";
const BROKER_DATA_URL: &str = "https://de.scalable.capital/broker/api/data";
const DOWNLOAD_URL: &str = "https://de.scalable.capital/cockpit/api/download";

const MAX_JSON_BYTES: usize = 16 * 1024 * 1024;
const TX_PAGE_SIZE: u32 = 50;
/// Broker receipts: at most 400 pages of 50 = 20,000 transactions per portfolio and fetch. A longer
/// history leaves the listing incomplete, so the Postfach window stays open.
const TX_MAX_PAGES: usize = 400;

const Q_PERSON_OVERVIEW: &str =
    r#"query PersonOverview($id: ID!) { personOverview(id: $id) { id } }"#;
const Q_BROKER_PORTFOLIOS: &str = r#"query AccountBrokerPortfolios($personId: ID!) { account(id: $personId) { brokerPortfolios { id custodianBank } } }"#;
const Q_MAILBOX: &str = r#"query DocumentMailbox($userId: ID!) { documentMailbox(userId: $userId) { documents { id date senderName subject portfolioId } } }"#;
const Q_BROKER_TX_DOCS: &str = r#"query BrokerTransactionDocuments($accountId: ID!, $portfolioId: ID!, $input: BrokerTransactionInput!) {
  account(id: $accountId) {
    brokerPortfolio(id: $portfolioId) {
      moreTransactions(input: $input) {
        cursor
        transactions {
          id
          type
          lastEventDateTime
          description
          documents { id url label }
        }
      }
    }
  }
}"#;

/// Active accounts of this Scalable connection, grouped by their Scalable product ID.
#[derive(Default)]
struct ActiveAccounts {
    broker_pids: BTreeSet<String>,
    overnight_ids: HashSet<String>,
    fixedterm_ids: HashSet<String>,
    wealth_ids: HashSet<String>,
}

impl ActiveAccounts {
    fn from_remote(accounts: &[&RemoteAccount]) -> Self {
        let mut out = Self::default();
        for a in accounts {
            if let Some(pid) = a
                .external_ref
                .strip_prefix("sc:depot:")
                .or_else(|| a.external_ref.strip_prefix("sc:cash:"))
            {
                if !pid.is_empty() {
                    out.broker_pids.insert(pid.to_string());
                }
            } else if let Some(id) = a.external_ref.strip_prefix("sc:overnight:") {
                if !id.is_empty() {
                    out.overnight_ids.insert(id.to_string());
                }
            } else if let Some(id) = a.external_ref.strip_prefix("sc:fixedterm:") {
                if !id.is_empty() {
                    out.fixedterm_ids.insert(id.to_string());
                }
            } else if let Some(id) = a.external_ref.strip_prefix("sc:wealth:")
                && !id.is_empty()
            {
                out.wealth_ids.insert(id.to_string());
            }
        }
        out
    }
}

pub(crate) struct ScalablePostbox {
    /// Download IDs (part after `SOURCE_PREFIX`) already stored in the vault.
    known: HashSet<String>,
    /// Whether to include ex-ante order `Kosteninformation` PDFs from broker transactions.
    include_cost_info: bool,
    /// Session cookies obtained from the in-app web login (only sent to `de.scalable.capital`).
    cookies: SecretString,
    person_id: String,
    active: ActiveAccounts,
    /// `source_url` -> target `account.external_ref` (`None` = intentionally unassigned).
    targets: HashMap<String, Option<String>>,
    incomplete: bool,
    auth_failed: bool,
    products_partial: bool,
    client: Option<reqwest::Client>,
    cancelled: super::CancelFlag,
}

impl ScalablePostbox {
    pub(crate) fn new(
        known: HashSet<String>,
        include_cost_info: bool,
        cookies: SecretString,
    ) -> Self {
        Self {
            known,
            include_cost_info,
            cookies,
            person_id: String::new(),
            active: ActiveAccounts::default(),
            targets: HashMap::new(),
            incomplete: false,
            auth_failed: false,
            products_partial: false,
            client: None,
            cancelled: Default::default(),
        }
    }

    fn log(msg: &str) {
        crate::depot_debug::log(&format!("scalable_postbox: {msg}"));
    }

    fn client(&mut self) -> CoreResult<&reqwest::Client> {
        if self.client.is_none() {
            let built = client_builder(Duration::from_secs(45))
                .user_agent(BROWSER_UA)
                .redirect(reqwest::redirect::Policy::none())
                .build()?;
            self.client = Some(built);
        }
        Ok(self.client.as_ref().expect("initialized above"))
    }

    async fn graphql(
        &mut self,
        endpoint: &str,
        operation: &str,
        query: &str,
        variables: Value,
    ) -> CoreResult<Value> {
        let url = Url::parse(endpoint)
            .map_err(|_| CoreError::protocol("Scalable Capital: ungültige Endpunkt-URL"))?;
        if !allowed_web_url(&url) {
            return Err(CoreError::protocol(
                "Scalable Capital: ungültiger GraphQL-Host",
            ));
        }
        let mut cookie_header = self.cookies.expose().to_string();
        let client = self.client()?.clone();
        let req = client
            .post(url)
            .header(reqwest::header::COOKIE, &cookie_header)
            .header("Origin", format!("https://{WEB_HOST}"))
            .header("Referer", COCKPIT_URL)
            .json(&json!({
                "operationName": operation,
                "query": query,
                "variables": variables,
            }));
        cookie_header.zeroize();
        let resp = req.send().await?;
        let status = resp.status();
        let bytes = read_body_limited(resp, MAX_JSON_BYTES).await?;
        if status == reqwest::StatusCode::UNAUTHORIZED
            || status == reqwest::StatusCode::FORBIDDEN
            || status.is_redirection()
        {
            self.auth_failed = true;
            return Err(session_expired_error());
        }
        let v: Value = match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(_) => {
                // a login page instead of JSON means the session is gone; an HTML error page of a
                // failed request (e.g. 502) is a server failure, not a rejected session
                if html_login_page(status, &bytes) {
                    self.auth_failed = true;
                    return Err(session_expired_error());
                }
                return Err(CoreError::protocol(trf(
                    "Scalable Capital: unlesbare Antwort (HTTP {0}).",
                    &[&status.as_u16()],
                )));
            }
        };
        if let Some(errs) = v["errors"].as_array().filter(|a| !a.is_empty()) {
            let code = errs[0]["extensions"]["code"].as_str().unwrap_or("");
            Self::log(&format!(
                "{operation}: graphql error code={code} status={}",
                status.as_u16()
            ));
            if code == "UNAUTHENTICATED" {
                self.auth_failed = true;
                return Err(session_expired_error());
            }
            return Err(CoreError::protocol(trf(
                "Scalable Capital: unerwartete Antwort ({0}).",
                &[&operation],
            )));
        }
        if !status.is_success() {
            return Err(CoreError::protocol(trf(
                "Scalable Capital: Anfrage fehlgeschlagen (HTTP {0}).",
                &[&status.as_u16()],
            )));
        }
        Ok(v["data"].clone())
    }

    async fn active_scalable_broker_pids(&mut self, person_id: &str) -> Option<BTreeSet<String>> {
        let v = self
            .graphql(
                COCKPIT_GRAPHQL_URL,
                "AccountBrokerPortfolios",
                Q_BROKER_PORTFOLIOS,
                json!({"personId": person_id}),
            )
            .await
            .ok()?;
        let mut web_scalable = BTreeSet::new();
        for p in v["account"]["brokerPortfolios"].as_array()? {
            let id = str_of(&p["id"]);
            let custodian = str_of(&p["custodianBank"]);
            if !id.is_empty() && custodian.eq_ignore_ascii_case("SCALABLE") {
                web_scalable.insert(id);
            }
        }
        // Only portfolios that are both active in GiroCrab (not deselected/archived) and held
        // with custodianBank == SCALABLE (excluding legacy Baader Bank depots).
        Some(
            web_scalable
                .intersection(&self.active.broker_pids)
                .cloned()
                .collect(),
        )
    }

    async fn fetch_mailbox_entries(
        &mut self,
        person_id: &str,
        scalable_broker_pids: &BTreeSet<String>,
        since: &str,
        seen_sources: &mut HashSet<String>,
        out: &mut Vec<Value>,
    ) -> bool {
        let Ok(data) = self
            .graphql(
                COCKPIT_GRAPHQL_URL,
                "DocumentMailbox",
                Q_MAILBOX,
                json!({"userId": person_id}),
            )
            .await
        else {
            return false;
        };
        let Some(docs) = data["documentMailbox"]["documents"].as_array() else {
            return false;
        };
        let mut accepted = 0usize;
        let mut known_stubs = 0usize;
        let mut skipped = MailboxSkipCounts::default();
        for doc in docs {
            match map_mailbox_document(
                doc,
                since,
                scalable_broker_pids,
                &self.active,
                self.include_cost_info,
            ) {
                Ok((entry, target)) => {
                    let source = str_of(&entry["source"]);
                    if !source.is_empty() && seen_sources.insert(source.clone()) {
                        if self.is_known(&source) {
                            known_stubs += 1;
                        } else {
                            accepted += 1;
                        }
                        // Keep known documents in the listing so FintsWithPostbox emits their
                        // stub (without downloading again) for late account/booking assignment.
                        self.targets.insert(source, target);
                        out.push(entry);
                    }
                }
                Err(reason) => skipped.record(reason),
            }
        }
        Self::log(&format!(
            "mailbox: total={} new={} known={} skipped_baader={} skipped_unknown_pid={} skipped_old={} skipped_cost_info={} skipped_other={}",
            docs.len(),
            accepted,
            known_stubs,
            skipped.baader,
            skipped.unknown_pid,
            skipped.old,
            skipped.cost_info,
            skipped.other,
        ));
        true
    }

    async fn fetch_broker_tx_entries(
        &mut self,
        person_id: &str,
        pid: &str,
        since: &str,
        seen_sources: &mut HashSet<String>,
        out: &mut Vec<Value>,
    ) -> bool {
        let mut cursor: Option<String> = None;
        let mut pages = 0usize;
        let mut accepted = 0usize;
        let mut known_stubs = 0usize;
        let mut limit_reached = false;
        loop {
            if self.cancelled.is_set() {
                return false;
            }
            let input = json!({
                "pageSize": TX_PAGE_SIZE,
                "cursor": cursor,
            });
            let Ok(v) = self
                .graphql(
                    BROKER_DATA_URL,
                    "BrokerTransactionDocuments",
                    Q_BROKER_TX_DOCS,
                    json!({
                        "accountId": person_id,
                        "portfolioId": pid,
                        "input": input,
                    }),
                )
                .await
            else {
                return false;
            };
            let more = &v["account"]["brokerPortfolio"]["moreTransactions"];
            let Some(txs) = more["transactions"].as_array() else {
                return false;
            };
            let mut all_older = !txs.is_empty();
            for tx in txs {
                let date = iso_date_prefix(str_of(&tx["lastEventDateTime"]).as_str());
                if since.is_empty() || date.is_empty() || date.as_str() >= since {
                    all_older = false;
                }
                for (entry, target) in
                    map_transaction_documents(tx, pid, since, self.include_cost_info)
                {
                    let source = str_of(&entry["source"]);
                    if !source.is_empty() && seen_sources.insert(source.clone()) {
                        if self.is_known(&source) {
                            known_stubs += 1;
                        } else {
                            accepted += 1;
                        }
                        // Keep known documents in the listing so FintsWithPostbox emits their
                        // stub (without downloading again) for late cash-booking linking.
                        self.targets.insert(source, target);
                        out.push(entry);
                    }
                }
            }
            pages += 1;
            cursor = more["cursor"]
                .as_str()
                .filter(|c| !c.is_empty())
                .map(str::to_string);
            if cursor.is_none() || txs.is_empty() || all_older {
                break;
            }
            if pages >= TX_MAX_PAGES {
                limit_reached = true;
                self.incomplete = true;
                break;
            }
        }
        Self::log(&format!(
            "broker tx docs: new={} known={} pages={} limit_reached={}",
            accepted, known_stubs, pages, limit_reached
        ));
        !limit_reached
    }
}

#[async_trait]
impl PostboxSource for ScalablePostbox {
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        self.cancelled = ctx.cancelled.clone();
        self.person_id.clear();
        self.targets.clear();
        self.incomplete = false;
        self.auth_failed = false;

        if !valid_cookie_header(self.cookies.expose()) {
            return Err(CoreError::Authentication {
                message: tr(
                    "Für das Scalable-Postfach ist eine Anmeldung im Browser-Fenster erforderlich.",
                )
                .into(),
            });
        }

        let state_pid = ctx.state.with_value(|v| str_of(&v["person_id"]));
        if state_pid.is_empty() {
            // Do not classify a missing local identifier as rejected web authentication: valid
            // web cookies stay stored while the user completes a regular CLI sync first.
            return Err(CoreError::protocol(tr(
                "Für das Scalable-Postfach fehlt die Benutzerkennung. Bitte zuerst einmal regulär Umsätze und Depot abrufen.",
            )));
        }

        let v = self
            .graphql(
                COCKPIT_GRAPHQL_URL,
                "PersonOverview",
                Q_PERSON_OVERVIEW,
                json!({"id": state_pid}),
            )
            .await?;
        let pid = str_of(&v["personOverview"]["id"]);
        if pid.is_empty() || pid != state_pid {
            return Err(session_expired_error());
        }
        self.person_id = pid;
        Ok(Phase::Ready)
    }

    async fn respond(
        &mut self,
        _ctx: &ConnectContext,
        _response: ChallengeResponse,
    ) -> CoreResult<Phase> {
        if self.person_id.is_empty() {
            Err(CoreError::SessionClosed)
        } else {
            Ok(Phase::Ready)
        }
    }

    async fn list(&mut self, since: &str) -> Option<Vec<Value>> {
        let person_id = self.person_id.clone();
        if person_id.is_empty() || self.cancelled.is_set() {
            return None;
        }
        if self.products_partial {
            // At least one CLI product fetch (overnight, fixed-term, wealth) failed in this sync,
            // so its accounts may be absent from `self.active`: keep the postbox window open.
            self.incomplete = true;
        }
        let scalable_broker_pids = match self.active_scalable_broker_pids(&person_id).await {
            Some(pids) => pids,
            None => {
                // Do not fall back to unfiltered CLI broker PIDs: they could include legacy
                // Baader Bank depots. Fetch customer-wide mailbox notices and keep the window open.
                self.incomplete = true;
                BTreeSet::new()
            }
        };
        let mut out = Vec::new();
        let mut seen = HashSet::new();

        let mailbox_ok = self
            .fetch_mailbox_entries(
                &person_id,
                &scalable_broker_pids,
                since,
                &mut seen,
                &mut out,
            )
            .await;
        if !mailbox_ok {
            self.incomplete = true;
        }

        let mut tx_ok_any = false;
        let mut tx_attempted = 0usize;
        for pid in &scalable_broker_pids {
            if self.cancelled.is_set() {
                self.incomplete = true;
                break;
            }
            tx_attempted += 1;
            if self
                .fetch_broker_tx_entries(&person_id, pid, since, &mut seen, &mut out)
                .await
            {
                tx_ok_any = true;
            } else {
                self.incomplete = true;
            }
        }

        // a failed listing still hands over what its successful pages brought (marked incomplete,
        // the window stays); nothing usable, or a rejected session: no listing
        if !mailbox_ok && (tx_attempted == 0 || !tx_ok_any) && (out.is_empty() || self.auth_failed)
        {
            return None;
        }
        // Download newest documents first so partial/skipped runs already bring the latest
        // statements and trade confirmations.
        out.sort_by(|a, b| str_of(&b["date"]).cmp(&str_of(&a["date"])));
        Some(out)
    }

    async fn download(&mut self, _ctx: &ConnectContext, entry: &Value) -> Option<RemoteDocument> {
        if self.cancelled.is_set() {
            return None;
        }
        let mut doc = self.stub(entry)?;
        let id = entry["download_id"].as_str()?;
        if !is_valid_download_id(id) {
            return None;
        }
        let mut cookie_header = self.cookies.expose().to_string();
        let client = self.client().ok()?.clone();
        let req = client
            .get(DOWNLOAD_URL)
            .query(&[("id", id)])
            .header(reqwest::header::COOKIE, &cookie_header)
            .header("Referer", COCKPIT_URL);
        cookie_header.zeroize();
        let resp = req.send().await.ok()?;
        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED
            || status == reqwest::StatusCode::FORBIDDEN
            || status.is_redirection()
        {
            Self::log(&format!("download auth rejected HTTP {}", status.as_u16()));
            self.auth_failed = true;
            return None;
        }
        if !status.is_success() {
            Self::log(&format!("download HTTP {}", status.as_u16()));
            return None;
        }
        let bytes = read_body_limited(resp, MAX_DOC_BYTES).await.ok()?;
        if bytes.len() < 5 || !bytes.starts_with(b"%PDF-") {
            if bytes.iter().copied().find(|b| !b.is_ascii_whitespace()) == Some(b'<') {
                Self::log("download auth rejected: HTML response");
                self.auth_failed = true;
            } else {
                Self::log("download rejected: not a PDF");
            }
            return None;
        }
        doc.bytes = bytes;
        Some(doc)
    }

    fn stub(&self, entry: &Value) -> Option<RemoteDocument> {
        let source_url = entry["source"].as_str()?.to_string();
        let title = entry["title"].as_str()?.to_string();
        let date = entry["date"].as_str().unwrap_or("").to_string();
        let file_name = entry["file_name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| default_file_name(&title, &date));
        let doc_type = entry["doc_type"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| account_document_type(&title).to_string());
        let booking_external_id = entry["booking_external_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        Some(RemoteDocument {
            account_ref: String::new(),
            booking_external_id,
            title,
            doc_type,
            mime_type: "application/pdf".into(),
            file_name,
            bytes: Vec::new(),
            source_url,
            date,
            delivered: String::new(),
        })
    }

    fn is_known(&self, source_url: &str) -> bool {
        source_url
            .strip_prefix(SOURCE_PREFIX)
            .is_some_and(|id| self.known.contains(id))
    }

    fn listing_incomplete(&self) -> bool {
        self.incomplete
    }

    fn auth_error_message(&self) -> Option<String> {
        self.auth_failed
            .then(|| session_expired_error().to_string())
    }

    fn set_products_partial(&mut self) {
        self.products_partial = true;
    }

    async fn finish(&mut self, _ctx: &ConnectContext) {
        self.cookies = SecretString::default();
        self.person_id.clear();
        self.client = None;
    }

    fn set_accounts(&mut self, accounts: &[&RemoteAccount], _complete: bool) {
        // `ScalableConnector` leaves `FetchResult::accounts_complete` false so partial API
        // glitches never auto-archive accounts; do not mark the postbox listing incomplete on it.
        self.active = ActiveAccounts::from_remote(accounts);
    }

    fn label(&self) -> String {
        tr("Scalable-Postfach").into()
    }

    fn assign<'a>(
        &self,
        doc: &RemoteDocument,
        accounts: &[&'a RemoteAccount],
    ) -> Option<&'a RemoteAccount> {
        let target = self.targets.get(&doc.source_url)?.as_deref()?;
        accounts.iter().copied().find(|a| a.external_ref == target)
    }
}

// ------------------------------------------------------------------ validation & mapping

/// A successful response that is an HTML page (the sign-in) instead of JSON: the session is
/// gone. An HTML error page of a failed request (e.g. 502) is a server failure instead.
fn html_login_page(status: reqwest::StatusCode, body: &[u8]) -> bool {
    status.is_success() && body.iter().copied().find(|b| !b.is_ascii_whitespace()) == Some(b'<')
}

fn session_expired_error() -> CoreError {
    CoreError::Authentication {
        message: tr(
            "Die Web-Sitzung für das Scalable-Postfach wurde abgelehnt oder ist abgelaufen. Bitte im Browser-Fenster neu anmelden.",
        )
        .into(),
    }
}

fn str_of(v: &Value) -> String {
    v.as_str().unwrap_or("").trim().to_string()
}

fn allowed_web_url(url: &Url) -> bool {
    url.scheme() == "https" && url.port().is_none() && url.host_str() == Some(WEB_HOST)
}

/// Validates a `Cookie` header string handed over by the in-app web login.
pub(crate) fn valid_cookie_header(raw: &str) -> bool {
    let s = raw.trim();
    !s.is_empty() && s.contains('=') && !s.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0)
}

fn is_valid_download_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Extracts a validated download ID from `./api/download?id=<ID>`, `/cockpit/api/download?id=<ID>`
/// or a raw fallback `id`. Rejects foreign hosts or unexpected paths.
fn download_id_from_path(path: &str, fallback_id: &str) -> Option<String> {
    let trimmed = path.trim();
    if !trimmed.is_empty() {
        let base = Url::parse(COCKPIT_URL).ok()?;
        let resolved = base.join(trimmed).ok()?;
        if !allowed_web_url(&resolved) {
            return None;
        }
        if resolved.path() != "/cockpit/api/download" {
            return None;
        }
        if let Some((_, id)) = resolved.query_pairs().find(|(k, _)| k == "id")
            && is_valid_download_id(&id)
        {
            return Some(id.into_owned());
        }
        return None;
    }
    if is_valid_download_id(fallback_id) {
        Some(fallback_id.to_string())
    } else {
        None
    }
}

fn iso_date_prefix(s: &str) -> String {
    let s = s.trim();
    match s.get(..10) {
        Some(day) if crate::dates::parse_iso(day).is_some() => day.to_string(),
        _ => String::new(),
    }
}

fn default_file_name(title: &str, date: &str) -> String {
    let clean: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_");
    let stem = if clean.is_empty() { "Dokument" } else { &clean };
    if date.is_empty() {
        format!("{stem}.pdf")
    } else {
        format!("{date}_{stem}.pdf")
    }
}

/// Ex-ante order cost information attached to individual broker transactions.
/// Annual `Ex-post Kosteninformation` / `Jährliche Kosteninformation` documents live in
/// `documentMailbox` and are never filtered by this check.
fn is_ex_ante_cost_info(label: &str) -> bool {
    let lower = label.trim().to_lowercase();
    lower == "kosteninformation"
        || lower == "cost information"
        || lower.starts_with("ex-ante")
        || (lower.contains("kosteninformation")
            && !lower.contains("ex-post")
            && !lower.contains("jährlich")
            && !lower.contains("jahres"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MailboxSkip {
    Baader,
    UnknownPid,
    Old,
    CostInfo,
    Other,
}

#[derive(Default)]
struct MailboxSkipCounts {
    baader: usize,
    unknown_pid: usize,
    old: usize,
    cost_info: usize,
    other: usize,
}

impl MailboxSkipCounts {
    fn record(&mut self, reason: MailboxSkip) {
        match reason {
            MailboxSkip::Baader => self.baader += 1,
            MailboxSkip::UnknownPid => self.unknown_pid += 1,
            MailboxSkip::Old => self.old += 1,
            MailboxSkip::CostInfo => self.cost_info += 1,
            MailboxSkip::Other => self.other += 1,
        }
    }
}

/// Maps one `documentMailbox` entry into a download queue item and its target `account_ref`
/// (`None` = intentionally unassigned, rule 6 / #4112). Returns `Err(reason)` if the document is
/// skipped (Baader Bank, non-PDF, outside `since`, ex-ante cost info when opted out, or belonging
/// to an inactive/legacy portfolio).
fn map_mailbox_document(
    doc: &Value,
    since: &str,
    scalable_broker_pids: &BTreeSet<String>,
    active: &ActiveAccounts,
    include_cost_info: bool,
) -> Result<(Value, Option<String>), MailboxSkip> {
    let sender = str_of(&doc["senderName"]);
    if sender.to_ascii_lowercase().contains("baader") {
        return Err(MailboxSkip::Baader);
    }
    let date = iso_date_prefix(&str_of(&doc["date"]));
    if !since.is_empty() && !date.is_empty() && date.as_str() < since {
        return Err(MailboxSkip::Old);
    }
    let subject = str_of(&doc["subject"]);
    let title = if !subject.is_empty() {
        subject
    } else {
        tr("Postbox-Nachricht").to_string()
    };
    if !include_cost_info && is_ex_ante_cost_info(&title) {
        return Err(MailboxSkip::CostInfo);
    }

    let pid = str_of(&doc["portfolioId"]);
    let target = if pid.is_empty() {
        // Customer-wide Scalable Capital notice (annual tax certificate, tax exemption order,
        // financial status, interest rate notice): spans multiple accounts -> unassigned (#4112).
        None
    } else if active.overnight_ids.contains(&pid) {
        Some(format!("sc:overnight:{pid}"))
    } else if active.fixedterm_ids.contains(&pid) {
        Some(format!("sc:fixedterm:{pid}"))
    } else if active.wealth_ids.contains(&pid) {
        Some(format!("sc:wealth:{pid}"))
    } else if scalable_broker_pids.contains(&pid) {
        broker_mailbox_account_ref(&pid, &title)
    } else {
        // Legacy Baader portfolio or inactive/excluded account: skip.
        return Err(MailboxSkip::UnknownPid);
    };

    let download_id = str_of(&doc["id"]);
    if !is_valid_download_id(&download_id) {
        return Err(MailboxSkip::Other);
    }
    let source = format!("{SOURCE_PREFIX}{download_id}");
    let doc_type = classify_mailbox_doc_type(&title);

    let entry = json!({
        "source": source,
        "download_id": download_id,
        "title": title,
        "date": date,
        "file_name": default_file_name(&title, &date),
        "doc_type": doc_type,
        "booking_external_id": Value::Null,
    });
    Ok((entry, target))
}

/// Decides between the broker settlement account (`sc:cash:<pid>`) and the brokerage depot
/// (`sc:depot:<pid>`) for a mailbox document that carries an active Scalable broker `portfolioId`.
/// Returns `None` when the title does not clearly identify either side (rule 6 / #4112).
fn broker_mailbox_account_ref(pid: &str, title: &str) -> Option<String> {
    let lower = title.to_lowercase();

    // Cash / settlement account documents (statements, credit line, SEPA mandates, cash interest).
    let is_depot_statement = lower.contains("depotauszug") || lower.contains("portfolio statement");
    if !is_depot_statement
        && (lower.contains("kontoauszug")
            || lower.contains("rechnungsabschluss")
            || lower.contains("account statement")
            || lower.contains("depotkredit")
            || lower.contains("wertpapierkredit")
            || lower.contains("sepa-mandat")
            || lower.contains("sepa mandat")
            || lower.contains("sepa mandate"))
    {
        return Some(format!("sc:cash:{pid}"));
    }
    if !lower.contains("dividende")
        && !lower.contains("ex-post")
        && !lower.contains("kosteninformation")
        && (lower.contains("zins") || lower.contains("kontoführung"))
    {
        return Some(format!("sc:cash:{pid}"));
    }

    // Securities / depot documents (including portfolio-scoped tax notices such as Vorabpauschale
    // or Steuerausgleichsrechnung).
    if is_depot_statement
        || [
            "wertpapier",
            "abrechnung",
            "einlieferung",
            "auslieferung",
            "dividende",
            "ausschüttung",
            "kapitalmaßnahme",
            "hauptversammlung",
            "verlustschwellenreport",
            "geeignetheitsprüfung",
            "ex-post",
            "kosteninformation",
            "mifid",
            "vorabpauschale",
            "steuerausgleich",
            "quellensteuer",
            "steuer",
        ]
        .iter()
        .any(|k| lower.contains(k))
    {
        return Some(format!("sc:depot:{pid}"));
    }

    None
}

fn classify_mailbox_doc_type(title: &str) -> &'static str {
    let lower = title.to_lowercase();
    if lower.contains("depotkredit") || lower.contains("wertpapierkredit") {
        return "postbox";
    }
    if lower.contains("rechnungsabschluss")
        || lower.contains("kontoauszug")
        || lower.contains("depotauszug")
    {
        return "kontoauszug";
    }
    account_document_type(title)
}

/// Maps the `documents` array attached to one broker transaction into queue entries.
fn map_transaction_documents(
    tx: &Value,
    pid: &str,
    since: &str,
    include_cost_info: bool,
) -> Vec<(Value, Option<String>)> {
    let date = iso_date_prefix(&str_of(&tx["lastEventDateTime"]));
    if !since.is_empty() && !date.is_empty() && date.as_str() < since {
        return Vec::new();
    }
    let tx_id = str_of(&tx["id"]);
    let description = str_of(&tx["description"]);
    let Some(docs) = tx["documents"].as_array() else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for doc in docs {
        let label = str_of(&doc["label"]);
        if !include_cost_info && is_ex_ante_cost_info(&label) {
            continue;
        }
        let Some(download_id) = download_id_from_path(&str_of(&doc["url"]), &str_of(&doc["id"]))
        else {
            continue;
        };
        let label_or_default = if label.is_empty() {
            tr("Wertpapierabrechnung").to_string()
        } else {
            label.clone()
        };
        let title = if !description.is_empty()
            && !label_or_default
                .to_lowercase()
                .contains(&description.to_lowercase())
        {
            format!("{label_or_default} – {description}")
        } else {
            label_or_default
        };
        let doc_type = classify_broker_doc_type(&label, &title);
        let source = format!("{SOURCE_PREFIX}{download_id}");
        let booking_ext = (!tx_id.is_empty()).then(|| format!("sc:{tx_id}"));
        let entry = json!({
            "source": source,
            "download_id": download_id,
            "title": title,
            "date": date,
            "file_name": default_file_name(&title, &date),
            "doc_type": doc_type,
            "booking_external_id": booking_ext,
        });
        out.push((entry, Some(format!("sc:depot:{pid}"))));
    }
    out
}

fn classify_broker_doc_type(label: &str, title: &str) -> &'static str {
    let lower = label.to_lowercase();
    if lower.contains("wertpapierabrechnung") || lower.contains("wertpapierereignis") {
        return "abrechnung";
    }
    if lower.contains("kosteninformation") {
        return "postbox";
    }
    account_document_type(title)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::AccountKind;

    #[test]
    fn only_a_successful_html_answer_rejects_the_session() {
        use reqwest::StatusCode;
        assert!(html_login_page(
            StatusCode::OK,
            b"  <!DOCTYPE html><title>Login</title>"
        ));
        assert!(!html_login_page(StatusCode::OK, br#"{"data":{}}"#));
        // a server failure with an HTML error page keeps the session
        assert!(!html_login_page(
            StatusCode::BAD_GATEWAY,
            b"<html>502 Bad Gateway</html>"
        ));
        assert!(!html_login_page(
            StatusCode::SERVICE_UNAVAILABLE,
            b"<html></html>"
        ));
    }

    fn account(external_ref: &str, kind: AccountKind) -> RemoteAccount {
        RemoteAccount {
            external_ref: external_ref.into(),
            name: external_ref.into(),
            owner: String::new(),
            iban: String::new(),
            account_number: String::new(),
            currency: "EUR".into(),
            kind,
            balance_cents: 0,
            balance_date: "2026-12-31".into(),
        }
    }

    #[test]
    fn host_cookie_and_download_id_validation_rejects_bad_inputs() {
        assert!(allowed_web_url(
            &Url::parse("https://de.scalable.capital/cockpit/").unwrap()
        ));
        assert!(!allowed_web_url(
            &Url::parse("http://de.scalable.capital/cockpit/").unwrap()
        ));
        assert!(!allowed_web_url(
            &Url::parse("https://de.scalable.capital:8443/cockpit/").unwrap()
        ));
        assert!(!allowed_web_url(
            &Url::parse("https://evil.example/cockpit/").unwrap()
        ));

        assert!(valid_cookie_header("session=abc123; other=xyz"));
        assert!(!valid_cookie_header(""));
        assert!(!valid_cookie_header("no-equals-sign"));
        assert!(!valid_cookie_header("a=1\r\nX-Injected: yes"));

        assert_eq!(
            download_id_from_path("./api/download?id=abcDEF_123-456", ""),
            Some("abcDEF_123-456".into())
        );
        assert_eq!(
            download_id_from_path("/cockpit/api/download?id=doc99", ""),
            Some("doc99".into())
        );
        assert_eq!(
            download_id_from_path("https://evil.example/api/download?id=abc", "abc"),
            None
        );
        assert_eq!(download_id_from_path("./api/other?id=abc", "abc"), None);
        assert_eq!(
            download_id_from_path("./api/download?id=../../etc/passwd", ""),
            None
        );
        assert_eq!(
            download_id_from_path("", "fallback_123"),
            Some("fallback_123".into())
        );
    }

    #[test]
    fn mailbox_routing_assigns_depot_cash_overnight_and_unassigned_correctly() {
        let depot = account("sc:depot:p1", AccountKind::Brokerage);
        let cash = account("sc:cash:p1", AccountKind::Checking);
        let overnight = account("sc:overnight:ov1", AccountKind::Savings);
        let refs = [&depot, &cash, &overnight];
        let active = ActiveAccounts::from_remote(&refs);
        let scalable_pids: BTreeSet<String> = ["p1".to_string()].into_iter().collect();

        let map = |sender: &str, pid: Option<&str>, subject: &str, id: &str| {
            let doc = json!({
                "id": id,
                "date": "2026-12-20",
                "senderName": sender,
                "subject": subject,
                "portfolioId": pid,
            });
            map_mailbox_document(&doc, "2026-12-01", &scalable_pids, &active, false)
        };

        // Broker depot documents
        for subject in [
            "Depotauszug Q4 2026",
            "Einlieferungsbeleg",
            "Auslieferungsbeleg",
            "Korrigierte Wertpapierabrechnung",
            "Hauptversammlung",
            "Verlustschwellenreport",
            "Ex-post Kosteninformation (Scalable Capital Bank)",
            "Jährliche Kosteninformation 2026",
            "JÄHRLICHE KOSTENINFORMATION 2026",
            "Vorabpauschale 2026",
            "Steuerausgleichsrechnung",
        ] {
            let (_, target) = map("Scalable Capital", Some("p1"), subject, "d1").unwrap();
            assert_eq!(target.as_deref(), Some("sc:depot:p1"), "{subject}");
        }

        // Ex-ante cost disclosures in mailbox are skipped when opted out
        assert_eq!(
            map("Scalable Capital", Some("p1"), "Kosteninformation", "c1"),
            Err(MailboxSkip::CostInfo)
        );

        // Broker cash / settlement account documents (including credit line & SEPA)
        for subject in [
            "Monatlicher Kontoauszug Dezember 2026",
            "Kontoauszug",
            "Rechnungsabschluss Q4",
            "Bestätigungsschreiben Depotkredit",
            "Vertrag Depotkredit",
            "Vorvertragliche Informationen Depotkredit",
            "SEPA-Mandate",
        ] {
            let (entry, target) = map("Scalable Capital", Some("p1"), subject, "d2").unwrap();
            assert_eq!(target.as_deref(), Some("sc:cash:p1"), "{subject}");
            if subject.contains("Depotkredit") {
                assert_eq!(entry["doc_type"], "postbox", "{subject}");
            }
        }

        // Overnight savings documents go to the overnight account, never to sc:cash
        for subject in [
            "Monatlicher Kontoauszug",
            "Rechnungsabschluss",
            "Produktübersicht",
        ] {
            let (_, target) = map("Scalable Capital", Some("ov1"), subject, "d3").unwrap();
            assert_eq!(target.as_deref(), Some("sc:overnight:ov1"), "{subject}");
        }

        // Customer-wide Scalable documents (no portfolioId) stay unassigned (rule 6 / #4112)
        for subject in [
            "Steuerbescheinigung 2026",
            "Eingereichter Freistellungsauftrag",
            "Finanzstatus",
            "Zinsänderung",
            "Steuerliche Hinweise",
        ] {
            let (entry, target) = map("Scalable Capital", None, subject, "d4").unwrap();
            assert_eq!(target, None, "{subject}");
            assert_eq!(entry["source"], "scalable:doc:d4");
        }

        // Baader Bank documents and legacy/unknown portfolio IDs are skipped
        assert_eq!(
            map("Baader Bank", Some("p1"), "Monatlicher Kontoauszug", "b1"),
            Err(MailboxSkip::Baader)
        );
        assert_eq!(
            map("Baader Bank", None, "Steuerbescheinigung", "b2"),
            Err(MailboxSkip::Baader)
        );
        assert_eq!(
            map("Scalable Capital", Some("legacy_pid"), "Depotauszug", "b3"),
            Err(MailboxSkip::UnknownPid)
        );

        // Documents older than `since` are skipped
        let old = json!({
            "id": "old1",
            "date": "2026-11-15",
            "senderName": "Scalable Capital",
            "subject": "Depotauszug",
            "portfolioId": "p1",
        });
        assert_eq!(
            map_mailbox_document(&old, "2026-12-01", &scalable_pids, &active, false),
            Err(MailboxSkip::Old)
        );
    }

    #[test]
    fn transaction_documents_filter_ex_ante_cost_info_by_option_and_link_booking() {
        let tx = json!({
            "id": "TX_ORDER_42",
            "type": "SECURITY_TRANSACTION",
            "lastEventDateTime": "2026-12-22T10:15:00.000Z",
            "description": "Beispiel ETF",
            "documents": [
                {"id": "doc_trade_1", "url": "./api/download?id=doc_trade_1", "label": "Wertpapierabrechnung"},
                {"id": "doc_cost_1", "url": "./api/download?id=doc_cost_1", "label": "Kosteninformation"}
            ]
        });

        let without = map_transaction_documents(&tx, "p1", "2026-12-01", false);
        assert_eq!(without.len(), 1);
        assert_eq!(without[0].0["source"], "scalable:doc:doc_trade_1");
        assert_eq!(without[0].0["doc_type"], "abrechnung");
        assert_eq!(without[0].0["booking_external_id"], "sc:TX_ORDER_42");
        assert_eq!(without[0].0["title"], "Wertpapierabrechnung – Beispiel ETF");
        assert_eq!(without[0].1.as_deref(), Some("sc:depot:p1"));

        let with = map_transaction_documents(&tx, "p1", "2026-12-01", true);
        assert_eq!(with.len(), 2);
        assert_eq!(with[1].0["source"], "scalable:doc:doc_cost_1");
        assert_eq!(with[1].0["doc_type"], "postbox");
        assert_eq!(with[1].0["booking_external_id"], "sc:TX_ORDER_42");
    }

    #[test]
    fn assign_and_is_known_follow_document_contract() {
        let depot = account("sc:depot:p1", AccountKind::Brokerage);
        let cash = account("sc:cash:p1", AccountKind::Checking);
        let refs = [&depot, &cash];

        let mut pb = ScalablePostbox::new(
            ["known_1".into()].into_iter().collect(),
            false,
            SecretString::default(),
        );
        pb.targets
            .insert("scalable:doc:d_depot".into(), Some("sc:depot:p1".into()));
        pb.targets.insert("scalable:doc:d_none".into(), None);

        assert!(pb.is_known("scalable:doc:known_1"));
        assert!(!pb.is_known("scalable:doc:d_depot"));

        let mut d = pb
            .stub(&json!({
                "source": "scalable:doc:d_depot",
                "title": "Depotauszug",
                "date": "2026-12-20",
            }))
            .unwrap();
        assert_eq!(
            pb.assign(&d, &refs).map(|a| a.external_ref.as_str()),
            Some("sc:depot:p1")
        );

        d.source_url = "scalable:doc:d_none".into();
        assert!(pb.assign(&d, &refs).is_none());

        d.source_url = "scalable:doc:unknown".into();
        assert!(pb.assign(&d, &refs).is_none());
    }

    #[tokio::test]
    async fn begin_without_cookies_asks_for_browser_login() {
        let mut pb = ScalablePostbox::new(HashSet::new(), false, SecretString::default());
        let ctx = ConnectContext::default();
        let err = pb.begin(&ctx).await.unwrap_err();
        assert!(matches!(err, CoreError::Authentication { .. }));
    }

    #[tokio::test]
    async fn begin_without_person_id_returns_protocol_not_auth_error() {
        let mut pb = ScalablePostbox::new(
            HashSet::new(),
            false,
            SecretString::new("session=valid".into()),
        );
        let ctx = ConnectContext::default();
        let err = pb.begin(&ctx).await.unwrap_err();
        assert!(matches!(err, CoreError::Protocol { .. }));
    }

    #[test]
    fn iso_date_prefix_validates_calendar_dates() {
        assert_eq!(iso_date_prefix("2026-12-31T10:00:00Z"), "2026-12-31");
        assert_eq!(iso_date_prefix("2024-02-29"), "2024-02-29");
        assert_eq!(iso_date_prefix("2026-02-29"), "");
        assert_eq!(iso_date_prefix("2026-02-30"), "");
        assert_eq!(iso_date_prefix("2026-13-01"), "");
        // byte 10 inside a multi-byte character: no panic
        assert_eq!(iso_date_prefix("123456789ä"), "");
    }
}
