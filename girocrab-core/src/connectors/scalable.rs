//! Scalable Capital – the GraphQL API behind the official open-source CLI
//! (<https://github.com/ScalableCapital/scalable-cli>). Read-only.
//!
//! Some GraphQL query texts below come from that project (Apache-2.0, v1.3.0; Wealth:
//! v1.4.0) and are adapted here; see THIRD_PARTY_NOTICES.md.
//!
//!  1. POST {issuer}/oauth/device/code  (DPoP)           -> user_code + URL
//!     the user signs in in the browser; we poll
//!  2. POST {issuer}/oauth/token grant_type=device_code   -> DPoP-bound tokens
//!  3. optional 2FA-on-login (approve in the Scalable app) via GraphQL
//!  4. GraphQL: ResolveBrokerIds, BrokerOverview, BrokerLimits, BrokerHoldings,
//!     BrokerTransactions, DiscoverOvernightAccounts, OvernightSummary,
//!     OvernightTransactions, ListFixedTermAccounts, WealthPortfolios, WealthOverview
//!
//! Sessions last at most 7 days (24 h idle); afterwards the browser login is
//! requested again. The refresh token and the DPoP key live in the connector
//! state (encrypted vault). Requires "Agentic Investing" to be enabled in the
//! Scalable web profile. See docs/scalable-capital-connector.md.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::dpop::DpopKey;
use super::{
    BankConnector, Challenge, ChallengeKind, ChallengeResponse, ConnectContext, FetchResult, Phase,
    RemoteAccount, RemoteHolding, RemoteSecurityTransaction, RemoteTransaction,
    http_client_same_host,
};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};
use crate::models::{AccountKind, Holding, SecurityDirection, SecurityTransaction};
use crate::money::{json_number_to_cents, json_number_to_cents_rounded, json_number_to_f64};
use crate::secret::{SecretJson, SecretString};

/// `https://` on `scalable.capital` or one of its subdomains, no user info.
fn is_scalable_https(uri: &str) -> bool {
    let Ok(u) = url::Url::parse(uri) else {
        return false;
    };
    u.scheme() == "https"
        && u.username().is_empty()
        && u.password().is_none()
        && u.host_str().is_some_and(|h| {
            let h = h.to_ascii_lowercase();
            h == "scalable.capital" || h.ends_with(".scalable.capital")
        })
}

const GRAPHQL_URL: &str = "https://de.scalable.capital/api/cli/graphql";
const ISSUER: &str = "https://secure.scalable.capital";
const AUDIENCE: &str = "https://de.scalable.capital/api-gateway";
/// Public OAuth client of the official CLI (no secret).
const CLIENT_ID: &str = "yBM3BrpRgwSTJZRdJllvtD6jJEmyxWfE";
const SCOPE: &str = "offline_access openid email";
/// Backend policy: a new interactive login after 7 days at the latest.
const MAX_SESSION_SECS: i64 = 7 * 24 * 3600;
const PAGE_SIZE: u32 = 100;
const MAX_PAGES: usize = 100;
/// Maximum sequential `transactionDetails` calls per sync (budget against rate limits).
const DETAIL_BATCH: usize = 50;
/// Maximum enriched transaction IDs remembered in session state (never evicted once full).
const MAX_ENRICHED_IDS: usize = 20_000;
/// Failed detail fetch attempts before an ID is marked done and kept bare.
const MAX_DETAIL_ATTEMPTS: u8 = 3;
/// Consecutive detail fetch errors before stopping the detail pass for this sync.
const MAX_CONSECUTIVE_DETAIL_ERRORS: usize = 5;
/// Non-localized marker code on `CoreError::Bank` for rate-limit responses.
const RATE_LIMIT_CODE: &str = "429";

/// Un-enriched broker transaction ID kept in session state for a `transactionDetails`
/// retry on a subsequent sync.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq, Eq)]
struct PendingDetail {
    #[serde(default)]
    portfolio_id: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    attempts: u8,
    /// War bereits vor einem Vollabruf angereichert: darf niemals nackt emittiert
    /// werden, damit ein `upsert` bestehende angereicherte Werte nicht überschreibt.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    was_enriched: bool,
}

/// Persisted between syncs in the connector state.
#[derive(Serialize, Deserialize, Default, Clone)]
struct Session {
    #[serde(default)]
    dpop_key_hex: SecretString,
    #[serde(default)]
    access_token: SecretString,
    #[serde(default)]
    access_expires_at: i64,
    #[serde(default)]
    refresh_token: SecretString,
    #[serde(default)]
    login_at: i64,
    #[serde(default)]
    person_id: String,
    #[serde(default)]
    session_id: String,
    /// Transaction IDs already enriched via `transactionDetails` (not fetched again).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    enriched_detail_ids: Vec<String>,
    /// Un-enriched transaction IDs awaiting a `transactionDetails` retry on a later sync.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    detail_retry: Vec<PendingDetail>,
}

enum Step {
    Idle,
    DeviceWait {
        device_code: String,
        interval: u32,
        expires_at: i64,
        challenge: Challenge,
    },
    MfaWait {
        mfa_session_id: String,
        challenge: Challenge,
    },
}

/// OAuth error body (`{"error": ..., "error_description": ...}`).
struct OAuthError {
    status: u16,
    error: String,
    description: String,
}

enum DetailFetchError {
    RateLimited,
    /// HTTP 401 trotz erfolgreichem Token-Refresh: Detail-Pass stoppen ohne
    /// Basisdaten oder den rotierten Refresh-Token zu verwerfen.
    UnauthorizedRetry,
    Auth(CoreError),
    Other(String),
}

fn classify_detail_error(e: CoreError) -> DetailFetchError {
    if is_rate_limited(&e) {
        DetailFetchError::RateLimited
    } else if matches!(e, CoreError::Authentication { .. }) {
        DetailFetchError::Auth(e)
    } else if matches!(&e, CoreError::Bank { code, .. } if code == "401") {
        DetailFetchError::UnauthorizedRetry
    } else {
        DetailFetchError::Other(e.to_string())
    }
}

/// Ergebnis von [`enrich_security_transaction`]: akzeptierte Detailantwort oder
/// abgelehntes Payload (z. B. leer, storniert oder noch offen).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EnrichOutcome {
    Accepted,
    Rejected,
}

fn rate_limit_error() -> CoreError {
    CoreError::Bank {
        code: RATE_LIMIT_CODE.into(),
        message: tr("Scalable Capital: Ratenlimit erreicht – bitte später erneut abrufen.").into(),
    }
}

fn is_rate_limited(e: &CoreError) -> bool {
    matches!(e, CoreError::Bank { code, .. } if code == RATE_LIMIT_CODE)
}

/// Detects rate-limit signals in GraphQL `errors` entries via `extensions.code`
/// or `message`. Used uniformly for every GraphQL operation in `graphql()`.
fn is_graphql_rate_limited(errs: &[Value]) -> bool {
    errs.iter().any(|e| {
        let code = str_of(&e["extensions"]["code"]).to_ascii_uppercase();
        if code == "RATE_LIMITED"
            || code == "TOO_MANY_REQUESTS"
            || code == RATE_LIMIT_CODE
            || code.contains("RATE_LIMIT")
        {
            return true;
        }
        let msg = str_of(&e["message"]).to_ascii_lowercase();
        msg.contains("rate_limited")
            || msg.contains("rate limit")
            || msg.contains("too many requests")
    })
}

/// Verwirft Retry-Einträge mit leerer ID und offene Erstanreicherungen
/// verschwundener Portfolios. Ein Reload eines schon angereicherten Umsatzes
/// schützt die vorhandenen Details auch dann, wenn das Portfolio zeitweise fehlt.
/// Bei leerer Portfolio-Liste (z. B. transienter Antwort) wird nicht geprunt.
fn prune_detail_retries(retries: &mut Vec<PendingDetail>, portfolios: &[String]) {
    if portfolios.is_empty() {
        return;
    }
    let known: HashSet<&str> = portfolios.iter().map(String::as_str).collect();
    retries.retain(|p| {
        !p.id.is_empty() && (p.was_enriched || known.contains(p.portfolio_id.as_str()))
    });
}

struct DetailPassOutcome {
    emitted: Vec<RemoteSecurityTransaction>,
    enriched_count: usize,
    fetched_count: usize,
    total_queued: usize,
    remaining: usize,
    error_count: usize,
    rate_limited_now: bool,
    unauthorized_retry_now: bool,
    auth_error: Option<CoreError>,
}

/// Gesammelte Basisdaten eines Broker-Portfolios für den separaten
/// Detail-Anreicherungs-Pass.
struct PortfolioDetailInput {
    pid: String,
    sec_candidates: Vec<(String, RemoteSecurityTransaction)>,
    linked_index: HashMap<String, (String, String)>,
    names: HashMap<String, String>,
    unscanned_pending: HashSet<String>,
}

struct QueuedDetail {
    id: String,
    tx: RemoteSecurityTransaction,
    attempts: u8,
    /// War bereits vor einem Vollabruf angereichert: niemals nackt emittieren.
    was_enriched: bool,
}

/// Sequential detail enrichment state machine for one broker portfolio:
/// - Emits bare summary rows only for IDs not previously enriched (so the first
///   sync delivers all depot rows immediately, while subsequent syncs — including
///   full fetches — never overwrite enriched rows with bare summaries).
/// - On `ignore_enriched` (`first_sync` or `ctx.full_fetch`), drops window IDs
///   from `enriched_ids` and reloads their details; IDs that were previously in
///   `enriched_ids` carry `was_enriched = true` across retries so they are never
///   emitted bare on budget exhaustion, rate limits, or after `MAX_DETAIL_ATTEMPTS`.
/// - Retries pending IDs first, retires an ID after `MAX_DETAIL_ATTEMPTS`
///   failures, stops the pass after `MAX_CONSECUTIVE_DETAIL_ERRORS` consecutive
///   errors or on rate-limit/auth errors, and never evicts existing enriched IDs
///   when `max_enriched` is reached (holding back new detail fetches instead).
struct DetailPass {
    pid: String,
    queue: std::collections::VecDeque<QueuedDetail>,
    total_queued: usize,
    emitted: Vec<RemoteSecurityTransaction>,
    /// `(id, was_enriched)` – vorab angereicherte IDs behalten ihren Schutz-Slot
    /// und dürfen beim Zurückschreiben niemals durch das Cap verdrängt werden.
    newly_enriched: Vec<(String, bool)>,
    enriched_count: usize,
    existing_enriched_count: usize,
    max_enriched: usize,
    retries: Vec<PendingDetail>,
    other_count: usize,
    fetched_count: usize,
    error_count: usize,
    consecutive_errors: usize,
    cap_skipped_new: bool,
    rate_limited_now: bool,
    unauthorized_retry_now: bool,
    stopped: bool,
    auth_error: Option<CoreError>,
    current: Option<QueuedDetail>,
}

impl DetailPass {
    fn start(
        pid: &str,
        window_candidates: Vec<(String, RemoteSecurityTransaction)>,
        enriched_ids: &mut Vec<String>,
        retry_queue: &mut Vec<PendingDetail>,
        ignore_enriched: bool,
        max_enriched: usize,
        unscanned_pending: &HashSet<String>,
    ) -> Self {
        let mut retries = Vec::new();
        let mut prev_retries = Vec::new();
        for p in std::mem::take(retry_queue) {
            if p.portfolio_id == pid {
                prev_retries.push(p);
            } else {
                retries.push(p);
            }
        }
        let other_count = retries.len();
        let mut window_order = Vec::with_capacity(window_candidates.len());
        let mut window_by_id = HashMap::with_capacity(window_candidates.len());
        for (id, tx) in window_candidates {
            if window_by_id.insert(id.clone(), tx).is_none() {
                window_order.push(id);
            }
        }
        let mut prev_enriched = HashSet::new();
        if ignore_enriched {
            enriched_ids.retain(|id| {
                if window_by_id.contains_key(id) {
                    prev_enriched.insert(id.clone());
                    false
                } else {
                    true
                }
            });
        }
        let enriched: HashSet<&str> = enriched_ids.iter().map(String::as_str).collect();
        let existing_enriched_count = enriched_ids.len();
        let mut queue = std::collections::VecDeque::new();
        let mut newly_enriched = Vec::new();
        for p in prev_retries {
            if !enriched.contains(p.id.as_str()) {
                if let Some(tx) = window_by_id.remove(&p.id) {
                    let attempts = if ignore_enriched { 0 } else { p.attempts };
                    debug_assert!(
                        attempts < MAX_DETAIL_ATTEMPTS,
                        "detail_retry darf keine erschöpften Einträge enthalten"
                    );
                    let was_enriched = p.was_enriched || prev_enriched.contains(&p.id);
                    queue.push_back(QueuedDetail {
                        id: p.id,
                        tx,
                        attempts,
                        was_enriched,
                    });
                } else if p.was_enriched && unscanned_pending.contains(&p.id) {
                    // Am Page-Limit nicht mehr gescannt: Schutz-Marker wiederherstellen,
                    // statt den Schutz zu verlieren oder endlos MAX_PAGES abzurufen.
                    newly_enriched.push((p.id, true));
                }
            }
        }
        for id in window_order {
            if !enriched.contains(id.as_str())
                && let Some(tx) = window_by_id.remove(&id)
            {
                let was_enriched = prev_enriched.contains(&id);
                queue.push_back(QueuedDetail {
                    id,
                    tx,
                    attempts: 0,
                    was_enriched,
                });
            }
        }
        let total_queued = queue.len();
        Self {
            pid: pid.to_string(),
            queue,
            total_queued,
            emitted: Vec::new(),
            newly_enriched,
            enriched_count: 0,
            existing_enriched_count,
            max_enriched,
            retries,
            other_count,
            fetched_count: 0,
            error_count: 0,
            consecutive_errors: 0,
            cap_skipped_new: false,
            rate_limited_now: false,
            unauthorized_retry_now: false,
            stopped: false,
            auth_error: None,
            current: None,
        }
    }

    /// Freie Slots für *neue* (`!was_enriched`) IDs. Bereits angereicherte IDs in
    /// Warteschlange oder Retry reservieren ihren bestehenden Slot, damit ein
    /// Reload-Scheduling ihn nicht an neue Zeilen freigibt.
    fn remaining_new_slots(&self) -> usize {
        let reserved = self
            .current
            .iter()
            .chain(self.queue.iter())
            .filter(|item| item.was_enriched)
            .count()
            + self.retries.iter().filter(|p| p.was_enriched).count();
        self.max_enriched
            .saturating_sub(self.existing_enriched_count + self.newly_enriched.len() + reserved)
    }

    fn next_id(&mut self, budget: usize, halted: bool, cancelled: bool) -> Option<String> {
        if self.stopped || halted || budget == 0 || cancelled {
            return None;
        }
        while let Some(item) = self.queue.pop_front() {
            if !item.was_enriched && self.remaining_new_slots() == 0 {
                self.emitted.push(item.tx);
                self.cap_skipped_new = true;
                continue;
            }
            self.fetched_count += 1;
            let out = item.id.clone();
            self.current = Some(item);
            return Some(out);
        }
        None
    }

    fn requeue_without_attempt(&mut self, item: QueuedDetail) {
        if !item.was_enriched {
            self.emitted.push(item.tx);
        }
        self.retries.push(PendingDetail {
            portfolio_id: self.pid.clone(),
            id: item.id,
            attempts: item.attempts,
            was_enriched: item.was_enriched,
        });
    }

    fn record_failure(&mut self, item: QueuedDetail, count_consecutive: bool) {
        if !item.was_enriched {
            self.emitted.push(item.tx);
        }
        let next_attempts = item.attempts.saturating_add(1);
        if next_attempts >= MAX_DETAIL_ATTEMPTS {
            if item.was_enriched {
                log("transactionDetails reached max attempts, keeping existing enriched row");
            } else {
                log("transactionDetails reached max attempts, marking done with bare row");
            }
            self.newly_enriched.push((item.id, item.was_enriched));
        } else {
            self.retries.push(PendingDetail {
                portfolio_id: self.pid.clone(),
                id: item.id,
                attempts: next_attempts,
                was_enriched: item.was_enriched,
            });
        }
        self.error_count += 1;
        if count_consecutive {
            self.consecutive_errors += 1;
            if self.consecutive_errors >= MAX_CONSECUTIVE_DETAIL_ERRORS {
                log("transactionDetails hit consecutive error limit, stopping detail pass");
                self.stopped = true;
            }
        }
    }

    fn apply(
        &mut self,
        res: Result<Value, DetailFetchError>,
        linked_index: &HashMap<String, (String, String)>,
        names: &HashMap<String, String>,
        halted: &mut bool,
    ) {
        let Some(mut item) = self.current.take() else {
            return;
        };
        match res {
            Ok(detail) => {
                match enrich_security_transaction(&mut item.tx, &detail, linked_index, names) {
                    EnrichOutcome::Accepted => {
                        self.emitted.push(item.tx);
                        self.newly_enriched.push((item.id, item.was_enriched));
                        self.enriched_count += 1;
                        self.consecutive_errors = 0;
                    }
                    EnrichOutcome::Rejected => {
                        // Dauerzustand (z. B. storniert/offen), kein Systemfehler:
                        // attempts begrenzen den Retry, consecutive_errors bleibt unverändert.
                        log("transactionDetails rejected payload, keeping previous row");
                        self.record_failure(item, false);
                    }
                }
            }
            Err(DetailFetchError::RateLimited) => {
                log("transactionDetails rate-limited (HTTP 429), stopping detail pass");
                self.stopped = true;
                if !*halted {
                    *halted = true;
                    self.rate_limited_now = true;
                }
                self.requeue_without_attempt(item);
            }
            Err(DetailFetchError::UnauthorizedRetry) => {
                log("transactionDetails HTTP 401 nach Refresh, stoppe Detail-Pass");
                self.stopped = true;
                if !*halted {
                    *halted = true;
                    self.unauthorized_retry_now = true;
                }
                self.requeue_without_attempt(item);
            }
            Err(DetailFetchError::Auth(e)) => {
                log(&format!("transactionDetails auth error, stopping: {e}"));
                self.stopped = true;
                self.auth_error = Some(e);
                self.requeue_without_attempt(item);
            }
            Err(DetailFetchError::Other(msg)) => {
                log(&format!(
                    "transactionDetails failed, keeping previous row: {msg}"
                ));
                self.record_failure(item, true);
            }
        }
    }

    fn finish(
        mut self,
        enriched_ids: &mut Vec<String>,
        retry_queue: &mut Vec<PendingDetail>,
    ) -> DetailPassOutcome {
        let cap_full = self.remaining_new_slots() == 0;
        for item in self.current.into_iter().chain(self.queue) {
            if item.was_enriched {
                self.retries.push(PendingDetail {
                    portfolio_id: self.pid.clone(),
                    id: item.id,
                    attempts: item.attempts,
                    was_enriched: true,
                });
            } else {
                self.emitted.push(item.tx);
                if !cap_full {
                    self.retries.push(PendingDetail {
                        portfolio_id: self.pid.clone(),
                        id: item.id,
                        attempts: item.attempts,
                        was_enriched: false,
                    });
                } else {
                    self.cap_skipped_new = true;
                }
            }
        }
        if cap_full {
            let before = self.retries.len();
            let mut idx = 0;
            self.retries.retain(|p| {
                let keep = idx < self.other_count || p.was_enriched;
                idx += 1;
                keep
            });
            if self.retries.len() < before {
                self.cap_skipped_new = true;
            }
            if self.cap_skipped_new {
                log("enriched_detail_ids cap reached; emitting remaining new rows bare");
            }
        }
        let mut seen: HashSet<String> = enriched_ids.iter().cloned().collect();
        for (id, was_enriched) in self.newly_enriched {
            if !was_enriched && enriched_ids.len() >= self.max_enriched {
                continue;
            }
            if seen.insert(id.clone()) {
                enriched_ids.push(id);
            }
        }
        let remaining = self.retries.len() - self.other_count;
        *retry_queue = self.retries;
        DetailPassOutcome {
            emitted: self.emitted,
            enriched_count: self.enriched_count,
            fetched_count: self.fetched_count,
            total_queued: self.total_queued,
            remaining,
            error_count: self.error_count,
            rate_limited_now: self.rate_limited_now,
            unauthorized_retry_now: self.unauthorized_retry_now,
            auth_error: self.auth_error,
        }
    }
}

/// Gemeinsamer Laufzustand über alle Broker-Portfolios eines Detail-Passes.
#[derive(Default)]
struct DetailRun {
    halted: bool,
    remaining: usize,
    total_queued: usize,
    error_count: usize,
}

impl DetailRun {
    fn absorb(&mut self, mut outcome: DetailPassOutcome, out: &mut FetchResult) -> CoreResult<()> {
        if let Some(err) = outcome.auth_error.take() {
            return Err(err);
        }
        if outcome.rate_limited_now {
            out.warnings.push(
                tr("Scalable Capital: Ratenlimit beim Laden der Transaktionsdetails erreicht – offene Details werden in späteren Abrufen portionsweise nachgeladen.")
                    .into(),
            );
        }
        if outcome.unauthorized_retry_now {
            out.warnings.push(
                tr("Scalable Capital: Anmeldung vorübergehend abgelehnt – offene Details werden später nachgeladen.")
                    .into(),
            );
        }
        log(&format!(
            "portfolio details: {} enriched, {} emitted, {} queued for retry (fetched {}/{}, {} errors)",
            outcome.enriched_count,
            outcome.emitted.len(),
            outcome.remaining,
            outcome.fetched_count,
            outcome.total_queued,
            outcome.error_count
        ));
        out.security_transactions
            .extend(std::mem::take(&mut outcome.emitted));
        self.remaining += outcome.remaining;
        self.total_queued += outcome.total_queued;
        self.error_count += outcome.error_count;
        Ok(())
    }

    fn finish(self, out: &mut FetchResult) {
        push_detail_errors_warning(out, self.error_count);
        if self.remaining > 0 {
            out.history_incomplete = true;
            out.history_remaining = self.remaining as u32;
            out.history_total = self.total_queued as u32;
        }
    }
}

pub struct ScalableConnector {
    client: Option<reqwest::Client>,
    key: Option<DpopKey>,
    session: Session,
    step: Step,
    auth_nonce: Option<String>,
    api_nonce: Option<String>,
}

impl Default for ScalableConnector {
    fn default() -> Self {
        Self::new()
    }
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

fn log(msg: &str) {
    crate::depot_debug::log(&format!("scalable: {msg}"));
}

/// Unverified JWT payload (the token came straight from the issuer over TLS).
fn jwt_claims(token: &str) -> Value {
    token
        .split('.')
        .nth(1)
        .and_then(|p| URL_SAFE_NO_PAD.decode(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null)
}

fn str_of(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().to_string()
}

/// `2026-11-10T12:48:01.123Z` (or epoch seconds) -> local `YYYY-MM-DD`.
fn local_date(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        if let Ok(ts) = s.parse::<jiff::Timestamp>() {
            return crate::dates::iso(crate::dates::local_date(ts));
        }
        let d: String = s.chars().take(10).collect();
        return if jiff::civil::Date::strptime("%Y-%m-%d", &d).is_ok() {
            d
        } else {
            String::new()
        };
    }
    if let Some(secs) = v.as_i64()
        && let Ok(ts) = jiff::Timestamp::from_second(secs)
    {
        return crate::dates::iso(crate::dates::local_date(ts));
    }
    String::new()
}

fn since_epoch(since: &str) -> Option<i64> {
    if since <= "1970-01-01" {
        return None;
    }
    let d = jiff::civil::Date::strptime("%Y-%m-%d", since).ok()?;
    let local = d.to_zoned_datetime(jiff::tz::TimeZone::system()).ok()?;
    Some(local.timestamp().as_second())
}

/// Ergebnis der Datums-Prüfung beim Abruf. `Unreadable` = `lastEventDateTime`
/// ist vorhanden, aber nicht lesbar: die Zeile wird gemeldet statt wie ein
/// älterer Eintrag still verworfen.
#[derive(Debug, PartialEq)]
enum DateGate {
    Keep,
    Old,
    Unreadable,
}

fn date_gate(item: &Value, since: &str) -> DateGate {
    let date = local_date(&item["lastEventDateTime"]);
    if !date.is_empty() && date.as_str() >= since {
        DateGate::Keep
    } else if date.is_empty() && !item["lastEventDateTime"].is_null() {
        DateGate::Unreadable
    } else {
        DateGate::Old
    }
}

/// Ergebnis einer abgerufenen Broker-Seite.
struct PageOutcome {
    /// Auf der Seite neu gebildete Buchungen.
    bookings: usize,
    /// Zeilen mit vorhandenem, aber unlesbarem `lastEventDateTime`.
    unreadable: usize,
    /// Alle Zeilen der Seite sind älter als `since` → die Pagination endet.
    all_older: bool,
}

/// Mappt eine Seite Broker-Items auf Buchungen, sammelt Depot-Kandidaten für
/// die Detail-Anreicherung und führt den ISIN-/Namens-Index `linked_index`.
/// `remaining_pending` enthält Item-IDs ausstehender Detail-Wiederholungen:
/// sie bleiben auch außerhalb des Abruffensters für die Depot-Zeile passierbar
/// (ohne Cash-Buchung) und werden aus der Menge entfernt.
fn process_broker_page(
    cash_ref: &str,
    depot_ref: &str,
    items: &[Value],
    since: &str,
    names: &HashMap<String, String>,
    linked_index: &mut HashMap<String, (String, String)>,
    sec_candidates: &mut Vec<(String, RemoteSecurityTransaction)>,
    remaining_pending: &mut HashSet<String>,
    out: &mut FetchResult,
) -> PageOutcome {
    let mut res = PageOutcome {
        bookings: 0,
        unreadable: 0,
        all_older: !items.is_empty(),
    };
    for item in items {
        let item_id = str_of(&item["id"]);
        if !item_id.is_empty() {
            let isin = {
                let i = str_of(&item["isin"]);
                if i.is_empty() {
                    str_of(&item["relatedIsin"])
                } else {
                    i
                }
            };
            let desc = str_of(&item["description"]);
            let sec_name = if !desc.is_empty() {
                desc
            } else if !isin.is_empty() {
                names.get(&isin).cloned().unwrap_or_default()
            } else {
                String::new()
            };
            if !isin.is_empty() || !sec_name.is_empty() {
                linked_index.insert(item_id.clone(), (isin, sec_name));
            }
        }
        let needed_for_retry = remaining_pending.remove(&item_id);
        let in_window = match date_gate(item, since) {
            DateGate::Keep => {
                res.all_older = false;
                true
            }
            DateGate::Old => false,
            // Unlesbare Daten hebeln den Abbruch aus: Folgeseiten können noch
            // gültige Buchungen enthalten.
            DateGate::Unreadable => {
                res.all_older = false;
                res.unreadable += 1;
                continue;
            }
        };
        if !in_window && !needed_for_retry {
            continue;
        }
        if in_window && let Some(t) = map_transaction(cash_ref, item, names) {
            out.transactions.push(t);
            res.bookings += 1;
        }
        if let Some(t) = map_security_transaction(depot_ref, item, names) {
            sec_candidates.push((item_id, t));
        }
    }
    res
}

fn push_unreadable_dates_warning(out: &mut FetchResult, count: usize) {
    if count > 0 {
        out.warnings.push(trf(
            "Scalable: {0} Buchung(en) mit unlesbarem Datum wurden nicht übernommen. Falls Umsätze fehlen, bitte melden.",
            &[&count],
        ));
    }
}

fn push_detail_errors_warning(out: &mut FetchResult, count: usize) {
    if count > 0 {
        out.warnings.push(trf(
            "Scalable Capital: {0} Transaktionsdetail(s) konnten nicht geladen werden – offene Details werden in späteren Abrufen erneut versucht.",
            &[&count],
        ));
    }
}

fn fmt_quantity(q: f64) -> String {
    if q == 0.0 {
        return String::new();
    }
    let s = format!("{q:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn f64_of(v: &Value) -> f64 {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0.0)
}

/// Stückzahl einer Broker-Transaktion (`quantity` hat Vorrang vor `eltifQuantity`).
fn summary_quantity(item: &Value) -> f64 {
    let q = f64_of(&item["quantity"]).abs();
    if q > 0.0 {
        q
    } else {
        f64_of(&item["eltifQuantity"]).abs()
    }
}

/// Statuses that are not (yet) a booking.
fn is_open_status(status: &str) -> bool {
    matches!(
        status,
        "CREATED"
            | "REQUESTED"
            | "PENDING"
            | "PARTIAL_FILLED"
            | "CANCELLED"
            | "CANCEL_REQUESTED"
            | "EXPIRED"
            | "REJECTED"
    )
}

/// Transaction kinds (type + subtypes) that take money out of the account.
fn is_outflow(kinds: &[&str], side: &str) -> bool {
    if side == "BUY" {
        return true;
    }
    if side == "SELL" {
        return false;
    }
    kinds.iter().any(|k| {
        matches!(*k, "BUY" | "SAVINGS_PLAN" | "REINVESTMENT" | "FEE" | "TAX")
            || k.contains("WITHDRAW")
            || k.contains("PAYOUT")
            || k.ends_with("_OUT")
            || k.contains("_OUT_")
            || k.contains("FEE")
            || (k.starts_with("TAX") && !k.contains("RETURN") && !k.contains("REFUND"))
    })
}

/// Human label for a transaction kind (German source text, translated via `tr`).
fn kind_label(kinds: &[&str], side: &str) -> Option<&'static str> {
    for k in kinds {
        let label = match *k {
            "DEPOSIT" | "TRANSFER_IN" | "CASH_TRANSFER_IN" | "INCOMING_TRANSFER" => {
                tr("Einzahlung")
            }
            "WITHDRAWAL" | "TRANSFER_OUT" | "CASH_TRANSFER_OUT" | "OUTGOING_TRANSFER"
            | "PAYOUT" => tr("Auszahlung"),
            "INTEREST" | "INTEREST_PAYMENT" => tr("Zinsen"),
            "DISTRIBUTION" | "DIVIDEND" | "REINVESTMENT_DISTRIBUTION" => tr("Ausschüttung"),
            "BUY" => tr("Kauf"),
            "SELL" => tr("Verkauf"),
            "SAVINGS_PLAN" => tr("Sparplan"),
            "FEE" => tr("Gebühr"),
            "TAX" => tr("Steuer"),
            "TAX_RETURN" | "TAX_REFUND" => tr("Steuererstattung"),
            "SWAP_IN" | "SWAP_OUT" => tr("Tausch"),
            "POCKET_MONEY" | "REINVESTMENT_POCKET_MONEY" => tr("Bonus"),
            "REINVESTMENT" => tr("Wiederanlage"),
            "CURRENCY_SWITCH_BUY" | "CURRENCY_SWITCH_SELL" => tr("Währungstausch"),
            _ => continue,
        };
        return Some(label);
    }
    match side {
        "BUY" => Some(tr("Kauf")),
        "SELL" => Some(tr("Verkauf")),
        _ => None,
    }
}

/// `CASH_TRANSFER_OUT` -> `Cash transfer out` for kinds without a label.
fn humanize(kind: &str) -> String {
    let lower = kind.to_ascii_lowercase().replace('_', " ");
    let mut c = lower.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Maps one broker / overnight transaction summary to a booking.
/// `names`: ISIN -> security name from the holdings (fills empty descriptions).
pub(crate) fn map_transaction(
    account_ref: &str,
    item: &Value,
    names: &HashMap<String, String>,
) -> Option<RemoteTransaction> {
    let id = str_of(&item["id"]);
    if id.is_empty() {
        return None;
    }
    let status = str_of(&item["status"]);
    if is_open_status(&status) || item["isCancellation"].as_bool().unwrap_or(false) {
        return None;
    }
    let date = local_date(&item["lastEventDateTime"]);
    if date.is_empty() {
        return None;
    }
    let typ = str_of(&item["type"]);
    let side = str_of(&item["side"]);
    let subtypes: Vec<String> = [
        &item["cashTransactionType"],
        &item["securityTransactionType"],
        &item["nonTradeSecurityTransactionType"],
    ]
    .iter()
    .map(|v| str_of(v))
    .filter(|s| !s.is_empty())
    .collect();
    // most specific first: subtypes, then the generic type
    let mut kinds: Vec<&str> = subtypes.iter().map(String::as_str).collect();
    if !typ.is_empty() {
        kinds.push(typ.as_str());
    }
    let mut amount = json_number_to_cents_rounded(&item["amount"]).unwrap_or(0);
    // Depot transfers (non-trade security movements) carry the securities'
    // value, but no cash moves: booking it would corrupt the clearing account.
    let non_trade = str_of(&item["nonTradeSecurityTransactionType"]).to_ascii_uppercase();
    if !non_trade.is_empty() && !non_trade.contains("DIVIDEND") {
        amount = 0;
    }
    if amount > 0 && is_outflow(&kinds, &side) {
        amount = -amount;
    }
    let isin = str_of(&item["isin"]);
    let isin = if isin.is_empty() {
        str_of(&item["relatedIsin"])
    } else {
        isin
    };
    let qty = fmt_quantity(summary_quantity(item));
    let description = str_of(&item["description"]);
    let mut purpose = description.clone();
    if !isin.is_empty() {
        if !purpose.is_empty() {
            purpose.push_str(" · ");
        }
        purpose.push_str(&isin);
        if !qty.is_empty() {
            purpose.push_str(&format!(" × {qty}"));
        }
    }
    let label = kind_label(&kinds, &side)
        .map(|l| l.to_string())
        .or_else(|| kinds.first().map(|k| humanize(k)))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Scalable Capital".to_string());
    let is_trade = !isin.is_empty() && !qty.is_empty();
    let is_savings_plan = kinds.iter().any(|k| k.contains("SAVINGS_PLAN"));
    let is_internal = {
        let d = description.to_ascii_lowercase();
        d.contains("internal transfer") || d.contains("umbuchung")
    };
    // booking_text doubles as the classification hint for the merchant matcher
    // (German keywords like the FinTS/Trade Republic connectors deliver them).
    let booking_text = if is_savings_plan {
        "Sparplan ausgeführt".to_string()
    } else if is_trade && amount < 0 {
        "Wertpapierkauf".to_string()
    } else if is_trade && amount > 0 {
        "Wertpapierverkauf".to_string()
    } else if is_internal {
        "Umbuchung".to_string()
    } else if kinds
        .iter()
        .any(|k| k.contains("DEPOSIT") || k.ends_with("_IN"))
    {
        // money from the user's own reference account: a transfer, not income
        "Einzahlung".to_string()
    } else if kinds
        .iter()
        .any(|k| k.contains("WITHDRAW") || k.ends_with("_OUT"))
    {
        "Auszahlung Übertrag auf Referenzkonto".to_string()
    } else {
        kinds.join(" ")
    };
    // Title line: trades show the security (like Trade Republic), everything
    // else the booking kind ("Einzahlung", "Zinsen" …) like a bank statement.
    let security_name = if description.is_empty() {
        names.get(&isin).cloned().unwrap_or_default()
    } else {
        description.clone()
    };
    let (counterparty, purpose) = if is_trade && !security_name.is_empty() {
        let mut p = label.clone();
        p.push_str(&format!(" · {isin} × {qty}"));
        (security_name, p)
    } else {
        (label, purpose)
    };
    Some(RemoteTransaction {
        account_ref: account_ref.to_string(),
        external_id: format!("sc:{id}"),
        booking_date: date.clone(),
        value_date: date,
        amount_cents: amount,
        currency: {
            let c = str_of(&item["currency"]);
            if c.is_empty() { "EUR".into() } else { c }
        },
        counterparty,
        counterparty_iban: String::new(),
        purpose,
        booking_text,
        ..Default::default()
    })
}

/// The securities side of a broker transaction summary (#314): trades,
/// savings-plan executions and dividends/distributions that name an ISIN
/// (`isin` or `relatedIsin`), plus depot-level fees, taxes and tax refunds
/// (which may omit an ISIN). The API reports one net `amount` per summary and
/// no fees or price, so `value_cents` is `abs(amount)` (direction carries the
/// semantics) and `price_cents` the average per unit (0 for fees, taxes and
/// tax refunds). `TAX_RETURN` / `TAX_REFUND` map to `TaxRefund` so they appear
/// in depot activities without altering cost totals (a refund can cover
/// interest tax too). Zero-amount fee/tax/tax-refund rows are skipped. The
/// cash side is `map_transaction` (same `sc:{id}`) on the cash account.
pub(crate) fn map_security_transaction(
    depot_ref: &str,
    item: &Value,
    names: &HashMap<String, String>,
) -> Option<RemoteSecurityTransaction> {
    let id = str_of(&item["id"]);
    let status = str_of(&item["status"]);
    if id.is_empty() || is_open_status(&status) || item["isCancellation"].as_bool().unwrap_or(false)
    {
        return None;
    }
    let date = local_date(&item["lastEventDateTime"]);
    if date.is_empty() {
        return None;
    }
    let isin = {
        let i = str_of(&item["isin"]);
        if i.is_empty() {
            str_of(&item["relatedIsin"])
        } else {
            i
        }
    };
    let side = str_of(&item["side"]);
    let kinds: Vec<String> = [
        &item["securityTransactionType"],
        &item["nonTradeSecurityTransactionType"],
        &item["cashTransactionType"],
        &item["type"],
    ]
    .iter()
    .map(|v| str_of(v).to_ascii_uppercase())
    .filter(|s| !s.is_empty())
    .collect();
    let has = |w: &str| kinds.iter().any(|k| k.contains(w));
    let quantity = summary_quantity(item);
    let signed = json_number_to_cents_rounded(&item["amount"]).unwrap_or(0);
    let kind_refs: Vec<&str> = kinds.iter().map(String::as_str).collect();
    let direction = if has("DIVIDEND") || has("DISTRIBUTION") {
        SecurityDirection::Dividend
    } else if kinds
        .iter()
        .any(|k| k.contains("TAX") && (k.contains("RETURN") || k.contains("REFUND")))
    {
        SecurityDirection::TaxRefund
    } else if has("TAX") {
        SecurityDirection::Tax
    } else if has("FEE") {
        SecurityDirection::Fee
    } else if quantity > 0.0
        && (side.eq_ignore_ascii_case("BUY") || has("BUY") || has("SAVINGS_PLAN"))
    {
        SecurityDirection::Buy
    } else if quantity > 0.0 && (side.eq_ignore_ascii_case("SELL") || has("SELL")) {
        SecurityDirection::Sell
    } else if quantity > 0.0 {
        if is_outflow(&kind_refs, &side) {
            SecurityDirection::Buy
        } else {
            SecurityDirection::Sell
        }
    } else {
        SecurityDirection::Other
    };
    let is_cost_or_refund = matches!(
        direction,
        SecurityDirection::Fee | SecurityDirection::Tax | SecurityDirection::TaxRefund
    );
    if isin.is_empty() && !is_cost_or_refund {
        return None;
    }
    if is_cost_or_refund && signed == 0 {
        return None;
    }
    if direction == SecurityDirection::Other && quantity == 0.0 {
        return None;
    }
    let value = signed.abs();
    let description = str_of(&item["description"]);
    let name = if !description.is_empty() {
        description
    } else if let Some(n) = (!isin.is_empty()).then(|| names.get(&isin)).flatten() {
        n.clone()
    } else if is_cost_or_refund {
        kind_label(&kind_refs, &side)
            .unwrap_or(match direction {
                SecurityDirection::Fee => tr("Gebühr"),
                SecurityDirection::Tax => tr("Steuer"),
                SecurityDirection::TaxRefund => tr("Steuererstattung"),
                _ => "",
            })
            .to_string()
    } else {
        String::new()
    };
    let currency = {
        let c = str_of(&item["currency"]);
        if c.is_empty() { "EUR".to_string() } else { c }
    };
    Some(RemoteSecurityTransaction {
        account_ref: depot_ref.to_string(),
        external_id: format!("sc:{id}"),
        cash_external_id: format!("sc:{id}"),
        transaction: SecurityTransaction {
            booking_date: date,
            isin,
            name,
            direction,
            quantity,
            price_cents: if !is_cost_or_refund && quantity > 0.0 {
                (value as f64 / quantity).round() as i64
            } else {
                0
            },
            currency,
            value_cents: value,
            booking_text: kinds.first().cloned().unwrap_or_default(),
            ..Default::default()
        },
    })
}

fn abs_cents_opt(v: &Value) -> Option<i64> {
    json_number_to_cents_rounded(v).ok().map(i64::abs)
}

fn first_positive(values: &[&Value]) -> i64 {
    values
        .iter()
        .filter_map(|v| abs_cents_opt(v))
        .find(|&c| c > 0)
        .unwrap_or(0)
}

/// Reconciles `market_val`, `raw_fees` and `raw_taxes` against `cash_abs` using
/// the `expected_cash` invariant (`Buy: val + fees + taxes`, `Sell: val - fees - taxes`).
/// Subsets handle separately booked `TAX`/`FEE` cash items without double-counting.
fn reconcile_trade_amounts(
    dir: SecurityDirection,
    market_val: i64,
    raw_fees: i64,
    raw_taxes: i64,
    cash_abs: i64,
) -> Option<(i64, i64)> {
    let candidates = [(raw_fees, raw_taxes), (raw_fees, 0), (0, raw_taxes), (0, 0)];
    let try_tol = |tol: i64| -> Option<(i64, i64)> {
        let mut matched: Option<(i64, i64)> = None;
        for (i, &(fees, taxes)) in candidates.iter().enumerate() {
            if candidates[..i].contains(&(fees, taxes)) {
                continue;
            }
            let expected = match dir {
                SecurityDirection::Buy => market_val.saturating_add(fees).saturating_add(taxes),
                SecurityDirection::Sell => market_val.saturating_sub(fees).saturating_sub(taxes),
                _ => return None,
            };
            if (expected - cash_abs).abs() <= tol {
                if matched.is_some() {
                    return None;
                }
                matched = Some((fees, taxes));
            }
        }
        matched
    };
    try_tol(0).or_else(|| try_tol(1))
}

/// Enriches a mapped security transaction with data from GraphQL
/// `account.brokerPortfolio.transactionDetails(id:)`.
///
/// - Trades (`Buy`/`Sell`): `averagePrice` (> 0) becomes `price_cents`;
///   `marketValuation`, fees (`transactionFee` + `venueFee` + `cryptoSpreadFee`)
///   and taxes (`taxAmount` / `aggregatedTransactionTaxes.totalTax`) are only
///   adopted when reconciled against the summary cash amount (`expected_cash`),
///   avoiding double-counting when taxes or fees are booked as separate cash items.
/// - Cash-Buchungen (`Dividend`): `grossAmount` -> `value_cents`,
///   `sddiDetails.fee` -> `fees_cents` und `taxDetails.taxAmount` -> `taxes_cents`
///   werden nur übernommen, wenn sie über `reconcile_trade_amounts` (wie `Sell`:
///   `gross - fees - taxes == cash`) gegen die Barauszahlung aufgehen (ohne
///   `grossAmount` keine Übernahme). `expected_cash(Dividend)` in
///   `security_transactions` berechnet `value - taxes` und ignoriert `fees_cents`,
///   matcht also nur ohne Gebühr (`fees_cents == 0`) exakt; die Konsistenz zur
///   Bar-Buchung trägt der direkte Link über `cash_external_id` (`sc:{id}`).
/// - `security` / `linkedTransactions`: informative ISIN/name fallback for
///   ISIN-less rows; `cash_external_id` stays unchanged (`sc:{id}`).
pub(crate) fn enrich_security_transaction(
    tx: &mut RemoteSecurityTransaction,
    detail: &Value,
    linked_index: &HashMap<String, (String, String)>,
    names: &HashMap<String, String>,
) -> EnrichOutcome {
    if !detail.is_object()
        || detail["isCancellation"].as_bool().unwrap_or(false)
        || is_open_status(&str_of(&detail["status"]))
    {
        return EnrichOutcome::Rejected;
    }

    // 1. Informative ISIN & name fallback from `security` / `linkedTransactions`.
    let detail_isin = {
        let s = str_of(&detail["security"]["isin"]);
        if s.is_empty() {
            str_of(&detail["isin"])
        } else {
            s
        }
    };
    let detail_name = str_of(&detail["security"]["name"]);
    let linked_entries = || {
        detail["linkedTransactions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| linked_index.get(&str_of(&e["id"])))
    };
    let linked = linked_entries()
        .find(|(li, ln)| !li.is_empty() && !ln.is_empty())
        .or_else(|| linked_entries().find(|(li, _)| !li.is_empty()))
        .or_else(|| linked_entries().find(|(_, ln)| !ln.is_empty()));

    if tx.transaction.isin.is_empty() {
        if !detail_isin.is_empty() {
            tx.transaction.isin = detail_isin;
        } else if let Some((li, _)) = linked
            && !li.is_empty()
        {
            tx.transaction.isin = li.clone();
        }
    }
    let generic_name = tx.transaction.name.is_empty()
        || tx.transaction.name == tr("Gebühr")
        || tx.transaction.name == tr("Steuer")
        || tx.transaction.name == tr("Steuererstattung");
    if generic_name {
        let resolved = if !detail_name.is_empty() {
            Some(detail_name)
        } else if let Some(n) = (!tx.transaction.isin.is_empty())
            .then(|| names.get(&tx.transaction.isin))
            .flatten()
        {
            Some(n.clone())
        } else {
            linked.and_then(|(_, ln)| (!ln.is_empty()).then(|| ln.clone()))
        };
        if let Some(name) = resolved {
            tx.transaction.name = name;
        }
    }

    // 2. Multi-currency guard: never mix currencies across summary and detail.
    let detail_currency = str_of(&detail["currency"]);
    if !detail_currency.is_empty()
        && !detail_currency.eq_ignore_ascii_case(&tx.transaction.currency)
    {
        return EnrichOutcome::Accepted;
    }

    let cash_abs = tx.transaction.value_cents;
    match tx.transaction.direction {
        SecurityDirection::Buy | SecurityDirection::Sell => {
            let avg_price_val = [
                &detail["averagePrice"],
                &detail["nonTradeAveragePrice"],
                &detail["executionPrice"],
            ];
            let avg_price_cents = avg_price_val
                .iter()
                .filter_map(|v| json_number_to_cents_rounded(v).ok())
                .find(|&p| p > 0);
            if let Some(p) = avg_price_cents {
                tx.transaction.price_cents = p;
            }
            let tta = &detail["tradeTransactionAmounts"];
            let tta_fees = abs_cents_opt(&tta["transactionFee"])
                .unwrap_or(0)
                .saturating_add(abs_cents_opt(&tta["venueFee"]).unwrap_or(0))
                .saturating_add(abs_cents_opt(&tta["cryptoSpreadFee"]).unwrap_or(0));
            let raw_fees = if tta_fees > 0 {
                tta_fees
            } else {
                first_positive(&[&detail["fee"], &detail["transactionalFee"]])
            };
            let agg = &detail["aggregatedTransactionTaxes"];
            let raw_taxes = first_positive(&[
                &tta["taxAmount"],
                &agg["totalTax"],
                &agg["financialTransactionTax"],
                &detail["taxes"],
            ]);
            let market_val = first_positive(&[&tta["marketValuation"], &detail["marketValuation"]]);
            if market_val > 0
                && cash_abs > 0
                && let Some((fees, taxes)) = reconcile_trade_amounts(
                    tx.transaction.direction,
                    market_val,
                    raw_fees,
                    raw_taxes,
                    cash_abs,
                )
            {
                tx.transaction.value_cents = market_val;
                tx.transaction.fees_cents = fees;
                tx.transaction.taxes_cents = taxes;
                if avg_price_cents.is_none() && tx.transaction.quantity > 0.0 {
                    tx.transaction.price_cents =
                        (market_val as f64 / tx.transaction.quantity).round() as i64;
                }
            }
        }
        SecurityDirection::Dividend => {
            let sddi_fee = abs_cents_opt(&detail["sddiDetails"]["fee"]).unwrap_or(0);
            let tax_amt = abs_cents_opt(&detail["taxDetails"]["taxAmount"]).unwrap_or(0);
            let gross = first_positive(&[
                &detail["sddiDetails"]["grossAmount"],
                &detail["taxDetails"]["grossAmount"],
            ]);
            if gross > 0
                && cash_abs > 0
                && let Some((fees, taxes)) = reconcile_trade_amounts(
                    SecurityDirection::Sell,
                    gross,
                    sddi_fee,
                    tax_amt,
                    cash_abs,
                )
            {
                tx.transaction.value_cents = gross;
                tx.transaction.fees_cents = fees;
                tx.transaction.taxes_cents = taxes;
            }
        }
        SecurityDirection::Fee | SecurityDirection::Tax | SecurityDirection::TaxRefund => {}
        SecurityDirection::Other => {
            let avg_price_cents = [
                &detail["averagePrice"],
                &detail["nonTradeAveragePrice"],
                &detail["executionPrice"],
            ]
            .iter()
            .filter_map(|v| json_number_to_cents_rounded(v).ok())
            .find(|&p| p > 0);
            if let Some(p) = avg_price_cents {
                tx.transaction.price_cents = p;
            }
        }
    }
    EnrichOutcome::Accepted
}

/// Counts of (type/subtypes, sign) per fetch for the debug log – enum names only.
pub(crate) fn kind_stats(items: &[Value]) -> String {
    let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
    for item in items {
        let typ = str_of(&item["type"]);
        let sub = [
            &item["cashTransactionType"],
            &item["securityTransactionType"],
            &item["nonTradeSecurityTransactionType"],
        ]
        .iter()
        .map(|v| str_of(v))
        .find(|s| !s.is_empty())
        .unwrap_or_default();
        let sign = match json_number_to_cents(&item["amount"]) {
            Ok(a) if a < 0 => "-",
            Ok(a) if a > 0 => "+",
            _ => "0",
        };
        let key = format!(
            "{typ}/{sub}/{}/{}{sign}",
            str_of(&item["side"]),
            str_of(&item["status"])
        );
        *counts.entry(key).or_default() += 1;
    }
    counts
        .into_iter()
        .map(|(k, n)| format!("{k}×{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `BrokerHoldings` inventory items -> depot positions.
pub(crate) fn map_holdings(inventory: &Value) -> Vec<Holding> {
    // depot log: why positions have no day change, and what the quotes offered
    let mut without_day: BTreeMap<String, usize> = BTreeMap::new();
    let mut timeframes = BTreeSet::new();
    let mut dates = BTreeSet::new();
    let holdings: Vec<Holding> = inventory["items"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or_default()
        .iter()
        .filter_map(|it| {
            let isin = str_of(&it["isin"]);
            if isin.is_empty() {
                return None;
            }
            let pos = &it["inventory"]["position"];
            let quote = &it["quoteTick"];
            let quantity = f64_of(&pos["filled"]);
            let mut price = json_number_to_cents_rounded(&quote["midPrice"]).unwrap_or(0);
            let value = json_number_to_cents_rounded(&it["portfolioIsinPerformance"]["valuation"])
                .unwrap_or_else(|_| ((price as f64) * quantity).round() as i64);
            if price == 0 && quantity > 0.0 {
                price = ((value as f64) / quantity).round() as i64;
            }
            for p in quote["performancesByTimeframe"]
                .as_array()
                .into_iter()
                .flatten()
            {
                timeframes.insert(str_of(&p["timeframe"]));
            }
            dates.insert(str_of(&quote["performanceDate"]["date"]));
            let mut h = Holding {
                isin,
                wkn: String::new(),
                name: str_of(&it["name"]),
                quantity,
                current_price_cents: price,
                purchase_price_cents: json_number_to_cents_rounded(&pos["fifoPrice"]).unwrap_or(0),
                value_cents: value,
                ..Default::default()
            };
            match day_change(quote, value) {
                Ok(d) => {
                    h.prev_day_price_cents = Some(d.prev_price_cents);
                    h.prev_day_value_cents = Some(d.prev_value_cents);
                    h.profit_loss_prev_day_cents = Some(d.cents);
                    h.profit_loss_prev_day_rel = Some(d.rel);
                }
                Err(why) => *without_day.entry(why).or_default() += 1,
            }
            Some(h)
        })
        .collect();
    let join = |set: BTreeSet<String>| {
        let list: Vec<String> = set.into_iter().filter(|s| !s.is_empty()).collect();
        if list.is_empty() {
            "-".to_string()
        } else {
            list.join(",")
        }
    };
    let missing: usize = without_day.values().sum();
    log(&format!(
        "holdings: {} positions, day change for {}; without: {}; timeframes={}; performanceDate={}",
        holdings.len(),
        holdings.len() - missing,
        without_day
            .iter()
            .map(|(why, n)| format!("{why}×{n}"))
            .collect::<Vec<_>>()
            .join(", "),
        join(timeframes),
        join(dates)
    ));
    holdings
}

/// Previous-day figures of one position (#2927).
struct DayChange {
    prev_price_cents: i64,
    prev_value_cents: i64,
    cents: i64,
    rel: f64,
}

/// From the quote's `INTRADAY` performance (Scalable sends no `ONE_DAY`): `simpleAbsoluteReturn`
/// is the change of one piece against the previous close, not the day's opening, `performance`
/// the same change as a fraction. Used only when both
/// agree and the quote is in euros (its price is read as euros), so a misread field leaves the
/// day change empty instead of showing a wrong one. The previous value scales the bank's
/// valuation by the price ratio, which holds even when the valuation is not quantity × price.
/// Err names why not, for the depot log (never a figure).
fn day_change(quote: &Value, value_cents: i64) -> Result<DayChange, String> {
    // the same reading as the price and the valuation
    let num = json_number_to_f64;
    let Some(mid) = num(&quote["midPrice"]).filter(|m| *m > 0.0) else {
        return Err("no quote".into());
    };
    let currency = str_of(&quote["currency"]);
    if !currency.is_empty() && !currency.eq_ignore_ascii_case("EUR") {
        return Err("quote not in EUR".into());
    }
    let Some(day) = quote["performancesByTimeframe"]
        .as_array()
        .and_then(|a| a.iter().find(|p| str_of(&p["timeframe"]) == "INTRADAY"))
    else {
        return Err("no INTRADAY".into());
    };
    let (Some(abs), Some(performance)) =
        (num(&day["simpleAbsoluteReturn"]), num(&day["performance"]))
    else {
        return Err("INTRADAY without figures".into());
    };
    let prev = mid - abs;
    if prev <= 0.0 || value_cents <= 0 {
        return Err("no basis".into());
    }
    let implied = abs / prev;
    let agrees = |p: f64| (p - implied).abs() <= 0.0002 + 0.01 * implied.abs();
    if !agrees(performance) {
        return Err(if agrees(performance / 100.0) {
            "performance in percent".into()
        } else {
            "figures disagree".into()
        });
    }
    let prev_value_cents = (value_cents as f64 * prev / mid).round() as i64;
    if prev_value_cents <= 0 {
        return Err("no basis".into());
    }
    let cents = value_cents - prev_value_cents;
    Ok(DayChange {
        prev_price_cents: (prev * 100.0).round() as i64,
        prev_value_cents,
        cents,
        rel: cents as f64 / prev_value_cents as f64 * 100.0,
    })
}

/// Whether a failed `BrokerHoldings` with the day-change fields is asked again without them
/// (#2927): the backend may not know those fields on inventory items, and without the retry the
/// depot would keep its old positions. Not after a rate limit, an expired session or a refused
/// request (HTTP 401 after the token refresh, 403), which the plain query would run into as well.
fn retry_holdings_without_day_change(e: &CoreError) -> bool {
    match e {
        CoreError::Bank { code, .. } => {
            !matches!(code.as_str(), "401" | "403") && !is_rate_limited(e)
        }
        CoreError::Protocol { .. } => true,
        _ => false,
    }
}

/// Whether a Wealth portfolio is fetched: like the CLI no junior or joint ones, and a closed one
/// only while it is `stored`, so its last value does not stay in the totals.
fn wants_wealth(portfolio: &Value, stored: bool) -> bool {
    let summary = &portfolio["portfolioSummary"];
    let closed = summary["cancelled"] == true && summary["invested"] == false;
    portfolio["configuration"] == "SINGLE" && (stored || !closed)
}

/// Takes one `WealthOverview` answer. A failed one is kept in `result` and its portfolio is still
/// listed. Returns whether to ask for the next portfolio: not after an error that every further
/// query would run into as well (rate limit, session, connection).
fn take_wealth(
    out: &mut FetchResult,
    id: &str,
    portfolio: &Value,
    overview: CoreResult<Value>,
    result: &mut CoreResult<()>,
) -> bool {
    let (overview, go_on) = match overview {
        Ok(o) => (o, true),
        Err(e) => {
            // 401: refused again although the token was just refreshed
            let stop = is_rate_limited(&e)
                || matches!(&e, CoreError::Bank { code, .. } if code == "401")
                || matches!(
                    e,
                    CoreError::Authentication { .. } | CoreError::Network { .. }
                );
            *result = Err(e);
            (Value::Null, !stop)
        }
    };
    push_wealth(out, id, portfolio, &overview);
    go_on
}

/// The balance of a fixed-term account. An unreadable one leaves the account out and marks the
/// products partial, so the Postfach keeps its window open for that account's documents.
fn fixed_term_balance(acc: &Value, out: &mut FetchResult) -> Option<i64> {
    let balance = json_number_to_cents(&acc["totalAmount"]).ok();
    out.partial_products |= balance.is_none();
    balance
}

/// The balance of one Tagesgeld account from its `OvernightSummary`. A failed summary or an
/// unreadable balance leaves the account out of this fetch and marks the products partial, so the
/// Postfach keeps its window open instead of skipping the account's documents (#4543).
fn overnight_balance(summary: CoreResult<Value>, out: &mut FetchResult) -> Option<i64> {
    let balance = match summary {
        Ok(s) => json_number_to_cents(&s["account"]["savingsAccount"]["totalAmount"]).ok(),
        Err(e) => {
            log(&format!("OvernightSummary failed: {e}"));
            None
        }
    };
    if balance.is_none() {
        out.partial_products = true;
    }
    balance
}

/// One step of the Wealth listing. `remaining` is how many wanted portfolios
/// follow this one: an early stop marks the depots incomplete only when
/// portfolios remain unlisted, never when the failed one was the last.
fn take_wealth_step(
    out: &mut FetchResult,
    id: &str,
    portfolio: &Value,
    overview: CoreResult<Value>,
    result: &mut CoreResult<()>,
    remaining: usize,
) -> bool {
    let go_on = take_wealth(out, id, portfolio, overview, result);
    if !go_on && remaining > 0 {
        out.depots_incomplete = true;
    }
    go_on
}

/// What the depot log says about a failed query. The answers to Wealth queries can name a
/// portfolio, its ID or an amount, so only the error codes are logged for them.
fn loggable_error(op: &str, codes: &str, text: &str) -> String {
    if op.starts_with("Wealth") {
        format!("details omitted [{codes}]")
    } else {
        text.to_string()
    }
}

/// A Wealth portfolio as a depot; the API reports its value, but no positions or bookings.
/// Without a valuation it is still listed: the stored balance stays, and another depot is not
/// taken for the only one when an imported account is adopted.
pub(crate) fn push_wealth(out: &mut FetchResult, id: &str, portfolio: &Value, overview: &Value) {
    let valuation = &overview["portfolioOverview"]["realTimeValuation"]["valuation"];
    let balance = json_number_to_cents_rounded(valuation).ok();
    let external_ref = format!("sc:wealth:{id}");
    match balance {
        Some(_) => out.balances_reported.push(external_ref.clone()),
        None => out.balances_unknown.push(external_ref.clone()),
    }
    // worth 0 means nothing is held: the empty inventory confirms the 0 for the value history
    if balance == Some(0) {
        out.holdings_fetched.push(external_ref.clone());
    }
    let mut name = str_of(&portfolio["personalizations"]["name"]);
    if name.is_empty() {
        name = str_of(&portfolio["portfolioSummary"]["name"]);
    }
    out.accounts.push(RemoteAccount {
        external_ref,
        name: if name.is_empty() {
            "Wealth".into()
        } else {
            name
        },
        owner: String::new(),
        iban: String::new(),
        account_number: String::new(),
        currency: "EUR".into(),
        kind: AccountKind::Brokerage,
        balance_cents: balance.unwrap_or(0),
        balance_date: super::today(),
    });
}

// ------------------------------------------------------------------ GraphQL documents

const Q_RESOLVE_IDS: &str =
    r#"query ResolveBrokerIds($id: ID!) { account(id: $id) { id brokerPortfolios { id } } }"#;

const Q_OVERVIEW: &str = r#"query BrokerOverview($accountId: ID!, $portfolioId: ID!, $includeYearToDate: Boolean!) {
  account(id: $accountId) { brokerPortfolio(id: $portfolioId) {
    valuation(includeYearToDate: $includeYearToDate) { valuation securitiesValuation cryptoValuation timestampUtc { time } }
  } } }"#;

const Q_LIMITS: &str = r#"query BrokerLimits($accountId: ID!, $portfolioId: ID!) {
  account(id: $accountId) { brokerPortfolio(id: $portfolioId) {
    payments { buyingPower { cashBalance cashAvailableToInvest cashAvailableToInvestWithoutCredit loaned } }
  } } }"#;

/// With the quote's performance for the day change (#2927); `Q_HOLDINGS` is the fallback.
const Q_HOLDINGS_DAY: &str = r#"query BrokerHoldings($accountId: ID!, $portfolioId: ID!, $includeYearToDate: Boolean!, $quoteSource: MarketDataSource!) {
  account(id: $accountId) { brokerPortfolio(id: $portfolioId) {
    inventory { items {
      isin name type
      inventory { position { filled pending blocked fifoPrice } }
      portfolioIsinPerformance { valuation currency }
      quoteTick(source: $quoteSource, includeYearToDate: $includeYearToDate) { venue midPrice currency timestampUtc { time } isOutdated
        performanceDate { date } performancesByTimeframe { timeframe performance simpleAbsoluteReturn } }
    } }
  } } }"#;

const Q_HOLDINGS: &str = r#"query BrokerHoldings($accountId: ID!, $portfolioId: ID!, $includeYearToDate: Boolean!, $quoteSource: MarketDataSource!) {
  account(id: $accountId) { brokerPortfolio(id: $portfolioId) {
    inventory { items {
      isin name type
      inventory { position { filled pending blocked fifoPrice } }
      portfolioIsinPerformance { valuation currency }
      quoteTick(source: $quoteSource, includeYearToDate: $includeYearToDate) { venue midPrice currency timestampUtc { time } isOutdated }
    } }
  } } }"#;

const Q_TRANSACTIONS: &str = r#"query BrokerTransactions($accountId: ID!, $portfolioId: ID!, $brokerInput: BrokerTransactionInput!, $cryptoInput: CryptoTransactionInput!, $includeCrypto: Boolean!) {
  account(id: $accountId) { brokerPortfolio(id: $portfolioId) {
    moreTransactions(input: $brokerInput) { cursor total transactions {
      __typename id currency type status isCancellation lastEventDateTime description custodian
      ... on BrokerSecurityTransactionSummary { isin securityTransactionType quantity amount side limitPrice stopPrice }
      ... on BrokerCashTransactionSummary { relatedIsin cashTransactionType amount }
      ... on BrokerNonTradeSecurityTransactionSummary { isin nonTradeSecurityTransactionType quantity amount }
      ... on BrokerEltifTransactionSummary { isin securityTransactionType eltifQuantity amount side }
    } }
    crypto @include(if: $includeCrypto) { moreTransactions(input: $cryptoInput) { cursor total transactions { __typename id } } }
  } } }"#;

const Q_TRANSACTION_DETAILS: &str = r#"query BrokerTransactionDetails($accountId: ID!, $portfolioId: ID!, $transactionId: ID!) {
  account(id: $accountId) { brokerPortfolio(id: $portfolioId) {
    transactionDetails(id: $transactionId) {
      currency isCancellation
      security { isin name }
      ... on BrokerSecurityTransaction {
        status averagePrice fee transactionalFee taxes
        tradeTransactionAmounts { marketValuation taxAmount transactionFee venueFee cryptoSpreadFee }
        aggregatedTransactionTaxes { totalTax financialTransactionTax }
        linkedTransactions { id }
      }
      ... on BrokerCashTransaction {
        sddiDetails { fee grossAmount }
        taxDetails { grossAmount taxAmount }
        linkedTransactions { id }
      }
      ... on BrokerNonTradeSecurityTransaction {
        isin
        nonTradeAveragePrice: averagePrice
        linkedTransactions { id }
      }
      ... on BrokerEltifTransaction {
        status executionPrice marketValuation
        linkedTransactions { id }
      }
    }
  } } }"#;

const Q_OVERNIGHT_ACCOUNTS: &str = r#"query DiscoverOvernightAccounts($accountId: ID!) {
  account(id: $accountId) { savingsAccounts { __typename id owners { firstName lastName } personalizations { name } state } }
  productList(personId: $accountId) { minors { id name type onboardingState state } }
}"#;

const Q_OVERNIGHT_SUMMARY: &str = r#"query OvernightSummary($accountId: ID!, $savingsAccountId: ID!) {
  account(id: $accountId) { savingsAccount(id: $savingsAccountId) { id
    ... on OvernightSavingsAccount {
      interests { currentAccruedAmount currentInterestBearingAmount depositAccruedLifetimeAmount depositInterestRate estimatedNextPayoutAmount nextPayoutDate { epochSecond } }
      nextPayoutDate { epochSecond }
      totalAmount
    }
  } } }"#;

const Q_OVERNIGHT_TRANSACTIONS: &str = r#"query OvernightTransactions($accountId: ID!, $savingsAccountId: ID!, $input: SavingsAccountCashTransactionInput!) {
  account(id: $accountId) { savingsAccount(id: $savingsAccountId) { id
    moreTransactions(input: $input) { cursor total transactions {
      id currency type status isCancellation lastEventDateTime description cashTransactionType amount custodian relatedIsin
    } }
  } } }"#;

const Q_FIXED_TERM: &str = r#"query ListFixedTermAccounts($accountId: ID!) {
  account(id: $accountId) { fixedTermSavingsAccounts {
    id state fixedTerm interestRate totalAmount configuration
    endDate { time }
    personalizations { name }
  } } }"#;

const Q_WEALTH_PORTFOLIOS: &str = r#"query WealthPortfolios($accountId: ID!) {
  account(id: $accountId) { wealthPortfolios {
    id configuration
    personalizations { name }
    portfolioSummary { name cancelled invested }
  } } }"#;

const Q_WEALTH_OVERVIEW: &str = r#"query WealthOverview($portfolioId: ID!) {
  portfolioOverview(id: $portfolioId) { realTimeValuation { valuation } }
}"#;

const Q_2FA_STATE: &str = r#"query Is2faOnLoginEnabled($input: Is2faOnLoginEnabledInput!) { is2faOnLoginEnabled(input: $input) { enabled hasApprovedSession } }"#;
const M_2FA_START: &str = r#"mutation Start2faOnLogin($input: Start2faOnLoginInput!) { start2faOnLogin(input: $input) { mfaSessionId } }"#;
const M_2FA_VALIDATE: &str = r#"mutation Validate2faOnLogin($input: Validate2faOnLoginInput!) { validate2faOnLogin(input: $input) { status } }"#;

// ------------------------------------------------------------------ connector

/// Text of the browser-login sheet. Scalable shows "Aktivierung abgelehnt" on its own page when
/// the "Agentic Investing" switch is off; the device-code request itself still succeeds, so the
/// connector cannot detect that and tells the user up front (#787).
fn login_message(uri: &str, user_code: &str) -> String {
    trf(
        "Öffnen Sie {0} und bestätigen Sie dort den Code {1}. Danach wartet GiroCrab automatisch auf die Freigabe. Erscheint dort „Aktivierung abgelehnt – Wir können Ihr Gerät nicht aktivieren“, schalten Sie zuerst im Browser auf scalable.capital (nicht in der Scalable-App) unter Profil → Sicherheit → „Agentic Investing“ den Zugriff ein und starten Sie die Anmeldung neu.",
        &[&uri, &user_code],
    )
}

fn denied_message() -> String {
    tr("Die Anmeldung wurde im Browser abgelehnt. Prüfen Sie, ob im Browser auf scalable.capital (nicht in der Scalable-App) unter Profil → Sicherheit → „Agentic Investing“ der Zugriff eingeschaltet ist, und starten Sie die Anmeldung neu.").into()
}

impl ScalableConnector {
    pub fn new() -> Self {
        ScalableConnector {
            client: None,
            key: None,
            session: Session::default(),
            step: Step::Idle,
            auth_nonce: None,
            api_nonce: None,
        }
    }

    fn client(&mut self) -> CoreResult<reqwest::Client> {
        if self.client.is_none() {
            self.client = Some(http_client_same_host()?);
        }
        Ok(self.client.clone().unwrap())
    }

    fn key(&self) -> CoreResult<&DpopKey> {
        self.key.as_ref().ok_or(CoreError::SessionClosed)
    }

    /// POST a form to the issuer with a DPoP proof (one nonce retry).
    /// `Ok(Err(e))` is an OAuth-level error (4xx with a JSON body).
    async fn oauth_form(
        &mut self,
        path: &str,
        form: &[(&str, &str)],
    ) -> CoreResult<Result<Value, OAuthError>> {
        let url = format!("{ISSUER}{path}");
        let client = self.client()?;
        for attempt in 0..2 {
            let proof = self
                .key()?
                .proof("POST", &url, self.auth_nonce.as_deref(), None);
            let resp = client
                .post(&url)
                .header("DPoP", proof)
                .form(form)
                .send()
                .await?;
            let status = resp.status().as_u16();
            let nonce = resp
                .headers()
                .get("dpop-nonce")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            let body = super::read_text_limited(resp).await.unwrap_or_default();
            if (200..300).contains(&status) {
                return Ok(Ok(serde_json::from_str(&body).unwrap_or(Value::Null)));
            }
            let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let error = str_of(&v["error"]);
            let description = str_of(&v["error_description"]);
            let needs_nonce =
                nonce.is_some() && (error == "use_dpop_nonce" || body.contains("use_dpop_nonce"));
            if attempt == 0 && needs_nonce {
                self.auth_nonce = nonce;
                continue;
            }
            if let Some(n) = nonce {
                self.auth_nonce = Some(n);
            }
            return Ok(Err(OAuthError {
                status,
                error,
                description: if description.is_empty() {
                    body.chars().take(200).collect()
                } else {
                    description
                },
            }));
        }
        unreachable!()
    }

    /// One GraphQL operation with the DPoP-bound access token. Refreshes the
    /// token once on 401. HTTP 429 and GraphQL rate-limit errors (checked via
    /// `extensions.code` and `message`) map uniformly to `rate_limit_error()`
    /// across all Scalable GraphQL operations.
    async fn graphql(&mut self, op: &str, query: &str, variables: Value) -> CoreResult<Value> {
        let mut refreshed = false;
        for attempt in 0..3 {
            let token = self.session.access_token.clone();
            if token.is_empty() {
                return Err(CoreError::Authentication {
                    message: tr("Keine Scalable-Sitzung – bitte anmelden.").into(),
                });
            }
            let proof = self.key()?.proof(
                "POST",
                GRAPHQL_URL,
                self.api_nonce.as_deref(),
                Some(token.expose()),
            );
            let client = self.client()?;
            let resp = client
                .post(GRAPHQL_URL)
                .header("Authorization", format!("DPoP {}", token.expose()))
                .header("DPoP", proof)
                .json(&json!({"query": query, "variables": variables, "operationName": op}))
                .send()
                .await?;
            let status = resp.status().as_u16();
            let nonce = resp
                .headers()
                .get("dpop-nonce")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            let body = super::read_text_limited(resp).await.unwrap_or_default();
            if let Some(n) = &nonce {
                self.api_nonce = Some(n.clone());
            }
            if (200..300).contains(&status) {
                let v: Value = serde_json::from_str(&body).map_err(|e| CoreError::Protocol {
                    message: format!("{op}: {e}"),
                })?;
                if let Some(errs) = v["errors"].as_array().filter(|a| !a.is_empty()) {
                    let msg = errs
                        .iter()
                        .map(|e| str_of(&e["message"]))
                        .filter(|m| !m.is_empty())
                        .collect::<Vec<_>>()
                        .join("; ");
                    let codes = errs
                        .iter()
                        .map(|e| str_of(&e["extensions"]["code"]))
                        .filter(|c| !c.is_empty())
                        .collect::<Vec<_>>()
                        .join(", ");
                    log(&format!(
                        "{op}: graphql errors: {}",
                        loggable_error(op, &codes, &msg)
                    ));
                    if is_graphql_rate_limited(errs) {
                        return Err(rate_limit_error());
                    }
                    return Err(CoreError::Bank {
                        code: String::new(),
                        message: format!("{op}: {msg}"),
                    });
                }
                return Ok(v["data"].clone());
            }
            let lower = body.to_ascii_lowercase();
            if attempt == 0
                && nonce.is_some()
                && (lower.contains("use_dpop_nonce") || lower.contains("invalid_dpop_proof"))
            {
                continue;
            }
            if status == 401 && !refreshed {
                refreshed = true;
                log(&format!("{op}: 401, refreshing token"));
                match self.refresh().await? {
                    Ok(()) => continue,
                    Err(e) => {
                        return Err(CoreError::Authentication {
                            message: trf(
                                "Scalable-Sitzung abgelaufen ({0}) – bitte erneut anmelden.",
                                &[&e.error],
                            ),
                        });
                    }
                }
            }
            if status == 429 {
                return Err(rate_limit_error());
            }
            log(&format!(
                "{op}: HTTP {status}: {}",
                loggable_error(op, "", &body.chars().take(160).collect::<String>())
            ));
            return Err(CoreError::Bank {
                code: status.to_string(),
                message: format!("{op}: HTTP {status}"),
            });
        }
        Err(CoreError::Protocol {
            message: format!("{op}: DPoP nonce negotiation failed"),
        })
    }

    async fn fetch_transaction_detail(
        &mut self,
        account_id: &str,
        pid: &str,
        tx_id: &str,
    ) -> Result<Value, DetailFetchError> {
        let vars = json!({"accountId": account_id, "portfolioId": pid, "transactionId": tx_id});
        match self
            .graphql("BrokerTransactionDetails", Q_TRANSACTION_DETAILS, vars)
            .await
        {
            Ok(data) => Ok(data["account"]["brokerPortfolio"]["transactionDetails"].clone()),
            Err(e) => Err(classify_detail_error(e)),
        }
    }

    fn apply_tokens(&mut self, v: &Value) {
        let access = str_of(&v["access_token"]);
        if !access.is_empty() {
            let claims = jwt_claims(&access);
            self.session.access_token = SecretString::new(access);
            let expires_in = v["expires_in"].as_i64().unwrap_or(1200);
            self.session.access_expires_at = now() + expires_in;
            let pid = [
                "https://de.scalable.capital/person_id",
                "https://de.scalable.capital/personId",
                "person_id",
                "personId",
            ]
            .iter()
            .map(|k| str_of(&claims[*k]))
            .find(|s| !s.is_empty());
            if let Some(pid) = pid {
                self.session.person_id = pid;
            }
            let sid = [
                "https://de.scalable.capital/session_id",
                "session_id",
                "sid",
            ]
            .iter()
            .map(|k| str_of(&claims[*k]))
            .find(|s| !s.is_empty());
            if let Some(sid) = sid {
                self.session.session_id = sid;
            }
        }
        let refresh = str_of(&v["refresh_token"]);
        if !refresh.is_empty() {
            self.session.refresh_token = SecretString::new(refresh);
        }
    }

    /// Refreshes the access token (rotating refresh token).
    async fn refresh(&mut self) -> CoreResult<Result<(), OAuthError>> {
        let refresh = self.session.refresh_token.clone();
        if refresh.is_empty() {
            return Ok(Err(OAuthError {
                status: 0,
                error: "no_refresh_token".into(),
                description: String::new(),
            }));
        }
        let sid = self.session.session_id.clone();
        let mut form = vec![
            ("grant_type", "refresh_token"),
            ("client_id", CLIENT_ID),
            ("refresh_token", refresh.expose()),
        ];
        if !sid.is_empty() {
            form.push(("session_id", sid.as_str()));
        }
        match self.oauth_form("/oauth/token", &form).await? {
            Ok(v) => {
                self.apply_tokens(&v);
                log("token refreshed");
                Ok(Ok(()))
            }
            Err(e) => {
                log(&format!(
                    "refresh failed: {} {} {}",
                    e.status, e.error, e.description
                ));
                Ok(Err(e))
            }
        }
    }

    /// Makes sure the access token is valid for at least a minute.
    async fn ensure_token(&mut self) -> CoreResult<()> {
        if self.session.access_expires_at - now() > 60 && !self.session.access_token.is_empty() {
            return Ok(());
        }
        match self.refresh().await? {
            Ok(()) => Ok(()),
            Err(e) => Err(CoreError::Authentication {
                message: trf(
                    "Scalable-Sitzung abgelaufen ({0}) – bitte erneut anmelden.",
                    &[&e.error],
                ),
            }),
        }
    }

    fn session_usable(&self) -> bool {
        !self.session.refresh_token.is_empty()
            && !self.session.dpop_key_hex.is_empty()
            && self.session.login_at > 0
            && now() - self.session.login_at < MAX_SESSION_SECS
    }

    async fn start_device_flow(&mut self) -> CoreResult<Phase> {
        let key = DpopKey::generate();
        let enriched_detail_ids = std::mem::take(&mut self.session.enriched_detail_ids);
        let detail_retry = std::mem::take(&mut self.session.detail_retry);
        self.session = Session {
            dpop_key_hex: key.to_hex(),
            enriched_detail_ids,
            detail_retry,
            ..Session::default()
        };
        self.key = Some(key);
        self.auth_nonce = None;
        self.api_nonce = None;
        let v = match self
            .oauth_form(
                "/oauth/device/code",
                &[
                    ("client_id", CLIENT_ID),
                    ("audience", AUDIENCE),
                    ("scope", SCOPE),
                ],
            )
            .await?
        {
            Ok(v) => v,
            Err(e) => {
                log(&format!(
                    "device code request failed: {} {} {}",
                    e.status, e.error, e.description
                ));
                return Err(CoreError::Bank {
                    code: e.status.to_string(),
                    message: trf(
                        "Scalable Capital: Anmeldung konnte nicht gestartet werden ({0}: {1}).",
                        &[&e.error, &e.description],
                    ),
                });
            }
        };
        let device_code = str_of(&v["device_code"]);
        let user_code = str_of(&v["user_code"]);
        let uri = str_of(&v["verification_uri"]);
        let uri_complete = str_of(&v["verification_uri_complete"]);
        if device_code.is_empty() || uri.is_empty() {
            return Err(CoreError::Protocol {
                message: "device code response incomplete".into(),
            });
        }
        // The user is sent to these addresses and the front end opens them: only
        // https on Scalable's own domain, whatever the response says.
        if !is_scalable_https(&uri)
            || (!uri_complete.is_empty() && !is_scalable_https(&uri_complete))
        {
            return Err(CoreError::Protocol {
                message: "device code response names an untrusted address".into(),
            });
        }
        let interval = v["interval"].as_u64().unwrap_or(5).max(1) as u32;
        let expires_in = v["expires_in"].as_u64().unwrap_or(600) as u32;
        log(&format!(
            "device flow started, interval {interval}s, expires in {expires_in}s"
        ));
        let challenge = Challenge {
            kind: ChallengeKind::DecoupledPush,
            title: tr("Bei Scalable Capital im Browser anmelden").into(),
            message: login_message(&uri, &user_code),
            method_name: tr("Browser-Anmeldung").into(),
            redirect_url: Some(if uri_complete.is_empty() {
                uri
            } else {
                uri_complete
            }),
            image: None,
            expires_in_seconds: Some(expires_in),
            poll_interval_seconds: interval,
        };
        self.step = Step::DeviceWait {
            device_code,
            interval,
            expires_at: now() + expires_in as i64,
            challenge: challenge.clone(),
        };
        Ok(Phase::Challenge(challenge))
    }

    async fn poll_device(&mut self) -> CoreResult<Phase> {
        let (device_code, interval, expires_at, challenge) = match &self.step {
            Step::DeviceWait {
                device_code,
                interval,
                expires_at,
                challenge,
            } => (
                device_code.clone(),
                *interval,
                *expires_at,
                challenge.clone(),
            ),
            _ => return Err(CoreError::SessionClosed),
        };
        if now() > expires_at {
            return Err(CoreError::Authentication {
                message: tr("Die Browser-Anmeldung ist abgelaufen – bitte erneut starten.").into(),
            });
        }
        let form = [
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("device_code", device_code.as_str()),
            ("client_id", CLIENT_ID),
        ];
        match self.oauth_form("/oauth/token", &form).await? {
            Ok(v) => {
                self.apply_tokens(&v);
                self.session.login_at = now();
                if self.session.access_token.is_empty() {
                    return Err(CoreError::Protocol {
                        message: "token response without access_token".into(),
                    });
                }
                log(&format!(
                    "device login done, person id {}",
                    if self.session.person_id.is_empty() {
                        "missing"
                    } else {
                        "ok"
                    }
                ));
                self.step = Step::Idle;
                // The device code is spent. The next step can start a separate MFA request.
                self.after_login()
                    .await
                    .map_err(super::after_approval_error)
            }
            Err(e) => match e.error.as_str() {
                "authorization_pending" => Ok(Phase::Pending(challenge)),
                "slow_down" => {
                    let interval = interval + 2;
                    let mut c = challenge;
                    c.poll_interval_seconds = interval;
                    self.step = Step::DeviceWait {
                        device_code,
                        interval,
                        expires_at,
                        challenge: c.clone(),
                    };
                    Ok(Phase::Pending(c))
                }
                "access_denied" => Err(CoreError::Authentication {
                    message: denied_message(),
                }),
                "expired_token" => Err(CoreError::Authentication {
                    message: tr("Die Browser-Anmeldung ist abgelaufen – bitte erneut starten.")
                        .into(),
                }),
                other => {
                    log(&format!(
                        "device poll failed: {} {} {}",
                        e.status, other, e.description
                    ));
                    Err(CoreError::Bank {
                        code: e.status.to_string(),
                        message: format!("{other}: {}", e.description),
                    })
                }
            },
        }
    }

    /// Optional second factor after the device login (approve in the app).
    async fn after_login(&mut self) -> CoreResult<Phase> {
        let user_id = self.session.person_id.clone();
        if user_id.is_empty() {
            log("no person id in token; skipping 2FA check");
            return Ok(Phase::Ready);
        }
        let state = self
            .graphql(
                "Is2faOnLoginEnabled",
                Q_2FA_STATE,
                json!({"input": {"userId": user_id}}),
            )
            .await?;
        let s = &state["is2faOnLoginEnabled"];
        let enabled = s["enabled"].as_bool().unwrap_or(false);
        let approved = s["hasApprovedSession"].as_bool().unwrap_or(false);
        log(&format!(
            "2FA on login: enabled={enabled} approved={approved}"
        ));
        if !enabled || approved {
            return Ok(Phase::Ready);
        }
        let started = self
            .graphql(
                "Start2faOnLogin",
                M_2FA_START,
                json!({"input": {"userId": user_id, "deviceName": "GiroCrab", "deviceType": "CLI"}}),
            )
            .await?;
        let mfa_session_id = str_of(&started["start2faOnLogin"]["mfaSessionId"]);
        if mfa_session_id.is_empty() {
            return Err(CoreError::Protocol {
                message: "2FA on login: no mfaSessionId".into(),
            });
        }
        let challenge = Challenge {
            kind: ChallengeKind::DecoupledPush,
            title: tr("Anmeldung in der Scalable-App freigeben").into(),
            message: tr("Scalable Capital hat eine Freigabe-Anfrage an Ihr verknüpftes Gerät gesendet. Bitte dort bestätigen.").into(),
            method_name: tr("2FA in der Scalable-App").into(),
            redirect_url: None,
            image: None,
            expires_in_seconds: Some(300),
            poll_interval_seconds: 3,
        };
        self.step = Step::MfaWait {
            mfa_session_id,
            challenge: challenge.clone(),
        };
        Ok(Phase::Challenge(challenge))
    }

    async fn poll_mfa(&mut self) -> CoreResult<Phase> {
        let (mfa_session_id, challenge) = match &self.step {
            Step::MfaWait {
                mfa_session_id,
                challenge,
            } => (mfa_session_id.clone(), challenge.clone()),
            _ => return Err(CoreError::SessionClosed),
        };
        let user_id = self.session.person_id.clone();
        let v = self
            .graphql(
                "Validate2faOnLogin",
                M_2FA_VALIDATE,
                json!({"input": {"userId": user_id, "mfaSessionId": mfa_session_id}}),
            )
            .await?;
        let status = str_of(&v["validate2faOnLogin"]["status"]);
        log(&format!("2FA status: {status}"));
        match status.as_str() {
            "APPROVED" | "APPROVE" | "SUCCESS" => {
                self.step = Step::Idle;
                Ok(Phase::Ready)
            }
            "DENY" | "DENIED" => Err(CoreError::Authentication {
                message: tr("Die Freigabe wurde in der Scalable-App abgelehnt.").into(),
            }),
            "TIMEOUT_RETRY" | "TIMEOUT" => Err(CoreError::Authentication {
                message: tr(
                    "Die Freigabe in der Scalable-App ist abgelaufen – bitte erneut anmelden.",
                )
                .into(),
            }),
            _ => Ok(Phase::Pending(challenge)),
        }
    }

    // ---------------------------------------------------------- fetch helpers

    async fn fetch_broker_base(
        &mut self,
        ctx: &ConnectContext,
        since: &str,
        account_id: &str,
        pid: &str,
        out: &mut FetchResult,
    ) -> CoreResult<Option<PortfolioDetailInput>> {
        let vars = json!({"accountId": account_id, "portfolioId": pid});
        let overview = self
            .graphql(
                "BrokerOverview",
                Q_OVERVIEW,
                json!({"accountId": account_id, "portfolioId": pid, "includeYearToDate": false}),
            )
            .await?;
        let valuation = &overview["account"]["brokerPortfolio"]["valuation"];
        let securities = json_number_to_cents_rounded(&valuation["securitiesValuation"])
            .unwrap_or(0)
            + json_number_to_cents_rounded(&valuation["cryptoValuation"]).unwrap_or(0);
        let total = json_number_to_cents_rounded(&valuation["valuation"]).unwrap_or(securities);
        let limits = self.graphql("BrokerLimits", Q_LIMITS, vars.clone()).await;
        let cash = match &limits {
            Ok(v) => json_number_to_cents(
                &v["account"]["brokerPortfolio"]["payments"]["buyingPower"]["cashBalance"],
            )
            .ok(),
            Err(e) => {
                log(&format!("BrokerLimits failed: {e}"));
                None
            }
        };
        // Unknown whether `valuation` includes cash (docs/scalable-capital-connector.md Q1).
        let depot_value = if securities > 0 { securities } else { total };
        log(&format!(
            "portfolio: valuation={} securities={} cash={}",
            total != 0,
            securities != 0,
            cash.is_some()
        ));

        let holdings_vars = json!({"accountId": account_id, "portfolioId": pid, "includeYearToDate": false, "quoteSource": "CONSOLIDATED"});
        let mut answer = self
            .graphql("BrokerHoldings", Q_HOLDINGS_DAY, holdings_vars.clone())
            .await;
        if let Err(e) = &answer
            && retry_holdings_without_day_change(e)
        {
            log(&format!(
                "BrokerHoldings with day change failed ({e}), asking without"
            ));
            answer = self
                .graphql("BrokerHoldings", Q_HOLDINGS, holdings_vars)
                .await;
        }
        let holdings = match answer {
            Ok(v) => map_holdings(&v["account"]["brokerPortfolio"]["inventory"]),
            Err(e) => {
                log(&format!("BrokerHoldings failed: {e}"));
                Vec::new()
            }
        };
        let today = super::today();
        let cash_ref = format!("sc:cash:{pid}");
        let depot_ref = format!("sc:depot:{pid}");
        out.accounts.push(RemoteAccount {
            external_ref: cash_ref.clone(),
            name: "Verrechnungskonto".into(),
            owner: String::new(),
            iban: String::new(),
            account_number: String::new(),
            currency: "EUR".into(),
            kind: AccountKind::Checking,
            balance_cents: cash.unwrap_or(0),
            balance_date: today.clone(),
        });
        out.accounts.push(RemoteAccount {
            external_ref: depot_ref.clone(),
            name: "Depot".into(),
            owner: String::new(),
            iban: String::new(),
            account_number: String::new(),
            currency: "EUR".into(),
            kind: AccountKind::Brokerage,
            balance_cents: depot_value,
            balance_date: today,
        });
        let names: HashMap<String, String> = holdings
            .iter()
            .filter(|h| !h.name.is_empty())
            .map(|h| (h.isin.clone(), h.name.clone()))
            .collect();
        for h in holdings {
            out.holdings.push(RemoteHolding {
                classification: Default::default(),
                direct_crypto: false,

                account_ref: depot_ref.clone(),
                holding: h,
            });
        }

        let depot_active = !ctx.skipped_accounts.contains(&depot_ref)
            && ctx
                .only_account
                .as_deref()
                .is_none_or(|only| only == depot_ref);
        let mut remaining_pending: HashSet<String> = if depot_active {
            self.session
                .detail_retry
                .iter()
                .filter(|p| p.portfolio_id == pid)
                .map(|p| p.id.clone())
                .collect()
        } else {
            HashSet::new()
        };

        // transactions, newest first, paged by cursor; reach past `since` while
        // pending detail retries for this portfolio have not been seen yet.
        let from_time = if remaining_pending.is_empty() {
            since_epoch(since)
        } else {
            None
        };
        let mut cursor: Option<String> = None;
        let mut pages = 0usize;
        let mut count = 0usize;
        let mut unreadable_dates = 0usize;
        let mut linked_index: HashMap<String, (String, String)> = HashMap::new();
        let mut sec_candidates: Vec<(String, RemoteSecurityTransaction)> = Vec::new();
        let mut page_limit_reached = false;
        loop {
            let broker_input = json!({
                "pageSize": PAGE_SIZE,
                "cursor": cursor,
                "fromTime": from_time,
            });
            let v = self
                .graphql(
                    "BrokerTransactions",
                    Q_TRANSACTIONS,
                    json!({
                        "accountId": account_id,
                        "portfolioId": pid,
                        "brokerInput": broker_input,
                        "cryptoInput": {"pageSize": 1},
                        "includeCrypto": false,
                    }),
                )
                .await?;
            let more = &v["account"]["brokerPortfolio"]["moreTransactions"];
            let items = more["transactions"].as_array().cloned().unwrap_or_default();
            if pages == 0 {
                log(&format!("broker tx kinds: {}", kind_stats(&items)));
            }
            let page = process_broker_page(
                &cash_ref,
                &depot_ref,
                &items,
                since,
                &names,
                &mut linked_index,
                &mut sec_candidates,
                &mut remaining_pending,
                out,
            );
            count += page.bookings;
            unreadable_dates += page.unreadable;
            pages += 1;
            cursor = more["cursor"]
                .as_str()
                .filter(|c| !c.is_empty())
                .map(|c| c.to_string());
            if cursor.is_none()
                || items.is_empty()
                || (page.all_older && remaining_pending.is_empty())
            {
                break;
            }
            if pages >= MAX_PAGES {
                page_limit_reached = true;
                break;
            }
        }
        log(&format!("portfolio: {count} bookings in {pages} page(s)"));
        push_unreadable_dates_warning(out, unreadable_dates);

        if !depot_active {
            return Ok(None);
        }
        let unscanned_pending = if page_limit_reached {
            remaining_pending
        } else {
            HashSet::new()
        };
        Ok(Some(PortfolioDetailInput {
            pid: pid.to_string(),
            sec_candidates,
            linked_index,
            names,
            unscanned_pending,
        }))
    }

    async fn enrich_broker_details(
        &mut self,
        ctx: &ConnectContext,
        account_id: &str,
        input: PortfolioDetailInput,
        reload_details: bool,
        detail_budget: &mut usize,
        detail_run: &mut DetailRun,
        out: &mut FetchResult,
    ) -> CoreResult<()> {
        let mut pass = DetailPass::start(
            &input.pid,
            input.sec_candidates,
            &mut self.session.enriched_detail_ids,
            &mut self.session.detail_retry,
            reload_details,
            MAX_ENRICHED_IDS,
            &input.unscanned_pending,
        );
        while let Some(tx_id) =
            pass.next_id(*detail_budget, detail_run.halted, ctx.cancelled.is_set())
        {
            *detail_budget -= 1;
            let res = self
                .fetch_transaction_detail(account_id, &input.pid, &tx_id)
                .await;
            pass.apply(
                res,
                &input.linked_index,
                &input.names,
                &mut detail_run.halted,
            );
        }
        let outcome = pass.finish(
            &mut self.session.enriched_detail_ids,
            &mut self.session.detail_retry,
        );
        detail_run.absorb(outcome, out)
    }

    async fn fetch_overnight(
        &mut self,
        since: &str,
        account_id: &str,
        out: &mut FetchResult,
    ) -> CoreResult<()> {
        let v = self
            .graphql(
                "DiscoverOvernightAccounts",
                Q_OVERNIGHT_ACCOUNTS,
                json!({"accountId": account_id}),
            )
            .await?;
        let accounts = v["account"]["savingsAccounts"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        log(&format!("overnight: {} savings account(s)", accounts.len()));
        let from_time = since_epoch(since);
        for acc in accounts {
            let id = str_of(&acc["id"]);
            if id.is_empty() {
                continue;
            }
            let state = str_of(&acc["state"]);
            if !state.is_empty() && state != "ACTIVE" {
                log(&format!("overnight: skipping state {state}"));
                continue;
            }
            let summary = self
                .graphql(
                    "OvernightSummary",
                    Q_OVERNIGHT_SUMMARY,
                    json!({"accountId": account_id, "savingsAccountId": id}),
                )
                .await;
            let Some(balance) = overnight_balance(summary, out) else {
                continue;
            };
            let name = str_of(&acc["personalizations"]["name"]);
            let owner = format!(
                "{} {}",
                str_of(&acc["owners"][0]["firstName"]),
                str_of(&acc["owners"][0]["lastName"])
            )
            .trim()
            .to_string();
            let ext = format!("sc:overnight:{id}");
            out.accounts.push(RemoteAccount {
                external_ref: ext.clone(),
                name: if name.is_empty() {
                    "Overnight".into()
                } else {
                    name
                },
                owner,
                iban: String::new(),
                account_number: String::new(),
                currency: "EUR".into(),
                kind: AccountKind::Savings,
                balance_cents: balance,
                balance_date: super::today(),
            });
            let mut cursor: Option<String> = None;
            let mut pages = 0usize;
            loop {
                let v = self
                    .graphql(
                        "OvernightTransactions",
                        Q_OVERNIGHT_TRANSACTIONS,
                        json!({
                            "accountId": account_id,
                            "savingsAccountId": id,
                            "input": {"pageSize": PAGE_SIZE, "cursor": cursor, "fromTime": from_time},
                        }),
                    )
                    .await?;
                let more = &v["account"]["savingsAccount"]["moreTransactions"];
                let items = more["transactions"].as_array().cloned().unwrap_or_default();
                if pages == 0 {
                    log(&format!("overnight tx kinds: {}", kind_stats(&items)));
                }
                let mut all_older = !items.is_empty();
                for item in &items {
                    let date = local_date(&item["lastEventDateTime"]);
                    if date.as_str() >= since {
                        all_older = false;
                    } else {
                        continue;
                    }
                    if let Some(t) = map_transaction(&ext, item, &Default::default()) {
                        out.transactions.push(t);
                    }
                }
                pages += 1;
                cursor = more["cursor"]
                    .as_str()
                    .filter(|c| !c.is_empty())
                    .map(|c| c.to_string());
                if cursor.is_none() || items.is_empty() || all_older || pages >= MAX_PAGES {
                    break;
                }
            }
        }
        Ok(())
    }

    async fn fetch_fixed_term(
        &mut self,
        account_id: &str,
        out: &mut FetchResult,
    ) -> CoreResult<()> {
        let v = self
            .graphql(
                "ListFixedTermAccounts",
                Q_FIXED_TERM,
                json!({"accountId": account_id}),
            )
            .await?;
        let accounts = v["account"]["fixedTermSavingsAccounts"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        log(&format!("fixed-term: {} account(s)", accounts.len()));
        for acc in accounts {
            let id = str_of(&acc["id"]);
            let state = str_of(&acc["state"]);
            if id.is_empty()
                || !matches!(
                    state.as_str(),
                    "PENDING" | "ACTIVE" | "CANCELLATION_REQUESTED"
                )
            {
                continue;
            }
            let Some(balance) = fixed_term_balance(&acc, out) else {
                continue;
            };
            let name = str_of(&acc["personalizations"]["name"]);
            let term = str_of(&acc["fixedTerm"]);
            let name = if !name.is_empty() {
                name
            } else if !term.is_empty() {
                format!("Festgeld {term}")
            } else {
                "Festgeld".into()
            };
            out.accounts.push(RemoteAccount {
                external_ref: format!("sc:fixedterm:{id}"),
                name,
                owner: String::new(),
                iban: String::new(),
                account_number: String::new(),
                currency: "EUR".into(),
                kind: AccountKind::Savings,
                balance_cents: balance,
                balance_date: super::today(),
            });
        }
        Ok(())
    }

    async fn fetch_wealth(
        &mut self,
        ctx: &ConnectContext,
        account_id: &str,
        out: &mut FetchResult,
    ) -> CoreResult<()> {
        // a sync of one other account stores nothing of Wealth
        let other_account = ctx
            .only_account
            .as_deref()
            .is_some_and(|r| !r.starts_with("sc:wealth:"));
        if ctx.cancelled.is_set() || other_account {
            log("wealth: not requested");
            return Ok(());
        }
        let v = self
            .graphql(
                "WealthPortfolios",
                Q_WEALTH_PORTFOLIOS,
                json!({"accountId": account_id}),
            )
            .await
            .inspect_err(|_| out.depots_incomplete = true)?;
        let portfolios = v["account"]["wealthPortfolios"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        log(&format!("wealth: {} portfolio(s)", portfolios.len()));
        let wanted = portfolios
            .iter()
            .filter(|p| {
                let id = str_of(&p["id"]);
                !id.is_empty()
                    && wants_wealth(
                        p,
                        ctx.since_by_account
                            .contains_key(&format!("sc:wealth:{id}")),
                    )
            })
            .count();
        let mut result = Ok(());
        let mut remaining = wanted;
        for portfolio in &portfolios {
            if ctx.cancelled.is_set() {
                log("fetch cancelled before Wealth portfolio");
                // only unlisted Wealth portfolios make the depots incomplete
                if remaining > 0 {
                    out.depots_incomplete = true;
                }
                break;
            }
            let id = str_of(&portfolio["id"]);
            // every active stored account has an entry there
            let stored = ctx
                .since_by_account
                .contains_key(&format!("sc:wealth:{id}"));
            if id.is_empty() || !wants_wealth(portfolio, stored) {
                log("wealth: skipping a portfolio");
                continue;
            }
            remaining -= 1;
            let overview = self
                .graphql(
                    "WealthOverview",
                    Q_WEALTH_OVERVIEW,
                    json!({"portfolioId": id}),
                )
                .await;
            // the caller reports the error
            if !take_wealth_step(out, &id, portfolio, overview, &mut result, remaining) {
                log("wealth: stopping after an error that affects every query");
                break;
            }
        }
        result
    }
}

#[async_trait]
impl BankConnector for ScalableConnector {
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        self.session = ctx.state.decode().unwrap_or_default();
        if self.session_usable() {
            match DpopKey::from_hex(self.session.dpop_key_hex.expose()) {
                Ok(k) => self.key = Some(k),
                Err(_) => return self.start_device_flow().await,
            }
            if self.session.access_expires_at - now() > 60 {
                log("stored session still valid");
                return Ok(Phase::Ready);
            }
            match self.refresh().await? {
                Ok(()) => return Ok(Phase::Ready),
                Err(_) => {
                    log("stored session not refreshable, new login");
                }
            }
        }
        self.start_device_flow().await
    }

    async fn respond(
        &mut self,
        _ctx: &ConnectContext,
        _response: ChallengeResponse,
    ) -> CoreResult<Phase> {
        match self.step {
            Step::DeviceWait { .. } => self.poll_device().await,
            Step::MfaWait { .. } => self.poll_mfa().await,
            Step::Idle => Err(CoreError::SessionClosed),
        }
    }

    async fn fetch(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        self.ensure_token().await?;
        let mut out = FetchResult::default();
        let person_id = self.session.person_id.clone();
        if person_id.is_empty() {
            return Err(CoreError::Protocol {
                message: "Scalable: no person id in access token".into(),
            });
        }
        let ids = self
            .graphql("ResolveBrokerIds", Q_RESOLVE_IDS, json!({"id": person_id}))
            .await?;
        let account_id = {
            let a = str_of(&ids["account"]["id"]);
            if a.is_empty() { person_id.clone() } else { a }
        };
        let portfolios: Vec<String> = ids["account"]["brokerPortfolios"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|p| str_of(&p["id"]))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        log(&format!("{} broker portfolio(s)", portfolios.len()));
        prune_detail_retries(&mut self.session.detail_retry, &portfolios);
        // First sync of a connection: the whole history (the API has no range
        // limit and a depot needs its full purchase history). Later syncs are
        // incremental via the app-wide window in `ctx.since`.
        #[derive(Deserialize)]
        struct LoginAt {
            login_at: Option<serde::de::IgnoredAny>,
        }
        let first_sync = ctx
            .state
            .decode::<LoginAt>()
            .map_or(true, |s| s.login_at.is_none());
        let reload_details = first_sync || ctx.full_fetch;
        let since = if first_sync {
            "1970-01-01"
        } else {
            ctx.since.as_str()
        };
        log(&format!(
            "first_sync={first_sync} full_fetch={}",
            ctx.full_fetch
        ));
        // Tagesgeld und Festgeld vor den Broker-Detail-Pässen abrufen, damit ein
        // 429-Ratenlimit bei transactionDetails sie nicht still mitreißt.
        if let Err(e) = self.fetch_overnight(since, &account_id, &mut out).await {
            out.partial_products = true;
            log(&format!("overnight fetch failed: {e}"));
        }
        if let Err(e) = self.fetch_fixed_term(&account_id, &mut out).await {
            out.partial_products = true;
            log(&format!("fixed-term fetch failed: {e}"));
        }
        // Erst Basisdaten aller Broker-Portfolios abrufen; Detail-Anreicherung folgt
        // in einem separaten Pass, damit ein 429 bei transactionDetails kein späteres
        // Portfolio verdrängt.
        let mut broker_inputs = Vec::new();
        for pid in &portfolios {
            if ctx.cancelled.is_set() {
                log("fetch cancelled before broker portfolio");
                break;
            }
            if let Some(input) = self
                .fetch_broker_base(ctx, since, &account_id, pid, &mut out)
                .await?
            {
                broker_inputs.push(input);
            }
        }
        // Wealth erst nach den Broker-Basisdaten: Ein Ratenlimit bricht dort den ganzen Abruf
        // ab, bei Wealth und den Details nicht.
        if self.fetch_wealth(ctx, &account_id, &mut out).await.is_err() {
            out.partial_products = true;
            // without the error text, see `loggable_error`
            log("wealth fetch incomplete");
            out.warnings.push(
                tr("Scalable Capital: Wealth konnte nicht vollständig abgerufen werden – der bisherige Stand bleibt erhalten.")
                    .into(),
            );
        }
        let mut detail_budget = DETAIL_BATCH;
        let mut detail_run = DetailRun::default();
        for input in broker_inputs {
            self.enrich_broker_details(
                ctx,
                &account_id,
                input,
                reload_details,
                &mut detail_budget,
                &mut detail_run,
                &mut out,
            )
            .await?;
        }
        detail_run.finish(&mut out);
        out.state = SecretJson::encode(&self.session).ok();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_scalable_https_addresses_are_trusted() {
        assert!(is_scalable_https(
            "https://secure.scalable.capital/device?code=A"
        ));
        assert!(is_scalable_https("https://scalable.capital/x"));
        assert!(!is_scalable_https("http://secure.scalable.capital/x"));
        assert!(!is_scalable_https(
            "https://scalable.capital.evil.example/x"
        ));
        assert!(!is_scalable_https("https://evilscalable.capital/x"));
        assert!(!is_scalable_https(
            "https://secure.scalable.capital@evil.example/x"
        ));
        assert!(!is_scalable_https("javascript:alert(1)"));
        assert!(!is_scalable_https("file:///etc/passwd"));
    }

    use super::*;

    #[test]
    fn maps_security_side_of_trades_and_dividends() {
        let buy = json!({
            "id": "tx-1", "currency": "EUR", "type": "BUY", "status": "SETTLED",
            "isCancellation": false, "lastEventDateTime": "2026-11-03T09:15:00Z",
            "description": "Vanguard FTSE All-World", "isin": "IE00BK5BQT80",
            "securityTransactionType": "BUY", "quantity": "1.5", "amount": "150.00", "side": "BUY"
        });
        let none = Default::default();
        let t = map_security_transaction("sc:depot:p1", &buy, &none).unwrap();
        assert_eq!(t.account_ref, "sc:depot:p1");
        assert_eq!(t.external_id, "sc:tx-1");
        assert_eq!(t.cash_external_id, "sc:tx-1");
        let x = &t.transaction;
        assert_eq!(x.direction, SecurityDirection::Buy);
        assert_eq!(
            (x.quantity, x.value_cents, x.price_cents),
            (1.5, 15_000, 10_000)
        );
        let mut sell = buy.clone();
        sell["securityTransactionType"] = json!("SELL");
        sell["type"] = json!("SELL");
        sell["side"] = json!("SELL");
        assert_eq!(
            map_security_transaction("d", &sell, &none)
                .unwrap()
                .transaction
                .direction,
            SecurityDirection::Sell
        );
        let div = json!({
            "id": "tx-2", "currency": "EUR", "type": "NON_TRADE", "status": "SETTLED",
            "isCancellation": false, "lastEventDateTime": "2026-11-05T09:15:00Z",
            "isin": "IE00BK5BQT80", "nonTradeSecurityTransactionType": "DIVIDEND", "amount": "2.10"
        });
        let d = map_security_transaction("d", &div, &none)
            .unwrap()
            .transaction;
        assert_eq!(
            (d.direction, d.value_cents, d.quantity),
            (SecurityDirection::Dividend, 210, 0.0)
        );
        // cancellations, open orders and rows without an ISIN are no securities transactions
        let mut cancelled = buy.clone();
        cancelled["isCancellation"] = json!(true);
        assert!(map_security_transaction("d", &cancelled, &none).is_none());
        let mut open = buy.clone();
        open["status"] = json!("PENDING");
        assert!(map_security_transaction("d", &open, &none).is_none());
        let mut deposit = buy.clone();
        deposit["isin"] = json!("");
        assert!(map_security_transaction("d", &deposit, &none).is_none());
    }

    #[test]
    fn maps_tax_return_and_tax_refund_as_tax_refund_direction() {
        let names = HashMap::new();
        let tax_item = |id: &str, kind: &str, amount: &str| {
            json!({
                "__typename": "BrokerCashTransactionSummary",
                "id": id, "currency": "EUR", "type": "CASH_TRANSACTION",
                "cashTransactionType": kind, "status": "SETTLED",
                "isCancellation": false, "lastEventDateTime": "2026-11-13T09:00:00Z",
                "description": "", "amount": amount
            })
        };

        for (id, kind, amount, expected_cents) in [
            ("tx-tax-ret-1", "TAX_RETURN", "42.00", 42_00),
            ("tx-tax-ref-1", "TAX_REFUND", "15.00", 15_00),
            ("tx-tax-prep-ref-1", "TAX_PREPAYMENT_REFUND", "7.50", 7_50),
        ] {
            let tx = map_security_transaction("sc:depot:p1", &tax_item(id, kind, amount), &names)
                .unwrap_or_else(|| panic!("{kind} must map"))
                .transaction;
            assert_eq!(
                (
                    tx.direction,
                    tx.direction.as_str(),
                    tx.value_cents,
                    tx.price_cents,
                    tx.isin.as_str(),
                    tx.name.as_str(),
                ),
                (
                    SecurityDirection::from_db("tax_refund"),
                    "tax_refund",
                    expected_cents,
                    0,
                    "",
                    tr("Steuererstattung"),
                ),
                "mapping failed for {kind}"
            );
        }

        assert!(
            map_security_transaction(
                "sc:depot:p1",
                &tax_item("tx-tax-ret-zero", "TAX_RETURN", "0.00"),
                &names,
            )
            .is_none()
        );
    }

    #[test]
    fn rounds_long_trade_amounts_and_zeroes_depot_transfers() {
        let names = HashMap::new();
        let buy = json!({
            "id": "tx-9", "currency": "EUR", "type": "BUY", "status": "SETTLED",
            "isCancellation": false, "lastEventDateTime": "2026-11-03T09:15:00Z",
            "isin": "IE00BK5BQT80", "securityTransactionType": "BUY", "quantity": "1.5",
            "amount": "150.2549", "side": "BUY"
        });
        let t = map_transaction("sc:cash:p1", &buy, &names).unwrap();
        assert_eq!(t.amount_cents, -150_25);
        let transfer = json!({
            "__typename": "BrokerNonTradeSecurityTransactionSummary",
            "id": "tx-10", "currency": "EUR", "type": "NON_TRADE", "status": "SETTLED",
            "isCancellation": false, "lastEventDateTime": "2026-11-03T09:15:00Z",
            "isin": "IE00BK5BQT80", "nonTradeSecurityTransactionType": "SECURITY_TRANSFER_IN",
            "quantity": "3", "amount": "300.00"
        });
        let t = map_transaction("sc:cash:p1", &transfer, &names).unwrap();
        assert_eq!(t.amount_cents, 0);
    }

    #[test]
    fn maps_buy_as_debit_and_keeps_signed_amounts() {
        let item = json!({
            "__typename": "BrokerSecurityTransactionSummary",
            "id": "tx-1", "currency": "EUR", "type": "BUY", "status": "SETTLED",
            "isCancellation": false, "lastEventDateTime": "2026-11-03T09:15:00Z",
            "description": "Vanguard FTSE All-World", "isin": "IE00BK5BQT80",
            "securityTransactionType": "BUY", "quantity": "1.5", "amount": "150.25", "side": "BUY"
        });
        let names = HashMap::new();
        let t = map_transaction("sc:cash:p1", &item, &names).unwrap();
        assert_eq!(t.amount_cents, -150_25);
        assert_eq!(t.external_id, "sc:tx-1");
        assert_eq!(t.booking_date, "2026-11-03");
        assert_eq!(t.counterparty, "Vanguard FTSE All-World");
        assert_eq!(t.purpose, "Kauf · IE00BK5BQT80 × 1.5");
        assert_eq!(t.booking_text, "Wertpapierkauf");
        // savings plan without description: name from the holdings, classified as Sparplan
        let mut sp = item.clone();
        sp["description"] = json!("");
        sp["type"] = json!("SAVINGS_PLAN");
        let names: HashMap<String, String> =
            [("IE00BK5BQT80".to_string(), "Vanguard All-World".to_string())].into();
        let t = map_transaction("x", &sp, &names).unwrap();
        assert_eq!(t.counterparty, "Vanguard All-World");
        assert_eq!(t.booking_text, "Sparplan ausgeführt");
        assert_eq!(t.amount_cents, -150_25);
        // already-signed amounts are left alone
        let mut signed = item.clone();
        signed["amount"] = json!(-150.25);
        assert_eq!(
            map_transaction("x", &signed, &Default::default())
                .unwrap()
                .amount_cents,
            -150_25
        );
    }

    #[test]
    fn skips_open_and_cancelled() {
        let base = json!({"id": "a", "type": "DEPOSIT", "status": "PENDING",
            "lastEventDateTime": "2026-11-03T09:15:00Z", "amount": "10"});
        let n = HashMap::new();
        assert!(map_transaction("x", &base, &n).is_none());
        let mut c = base.clone();
        c["status"] = json!("SETTLED");
        c["isCancellation"] = json!(true);
        assert!(map_transaction("x", &c, &n).is_none());
        c["isCancellation"] = json!(false);
        let t = map_transaction("x", &c, &n).unwrap();
        assert_eq!(t.amount_cents, 10_00);
        assert_eq!(t.booking_text, "Einzahlung");
        assert_eq!(t.counterparty, "Einzahlung");
        let wd = json!({"id": "wd", "type": "WITHDRAWAL", "status": "SETTLED",
            "lastEventDateTime": "2026-11-03T09:15:00Z", "amount": "10"});
        let t = map_transaction("x", &wd, &n).unwrap();
        assert_eq!(t.amount_cents, -10_00);
        assert!(t.booking_text.contains("Übertrag"));
        assert_eq!(t.counterparty, "Auszahlung");
        // overnight withdrawal: generic type with a cash subtype, unsigned amount
        let w = json!({"id": "w", "type": "CASH", "cashTransactionType": "WITHDRAWAL",
            "status": "SETTLED", "lastEventDateTime": "2026-10-12T08:00:00Z",
            "amount": "2000", "description": "Internal Transfer"});
        let t = map_transaction("x", &w, &n).unwrap();
        assert_eq!(t.amount_cents, -2000_00);
        assert_eq!(t.counterparty, "Auszahlung");
        assert_eq!(t.purpose, "Internal Transfer");
        assert_eq!(t.booking_text, "Umbuchung");
        let i = json!({"id": "i", "type": "INTEREST", "status": "SETTLED",
            "lastEventDateTime": "2026-11-01T08:00:00Z", "amount": "81.10"});
        let t = map_transaction("x", &i, &n).unwrap();
        assert_eq!((t.amount_cents, t.counterparty.as_str()), (81_10, "Zinsen"));
        let u = json!({"id": "u", "type": "SOMETHING_NEW_OUT", "status": "SETTLED",
            "lastEventDateTime": "2026-11-01T08:00:00Z", "amount": "5"});
        let t = map_transaction("x", &u, &n).unwrap();
        assert_eq!(
            (t.amount_cents, t.counterparty.as_str()),
            (-5_00, "Something new out")
        );
    }

    #[test]
    fn maps_holdings() {
        let inv = json!({"items": [{
            "isin": "IE00B4L5Y983", "name": "iShares Core MSCI World", "type": "ETF",
            "inventory": {"position": {"filled": "12.5", "pending": 0, "blocked": 0, "fifoPrice": "80.10"}},
            "portfolioIsinPerformance": {"valuation": "1234.56", "currency": "EUR"},
            "quoteTick": {"midPrice": "98.76", "currency": "EUR"}
        }, {"isin": ""}]});
        let h = map_holdings(&inv);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].quantity, 12.5);
        assert_eq!(h[0].value_cents, 1234_56);
        assert_eq!(h[0].current_price_cents, 98_76);
        assert_eq!(h[0].purchase_price_cents, 80_10);
        // missing quote: price derived from valuation / quantity
        let inv = json!({"items": [{"isin": "X", "name": "N",
            "inventory": {"position": {"filled": 175}},
            "portfolioIsinPerformance": {"valuation": "7982.45"}}]});
        let h = map_holdings(&inv);
        assert_eq!(h[0].current_price_cents, 45_61);
        // #369: quotes and FIFO prices with more than two decimals are rounded, not 0
        let inv = json!({"items": [{"isin": "X", "name": "N",
            "inventory": {"position": {"filled": 3.2871, "fifoPrice": 98.1234}},
            "portfolioIsinPerformance": {"valuation": 412.3871},
            "quoteTick": {"midPrice": 125.4562}}]});
        let h = map_holdings(&inv);
        assert_eq!(h[0].current_price_cents, 125_46);
        assert_eq!(h[0].purchase_price_cents, 98_12);
        assert_eq!(h[0].value_cents, 412_39);
    }

    #[test]
    fn maps_wealth_portfolios_as_depots() {
        let portfolio = |own: &str, strategy: &str| json!({"personalizations": {"name": own}, "portfolioSummary": {"name": strategy}});
        let overview =
            |v: Value| json!({"portfolioOverview": {"realTimeValuation": {"valuation": v}}});
        let mut out = FetchResult::default();
        for (id, portfolio, overview) in [
            (
                "w1",
                portfolio("Mein Ziel", "Strategie"),
                overview(json!("1234.565")),
            ),
            // strategy name, then a generic one; a reported 0 counts
            ("w2", portfolio("", "Strategie"), overview(json!(0))),
            ("w3", json!({}), overview(json!(5))),
            // no valuation, failed query: listed, the stored balance stays
            ("w4", portfolio("", "Leer"), overview(Value::Null)),
            ("w5", portfolio("", "Fehler"), Value::Null),
        ] {
            push_wealth(&mut out, id, &portfolio, &overview);
        }
        let got: Vec<_> = out
            .accounts
            .iter()
            .map(|a| (a.external_ref.as_str(), a.name.as_str(), a.balance_cents))
            .collect();
        assert_eq!(
            got,
            [
                ("sc:wealth:w1", "Mein Ziel", 1234_57),
                ("sc:wealth:w2", "Strategie", 0),
                ("sc:wealth:w3", "Wealth", 5_00),
                ("sc:wealth:w4", "Leer", 0),
                ("sc:wealth:w5", "Fehler", 0),
            ]
        );
        assert_eq!(
            out.balances_reported,
            ["sc:wealth:w1", "sc:wealth:w2", "sc:wealth:w3"]
        );
        assert_eq!(out.balances_unknown, ["sc:wealth:w4", "sc:wealth:w5"]);
        assert_eq!(out.holdings_fetched, ["sc:wealth:w2"]);
    }

    #[test]
    fn wealth_stops_only_after_errors_that_affect_every_query() {
        let bank = |code: &str| CoreError::Bank {
            code: code.into(),
            message: "x".into(),
        };
        let message = || "x".to_string();
        // (error of the first of two portfolios, listed portfolios)
        for (error, listed) in [
            (rate_limit_error(), 1),
            (CoreError::Authentication { message: message() }, 1),
            (CoreError::Network { message: message() }, 1),
            (bank("401"), 1),
            (bank("500"), 2),
            (bank(""), 2),
            (CoreError::Protocol { message: message() }, 2),
        ] {
            let case = format!("{error:?}");
            let value =
                json!({"portfolioOverview": {"realTimeValuation": {"valuation": "100.00"}}});
            let (mut out, mut result) = (FetchResult::default(), Ok(()));
            for (i, (id, overview)) in [("w1", Err(error)), ("w2", Ok(value))]
                .into_iter()
                .enumerate()
            {
                // 1: one more wanted portfolio follows; 0: this is the last one
                if !take_wealth_step(&mut out, id, &json!({}), overview, &mut result, 1 - i) {
                    break;
                }
            }
            // the failed one is listed either way and the error reaches the caller
            assert_eq!(out.accounts.len(), listed, "{case}");
            assert_eq!(out.balances_unknown, ["sc:wealth:w1"], "{case}");
            assert_eq!(out.balances_reported.len(), listed - 1, "{case}");
            assert!(result.is_err(), "{case}");
            // stopping early leaves unlisted Wealth portfolios, so an imported
            // depot must not be adopted for the only fetched brokerage
            assert_eq!(out.depots_incomplete, listed == 1, "{case}");
        }
        // a fatal error on the last portfolio is still a complete listing
        let (mut out, mut result) = (FetchResult::default(), Ok(()));
        assert!(!take_wealth_step(
            &mut out,
            "w1",
            &json!({}),
            Err(rate_limit_error()),
            &mut result,
            0
        ));
        assert_eq!(out.accounts.len(), 1);
        assert!(!out.depots_incomplete);
    }

    /// Without a session every query fails before it is sent.
    #[tokio::test]
    async fn wealth_is_requested_only_when_needed_and_a_failed_list_is_marked() {
        // (only this account, cancelled, requested)
        for (only, cancelled, requested) in [
            (None, false, true),
            (Some("sc:wealth:w1"), false, true),
            (Some("sc:depot:p1"), false, false),
            (None, true, false),
        ] {
            let ctx = ConnectContext {
                only_account: only.map(Into::into),
                ..Default::default()
            };
            if cancelled {
                ctx.cancelled.set();
            }
            let mut out = FetchResult::default();
            let result = ScalableConnector::new()
                .fetch_wealth(&ctx, "a1", &mut out)
                .await;
            assert_eq!(result.is_err(), requested, "{only:?} {cancelled}");
            assert_eq!(out.depots_incomplete, requested, "{only:?} {cancelled}");
        }
    }

    /// A Tagesgeld account whose summary fails or has no readable balance is left out and marks
    /// the fetch partial: the Postfach must not move its window past that account's documents.
    #[test]
    fn failed_overnight_summary_marks_the_products_partial() {
        let ok = json!({"account": {"savingsAccount": {"totalAmount": 12.34}}});
        let mut out = FetchResult::default();
        assert_eq!(overnight_balance(Ok(ok), &mut out), Some(1234));
        assert!(!out.partial_products);
        for summary in [
            Err(rate_limit_error()),
            Err(CoreError::Network {
                message: "timeout".into(),
            }),
            Ok(json!({"account": {"savingsAccount": {}}})),
            Ok(json!({"account": {"savingsAccount": {"totalAmount": "n/a"}}})),
        ] {
            let mut out = FetchResult::default();
            assert_eq!(overnight_balance(summary, &mut out), None);
            assert!(out.partial_products);
        }
    }

    #[test]
    fn an_unreadable_fixed_term_balance_marks_the_products_partial() {
        let mut out = FetchResult::default();
        assert_eq!(
            fixed_term_balance(&json!({"totalAmount": 1000.5}), &mut out),
            Some(100_050)
        );
        assert!(!out.partial_products);
        for acc in [json!({}), json!({"totalAmount": "n/a"})] {
            let mut out = FetchResult::default();
            assert_eq!(fixed_term_balance(&acc, &mut out), None);
            assert!(out.partial_products);
        }
    }

    #[test]
    fn wealth_error_texts_stay_out_of_the_depot_log() {
        let text = "portfolio 'Mein Ziel' (w-123): 1234.56";
        for op in ["WealthPortfolios", "WealthOverview"] {
            assert_eq!(
                loggable_error(op, "NOT_FOUND", text),
                "details omitted [NOT_FOUND]"
            );
        }
        assert_eq!(loggable_error("BrokerHoldings", "", text), text);
    }

    #[test]
    fn wealth_value_survives_a_failed_query_and_drops_to_a_reported_zero() {
        let dir = crate::test_support::TempDir::new("scalable-wealth");
        let path = dir.join("v.db").to_string_lossy().to_string();
        let v = crate::vault::Vault::open(path, vec![3u8; 32]).unwrap();
        let kind = crate::models::ConnectorKind::ScalableCapital;
        let login = v
            .add_bank_connection(kind, String::new(), "user@example.org".into())
            .unwrap();
        let day = |ago| crate::dates::iso(crate::dates::today() - crate::dates::days(ago));
        // (days ago, reported value, stored balance)
        for (ago, value, expected) in [
            (2, json!("100.00"), 100_00),
            (1, Value::Null, 100_00),
            (0, json!(0), 0),
        ] {
            let mut fetch = FetchResult::default();
            let overview =
                json!({"portfolioOverview": {"realTimeValuation": {"valuation": value}}});
            push_wealth(&mut fetch, "w1", &json!({}), &overview);
            fetch.accounts[0].balance_date = day(ago);
            super::super::store_fetch(&v, kind, login, fetch).unwrap();
            let accounts = v.list_accounts().unwrap();
            let account = accounts.iter().find(|a| a.name == "Wealth").unwrap();
            assert_eq!(account.kind, AccountKind::Brokerage);
            assert_eq!(account.balance_cents, expected, "{ago} days ago");
            let history = v.depot_value_history(vec![account.id], 3).unwrap();
            assert_eq!(history.last().unwrap().value_cents, expected);
        }
    }

    #[test]
    fn closed_wealth_portfolios_are_fetched_only_while_stored() {
        let portfolio = |configuration: &str, cancelled: bool, invested: bool| json!({"configuration": configuration, "portfolioSummary": {"cancelled": cancelled, "invested": invested}});
        // (portfolio, fetched when new, fetched when stored)
        for (p, new, stored) in [
            (portfolio("SINGLE", false, true), true, true),
            // not funded yet; cancelled, but still invested
            (portfolio("SINGLE", false, false), true, true),
            (portfolio("SINGLE", true, true), true, true),
            (portfolio("SINGLE", true, false), false, true),
            (portfolio("JOINT", false, true), false, false),
        ] {
            assert_eq!(
                (wants_wealth(&p, false), wants_wealth(&p, true)),
                (new, stored),
                "{p}"
            );
        }
    }

    #[test]
    fn holdings_query_falls_back_only_when_the_plain_one_can_succeed() {
        // #2927: unknown fields come back as GraphQL errors or HTTP 400
        let graphql = CoreError::Bank {
            code: String::new(),
            message: "BrokerHoldings: Cannot query field".into(),
        };
        let http = CoreError::Bank {
            code: "400".into(),
            message: "BrokerHoldings: HTTP 400".into(),
        };
        let parse = CoreError::Protocol {
            message: "BrokerHoldings: expected value".into(),
        };
        for e in [&graphql, &http, &parse] {
            assert!(retry_holdings_without_day_change(e), "{e:?}");
        }
        let expired = CoreError::Authentication {
            message: "abgelaufen".into(),
        };
        let offline = CoreError::Network {
            message: "timeout".into(),
        };
        // a 401 that outlived the token refresh, or a refused request
        let refused = |code: &str| CoreError::Bank {
            code: code.into(),
            message: format!("BrokerHoldings: HTTP {code}"),
        };
        for e in [
            &rate_limit_error(),
            &expired,
            &offline,
            &refused("401"),
            &refused("403"),
        ] {
            assert!(!retry_holdings_without_day_change(e), "{e:?}");
        }
    }

    #[test]
    fn day_change_log_reason_names_the_cause_without_figures() {
        let quote = |performance: f64| {
            json!({"midPrice": 100, "currency": "EUR", "performancesByTimeframe": [
                {"timeframe": "INTRADAY", "performance": performance, "simpleAbsoluteReturn": 2}]})
        };
        let why = |q: Value| day_change(&q, 1000_00).err().unwrap_or_default();
        assert_eq!(why(quote(2.0408)), "performance in percent");
        assert_eq!(why(quote(0.5)), "figures disagree");
        assert_eq!(why(json!({"midPrice": 100})), "no INTRADAY");
        assert!(day_change(&quote(0.020408), 1000_00).is_ok());
    }

    #[test]
    fn jwt_claims_decode_without_verification() {
        let payload = URL_SAFE_NO_PAD.encode(r#"{"https://de.scalable.capital/person_id":"p-1"}"#);
        let c = jwt_claims(&format!("h.{payload}.s"));
        assert_eq!(c["https://de.scalable.capital/person_id"], "p-1");
        assert_eq!(jwt_claims("garbage"), Value::Null);
    }

    #[test]
    fn local_date_rejects_invalid_calendar_dates() {
        // Ungültige Kalenderdaten aus der API werden verworfen, nicht gespeichert.
        assert_eq!(local_date(&json!("2026-02-30")), "");
        assert_eq!(local_date(&json!("2026-02-30T09:15:00Z")), "");
        assert_eq!(local_date(&json!("2026-02-28")), "2026-02-28");
        assert_eq!(local_date(&json!("2026-02-28T09:15:00Z")), "2026-02-28");
        assert_eq!(local_date(&json!("garbage")), "");
    }

    #[test]
    fn date_gate_reports_unreadable_dates_in_the_fetch_loop() {
        let gate = |v: &str| date_gate(&json!({"lastEventDateTime": v}), "2026-01-01");
        assert_eq!(gate("2026-02-28"), DateGate::Keep);
        assert_eq!(gate("2025-12-31"), DateGate::Old);
        // vorhandenes, aber unlesbares Datum → wird gemeldet, nicht still übersprungen
        assert_eq!(gate("2026-02-30"), DateGate::Unreadable);
        assert_eq!(gate("junk"), DateGate::Unreadable);
        // Feld fehlt ganz → anderer Skip-Grund, keine Meldung
        assert_eq!(date_gate(&json!({}), "2026-01-01"), DateGate::Old);
        assert_eq!(
            date_gate(&json!({"lastEventDateTime": null}), "2026-01-01"),
            DateGate::Old
        );
    }

    #[test]
    fn broker_pages_keep_paging_past_unreadable_dates_and_warn() {
        let fee = |id: &str, date: &str| {
            json!({
                "id": id, "status": "SETTLED", "isCancellation": false,
                "lastEventDateTime": date, "type": "CASH_TRANSACTION",
                "cashTransactionType": "FEE", "side": "DEBIT",
                "amount": "-4.99", "currency": "EUR", "description": "Prime+"
            })
        };
        let names = HashMap::new();
        let mut linked_index = HashMap::new();
        let mut sec_candidates = Vec::new();
        let mut pending = HashSet::new();
        let mut out = FetchResult::default();
        // Seite 1 nur mit unlesbaren Daten: darf die Pagination nicht beenden,
        // die Zeilen werden für die Warnung gezählt.
        let page1 = vec![fee("f1", "2026-02-30"), fee("f2", "junk")];
        let o1 = process_broker_page(
            "sc:cash:p",
            "sc:depot:p",
            &page1,
            "2026-01-01",
            &names,
            &mut linked_index,
            &mut sec_candidates,
            &mut pending,
            &mut out,
        );
        assert!(
            !o1.all_older,
            "unlesbare Zeilen dürfen die Pagination nicht beenden"
        );
        assert_eq!(o1.unreadable, 2);
        assert_eq!(o1.bookings, 0);
        // Seite 2 liefert die gültige Gebühr wie gewohnt.
        let page2 = vec![fee("f3", "2026-02-28")];
        let o2 = process_broker_page(
            "sc:cash:p",
            "sc:depot:p",
            &page2,
            "2026-01-01",
            &names,
            &mut linked_index,
            &mut sec_candidates,
            &mut pending,
            &mut out,
        );
        assert_eq!(o2.bookings, 1);
        assert_eq!(out.transactions.len(), 1);
        // Die gezählten Zeilen werden als Abruf-Warnung gemeldet.
        push_unreadable_dates_warning(&mut out, o1.unreadable);
        assert_eq!(out.warnings.len(), 1);
        assert!(out.warnings[0].contains('2') && out.warnings[0].contains("unlesbarem Datum"));
        push_unreadable_dates_warning(&mut out, 0);
        assert_eq!(out.warnings.len(), 1);
    }

    #[test]
    fn broker_pages_collect_old_pending_retry_without_cash_booking_and_drop_unreadable() {
        let old_dist = json!({
            "id": "dist-old", "status": "SETTLED", "isCancellation": false,
            "lastEventDateTime": "2025-11-15T10:00:00Z", "type": "CASH_TRANSACTION",
            "cashTransactionType": "DISTRIBUTION", "side": "CREDIT",
            "amount": "12.50", "currency": "EUR", "relatedIsin": "IE00BK5BQT80",
            "description": "Synthetic World ETF"
        });
        let old_other = json!({
            "id": "fee-old-other", "status": "SETTLED", "isCancellation": false,
            "lastEventDateTime": "2025-11-10T08:00:00Z", "type": "CASH_TRANSACTION",
            "cashTransactionType": "FEE", "side": "DEBIT",
            "amount": "-4.99", "currency": "EUR", "description": "Prime+"
        });
        let bad_pending = json!({
            "id": "fee-unreadable", "status": "SETTLED", "isCancellation": false,
            "lastEventDateTime": "2026-02-30", "type": "CASH_TRANSACTION",
            "cashTransactionType": "FEE", "side": "DEBIT",
            "amount": "-4.99", "currency": "EUR", "description": "Prime+"
        });
        let names = HashMap::new();
        let mut linked_index = HashMap::new();
        let mut sec_candidates = Vec::new();
        let mut pending: HashSet<String> = ["dist-old".into(), "fee-unreadable".into()].into();
        let mut out = FetchResult::default();

        // Seite 1: nur Zeilen vor `since`, davon eine in `remaining_pending`.
        let page1 = vec![old_dist, old_other];
        let o1 = process_broker_page(
            "sc:cash:p",
            "sc:depot:p",
            &page1,
            "2026-01-01",
            &names,
            &mut linked_index,
            &mut sec_candidates,
            &mut pending,
            &mut out,
        );
        assert!(o1.all_older, "alte Seite muss all_older=true behalten");
        assert_eq!((o1.bookings, o1.unreadable), (0, 0));
        assert!(
            out.transactions.is_empty(),
            "alte Retry-Zeile erzeugt keine Cash-Buchung"
        );
        assert_eq!(sec_candidates.len(), 1);
        assert_eq!(sec_candidates[0].0, "dist-old");
        assert_eq!(sec_candidates[0].1.external_id, "sc:dist-old");
        assert!(!pending.contains("dist-old"));
        assert_eq!(
            linked_index.get("dist-old"),
            Some(&(
                "IE00BK5BQT80".to_string(),
                "Synthetic World ETF".to_string()
            ))
        );
        assert_eq!(
            linked_index.get("fee-old-other"),
            Some(&(String::new(), "Prime+".to_string()))
        );

        // Seite 2: unlesbares Datum zu einer ausstehenden Retry-ID → unreadable++, ID entfernt.
        let page2 = vec![bad_pending];
        let o2 = process_broker_page(
            "sc:cash:p",
            "sc:depot:p",
            &page2,
            "2026-01-01",
            &names,
            &mut linked_index,
            &mut sec_candidates,
            &mut pending,
            &mut out,
        );
        assert!(!o2.all_older);
        assert_eq!((o2.bookings, o2.unreadable), (0, 1));
        assert!(pending.is_empty());
        assert_eq!(sec_candidates.len(), 1);
        assert!(out.transactions.is_empty());
    }

    #[tokio::test]
    async fn poll_without_a_pending_approval_cannot_complete_login() {
        // State after the device code was consumed but no MFA session was established.
        let mut c = ScalableConnector::new();
        c.session.access_token = SecretString::new("at".into());
        c.session.person_id = "p".into();
        assert!(matches!(
            c.respond(&ConnectContext::default(), ChallengeResponse::Poll)
                .await,
            Err(CoreError::SessionClosed)
        ));
    }

    #[tokio::test]
    async fn failed_second_factor_query_cannot_complete_login() {
        let mut c = ScalableConnector::new();
        c.session.access_token = SecretString::new("at".into());
        c.session.person_id = "p".into();
        // No DPoP key: the GraphQL call fails before any network access.
        assert!(matches!(
            c.after_login().await,
            Err(CoreError::SessionClosed)
        ));
    }

    #[tokio::test]
    async fn begin_with_stale_state_starts_device_flow_or_fails_cleanly() {
        // No network in unit tests: a stale session must not be treated as valid.
        let c = ScalableConnector::new();
        assert!(!c.session_usable());
    }

    #[test]
    fn login_texts_point_to_the_agentic_investing_switch() {
        let m = login_message("https://secure.scalable.capital/activate", "ABCD-EFGH");
        assert!(m.contains("https://secure.scalable.capital/activate"));
        assert!(m.contains("ABCD-EFGH"));
        assert!(m.contains("Agentic Investing"));
        assert!(denied_message().contains("Agentic Investing"));
    }

    #[test]
    fn stored_session_keeps_its_json_shape() {
        let stored = json!({
            "dpop_key_hex": "ab01", "access_token": "at", "access_expires_at": 5,
            "refresh_token": "rt", "login_at": 7, "person_id": "p", "session_id": "s"
        });
        let session: Session = serde_json::from_value(stored.clone()).unwrap();
        assert_eq!(session.refresh_token.expose(), "rt");
        assert_eq!(serde_json::to_value(&session).unwrap(), stored);
    }

    #[test]
    fn enriches_trades_with_real_price_fees_taxes_and_guards_double_counting() {
        const ISIN: &str = "IE00BK5BQT80";
        let (names, linked) = (HashMap::new(), HashMap::new());
        let mk = |id: &str, side: &str, qty: &str, amount: &str| {
            let item = json!({
                "id": id, "currency": "EUR", "type": side, "status": "SETTLED",
                "isCancellation": false, "lastEventDateTime": "2026-11-10T09:00:00Z",
                "description": "Synthetic World ETF", "isin": ISIN,
                "securityTransactionType": side, "quantity": qty, "amount": amount, "side": side
            });
            map_security_transaction("sc:depot:p1", &item, &names).unwrap()
        };
        let tuple = |tx: &RemoteSecurityTransaction| {
            let t = &tx.transaction;
            (t.price_cents, t.value_cents, t.fees_cents, t.taxes_cents)
        };

        // 1. Buy with FTT included in cash (383.56 + 1.54 = 385.10)
        let mut tx = mk("tx-buy-ftt", "BUY", "3.8356", "385.10");
        assert_eq!(tx.transaction.price_cents, 100_40);
        let detail_ftt = json!({
            "__typename": "BrokerSecurityTransaction", "currency": "EUR", "status": "SETTLED",
            "averagePrice": "100.00", "totalAmount": "385.10",
            "tradeTransactionAmounts": { "marketValuation": "383.56", "taxAmount": "1.54", "transactionFee": "0.00", "venueFee": "0.00" },
            "aggregatedTransactionTaxes": { "financialTransactionTax": "1.54", "totalTax": "1.54" }
        });
        enrich_security_transaction(&mut tx, &detail_ftt, &linked, &names);
        assert_eq!(tuple(&tx), (100_00, 383_56, 0, 1_54));
        assert_eq!(tx.cash_external_id, "sc:tx-buy-ftt");

        // 2. Buy with transactionFee + venueFee + aggregatedTransactionTaxes.totalTax fallback
        let mut tx = mk("tx-buy-fees", "BUY", "5", "503.03");
        let detail_fees = json!({
            "__typename": "BrokerSecurityTransaction", "currency": "EUR", "status": "SETTLED",
            "averagePrice": "100.00",
            "tradeTransactionAmounts": { "marketValuation": "500.00", "transactionFee": "0.99", "venueFee": "0.50" },
            "aggregatedTransactionTaxes": { "totalTax": "1.54" }
        });
        enrich_security_transaction(&mut tx, &detail_fees, &linked, &names);
        assert_eq!(tuple(&tx), (100_00, 500_00, 1_49, 1_54));

        // 3. Separately booked tax on Sell (cash = 1000.00 - 0.99) -> taxes_cents stays 0
        let mut tx = mk("tx-sell-sep", "SELL", "10", "999.01");
        let detail_sell = json!({
            "__typename": "BrokerSecurityTransaction", "currency": "EUR", "status": "SETTLED",
            "averagePrice": "100.00",
            "tradeTransactionAmounts": { "marketValuation": "1000.00", "transactionFee": "0.99", "taxAmount": "25.00" },
            "aggregatedTransactionTaxes": { "totalTax": "25.00" }
        });
        enrich_security_transaction(&mut tx, &detail_sell, &linked, &names);
        assert_eq!(tuple(&tx), (100_00, 1000_00, 99, 0));

        // 4. Buy where taxAmount is booked separately (cash == marketValuation) -> taxes_cents = 0
        let mut tx = mk("tx-buy-sep", "BUY", "3.8356", "383.56");
        enrich_security_transaction(&mut tx, &detail_ftt, &linked, &names);
        assert_eq!(tuple(&tx), (100_00, 383_56, 0, 0));

        // 5. Missing marketValuation: keep cash as value_cents instead of estimating avg*qty
        let mut tx_no_mv = mk("tx-no-mv", "BUY", "3.8356", "383.57");
        let no_mv = json!({ "currency": "EUR", "status": "SETTLED", "averagePrice": "100.00" });
        enrich_security_transaction(&mut tx_no_mv, &no_mv, &linked, &names);
        assert_eq!(tuple(&tx_no_mv), (100_00, 383_57, 0, 0));

        // 6. Inconsistent marketValuation and currency mismatch leave monetary fields unchanged
        let mut tx_bad = mk("tx-bad", "BUY", "3.8356", "385.10");
        let bad = json!({ "currency": "EUR", "status": "SETTLED", "averagePrice": "100.00",
            "tradeTransactionAmounts": { "marketValuation": "999.00", "taxAmount": "1.54" } });
        enrich_security_transaction(&mut tx_bad, &bad, &linked, &names);
        assert_eq!(tuple(&tx_bad), (100_00, 385_10, 0, 0));

        let mut tx_fx = mk("tx-fx", "BUY", "3.8356", "385.10");
        let mut usd = detail_ftt.clone();
        usd["currency"] = json!("USD");
        enrich_security_transaction(&mut tx_fx, &usd, &linked, &names);
        assert_eq!(tuple(&tx_fx), (100_40, 385_10, 0, 0));
    }

    #[test]
    fn enriches_cash_distributions_and_linked_isin_informatively() {
        const ISIN: &str = "IE00BK5BQT80";
        const ETF: &str = "Synthetic World ETF";
        let names: HashMap<String, String> = [(ISIN.into(), ETF.into())].into();
        let linked: HashMap<String, (String, String)> =
            [("tx-sell-1".into(), (ISIN.into(), ETF.into()))].into();
        let cash = |id: &str, kind: &str, isin: &str, amount: &str| {
            let item = json!({
                "__typename": "BrokerCashTransactionSummary", "id": id, "currency": "EUR",
                "type": "CASH_TRANSACTION", "cashTransactionType": kind, "status": "SETTLED",
                "isCancellation": false, "lastEventDateTime": "2026-11-14T09:00:00Z",
                "description": "", "relatedIsin": isin, "amount": amount
            });
            map_security_transaction("sc:depot:p1", &item, &names).unwrap()
        };

        // DISTRIBUTION: grossAmount -> value_cents, sddiDetails.fee + taxDetails.taxAmount
        let dist_detail = json!({
            "currency": "EUR",
            "sddiDetails": { "fee": "1.00", "grossAmount": "100.00" },
            "taxDetails": { "grossAmount": "100.00", "taxAmount": "25.37" }
        });
        let mut tx = cash("tx-dist-1", "DISTRIBUTION", ISIN, "73.63");
        assert_eq!(
            enrich_security_transaction(&mut tx, &dist_detail, &linked, &names),
            EnrichOutcome::Accepted
        );
        assert_eq!(
            (
                tx.transaction.value_cents,
                tx.transaction.fees_cents,
                tx.transaction.taxes_cents,
                tx.cash_external_id.as_str()
            ),
            (100_00, 1_00, 25_37, "sc:tx-dist-1")
        );

        // DISTRIBUTION: gross 100, fee 1 in cash (99.00), tax booked separately -> taxes stay 0
        let mut tx = cash("tx-dist-sep-tax", "DISTRIBUTION", ISIN, "99.00");
        enrich_security_transaction(&mut tx, &dist_detail, &linked, &names);
        assert_eq!(
            (
                tx.transaction.value_cents,
                tx.transaction.fees_cents,
                tx.transaction.taxes_cents
            ),
            (100_00, 1_00, 0)
        );

        // DISTRIBUTION paid gross (fee/tax separate) -> fees/taxes stay 0
        let mut tx = cash("tx-dist-gross", "DISTRIBUTION", ISIN, "100.00");
        enrich_security_transaction(&mut tx, &dist_detail, &linked, &names);
        assert_eq!(
            (
                tx.transaction.value_cents,
                tx.transaction.fees_cents,
                tx.transaction.taxes_cents
            ),
            (100_00, 0, 0)
        );

        // DISTRIBUTION without grossAmount -> nothing adopted
        let no_gross = json!({
            "currency": "EUR",
            "sddiDetails": { "fee": "1.00" },
            "taxDetails": { "taxAmount": "25.37" }
        });
        let mut tx = cash("tx-dist-nogross", "DISTRIBUTION", ISIN, "73.63");
        enrich_security_transaction(&mut tx, &no_gross, &linked, &names);
        assert_eq!(
            (
                tx.transaction.value_cents,
                tx.transaction.fees_cents,
                tx.transaction.taxes_cents
            ),
            (73_63, 0, 0)
        );

        // ISIN-less TAX resolves ISIN/name via linkedTransactions; bevorzugt ISIN+Name
        // vor ISIN-only und Name-only als Fallback; cash_external_id bleibt sc:{id}.
        let linked_multi: HashMap<String, (String, String)> = [
            ("tx-name-only".into(), (String::new(), "Nur Name".into())),
            ("tx-isin-only".into(), (ISIN.into(), String::new())),
            ("tx-sell-1".into(), (ISIN.into(), ETF.into())),
        ]
        .into();
        let mut tx = cash("tx-tax-1", "TAX", "", "-25.00");
        let tax_detail = json!({
            "currency": "EUR",
            "taxDetails": { "grossAmount": "100.00", "taxAmount": "25.00" },
            "linkedTransactions": [
                { "id": "tx-name-only" },
                { "id": "tx-isin-only" },
                { "id": "tx-sell-1" }
            ]
        });
        enrich_security_transaction(&mut tx, &tax_detail, &linked_multi, &HashMap::new());
        assert_eq!(
            (
                tx.transaction.isin.as_str(),
                tx.transaction.name.as_str(),
                tx.transaction.value_cents,
                tx.transaction.taxes_cents,
                tx.cash_external_id.as_str()
            ),
            (ISIN, ETF, 25_00, 0, "sc:tx-tax-1")
        );

        let mut tx_fallback = cash("tx-tax-2", "TAX", "", "-10.00");
        let name_only_detail = json!({
            "currency": "EUR",
            "linkedTransactions": [{ "id": "tx-name-only" }]
        });
        enrich_security_transaction(
            &mut tx_fallback,
            &name_only_detail,
            &linked_multi,
            &HashMap::new(),
        );
        assert_eq!(
            (
                tx_fallback.transaction.isin.as_str(),
                tx_fallback.transaction.name.as_str()
            ),
            ("", "Nur Name")
        );
    }

    fn synth_buy(id: &str) -> (String, RemoteSecurityTransaction) {
        let item = json!({
            "id": id, "currency": "EUR", "type": "BUY", "status": "SETTLED",
            "isCancellation": false, "lastEventDateTime": "2026-11-10T09:00:00Z",
            "description": "Synthetic World ETF", "isin": "IE00BK5BQT80",
            "securityTransactionType": "BUY", "quantity": "3.8356", "amount": "385.10", "side": "BUY"
        });
        (
            id.to_string(),
            map_security_transaction("sc:depot:p1", &item, &HashMap::new()).unwrap(),
        )
    }

    fn synth_buy_detail() -> Value {
        json!({
            "currency": "EUR", "status": "SETTLED", "averagePrice": "100.00",
            "tradeTransactionAmounts": { "marketValuation": "383.56", "taxAmount": "1.54" }
        })
    }

    #[test]
    fn detail_pass_emits_bare_rows_protects_enriched_and_reloads_on_full_fetch() {
        let (names, linked, ok_detail, no_unscanned) = (
            HashMap::new(),
            HashMap::new(),
            synth_buy_detail(),
            HashSet::new(),
        );

        let mut enriched = vec!["tx-done".to_string()];
        let mut retries = Vec::new();
        let (mut budget, mut rl, mut calls) = (DETAIL_BATCH, false, Vec::new());
        let mut p1 = DetailPass::start(
            "p1",
            ["tx-done", "tx-ok", "tx-err", "tx-429", "tx-after"]
                .into_iter()
                .map(synth_buy)
                .collect(),
            &mut enriched,
            &mut retries,
            false,
            MAX_ENRICHED_IDS,
            &no_unscanned,
        );
        while let Some(id) = p1.next_id(budget, rl, false) {
            budget -= 1;
            calls.push(id.clone());
            let res = match id.as_str() {
                "tx-ok" => Ok(ok_detail.clone()),
                "tx-err" => Err(DetailFetchError::Other("HTTP 500".into())),
                "tx-429" => Err(DetailFetchError::RateLimited),
                _ => unreachable!("must not fetch {id}"),
            };
            p1.apply(res, &linked, &names, &mut rl);
        }
        let out1 = p1.finish(&mut enriched, &mut retries);
        assert_eq!(calls, vec!["tx-ok", "tx-err", "tx-429"]);
        assert!(out1.rate_limited_now && rl && out1.auth_error.is_none());
        assert_eq!(out1.error_count, 1);
        // tx-done is suppressed; tx-ok enriched, tx-err/tx-429/tx-after emitted bare immediately
        assert_eq!(
            (out1.enriched_count, out1.emitted.len(), out1.remaining),
            (1, 4, 3)
        );
        assert_eq!(
            out1.emitted
                .iter()
                .map(|r| (r.external_id.as_str(), r.transaction.taxes_cents))
                .collect::<Vec<_>>(),
            vec![
                ("sc:tx-ok", 1_54),
                ("sc:tx-err", 0),
                ("sc:tx-429", 0),
                ("sc:tx-after", 0),
            ]
        );
        assert_eq!(
            retries
                .iter()
                .map(|p| (p.id.as_str(), p.attempts))
                .collect::<Vec<_>>(),
            vec![("tx-err", 1), ("tx-429", 0), ("tx-after", 0)]
        );
        assert_eq!(enriched, vec!["tx-done", "tx-ok"]);

        // Pass 2: summaries for retries loaded by paging, tight budget = 2 -> enriches 2, emits 3rd bare
        let (mut budget2, mut rl2, mut calls2) = (2, false, Vec::new());
        let mut p2 = DetailPass::start(
            "p1",
            ["tx-done", "tx-ok", "tx-err", "tx-429", "tx-after"]
                .into_iter()
                .map(synth_buy)
                .collect(),
            &mut enriched,
            &mut retries,
            false,
            MAX_ENRICHED_IDS,
            &no_unscanned,
        );
        while let Some(id) = p2.next_id(budget2, rl2, false) {
            budget2 -= 1;
            calls2.push(id.clone());
            p2.apply(Ok(ok_detail.clone()), &linked, &names, &mut rl2);
        }
        let out2 = p2.finish(&mut enriched, &mut retries);
        assert_eq!(calls2, vec!["tx-err", "tx-429"]);
        assert!(
            !out2.rate_limited_now
                && out2.enriched_count == 2
                && out2.emitted.len() == 3
                && out2.remaining == 1
        );

        // Pass 3: finishes final retry
        let (mut budget3, mut rl3) = (DETAIL_BATCH, false);
        let mut p3 = DetailPass::start(
            "p1",
            vec![synth_buy("tx-after")],
            &mut enriched,
            &mut retries,
            false,
            MAX_ENRICHED_IDS,
            &no_unscanned,
        );
        while p3.next_id(budget3, rl3, false).is_some() {
            budget3 -= 1;
            p3.apply(Ok(ok_detail.clone()), &linked, &names, &mut rl3);
        }
        let out3 = p3.finish(&mut enriched, &mut retries);
        assert_eq!(
            (out3.enriched_count, out3.emitted.len(), out3.remaining),
            (1, 1, 0)
        );
        assert!(retries.is_empty() && enriched.iter().any(|id| id == "tx-after"));

        // Full fetch / first_sync (ignore_enriched = true) reloads already-enriched IDs
        // ohne vorher angereicherte IDs bei Budget-Ende nackt zu emittieren.
        let (mut budget4, mut rl4, mut calls4) = (1, false, Vec::new());
        let mut p4 = DetailPass::start(
            "p1",
            ["tx-done", "tx-ok"].into_iter().map(synth_buy).collect(),
            &mut enriched,
            &mut retries,
            true,
            MAX_ENRICHED_IDS,
            &no_unscanned,
        );
        while let Some(id) = p4.next_id(budget4, rl4, false) {
            budget4 -= 1;
            calls4.push(id);
            p4.apply(Ok(ok_detail.clone()), &linked, &names, &mut rl4);
        }
        let out4 = p4.finish(&mut enriched, &mut retries);
        assert_eq!(calls4, vec!["tx-done"]);
        assert_eq!(
            (out4.enriched_count, out4.emitted.len(), out4.remaining),
            (1, 1, 1)
        );
        assert_eq!(out4.emitted[0].external_id, "sc:tx-done");
        assert!(!enriched.iter().any(|id| id == "tx-ok"));
        assert_eq!(
            retries,
            vec![PendingDetail {
                portfolio_id: "p1".into(),
                id: "tx-ok".into(),
                attempts: 0,
                was_enriched: true,
            }]
        );
    }

    #[test]
    fn detail_pass_never_emits_previously_enriched_row_bare_across_retries_and_max_attempts() {
        let (names, linked, ok_detail, no_unscanned) = (
            HashMap::new(),
            HashMap::new(),
            synth_buy_detail(),
            HashSet::new(),
        );

        // 1. Vollabruf mit Budget 0: vorher angereicherte IDs werden NICHT nackt emittiert,
        //    fliegen aus enriched und stehen mit was_enriched=true im Retry.
        let mut enriched = vec!["tx-prev".to_string(), "tx-reload".to_string()];
        let mut retries = Vec::new();
        let p0 = DetailPass::start(
            "p1",
            ["tx-prev", "tx-reload"]
                .into_iter()
                .map(synth_buy)
                .collect(),
            &mut enriched,
            &mut retries,
            true,
            MAX_ENRICHED_IDS,
            &no_unscanned,
        );
        let out0 = p0.finish(&mut enriched, &mut retries);
        assert!(
            out0.emitted.is_empty(),
            "vorher angereicherte IDs dürfen nicht nackt emittiert werden"
        );
        assert_eq!(out0.remaining, 2);
        assert!(enriched.is_empty());
        assert_eq!(
            retries,
            vec![
                PendingDetail {
                    portfolio_id: "p1".into(),
                    id: "tx-prev".into(),
                    attempts: 0,
                    was_enriched: true,
                },
                PendingDetail {
                    portfolio_id: "p1".into(),
                    id: "tx-reload".into(),
                    attempts: 0,
                    was_enriched: true,
                },
            ]
        );

        // 2. Folge-Sync mit Rate-Limit auf tx-prev: kein Bare-Emit, beide bleiben im Retry.
        let mut rl = false;
        let mut p_rl = DetailPass::start(
            "p1",
            ["tx-prev", "tx-reload"]
                .into_iter()
                .map(synth_buy)
                .collect(),
            &mut enriched,
            &mut retries,
            false,
            MAX_ENRICHED_IDS,
            &no_unscanned,
        );
        assert_eq!(
            p_rl.next_id(DETAIL_BATCH, rl, false).as_deref(),
            Some("tx-prev")
        );
        p_rl.apply(Err(DetailFetchError::RateLimited), &linked, &names, &mut rl);
        assert!(p_rl.next_id(DETAIL_BATCH, rl, false).is_none());
        let out_rl = p_rl.finish(&mut enriched, &mut retries);
        assert!(out_rl.emitted.is_empty());
        assert_eq!(out_rl.remaining, 2);
        assert!(retries.iter().all(|r| r.was_enriched && r.attempts == 0));

        // 3. Gemischter Folge-Sync: tx-prev scheitert (Versuch 1, kein Bare-Emit),
        //    tx-reload gelingt → angereichert emittiert und zurück in enriched.
        let mut rl = false;
        let mut p_mix = DetailPass::start(
            "p1",
            ["tx-prev", "tx-reload"]
                .into_iter()
                .map(synth_buy)
                .collect(),
            &mut enriched,
            &mut retries,
            false,
            MAX_ENRICHED_IDS,
            &no_unscanned,
        );
        while let Some(id) = p_mix.next_id(DETAIL_BATCH, rl, false) {
            let res = match id.as_str() {
                "tx-prev" => Err(DetailFetchError::Other("HTTP 500".into())),
                "tx-reload" => Ok(ok_detail.clone()),
                _ => unreachable!("unerwartete ID {id}"),
            };
            p_mix.apply(res, &linked, &names, &mut rl);
        }
        let out_mix = p_mix.finish(&mut enriched, &mut retries);
        assert_eq!(out_mix.emitted.len(), 1);
        assert_eq!(out_mix.emitted[0].external_id, "sc:tx-reload");
        assert_eq!(out_mix.emitted[0].transaction.taxes_cents, 1_54);
        assert!(enriched.iter().any(|id| id == "tx-reload"));
        assert!(!enriched.iter().any(|id| id == "tx-prev"));
        assert_eq!(
            retries,
            vec![PendingDetail {
                portfolio_id: "p1".into(),
                id: "tx-prev".into(),
                attempts: 1,
                was_enriched: true,
            }]
        );

        // 4. tx-prev scheitert noch zweimal (bis MAX_DETAIL_ATTEMPTS = 3): kein Bare-Emit;
        //    danach aus retries entfernt und wieder in enriched geschützt.
        for expected_rem in [1usize, 0] {
            let mut rl = false;
            let mut p = DetailPass::start(
                "p1",
                vec![synth_buy("tx-prev")],
                &mut enriched,
                &mut retries,
                false,
                MAX_ENRICHED_IDS,
                &no_unscanned,
            );
            assert_eq!(
                p.next_id(DETAIL_BATCH, rl, false).as_deref(),
                Some("tx-prev")
            );
            p.apply(
                Err(DetailFetchError::Other("HTTP 500".into())),
                &linked,
                &names,
                &mut rl,
            );
            let out = p.finish(&mut enriched, &mut retries);
            assert!(
                out.emitted.is_empty(),
                "auch bei MAX_DETAIL_ATTEMPTS kein Bare-Emit"
            );
            assert_eq!(out.remaining, expected_rem);
        }
        assert!(retries.is_empty());
        assert!(enriched.iter().any(|id| id == "tx-prev"));
    }

    #[test]
    fn detail_pass_retries_cap_consecutive_errors_and_auth_propagation() {
        let (names, linked, ok_detail, no_unscanned) = (
            HashMap::new(),
            HashMap::new(),
            synth_buy_detail(),
            HashSet::new(),
        );

        // 1. After 3 failed attempts, ID is marked done (bare row emitted, no infinite retry)
        let (mut enriched, mut retries) = (Vec::new(), Vec::new());
        for expected_rem in [1usize, 1, 0] {
            let mut rl = false;
            let mut p = DetailPass::start(
                "p1",
                vec![synth_buy("tx-broken")],
                &mut enriched,
                &mut retries,
                false,
                MAX_ENRICHED_IDS,
                &no_unscanned,
            );
            assert_eq!(
                p.next_id(DETAIL_BATCH, rl, false).as_deref(),
                Some("tx-broken")
            );
            p.apply(
                Err(DetailFetchError::Other("HTTP 500".into())),
                &linked,
                &names,
                &mut rl,
            );
            let out = p.finish(&mut enriched, &mut retries);
            assert_eq!((out.emitted.len(), out.remaining), (1, expected_rem));
        }
        assert!(retries.is_empty() && enriched == vec!["tx-broken"]);

        // 2. Stops after 5 consecutive errors in one run; remaining rows emitted bare
        let (mut enriched, mut retries, mut rl, mut calls) = (Vec::new(), Vec::new(), false, 0);
        let mut p = DetailPass::start(
            "p1",
            (1..=7).map(|i| synth_buy(&format!("tx-{i}"))).collect(),
            &mut enriched,
            &mut retries,
            false,
            MAX_ENRICHED_IDS,
            &no_unscanned,
        );
        while p.next_id(DETAIL_BATCH, rl, false).is_some() {
            calls += 1;
            p.apply(
                Err(DetailFetchError::Other("HTTP 502".into())),
                &linked,
                &names,
                &mut rl,
            );
        }
        let out = p.finish(&mut enriched, &mut retries);
        assert_eq!((calls, out.emitted.len(), out.remaining), (5, 7, 7));
        assert_eq!(retries.iter().filter(|r| r.attempts == 1).count(), 5);
        assert_eq!(retries.iter().filter(|r| r.attempts == 0).count(), 2);

        // 3. Auth error stops the pass and propagates through DetailPassOutcome
        let (mut enriched, mut retries, mut rl) = (Vec::new(), Vec::new(), false);
        let mut p = DetailPass::start(
            "p1",
            vec![synth_buy("tx-a"), synth_buy("tx-b")],
            &mut enriched,
            &mut retries,
            false,
            MAX_ENRICHED_IDS,
            &no_unscanned,
        );
        assert_eq!(p.next_id(DETAIL_BATCH, rl, false).as_deref(), Some("tx-a"));
        p.apply(
            Err(DetailFetchError::Auth(CoreError::Authentication {
                message: "expired".into(),
            })),
            &linked,
            &names,
            &mut rl,
        );
        assert!(p.next_id(DETAIL_BATCH, rl, false).is_none());
        let out = p.finish(&mut enriched, &mut retries);
        assert!(matches!(
            out.auth_error,
            Some(CoreError::Authentication { .. })
        ));

        // 4. Cap reached: never evicts existing enriched IDs, holds back new details and emits bare
        let mut enriched = vec!["tx-1".to_string()];
        let (mut retries, mut rl, mut calls) = (Vec::new(), false, Vec::new());
        let mut p = DetailPass::start(
            "p1",
            ["tx-1", "tx-2", "tx-3"]
                .into_iter()
                .map(synth_buy)
                .collect(),
            &mut enriched,
            &mut retries,
            false,
            2,
            &no_unscanned,
        );
        while let Some(id) = p.next_id(DETAIL_BATCH, rl, false) {
            calls.push(id);
            p.apply(Ok(ok_detail.clone()), &linked, &names, &mut rl);
        }
        let out = p.finish(&mut enriched, &mut retries);
        assert_eq!(calls, vec!["tx-2"]);
        assert_eq!(enriched, vec!["tx-1", "tx-2"]);
        assert_eq!(
            (out.enriched_count, out.emitted.len(), out.remaining),
            (1, 2, 0)
        );
        assert!(retries.is_empty());
    }

    #[test]
    fn returning_portfolio_does_not_overwrite_enriched_trades_with_summaries() {
        let mut enriched = Vec::new();
        let mut retries = vec![PendingDetail {
            portfolio_id: "returning".into(),
            id: "tx-protected".into(),
            attempts: 0,
            was_enriched: true,
        }];
        // A partial portfolio list temporarily omits the portfolio with an
        // already enriched trade awaiting a reload.
        prune_detail_retries(&mut retries, &["other".into()]);

        let mut pass = DetailPass::start(
            "returning",
            vec![synth_buy("tx-protected")],
            &mut enriched,
            &mut retries,
            false,
            MAX_ENRICHED_IDS,
            &HashSet::new(),
        );
        assert!(pass.next_id(0, false, false).is_none());
        let outcome = pass.finish(&mut enriched, &mut retries);
        assert!(
            outcome.emitted.is_empty(),
            "a bare summary would overwrite the enriched trade"
        );
        assert_eq!(outcome.remaining, 1);
        assert!(retries[0].was_enriched);
    }

    #[test]
    fn session_detail_state_roundtrip_defaults_pruning_and_rate_limit_detection() {
        // Roundtrip with populated detail state
        let session = Session {
            enriched_detail_ids: vec!["tx-1".into(), "tx-2".into()],
            detail_retry: vec![PendingDetail {
                portfolio_id: "p1".into(),
                id: "tx-3".into(),
                attempts: 2,
                was_enriched: true,
            }],
            ..Session::default()
        };
        let encoded = serde_json::to_value(&session).unwrap();
        let decoded: Session = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded.enriched_detail_ids, vec!["tx-1", "tx-2"]);
        assert_eq!(decoded.detail_retry, session.detail_retry);

        // Missing fields / legacy extra fields deserialize via #[serde(default)]
        let legacy: PendingDetail = serde_json::from_value(json!({
            "portfolio_id": "p1",
            "id": "tx-old",
            "booking_date": "2026-11-01",
            "value_cents": 100
        }))
        .unwrap();
        assert_eq!(
            legacy,
            PendingDetail {
                portfolio_id: "p1".into(),
                id: "tx-old".into(),
                attempts: 0,
                was_enriched: false,
            }
        );

        // Disappeared portfolios and empty IDs are pruned; empty portfolio list skips pruning
        let mut retries = vec![
            PendingDetail {
                portfolio_id: "p1".into(),
                id: "tx-1".into(),
                attempts: 1,
                was_enriched: false,
            },
            PendingDetail {
                portfolio_id: "gone".into(),
                id: "tx-2".into(),
                attempts: 0,
                was_enriched: false,
            },
            PendingDetail {
                portfolio_id: "p1".into(),
                id: String::new(),
                attempts: 0,
                was_enriched: false,
            },
        ];
        let before_empty = retries.clone();
        prune_detail_retries(&mut retries, &[]);
        assert_eq!(retries, before_empty);
        prune_detail_retries(&mut retries, &["p1".to_string()]);
        assert_eq!(retries.len(), 1);
        assert_eq!(retries[0].id, "tx-1");

        // Rate-limit detection: marker code (not translated text) + extensions.code + message
        assert!(is_rate_limited(&rate_limit_error()));
        assert!(is_rate_limited(&CoreError::Bank {
            code: RATE_LIMIT_CODE.into(),
            message: "any language".into(),
        }));
        assert!(!is_rate_limited(&CoreError::Bank {
            code: "500".into(),
            message: "server error".into(),
        }));
        assert!(is_graphql_rate_limited(&[json!({
            "message": "blocked",
            "extensions": { "code": "RATE_LIMITED" }
        })]));
        assert!(is_graphql_rate_limited(&[json!({
            "message": "blocked",
            "extensions": { "code": "TOO_MANY_REQUESTS" }
        })]));
        assert!(is_graphql_rate_limited(&[json!({
            "message": "Rate limit exceeded"
        })]));
        assert!(!is_graphql_rate_limited(&[json!({
            "message": "internal error",
            "extensions": { "code": "INTERNAL_SERVER_ERROR" }
        })]));
    }

    #[test]
    fn classify_detail_error_maps_401_auth_rate_limit_and_other() {
        assert!(matches!(
            classify_detail_error(CoreError::Bank {
                code: "401".into(),
                message: "BrokerTransactionDetails: HTTP 401".into(),
            }),
            DetailFetchError::UnauthorizedRetry
        ));
        assert!(matches!(
            classify_detail_error(CoreError::Authentication {
                message: "expired".into(),
            }),
            DetailFetchError::Auth(CoreError::Authentication { .. })
        ));
        assert!(matches!(
            classify_detail_error(rate_limit_error()),
            DetailFetchError::RateLimited
        ));
        assert!(matches!(
            classify_detail_error(CoreError::Bank {
                code: "403".into(),
                message: "BrokerTransactionDetails: HTTP 403".into(),
            }),
            DetailFetchError::Other(_)
        ));
        assert!(matches!(
            classify_detail_error(CoreError::Bank {
                code: "500".into(),
                message: "boom".into(),
            }),
            DetailFetchError::Other(_)
        ));
    }

    #[test]
    fn detail_pass_stops_on_401_after_refresh_without_dropping_data_or_attempts() {
        let (names, linked, no_unscanned) = (HashMap::new(), HashMap::new(), HashSet::new());
        let (mut enriched, mut retries) = (Vec::new(), Vec::new());
        let mut detail_run = DetailRun::default();
        let mut out = FetchResult::default();

        let mut pass = DetailPass::start(
            "p1",
            vec![synth_buy("tx-a"), synth_buy("tx-b")],
            &mut enriched,
            &mut retries,
            false,
            MAX_ENRICHED_IDS,
            &no_unscanned,
        );
        assert_eq!(
            pass.next_id(DETAIL_BATCH, detail_run.halted, false)
                .as_deref(),
            Some("tx-a")
        );
        let err = classify_detail_error(CoreError::Bank {
            code: "401".into(),
            message: "BrokerTransactionDetails: HTTP 401".into(),
        });
        pass.apply(Err(err), &linked, &names, &mut detail_run.halted);
        assert!(
            pass.next_id(DETAIL_BATCH, detail_run.halted, false)
                .is_none()
        );

        let outcome = pass.finish(&mut enriched, &mut retries);
        assert!(outcome.auth_error.is_none());
        assert!(outcome.unauthorized_retry_now && !outcome.rate_limited_now);
        assert_eq!(outcome.error_count, 0);
        assert!(detail_run.halted);

        detail_run
            .absorb(outcome, &mut out)
            .expect("HTTP 401 nach Refresh darf keinen Fetch-Abbruch auslösen");
        detail_run.finish(&mut out);

        assert_eq!(
            retries
                .iter()
                .map(|p| (p.id.as_str(), p.attempts))
                .collect::<Vec<_>>(),
            vec![("tx-a", 0), ("tx-b", 0)]
        );
        assert_eq!(
            out.security_transactions
                .iter()
                .map(|r| r.external_id.as_str())
                .collect::<Vec<_>>(),
            vec!["sc:tx-a", "sc:tx-b"]
        );
        assert!(out.history_incomplete && out.history_remaining == 2);
        assert_eq!(out.warnings.len(), 1);
        assert!(out.warnings[0].contains("Anmeldung vorübergehend abgelehnt"));
    }

    #[test]
    fn two_portfolio_detail_pass_preserves_second_portfolio_base_data_and_retries_on_rate_limit() {
        let make_item = |id: &str| {
            json!({
                "id": id,
                "status": "SETTLED",
                "isCancellation": false,
                "lastEventDateTime": "2026-11-10T12:00:00Z",
                "type": "SECURITY_TRANSACTION",
                "currency": "EUR",
                "isin": "IE00BK5BQT80",
                "securityTransactionType": "BUY",
                "quantity": "3.8356",
                "amount": "385.10",
                "side": "BUY"
            })
        };
        let mut out = FetchResult::default();
        let names = HashMap::new();

        // Pass 1: Basisdaten beider Portfolios einsammeln, bevor Details abgerufen werden.
        let mut inputs = Vec::new();
        for (pid, ids) in [
            ("p1", ["tx-p1-1", "tx-p1-2"]),
            ("p2", ["tx-p2-1", "tx-p2-2"]),
        ] {
            let cash_ref = format!("sc:cash:{pid}");
            let depot_ref = format!("sc:depot:{pid}");
            let items: Vec<Value> = ids.into_iter().map(make_item).collect();
            let (mut linked_index, mut sec_candidates, mut pending) =
                (HashMap::new(), Vec::new(), HashSet::new());
            process_broker_page(
                &cash_ref,
                &depot_ref,
                &items,
                "2026-11-01",
                &names,
                &mut linked_index,
                &mut sec_candidates,
                &mut pending,
                &mut out,
            );
            inputs.push(PortfolioDetailInput {
                pid: pid.to_string(),
                sec_candidates,
                linked_index,
                names: names.clone(),
                unscanned_pending: HashSet::new(),
            });
        }

        // Pass 2: Rate-Limit gleich beim ersten Detail-Aufruf in p1.
        let (mut enriched, mut retries) = (Vec::new(), Vec::new());
        let mut budget = DETAIL_BATCH;
        let mut detail_run = DetailRun::default();
        let mut detail_calls = Vec::new();
        for input in inputs {
            let mut pass = DetailPass::start(
                &input.pid,
                input.sec_candidates,
                &mut enriched,
                &mut retries,
                false,
                MAX_ENRICHED_IDS,
                &input.unscanned_pending,
            );
            while let Some(tx_id) = pass.next_id(budget, detail_run.halted, false) {
                budget -= 1;
                detail_calls.push((input.pid.clone(), tx_id));
                pass.apply(
                    Err(DetailFetchError::RateLimited),
                    &input.linked_index,
                    &input.names,
                    &mut detail_run.halted,
                );
            }
            let outcome = pass.finish(&mut enriched, &mut retries);
            detail_run.absorb(outcome, &mut out).unwrap();
        }
        detail_run.finish(&mut out);

        assert_eq!(detail_calls, vec![("p1".into(), "tx-p1-1".into())]);
        // Beide Portfolios behalten ihre Basis-Barbuchungen und nackten Wertpapierzeilen.
        assert_eq!(
            out.transactions
                .iter()
                .map(|t| (t.account_ref.as_str(), t.external_id.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("sc:cash:p1", "sc:tx-p1-1"),
                ("sc:cash:p1", "sc:tx-p1-2"),
                ("sc:cash:p2", "sc:tx-p2-1"),
                ("sc:cash:p2", "sc:tx-p2-2"),
            ]
        );
        assert_eq!(
            out.security_transactions
                .iter()
                .map(|r| (r.account_ref.as_str(), r.external_id.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("sc:depot:p1", "sc:tx-p1-1"),
                ("sc:depot:p1", "sc:tx-p1-2"),
                ("sc:depot:p2", "sc:tx-p2-1"),
                ("sc:depot:p2", "sc:tx-p2-2"),
            ]
        );
        assert_eq!(
            retries
                .iter()
                .map(|p| (p.portfolio_id.as_str(), p.id.as_str(), p.attempts))
                .collect::<Vec<_>>(),
            vec![
                ("p1", "tx-p1-1", 0),
                ("p1", "tx-p1-2", 0),
                ("p2", "tx-p2-1", 0),
                ("p2", "tx-p2-2", 0),
            ]
        );
        assert!(out.history_incomplete && (out.history_remaining, out.history_total) == (4, 4));
        assert_eq!(out.warnings.len(), 1);
        assert!(out.warnings[0].contains("Ratenlimit"));
    }

    #[test]
    fn reconcile_trade_amounts_requires_unique_match_in_tolerance_pass() {
        use SecurityDirection as D;
        // Exakt-Pass inkl. Sell mit nur Fee (Steuer separat gebucht) bleibt unverändert.
        assert_eq!(
            reconcile_trade_amounts(D::Sell, 1000_00, 99, 25_00, 999_01),
            Some((99, 0))
        );
        // Eindeutiger 1-Cent-Toleranz-Treffer wird akzeptiert.
        assert_eq!(
            reconcile_trade_amounts(D::Buy, 100_00, 1_00, 1_50, 102_51),
            Some((1_00, 1_50))
        );
        // Mehrdeutige Toleranz-Treffer: (100, 2) -> 101_02 und (100, 0) -> 101_00 liegen beide ±1 Cent.
        assert_eq!(
            reconcile_trade_amounts(D::Buy, 100_00, 1_00, 2, 101_01),
            None
        );
        // Mehrdeutige Toleranz-Treffer zwischen (100, 0) -> 101_00 und (0, 102) -> 101_02.
        assert_eq!(
            reconcile_trade_amounts(D::Buy, 100_00, 1_00, 1_02, 101_01),
            None
        );
    }

    #[test]
    fn rejected_detail_payload_routes_to_failure_and_emits_detail_warning() {
        let (names, linked, no_unscanned) = (HashMap::new(), HashMap::new(), HashSet::new());
        let mut tx = synth_buy("tx-open").1;
        assert_eq!(
            enrich_security_transaction(
                &mut tx,
                &json!({ "status": "PENDING", "averagePrice": "99.00" }),
                &linked,
                &names,
            ),
            EnrichOutcome::Rejected
        );
        assert_eq!(
            enrich_security_transaction(
                &mut tx,
                &json!({ "status": "SETTLED", "isCancellation": true }),
                &linked,
                &names,
            ),
            EnrichOutcome::Rejected
        );
        assert_eq!(
            enrich_security_transaction(&mut tx, &Value::Null, &linked, &names),
            EnrichOutcome::Rejected
        );

        // Abgelehntes Payload bei was_enriched=true: kein Bare-Emit, kein enriched-Marker, Retry + Fehlerzähler.
        let mut enriched = vec!["tx-prev".to_string()];
        let mut retries = Vec::new();
        let mut rl = false;
        let mut pass = DetailPass::start(
            "p1",
            vec![synth_buy("tx-prev")],
            &mut enriched,
            &mut retries,
            true,
            MAX_ENRICHED_IDS,
            &no_unscanned,
        );
        assert_eq!(
            pass.next_id(DETAIL_BATCH, rl, false).as_deref(),
            Some("tx-prev")
        );
        pass.apply(Ok(json!({ "status": "PENDING" })), &linked, &names, &mut rl);
        let outcome = pass.finish(&mut enriched, &mut retries);
        assert!(outcome.emitted.is_empty());
        assert!(enriched.is_empty());
        assert_eq!(
            (
                outcome.enriched_count,
                outcome.error_count,
                outcome.remaining
            ),
            (0, 1, 1)
        );
        assert_eq!(retries[0].attempts, 1);
        assert!(retries[0].was_enriched);

        let mut fetch_out = FetchResult::default();
        push_detail_errors_warning(&mut fetch_out, 0);
        assert!(fetch_out.warnings.is_empty());
        push_detail_errors_warning(&mut fetch_out, outcome.error_count);
        assert_eq!(fetch_out.warnings.len(), 1);
        assert!(
            fetch_out.warnings[0].contains('1')
                && fetch_out.warnings[0].contains("Transaktionsdetail")
        );

        // 6 abgelehnte Payloads in Folge (über MAX_CONSECUTIVE_DETAIL_ERRORS = 5) stoppen den
        // Pass nicht, sodass eine nachfolgende gültige Buchung trotzdem angereichert wird.
        let (mut enriched, mut retries, mut rl, mut calls) =
            (Vec::new(), Vec::new(), false, Vec::new());
        let ok_detail = synth_buy_detail();
        let mut candidates: Vec<_> = (1..=6).map(|i| synth_buy(&format!("tx-rej-{i}"))).collect();
        candidates.push(synth_buy("tx-valid"));
        let mut pass = DetailPass::start(
            "p1",
            candidates,
            &mut enriched,
            &mut retries,
            false,
            MAX_ENRICHED_IDS,
            &no_unscanned,
        );
        while let Some(id) = pass.next_id(DETAIL_BATCH, rl, false) {
            calls.push(id.clone());
            let payload = if id == "tx-valid" {
                ok_detail.clone()
            } else {
                json!({ "status": "SETTLED", "isCancellation": true })
            };
            pass.apply(Ok(payload), &linked, &names, &mut rl);
        }
        let outcome = pass.finish(&mut enriched, &mut retries);
        assert_eq!(calls.len(), 7);
        assert_eq!(
            (
                outcome.enriched_count,
                outcome.error_count,
                outcome.remaining
            ),
            (1, 6, 6)
        );
        assert!(enriched == vec!["tx-valid"]);
        assert!(retries.iter().all(|r| r.attempts == 1));
    }

    #[test]
    fn detail_pass_cap_full_preserves_was_enriched_and_unscanned_page_limit_protection() {
        let (names, linked, ok_detail) = (HashMap::new(), HashMap::new(), synth_buy_detail());

        // 1. Volles Cap (max_enriched = 2): Reload bereits angereicherter IDs behält reservierte
        //    Slots und Retries, während neue IDs nackt emittiert werden ohne Slots zu stehlen.
        let mut enriched = vec!["tx-1".to_string(), "tx-2".to_string()];
        let mut retries = Vec::new();
        let no_unscanned = HashSet::new();
        let (mut budget, mut rl, mut calls) = (1, false, Vec::new());
        let mut pass = DetailPass::start(
            "p1",
            ["tx-1", "tx-2", "tx-new"]
                .into_iter()
                .map(synth_buy)
                .collect(),
            &mut enriched,
            &mut retries,
            true,
            2,
            &no_unscanned,
        );
        while let Some(id) = pass.next_id(budget, rl, false) {
            budget -= 1;
            calls.push(id);
            pass.apply(Ok(ok_detail.clone()), &linked, &names, &mut rl);
        }
        let out = pass.finish(&mut enriched, &mut retries);
        assert_eq!(calls, vec!["tx-1"]);
        assert_eq!(enriched, vec!["tx-1"]);
        assert_eq!(
            out.emitted
                .iter()
                .map(|r| r.external_id.as_str())
                .collect::<Vec<_>>(),
            vec!["sc:tx-1", "sc:tx-new"]
        );
        assert_eq!(
            retries,
            vec![PendingDetail {
                portfolio_id: "p1".into(),
                id: "tx-2".into(),
                attempts: 0,
                was_enriched: true,
            }]
        );

        // 2. Am Page-Limit nicht mehr gescannte was_enriched-Retries behalten Schutz in enriched,
        //    gescannte+abgelehnte (nicht in unscanned) und nicht-geschützte Retries werden verworfen.
        let mut retries = vec![
            PendingDetail {
                portfolio_id: "p1".into(),
                id: "tx-deep-protected".into(),
                attempts: 0,
                was_enriched: true,
            },
            PendingDetail {
                portfolio_id: "p1".into(),
                id: "tx-scanned-rejected".into(),
                attempts: 0,
                was_enriched: true,
            },
            PendingDetail {
                portfolio_id: "p1".into(),
                id: "tx-deep-new".into(),
                attempts: 0,
                was_enriched: false,
            },
        ];
        let unscanned: HashSet<String> = ["tx-deep-protected".into(), "tx-deep-new".into()].into();
        let pass = DetailPass::start(
            "p1",
            Vec::new(),
            &mut enriched,
            &mut retries,
            false,
            1, // selbst bei vollem Cap darf der Schutz nicht verworfen werden
            &unscanned,
        );
        let out = pass.finish(&mut enriched, &mut retries);
        assert_eq!(out.remaining, 0);
        assert!(retries.is_empty());
        assert!(enriched.iter().any(|id| id == "tx-deep-protected"));
        assert!(!enriched.iter().any(|id| id == "tx-scanned-rejected"));
        assert!(!enriched.iter().any(|id| id == "tx-deep-new"));

        // 3. Abbruch (cancelled = true) stoppt DetailPass ohne Rate-Limit-Flag zu setzen.
        let rl = false;
        let mut pass = DetailPass::start(
            "p1",
            vec![synth_buy("tx-cancel")],
            &mut enriched,
            &mut retries,
            false,
            MAX_ENRICHED_IDS,
            &no_unscanned,
        );
        assert!(pass.next_id(DETAIL_BATCH, rl, true).is_none());
        let out = pass.finish(&mut enriched, &mut retries);
        assert!(!out.rate_limited_now && !rl);
        assert_eq!(out.remaining, 1);
    }

    #[test]
    fn maps_and_enriches_eltif_transaction_with_eltif_quantity() {
        let item = json!({
            "__typename": "BrokerEltifTransactionSummary",
            "id": "tx-eltif-1",
            "currency": "EUR",
            "type": "SECURITY_TRANSACTION",
            "securityTransactionType": "BUY",
            "status": "SETTLED",
            "isCancellation": false,
            "lastEventDateTime": "2026-11-12T09:00:00Z",
            "description": "Synthetic ELTIF",
            "isin": "LU0000000001",
            "eltifQuantity": "4.0",
            "amount": "-198.00",
            "side": "BUY"
        });
        let mut tx = map_security_transaction("sc:depot:p1", &item, &HashMap::new())
            .expect("ELTIF mit eltifQuantity muss gemappt werden");
        assert_eq!(tx.transaction.direction, SecurityDirection::Buy);
        assert!((tx.transaction.quantity - 4.0).abs() < 1e-9);
        assert_eq!(
            (tx.transaction.value_cents, tx.transaction.price_cents),
            (198_00, 49_50)
        );
        let cash = map_transaction("sc:cash:p1", &item, &HashMap::new())
            .expect("ELTIF-Cash-Buchung muss gemappt werden");
        assert_eq!(cash.booking_text, "Wertpapierkauf");
        assert!(cash.purpose.contains("LU0000000001 × 4"));

        // 4 × 49,50 = 198,00 (konsistente Fixture).
        let detail = json!({
            "__typename": "BrokerEltifTransaction",
            "currency": "EUR",
            "status": "SETTLED",
            "executionPrice": "49.50",
            "marketValuation": "198.00"
        });
        assert_eq!(
            enrich_security_transaction(&mut tx, &detail, &HashMap::new(), &HashMap::new()),
            EnrichOutcome::Accepted
        );
        assert_eq!(
            (tx.transaction.price_cents, tx.transaction.value_cents),
            (49_50, 198_00)
        );

        // executionPrice wird auch übernommen, wenn Cash-Betrag von marketValuation abweicht.
        let mut item_with_fee = item.clone();
        item_with_fee["amount"] = json!("-200.00");
        let mut tx_fee = map_security_transaction("sc:depot:p1", &item_with_fee, &HashMap::new())
            .expect("ELTIF-Summary mit abweichendem Cash-Betrag");
        assert_eq!(
            (
                tx_fee.transaction.value_cents,
                tx_fee.transaction.price_cents
            ),
            (200_00, 50_00)
        );
        assert_eq!(
            enrich_security_transaction(&mut tx_fee, &detail, &HashMap::new(), &HashMap::new()),
            EnrichOutcome::Accepted
        );
        assert_eq!(
            (
                tx_fee.transaction.price_cents,
                tx_fee.transaction.value_cents
            ),
            (49_50, 200_00)
        );

        // Vorrang: quantity schlägt eltifQuantity in beiden Mappern.
        let mut both = item.clone();
        both["quantity"] = json!("5.0");
        both["amount"] = json!("-250.00");
        let tx_both = map_security_transaction("sc:depot:p1", &both, &HashMap::new())
            .expect("Summary mit quantity und eltifQuantity");
        assert!((tx_both.transaction.quantity - 5.0).abs() < 1e-9);
        assert_eq!(tx_both.transaction.price_cents, 50_00);
        let cash_both = map_transaction("sc:cash:p1", &both, &HashMap::new())
            .expect("Cash-Buchung mit quantity und eltifQuantity");
        assert!(cash_both.purpose.contains("LU0000000001 × 5"));
    }
}
