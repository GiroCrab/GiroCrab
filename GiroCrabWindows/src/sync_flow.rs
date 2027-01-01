//! Bank sync flow of the Windows app, independent of Slint so it can be unit-tested.
//!
//! `sync_connection` asks for the PIN (FinTS, comdirect, Trade Republic) only when the connector
//! needs one, hands it to the core and keeps no copy; `drive` then runs the multi-step TAN
//! dialog (code, photoTAN, decoupled push, PSD2 redirect) against a `Stepper`.
//! PIN and TAN live only in memory (`Zeroizing`), are never logged and never written to disk.

use std::time::{Duration, Instant};

use girocrab_core::connectors::SyncSummary;
use girocrab_core::{Challenge, ChallengeKind, ConnectorKind, CoreError, SyncStep};
use zeroize::Zeroizing;

/// Upper bound for one bank dialog (push approval, TAN entry).
/// For the login only. During the fetch the core or the bank ends an open approval, as on the
/// other platforms: a limit here would throw away what is fetched already (#3718).
const DIALOG_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const TIMEOUT: &str = "Zeitüberschreitung: Der Abruf wurde abgebrochen.";

/// What the app has to ask the user before a connector can sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    /// PIN / password first, then the bank's TAN challenges.
    Secret,
    /// No secret up front (PSD2 aggregation): the bank page in the browser authorises.
    Browser,
    /// No online access: the user picks an export file that the core imports (Finpension, #975).
    FileImport,
    /// API username, password and signature (classic PayPal NVP API, #945). They live in the
    /// vault's settings, which the core reads itself; `ensure_api_signature` asks when one is missing.
    ApiSignature,
    /// Needs an API key or similar that the Windows app cannot collect yet.
    Unsupported,
}

pub fn auth_for(kind: ConnectorKind) -> Auth {
    match kind {
        ConnectorKind::VolksbankKasselGoettingen
        | ConnectorKind::FinTsGeneric
        | ConnectorKind::Direkt1822
        | ConnectorKind::Comdirect
        | ConnectorKind::TradeRepublic => Auth::Secret,
        ConnectorKind::AmericanExpress
        | ConnectorKind::AmazonVisa
        | ConnectorKind::EnableBanking => Auth::Browser,
        ConnectorKind::Finpension => Auth::FileImport,
        ConnectorKind::PayPal => Auth::ApiSignature,
        _ => Auth::Unsupported,
    }
}

/// The user interface as the flow sees it. `None` / `false` = the user cancelled.
pub trait Ui {
    fn ask_secret(&self, bank: &str) -> Option<Zeroizing<String>>;
    /// TAN / code (also photoTAN, with `challenge.image`, and the PSD2 redirect result).
    fn ask_code(&self, challenge: &Challenge) -> Option<Zeroizing<String>>;
    /// Shows the push approval prompt and waits `interval`; `false` = cancelled.
    fn wait_push(&self, challenge: &Challenge, interval: Duration, retrying: bool) -> bool;
    fn open_url(&self, url: &str) -> Result<(), String>;
    /// The user cancelled or locked the vault while a bank step ran: nothing more is asked or
    /// sent. Only the sync sets this (`stop::Stop`), payments never do.
    fn stopped(&self) -> bool {
        false
    }
    /// The three PayPal API signature fields, entered masked. Only the PayPal sync asks; the
    /// default (= cancelled) serves front ends that never do, e.g. the transfer flow.
    fn ask_api_signature(&self, _bank: &str) -> Option<ApiSignature> {
        None
    }
}

/// Setting keys of the PayPal API signature, as the core catalog (`KNOWN_SETTINGS`) lists them.
pub const API_SIGNATURE_KEYS: [&str; 3] = [
    "paypal.api_username",
    "paypal.api_password",
    "paypal.api_signature",
];
const API_SIGNATURE_LABELS: [&str; 3] = ["API-Benutzername", "API-Passwort", "Signatur"];
const PAYPAL_REST_KEYS: [&str; 2] = ["paypal.client_id", "paypal.client_secret"];

/// Settings key of `key` in a login's own PayPal set (`girocrab_core::vault::paypal_logins`, #1846).
fn own_key(key: &str, connection_id: i64) -> String {
    format!("{key}.conn.{connection_id}")
}

/// Signature first: a copy cut short (and not rolled back) then leaves either part of the signature,
/// which the sync check asks to complete, or the whole signature, which wins over a REST app. It
/// never leaves a REST app alone that would silently replace the signature.
fn paypal_keys() -> impl Iterator<Item = &'static str> + Clone {
    API_SIGNATURE_KEYS.into_iter().chain(PAYPAL_REST_KEYS)
}

/// The login's own PayPal keys that hold a value, by their global names.
fn own_keys(stored: &[String], connection_id: i64) -> Vec<String> {
    paypal_keys()
        .filter(|k| stored.contains(&own_key(k, connection_id)))
        .map(str::to_string)
        .collect()
}

/// The PayPal keys a login fetches with, by their global names: its own set once it holds a
/// value (it then replaces the whole default set, like the core's sync does), else the default.
fn effective_keys(stored: &[String], connection_id: i64) -> Vec<String> {
    let own = own_keys(stored, connection_id);
    if !own.is_empty() {
        return own;
    }
    paypal_keys()
        .filter(|k| stored.iter().any(|s| s == k))
        .map(str::to_string)
        .collect()
}

/// The PayPal keys that hold a value: the default set and the own sets of `logins`, by their stored
/// names. Read key by key: the settings list holds only the default keys.
fn stored_keys<T: SignatureStore + ?Sized>(
    store: &T,
    logins: &[i64],
) -> Result<Vec<String>, String> {
    let names = paypal_keys().map(str::to_string).chain(
        logins
            .iter()
            .flat_map(|&id| paypal_keys().map(move |k| own_key(k, id))),
    );
    let mut out = Vec::new();
    for name in names {
        if !store.value(&name)?.trim().is_empty() {
            out.push(name);
        }
    }
    Ok(out)
}

/// Before another PayPal login is added: every login that already fetched with the default set gets
/// that set as its own, so the new login's credentials can never change what it fetches (#1846).
/// `fetched`: the PayPal logins that synced before (a login never synced is asked for its own set).
pub fn keep_paypal_sets_of<T: SignatureStore + ?Sized>(
    fetched: &[i64],
    store: &T,
) -> Result<(), String> {
    let stored = stored_keys(store, fetched)?;
    for &id in fetched {
        if !own_keys(&stored, id).is_empty() {
            continue;
        }
        let mut copied: Vec<String> = Vec::new();
        for key in paypal_keys().filter(|k| stored.iter().any(|s| s == k)) {
            let target = own_key(key, id);
            let done = store
                .value(key)
                .and_then(|value| store.store(&target, value.trim()));
            if let Err(e) = done {
                // no partial own set: it would replace the whole default set on the next sync
                for key in &copied {
                    let _ = store.store(key, "");
                }
                return Err(e);
            }
            copied.push(target);
        }
    }
    Ok(())
}

/// PayPal API credentials. No `Debug`: the values must never reach a log or an error text.
pub struct ApiSignature {
    pub username: Zeroizing<String>,
    pub password: Zeroizing<String>,
    pub signature: Zeroizing<String>,
}

impl ApiSignature {
    fn values(&self) -> [&Zeroizing<String>; 3] {
        [&self.username, &self.password, &self.signature]
    }

    /// Rejects an empty field. The message names the field, never a value.
    pub fn validate(&self) -> Result<(), String> {
        for (value, label) in self.values().into_iter().zip(API_SIGNATURE_LABELS) {
            if value.trim().is_empty() {
                return Err(format!("PayPal: Bitte das Feld „{label}“ ausfüllen."));
            }
        }
        Ok(())
    }
}

/// Where the API signature is kept (production: the vault's encrypted settings).
pub trait SignatureStore {
    /// Stores a value; an empty one removes the setting.
    fn store(&self, key: &str, value: &str) -> Result<(), String>;
    /// The stored value ("" when unset).
    fn value(&self, key: &str) -> Result<Zeroizing<String>, String>;
}

/// Like the Mac app's `missingSettings`: once one signature field is set, all three are needed;
/// with none set, a complete REST app (client ID + secret) syncs without a prompt.
pub fn needs_api_signature(stored: &[String]) -> bool {
    let has = |key: &str| stored.iter().any(|s| s == key);
    let set = API_SIGNATURE_KEYS.into_iter().filter(|k| has(k)).count();
    set < API_SIGNATURE_KEYS.len() && (set > 0 || !PAYPAL_REST_KEYS.into_iter().all(has))
}

/// Makes sure the login's API signature is stored before a PayPal sync: asks once when a field
/// is missing, rejects empty fields (an empty value would delete the stored one), then saves all
/// three as the login's own set, so a second PayPal login never overwrites the first (#1846).
/// `other_logins`: more PayPal logins exist, so the default set may be another login's and a login
/// without its own set is asked for its own.
pub fn ensure_api_signature<U: Ui, T: SignatureStore + ?Sized>(
    bank: &str,
    connection_id: i64,
    other_logins: bool,
    ui: &U,
    store: &T,
) -> Result<(), String> {
    let stored = stored_keys(store, &[connection_id])?;
    let shared_default = other_logins && own_keys(&stored, connection_id).is_empty();
    if !shared_default && !needs_api_signature(&effective_keys(&stored, connection_id)) {
        return Ok(());
    }
    let sig = ui
        .ask_api_signature(bank)
        .ok_or_else(|| CANCELLED.to_string())?;
    sig.validate()?;
    // locked after the last field: store nothing. Once the first field is written the other two
    // follow, a mix of old and new values would pass as complete and never be asked for again
    if ui.stopped() {
        return Err(CANCELLED.to_string());
    }
    for (key, value) in API_SIGNATURE_KEYS.into_iter().zip(sig.values()) {
        store.store(&own_key(key, connection_id), value.trim())?;
    }
    Ok(())
}

/// The running bank session (`SyncSession` in production, a fake in tests).
pub trait Stepper {
    fn start(&self) -> Result<SyncStep, CoreError>;
    fn submit_code(&self, code: String) -> Result<SyncStep, CoreError>;
    fn poll(&self) -> Result<SyncStep, CoreError>;
    fn is_fetching(&self) -> bool;
    fn cancel(&self);
}

pub const CANCELLED: &str = "Abruf abgebrochen.";

/// Shown instead of a core message that might quote the file.
pub const INVALID_EXPORT: &str = "Die Datei ist kein gültiger Finpension-Export (CSV oder JSON).";

/// Second sentence after "<Bank> hinzugefügt.": file-import banks are fed with an export file.
pub fn added_hint(file_import: bool) -> &'static str {
    if file_import {
        "Mit „Jetzt abrufen“ wählen Sie die Exportdatei (CSV oder JSON) und importieren sie."
    } else {
        "Mit „Jetzt abrufen“ starten Sie den ersten Abruf."
    }
}

/// Reads an export file. The message never names the path or quotes the content.
pub fn read_export(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("Die Datei konnte nicht gelesen werden: {e}"))?;
    if bytes.is_empty() {
        return Err("Die Datei ist leer.".into());
    }
    Ok(bytes)
}

/// Core import error → user text. Keeps only the last `:`-separated part of the first line (the
/// reason after the core's category prefixes, e.g. "Ungültige Eingabe: Finpension: …") and drops it
/// entirely if it looks like file content (quotes, separators, JSON, no letters at all, e.g. a bare
/// number) or is overlong.
pub fn import_error_text(core: &str) -> String {
    let head = core
        .lines()
        .next()
        .unwrap_or_default()
        .rsplit(':')
        .next()
        .unwrap_or_default()
        .trim();
    if head.is_empty()
        || head.chars().count() > 120
        || head.contains(['"', '\'', ';', '{', '['])
        || !head.chars().any(char::is_alphabetic)
        || head.split_whitespace().any(looks_like_isin)
    {
        return INVALID_EXPORT.into();
    }
    format!("Finpension-Import: {head}")
}

/// Fallback guard: a word shaped like an ISIN (2 letters, 9 letters/digits, 1 check digit) is file
/// content and never shown, whatever message the core builds.
fn looks_like_isin(word: &str) -> bool {
    let w = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    let b = w.as_bytes();
    b.len() == 12
        && b[..2].iter().all(u8::is_ascii_uppercase)
        && b[2..11]
            .iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && b[11].is_ascii_digit()
}

/// Asks for the secret if needed, opens the session with it and drives it to the end.
/// A run that stops before the bank dialog (cancelled or empty PIN, file import, unsupported
/// connector, failed session start) still gets its `sync#N` start and final line (#2070).
pub fn sync_connection<S: Stepper, U: Ui>(
    kind: ConnectorKind,
    bank: &str,
    ui: &U,
    begin: impl FnOnce(String) -> Result<S, String>,
) -> Result<SyncSummary, String> {
    let attempt = crate::log_trace::Attempt::start("sync");
    attempt.info("step=sync-start");
    let session = open_session(kind, bank, ui, begin);
    let (result, cause) = match session {
        Ok(ref session) => {
            let mut result = run_steps(session, ui, &attempt, Instant::now);
            // the dropped step ends with a core error: end the dialog, say what happened
            if result.is_err() && ui.stopped() {
                session.cancel();
                result = Err(CANCELLED.into());
            }
            (result, None)
        }
        // Setup errors can include the bank name; keep their full text for the caller.
        Err(e) => (Err(e), Some("setup")),
    };
    finish(&attempt, result, cause)
}

/// Asks for the secret if the connector needs one and opens the session with it.
fn open_session<S, U: Ui>(
    kind: ConnectorKind,
    bank: &str,
    ui: &U,
    begin: impl FnOnce(String) -> Result<S, String>,
) -> Result<S, String> {
    let secret = match auth_for(kind) {
        Auth::Secret => match ui.ask_secret(bank) {
            Some(s) if !s.trim().is_empty() => s,
            Some(_) => return Err("Bitte die PIN eingeben.".into()),
            None => return Err(CANCELLED.into()),
        },
        // PayPal's API signature is read by the core from the settings (`ensure_api_signature`).
        Auth::Browser | Auth::ApiSignature => Zeroizing::new(String::new()),
        Auth::FileImport => {
            return Err(format!(
                "{bank}: Dieser Zugang wird per Exportdatei importiert."
            ));
        }
        Auth::Unsupported => {
            return Err(format!(
                "{bank}: Dieser Zugang wird von der Windows-App noch nicht unterstützt."
            ));
        }
    };
    // Move the PIN out: the core wipes its copy when the session ends, ours is left empty.
    let mut secret = secret;
    if ui.stopped() {
        return Err(CANCELLED.into());
    }
    begin(std::mem::take(&mut *secret))
}

/// Schlusszeile eines Abrufs: `info` bei Erfolg, `warn` bei einem Fehler. Das Ergebnis bleibt unverändert.
fn finish<T>(
    attempt: &crate::log_trace::Attempt,
    result: Result<T, String>,
    cause: Option<&str>,
) -> Result<T, String> {
    let done = crate::log_trace::done_line(&result, cause);
    if result.is_ok() {
        attempt.info(&done);
    } else {
        attempt.warn(&done);
    }
    result
}

/// Führt den Abruf-Dialog bis zum Ende und protokolliert Rückfragen, Polls und die Frist (#2070).
fn run_steps<S: Stepper, U: Ui>(
    session: &S,
    ui: &U,
    attempt: &crate::log_trace::Attempt,
    now: impl Fn() -> Instant,
) -> Result<SyncSummary, String> {
    let deadline = now() + DIALOG_TIMEOUT;
    let mut polls = 0u32;
    let mut poll = |challenge: Challenge| {
        wait_and_poll(session, ui, challenge, deadline, &now, |secs| {
            polls += 1;
            attempt.info(&format!("step=poll poll={polls} interval_s={secs}"));
        })
    };
    let mut step = session.start().map_err(|e| e.to_string())?;
    loop {
        if !session.is_fetching() && now() >= deadline {
            attempt.warn("step=deadline");
            session.cancel();
            return Err(TIMEOUT.into());
        }
        // stopped while the step ran: no further question (a finished fetch is stored)
        if ui.stopped() && !matches!(step, SyncStep::Finished { .. }) {
            return Err(CANCELLED.into());
        }
        step = match step {
            SyncStep::Finished { summary } => return Ok(summary),
            SyncStep::StillWaiting { challenge } => poll(challenge)?,
            SyncStep::NeedsChallenge { challenge } => {
                attempt.info(&format!(
                    "step=challenge kind={}",
                    kind_name(&challenge.kind)
                ));
                match challenge.kind {
                    ChallengeKind::DecoupledPush | ChallengeKind::Progress => poll(challenge)?,
                    ChallengeKind::Code | ChallengeKind::ImageCode => {
                        submit(session, ui, &challenge)?
                    }
                    ChallengeKind::Redirect => {
                        let url = challenge.redirect_url.as_deref().unwrap_or_default();
                        if let Err(e) = safe_https_url(url).and_then(|u| ui.open_url(u)) {
                            session.cancel();
                            return Err(format!(
                                "Die Bank-Seite konnte nicht geöffnet werden: {e}"
                            ));
                        }
                        submit(session, ui, &challenge)?
                    }
                }
            }
        };
    }
}

/// Name der Rückfrage-Art fürs Protokoll.
fn kind_name(kind: &ChallengeKind) -> &'static str {
    match kind {
        ChallengeKind::Code => "Code",
        ChallengeKind::ImageCode => "ImageCode",
        ChallengeKind::DecoupledPush => "DecoupledPush",
        ChallengeKind::Progress => "Progress",
        ChallengeKind::Redirect => "Redirect",
    }
}

fn wait_and_poll<S: Stepper, U: Ui>(
    session: &S,
    ui: &U,
    mut challenge: Challenge,
    deadline: Instant,
    now: &impl Fn() -> Instant,
    mut trace: impl FnMut(u64),
) -> Result<SyncStep, String> {
    let mut expires = deadline;
    let mut retrying = false;
    loop {
        // StillWaiting can repeat the original TTL. Never move the deadline forward.
        let fetching = session.is_fetching();
        if !fetching && let Some(ttl) = challenge.expires_in_seconds {
            expires = expires.min(now() + Duration::from_secs(ttl.into()));
        }
        let secs = u64::from(challenge.poll_interval_seconds.clamp(1, 30));
        let mut wait = Duration::from_secs(secs);
        if !fetching {
            wait = wait.min(expires.saturating_duration_since(now()));
        }
        if !wait.is_zero() && !ui.wait_push(&challenge, wait, retrying) {
            session.cancel();
            return Err(CANCELLED.into());
        }
        if !fetching && now() >= expires {
            session.cancel();
            return Err(if expires == deadline {
                TIMEOUT
            } else if girocrab_core::i18n::current() == girocrab_core::i18n::Lang::En {
                "The approval has expired. Please restart the sync."
            } else {
                "Die Freigabe ist abgelaufen. Bitte den Abruf neu starten."
            }
            .into());
        }
        trace(secs);
        match session.poll() {
            // A poll can enter fetch and fail there. Only the login survives Network.
            Err(e @ CoreError::Network { .. }) if !session.is_fetching() => {
                if challenge.kind != ChallengeKind::DecoupledPush {
                    session.cancel();
                    return Err(e.to_string());
                }
                retrying = true;
            }
            // A different approval in the same response gets its own deadline (#2660).
            Ok(SyncStep::StillWaiting { challenge: next })
                if fetching == session.is_fetching()
                    && next.kind == challenge.kind
                    && next.title == challenge.title
                    && next.method_name == challenge.method_name =>
            {
                challenge = next;
                retrying = false;
            }
            other => return other.map_err(|e| e.to_string()),
        }
    }
}

fn submit<S: Stepper, U: Ui>(
    session: &S,
    ui: &U,
    challenge: &Challenge,
) -> Result<SyncStep, String> {
    match ui.ask_code(challenge) {
        Some(mut code) if !code.trim().is_empty() => session
            .submit_code(std::mem::take(&mut *code).trim().to_string())
            .map_err(|e| e.to_string()),
        _ => {
            session.cancel();
            Err(CANCELLED.into())
        }
    }
}

/// Only plain https URLs are handed to the system: no other scheme, no control characters,
/// whitespace or quotes.
pub fn safe_https_url(url: &str) -> Result<&str, String> {
    let url = url.trim();
    let ok = url.len() > "https://".len()
        && url.len() <= 4096
        && url.starts_with("https://")
        && !url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '"' || c == '\\');
    if ok {
        Ok(url)
    } else {
        Err("ungültige Adresse (nur https erlaubt)".into())
    }
}

/// Opens `url` in the user's default browser.
pub fn open_in_browser(url: &str) -> Result<(), String> {
    let url = safe_https_url(url)?;
    #[cfg(windows)]
    // `rundll32 url.dll,FileProtocolHandler` is what `start` does, but without a cmd.exe
    // command line, where `&` and `%VAR%` in a bank URL would be interpreted.
    let mut cmd = {
        let mut c = std::process::Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;

    fn drive(session: &FakeSession, ui: &FakeUi) -> Result<SyncSummary, String> {
        let start = Instant::now();
        run_steps(
            session,
            ui,
            &crate::log_trace::Attempt::start("sync"),
            || start + ui.elapsed.get(),
        )
    }

    fn challenge(kind: ChallengeKind, url: Option<&str>) -> Challenge {
        Challenge {
            kind,
            title: "TAN".into(),
            message: "Bitte freigeben".into(),
            method_name: "pushTAN".into(),
            redirect_url: url.map(String::from),
            image: None,
            expires_in_seconds: None,
            poll_interval_seconds: 2,
        }
    }

    fn summary() -> SyncSummary {
        SyncSummary {
            accounts_updated: 1,
            transactions_imported: 3,
            transactions_categorized: 0,
            transactions_skipped_archived: 0,
            new_accounts: vec![],
            revoked_accounts: vec![],
            postbox_documents: None,
            warnings: vec![],
            hints: vec![],
            documents_imported: 0,
            documents_duplicate: 0,
            security_transactions: 0,
            holdings: 0,
            history_incomplete: false,
            history_remaining: 0,
            history_total: 0,
            documents_off: false,
            approval_skipped: false,
            documents_elsewhere: 0,
        }
    }

    #[derive(Default)]
    struct FakeSession {
        steps: RefCell<VecDeque<Result<SyncStep, CoreError>>>,
        log: RefCell<Vec<String>>,
        fetching: Cell<bool>,
        fetch_on_poll: bool,
    }
    impl FakeSession {
        fn with(steps: Vec<Result<SyncStep, CoreError>>) -> Self {
            Self {
                steps: RefCell::new(steps.into()),
                ..Default::default()
            }
        }
        fn next(&self, what: String) -> Result<SyncStep, CoreError> {
            self.log.borrow_mut().push(what);
            self.steps
                .borrow_mut()
                .pop_front()
                .expect("unexpected call")
        }
    }
    impl Stepper for FakeSession {
        fn start(&self) -> Result<SyncStep, CoreError> {
            self.next("start".into())
        }
        fn submit_code(&self, code: String) -> Result<SyncStep, CoreError> {
            self.next(format!("code:{code}"))
        }
        fn poll(&self) -> Result<SyncStep, CoreError> {
            if self.fetch_on_poll {
                self.fetching.set(true);
            }
            self.next("poll".into())
        }
        fn is_fetching(&self) -> bool {
            self.fetching.get()
        }
        fn cancel(&self) {
            self.log.borrow_mut().push("cancel".into());
        }
    }

    #[derive(Default)]
    struct FakeUi {
        pin: Option<&'static str>,
        codes: RefCell<VecDeque<Option<&'static str>>>,
        push_ok: bool,
        elapsed: Cell<Duration>,
        retrying: RefCell<Vec<bool>>,
        opened: RefCell<Vec<String>>,
        asked_pin: RefCell<u32>,
        signature: Option<[&'static str; 3]>,
        asked_signature: RefCell<u32>,
        /// The vault is locked by now.
        stopped: bool,
    }
    impl Ui for FakeUi {
        fn stopped(&self) -> bool {
            self.stopped
        }
        fn ask_secret(&self, _bank: &str) -> Option<Zeroizing<String>> {
            *self.asked_pin.borrow_mut() += 1;
            self.pin.map(|p| Zeroizing::new(p.to_string()))
        }
        fn ask_code(&self, _c: &Challenge) -> Option<Zeroizing<String>> {
            self.codes
                .borrow_mut()
                .pop_front()
                .flatten()
                .map(|c| Zeroizing::new(c.to_string()))
        }
        fn wait_push(&self, _c: &Challenge, interval: Duration, retrying: bool) -> bool {
            self.elapsed.set(self.elapsed.get() + interval);
            self.retrying.borrow_mut().push(retrying);
            self.push_ok
        }
        fn open_url(&self, url: &str) -> Result<(), String> {
            self.opened.borrow_mut().push(url.into());
            Ok(())
        }
        fn ask_api_signature(&self, _bank: &str) -> Option<ApiSignature> {
            *self.asked_signature.borrow_mut() += 1;
            self.signature.map(|[u, p, s]| ApiSignature {
                username: Zeroizing::new(u.into()),
                password: Zeroizing::new(p.into()),
                signature: Zeroizing::new(s.into()),
            })
        }
    }

    #[derive(Default)]
    struct FakeStore {
        values: RefCell<Vec<(String, String)>>,
        /// Fails writing a non-empty value once this many writes went through.
        fail_after: Cell<Option<usize>>,
        /// Removing a value fails too (the rollback after a failed copy).
        fail_removal: Cell<bool>,
    }
    impl SignatureStore for FakeStore {
        fn store(&self, key: &str, value: &str) -> Result<(), String> {
            if value.is_empty() && self.fail_removal.get() {
                return Err("Entfernen fehlgeschlagen".into());
            }
            if !value.is_empty()
                && let Some(n) = self.fail_after.get()
            {
                if n == 0 {
                    return Err("Speichern fehlgeschlagen".into());
                }
                self.fail_after.set(Some(n - 1));
            }
            self.values.borrow_mut().push((key.into(), value.into()));
            Ok(())
        }
        fn value(&self, key: &str) -> Result<Zeroizing<String>, String> {
            let values = self.values.borrow();
            let v = values
                .iter()
                .rev()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone());
            Ok(Zeroizing::new(v.unwrap_or_default()))
        }
    }

    fn need(kind: ChallengeKind, url: Option<&str>) -> Result<SyncStep, CoreError> {
        Ok(SyncStep::NeedsChallenge {
            challenge: challenge(kind, url),
        })
    }
    fn done() -> Result<SyncStep, CoreError> {
        Ok(SyncStep::Finished { summary: summary() })
    }

    #[test]
    fn sync_setup_failures_keep_their_error_text() {
        let ui = FakeUi::default();
        let cancelled = sync_connection(
            ConnectorKind::FinTsGeneric,
            "Testbank",
            &ui,
            |_| -> Result<FakeSession, String> {
                panic!("cancelling the PIN prompt must not start the session")
            },
        );
        assert_eq!(cancelled.unwrap_err(), CANCELLED);

        let begin_error = sync_connection(ConnectorKind::EnableBanking, "Testbank", &ui, |_| {
            Err::<FakeSession, _>("Testbank: Sitzung konnte nicht geöffnet werden.".into())
        });
        assert_eq!(
            begin_error.unwrap_err(),
            "Testbank: Sitzung konnte nicht geöffnet werden."
        );
    }

    #[test]
    fn fints_pin_then_code_tan_finishes() {
        let ui = FakeUi {
            pin: Some("12345"),
            codes: RefCell::new([Some(" 654321 ")].into()),
            ..Default::default()
        };
        let session = FakeSession::with(vec![need(ChallengeKind::Code, None), done()]);
        let mut got_pin = String::new();
        let out = sync_connection(ConnectorKind::FinTsGeneric, "Testbank", &ui, |pin| {
            got_pin = pin;
            Ok(session)
        });
        assert_eq!(out.unwrap().transactions_imported, 3);
        assert_eq!(got_pin, "12345");
    }

    #[test]
    fn tan_is_trimmed_and_submitted_once() {
        let ui = FakeUi {
            codes: RefCell::new([Some(" 654321 ")].into()),
            ..Default::default()
        };
        let session = FakeSession::with(vec![need(ChallengeKind::ImageCode, None), done()]);
        drive(&session, &ui).unwrap();
        assert_eq!(*session.log.borrow(), ["start", "code:654321"]);
    }

    #[test]
    fn cancelled_pin_never_opens_a_session() {
        let ui = FakeUi {
            pin: None,
            ..Default::default()
        };
        let out = sync_connection::<FakeSession, _>(ConnectorKind::Direkt1822, "Bank", &ui, |_| {
            panic!("session must not start without a PIN")
        });
        assert_eq!(out.unwrap_err(), CANCELLED);
    }

    #[test]
    fn empty_pin_is_rejected_before_the_bank_is_contacted() {
        let ui = FakeUi {
            pin: Some("  "),
            ..Default::default()
        };
        let out = sync_connection::<FakeSession, _>(ConnectorKind::Comdirect, "Bank", &ui, |_| {
            panic!("no session for an empty PIN")
        });
        assert!(out.is_err());
    }

    #[test]
    fn cancelled_tan_cancels_the_session() {
        let ui = FakeUi {
            codes: RefCell::new([None].into()),
            ..Default::default()
        };
        let session = FakeSession::with(vec![need(ChallengeKind::Code, None)]);
        assert_eq!(drive(&session, &ui).unwrap_err(), CANCELLED);
        assert_eq!(*session.log.borrow(), ["start", "cancel"]);
    }

    #[test]
    fn decoupled_push_polls_until_approved() {
        let ui = FakeUi {
            push_ok: true,
            ..Default::default()
        };
        let waiting = || {
            Ok(SyncStep::StillWaiting {
                challenge: challenge(ChallengeKind::DecoupledPush, None),
            })
        };
        let session = FakeSession::with(vec![
            need(ChallengeKind::DecoupledPush, None),
            waiting(),
            done(),
        ]);
        drive(&session, &ui).unwrap();
        assert_eq!(*session.log.borrow(), ["start", "poll", "poll"]);
    }

    fn waiting_ui() -> FakeUi {
        FakeUi {
            push_ok: true,
            ..Default::default()
        }
    }

    fn offline() -> CoreError {
        CoreError::Network {
            message: "offline".into(),
        }
    }

    #[test]
    fn network_retries_only_until_the_next_answer() {
        let ui = waiting_ui();
        let session = FakeSession::with(vec![
            need(ChallengeKind::DecoupledPush, None),
            Err(offline()),
            Ok(SyncStep::StillWaiting {
                challenge: challenge(ChallengeKind::DecoupledPush, None),
            }),
            done(),
        ]);
        drive(&session, &ui).unwrap();
        assert_eq!(*session.log.borrow(), ["start", "poll", "poll", "poll"]);
        assert_eq!(*ui.retrying.borrow(), [false, true, false]);
        assert_eq!(ui.elapsed.get(), Duration::from_secs(6));
    }

    #[test]
    fn neither_waiting_nor_network_extends_approval() {
        let ui = waiting_ui();
        let mut push = challenge(ChallengeKind::DecoupledPush, None);
        push.expires_in_seconds = Some(5);
        let session = FakeSession::with(vec![
            Ok(SyncStep::NeedsChallenge {
                challenge: push.clone(),
            }),
            Ok(SyncStep::StillWaiting { challenge: push }),
            Err(offline()),
        ]);
        assert_eq!(
            drive(&session, &ui).unwrap_err(),
            "Die Freigabe ist abgelaufen. Bitte den Abruf neu starten."
        );
        assert_eq!(ui.elapsed.get(), Duration::from_secs(5));
        assert_eq!(*ui.retrying.borrow(), [false, false, true]);
        assert_eq!(*session.log.borrow(), ["start", "poll", "poll", "cancel"]);
    }

    #[test]
    fn another_approval_in_still_waiting_gets_its_own_deadline() {
        let ui = waiting_ui();
        let mut push = challenge(ChallengeKind::DecoupledPush, None);
        push.expires_in_seconds = Some(3);
        let mut next = push.clone();
        next.title = "Zweite Freigabe".into();
        let session = FakeSession::with(vec![
            Ok(SyncStep::NeedsChallenge { challenge: push }),
            Ok(SyncStep::StillWaiting { challenge: next }),
            done(),
        ]);
        drive(&session, &ui).unwrap();
        assert_eq!(ui.elapsed.get(), Duration::from_secs(4));
    }

    #[test]
    fn only_a_pending_login_approval_can_retry() {
        use ChallengeKind::{DecoupledPush, Progress};
        for (kind, error, fetching, fetch_on_poll) in [
            (DecoupledPush, CoreError::SessionClosed, false, false),
            (DecoupledPush, offline(), true, false),
            (DecoupledPush, offline(), false, true),
            (Progress, offline(), false, false),
        ] {
            let ui = waiting_ui();
            let message = error.to_string();
            let mut push = challenge(kind, None);
            push.expires_in_seconds = fetching.then_some(0); // The fetch has no limit.
            let mut session = FakeSession::with(vec![
                Ok(SyncStep::StillWaiting { challenge: push }),
                Err(error),
            ]);
            session.fetching.set(fetching);
            session.fetch_on_poll = fetch_on_poll;
            assert_eq!(drive(&session, &ui).unwrap_err(), message);
            assert_eq!(*ui.retrying.borrow(), [false]);
            let mut expected = vec!["start", "poll"];
            if kind == Progress {
                expected.push("cancel");
            }
            assert_eq!(*session.log.borrow(), expected);
        }
    }

    /// Twenty answers "still waiting", 30 seconds apart: the whole dialog timeout.
    fn ten_minutes_of(kind: ChallengeKind) -> Vec<Result<SyncStep, CoreError>> {
        let mut c = challenge(kind, None);
        c.poll_interval_seconds = 30;
        (0..20)
            .map(|_| {
                Ok(SyncStep::StillWaiting {
                    challenge: c.clone(),
                })
            })
            .collect()
    }

    #[test]
    fn dialog_timeout_does_not_end_a_running_fetch() {
        let ui = FakeUi {
            codes: RefCell::new([Some("123456")].into()),
            ..waiting_ui()
        };
        // an approval, a long download and a TAN to type, one after another
        let mut steps = ten_minutes_of(ChallengeKind::DecoupledPush);
        steps.extend(ten_minutes_of(ChallengeKind::Progress));
        steps.push(need(ChallengeKind::Code, None));
        steps.push(done());
        let session = FakeSession::with(steps);
        session.fetching.set(true);
        drive(&session, &ui).unwrap();
        assert!(ui.elapsed.get() >= DIALOG_TIMEOUT * 2);
        let log = session.log.borrow();
        assert_eq!(log.last().unwrap(), "code:123456");
        assert!(!log.iter().any(|c| c == "cancel"));
    }

    #[test]
    fn dialog_timeout_during_the_login_cancels() {
        let ui = waiting_ui();
        let session = FakeSession::with(ten_minutes_of(ChallengeKind::DecoupledPush));
        assert_eq!(drive(&session, &ui).unwrap_err(), TIMEOUT);
        assert_eq!(session.log.borrow().last().unwrap(), "cancel");
    }

    #[test]
    fn cancelling_the_push_prompt_stops_polling() {
        let ui = FakeUi {
            push_ok: false,
            ..Default::default()
        };
        let session = FakeSession::with(vec![need(ChallengeKind::DecoupledPush, None)]);
        assert_eq!(drive(&session, &ui).unwrap_err(), CANCELLED);
        assert_eq!(*session.log.borrow(), ["start", "cancel"]);
    }

    #[test]
    fn psd2_redirect_opens_browser_then_submits_pasted_url() {
        let url = "https://bank.example/auth?client=1&state=abc";
        let pasted = "https://girocrab.de/callback?code=XYZ&state=abc";
        let ui = FakeUi {
            codes: RefCell::new([Some(pasted)].into()),
            ..Default::default()
        };
        let session = FakeSession::with(vec![need(ChallengeKind::Redirect, Some(url)), done()]);
        let out = sync_connection(ConnectorKind::EnableBanking, "N26", &ui, |pin| {
            assert!(pin.is_empty(), "PSD2 asks no PIN");
            Ok(session)
        });
        assert!(out.is_ok());
        assert_eq!(*ui.opened.borrow(), [url]);
        assert_eq!(*ui.asked_pin.borrow(), 0);
    }

    #[test]
    fn psd2_redirect_rejects_non_https_urls() {
        let ui = FakeUi::default();
        let session = FakeSession::with(vec![need(
            ChallengeKind::Redirect,
            Some("file:///C:/Windows/calc.exe"),
        )]);
        assert!(drive(&session, &ui).is_err());
        assert!(ui.opened.borrow().is_empty());
        assert_eq!(*session.log.borrow(), ["start", "cancel"]);
    }

    #[test]
    fn url_check() {
        assert!(safe_https_url("https://a.example/x?y=1&z=%20").is_ok());
        for bad in [
            "http://a.example",
            "https://",
            "https://a b",
            "https://a\"&calc",
            "javascript:1",
            "",
        ] {
            assert!(safe_https_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn connector_auth_modes() {
        assert_eq!(auth_for(ConnectorKind::FinTsGeneric), Auth::Secret);
        assert_eq!(auth_for(ConnectorKind::EnableBanking), Auth::Browser);
        assert_eq!(auth_for(ConnectorKind::Finpension), Auth::FileImport);
        assert_eq!(auth_for(ConnectorKind::PayPal), Auth::ApiSignature);
    }

    #[test]
    fn early_stops_keep_their_message_and_open_no_session() {
        let ui = FakeUi::default();
        let out = sync_connection::<FakeSession, _>(ConnectorKind::Finpension, "Fp", &ui, |_| {
            panic!("file import opens no session")
        });
        assert_eq!(
            out.unwrap_err(),
            "Fp: Dieser Zugang wird per Exportdatei importiert."
        );

        let out =
            sync_connection::<FakeSession, _>(ConnectorKind::EnableBanking, "N26", &ui, |_| {
                Err("Bank nicht erreichbar".into())
            });
        assert_eq!(out.unwrap_err(), "Bank nicht erreichbar");
        assert_eq!(*ui.asked_pin.borrow(), 0);
    }

    #[test]
    fn empty_api_signature_field_is_rejected_before_anything_is_stored() {
        let ui = FakeUi {
            signature: Some(["nutzer-123", "  ", "sig-geheim-456"]),
            ..Default::default()
        };
        let store = FakeStore::default();
        let err = ensure_api_signature("PayPal", 7, false, &ui, &store).unwrap_err();
        assert!(err.contains("API-Passwort"), "{err}");
        assert!(!err.contains("nutzer-123") && !err.contains("sig-geheim-456"));
        assert!(store.values.borrow().is_empty());
    }

    #[test]
    fn a_lock_after_the_last_api_field_stores_nothing() {
        let ui = FakeUi {
            signature: Some(["nutzer-123", "pass", "sig"]),
            stopped: true,
            ..Default::default()
        };
        let store = FakeStore::default();
        assert_eq!(
            ensure_api_signature("PayPal", 7, false, &ui, &store).unwrap_err(),
            CANCELLED
        );
        assert!(store.values.borrow().is_empty());
    }

    #[test]
    fn cancelled_api_signature_stores_nothing() {
        let ui = FakeUi::default();
        let store = FakeStore::default();
        assert_eq!(
            ensure_api_signature("PayPal", 7, false, &ui, &store).unwrap_err(),
            CANCELLED
        );
        assert!(store.values.borrow().is_empty());
    }

    #[test]
    fn api_signature_is_stored_once_then_paypal_syncs_without_a_secret() {
        let ui = FakeUi {
            signature: Some([" nutzer ", "pw", "sig"]),
            ..Default::default()
        };
        let store = FakeStore::default();
        ensure_api_signature("PayPal", 7, false, &ui, &store).unwrap();
        ensure_api_signature("PayPal", 7, false, &ui, &store).unwrap();
        assert_eq!(*ui.asked_signature.borrow(), 1);
        let stored = store.values.borrow().clone();
        assert_eq!(
            stored[0],
            ("paypal.api_username.conn.7".into(), "nutzer".into())
        );
        assert_eq!(stored.len(), 3);

        let session = FakeSession::with(vec![done()]);
        let out = sync_connection(ConnectorKind::PayPal, "PayPal", &ui, |secret| {
            assert!(secret.is_empty(), "the core reads the signature itself");
            Ok(session)
        });
        assert_eq!(out.unwrap().transactions_imported, 3);
        assert_eq!(*ui.asked_pin.borrow(), 0);
    }

    #[test]
    fn each_paypal_login_keeps_its_own_signature() {
        let store = FakeStore::default();
        // the default set from before #1846 serves a login without its own set
        for key in API_SIGNATURE_KEYS {
            store.store(key, "default").unwrap();
        }
        let ui = FakeUi {
            signature: Some(["usd", "pw-usd", "sig-usd"]),
            ..Default::default()
        };
        ensure_api_signature("PayPal EUR", 7, false, &ui, &store).unwrap();
        assert_eq!(
            *ui.asked_signature.borrow(),
            0,
            "the default set is complete"
        );

        // a login with its own, incomplete set is asked and the default stays as it was
        store
            .store(&own_key("paypal.api_signature", 8), "alt")
            .unwrap();
        ensure_api_signature("PayPal USD", 8, true, &ui, &store).unwrap();
        assert_eq!(*ui.asked_signature.borrow(), 1);
        let stored = store.values.borrow().clone();
        assert!(stored.contains(&("paypal.api_username.conn.8".into(), "usd".into())));
        assert_eq!(
            stored.iter().filter(|(k, _)| !k.contains(".conn.")).count(),
            3
        );
        assert!(stored.iter().all(|(k, _)| !k.ends_with(".conn.7")));
    }

    #[test]
    fn a_second_paypal_login_is_asked_and_the_first_keeps_its_set() {
        let store = FakeStore::default();
        for key in API_SIGNATURE_KEYS {
            store.store(key, &format!("eur-{key}")).unwrap();
        }
        // the add dialog: the existing login takes the default set as its own
        keep_paypal_sets_of(&[7], &store).unwrap();
        let ui = FakeUi {
            signature: Some(["usd", "pw-usd", "sig-usd"]),
            ..Default::default()
        };
        // the new login has no own set while another login exists: asked
        ensure_api_signature("PayPal USD", 8, true, &ui, &store).unwrap();
        // the first login is not asked again
        ensure_api_signature("PayPal EUR", 7, true, &ui, &store).unwrap();
        assert_eq!(*ui.asked_signature.borrow(), 1);
        let v = |k: &str| store.value(k).unwrap().to_string();
        assert_eq!(
            v(&own_key("paypal.api_username", 7)),
            "eur-paypal.api_username"
        );
        assert_eq!(v(&own_key("paypal.api_username", 8)), "usd");
        assert_eq!(v("paypal.api_username"), "eur-paypal.api_username");
    }

    #[test]
    fn a_login_added_but_never_synced_keeps_being_asked() {
        let store = FakeStore::default();
        for key in API_SIGNATURE_KEYS {
            store.store(key, "eur").unwrap();
        }
        // login 7 fetched before, login 8 was added but never synced; a third one is added
        keep_paypal_sets_of(&[7], &store).unwrap();
        let ui = FakeUi {
            signature: Some(["usd", "pw-usd", "sig-usd"]),
            ..Default::default()
        };
        ensure_api_signature("PayPal USD", 8, true, &ui, &store).unwrap();
        assert_eq!(*ui.asked_signature.borrow(), 1, "8 must not get 7's set");
        assert_eq!(
            store
                .value(&own_key("paypal.api_username", 8))
                .unwrap()
                .as_str(),
            "usd"
        );
    }

    #[test]
    fn a_failed_copy_leaves_no_partial_own_set() {
        let store = FakeStore::default();
        for key in API_SIGNATURE_KEYS {
            store.store(key, "eur").unwrap();
        }
        store.fail_after.set(Some(1));
        assert!(keep_paypal_sets_of(&[7], &store).is_err());
        assert!(own_keys(&stored_keys(&store, &[7]).unwrap(), 7).is_empty());
        // a retry copies the whole set
        store.fail_after.set(None);
        keep_paypal_sets_of(&[7], &store).unwrap();
        assert_eq!(own_keys(&stored_keys(&store, &[7]).unwrap(), 7).len(), 3);
    }

    #[test]
    fn a_copy_cut_short_without_rollback_never_leaves_a_rest_app_alone() {
        // whichever write fails, and the rollback with it: the login is asked or keeps the signature
        for written in 1..5 {
            let store = FakeStore::default();
            for key in PAYPAL_REST_KEYS.into_iter().chain(API_SIGNATURE_KEYS) {
                store.store(key, "default").unwrap();
            }
            store.fail_after.set(Some(written));
            store.fail_removal.set(true);
            assert!(keep_paypal_sets_of(&[7], &store).is_err());
            let own = own_keys(&stored_keys(&store, &[7]).unwrap(), 7);
            let signature_complete = API_SIGNATURE_KEYS
                .iter()
                .all(|k| own.iter().any(|o| o == k));
            let asked =
                needs_api_signature(&effective_keys(&stored_keys(&store, &[7]).unwrap(), 7));
            assert!(signature_complete || asked, "{written}: {own:?}");
        }
    }

    #[test]
    fn an_own_set_replaces_the_default_when_checking() {
        let keys = |k: &[&str]| k.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let own = own_key("paypal.api_signature", 3);
        // a complete default REST app does not make an own signature set complete
        assert!(needs_api_signature(&effective_keys(
            &keys(&["paypal.client_id", "paypal.client_secret", &own]),
            3
        )));
        // another login's own set does not count for this one
        assert!(needs_api_signature(&effective_keys(&keys(&[&own]), 4)));
    }

    #[test]
    fn signature_prompt_follows_the_mac_rules() {
        let keys = |k: &[&str]| k.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(needs_api_signature(&[]));
        assert!(!needs_api_signature(&keys(&PAYPAL_REST_KEYS)));
        assert!(!needs_api_signature(&keys(&API_SIGNATURE_KEYS)));
        // One signature field set: signature mode, the other two are still missing.
        assert!(needs_api_signature(&keys(&[
            "paypal.client_id",
            "paypal.client_secret",
            "paypal.api_signature",
        ])));
    }

    #[test]
    fn added_hint_points_file_import_to_the_export() {
        assert!(added_hint(true).contains("Exportdatei"));
        assert!(added_hint(false).contains("ersten Abruf"));
    }

    #[test]
    fn missing_export_file_is_a_read_error_without_path() {
        let path =
            std::env::temp_dir().join(format!("girocrab-975-missing-{}.csv", std::process::id()));
        let err = read_export(&path).unwrap_err();
        assert!(
            err.starts_with("Die Datei konnte nicht gelesen werden"),
            "{err}"
        );
        assert!(!err.contains("girocrab-975"), "{err}");
    }

    #[test]
    fn empty_export_file_is_rejected() {
        let path =
            std::env::temp_dir().join(format!("girocrab-975-empty-{}.json", std::process::id()));
        std::fs::write(&path, b"").unwrap();
        let result = read_export(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(result.unwrap_err(), "Die Datei ist leer.");
    }

    #[test]
    fn core_errors_never_carry_file_content() {
        assert_eq!(
            import_error_text("Keine Finpension-Verbindung."),
            "Finpension-Import: Keine Finpension-Verbindung."
        );
        assert_eq!(
            import_error_text("Ungültiger Export: Zeile 2 \"4711;Kauf\""),
            INVALID_EXPORT
        );
        assert_eq!(
            import_error_text(
                "Ungültige Eingabe: Finpension: Keine Positionen oder Buchungen erkannt."
            ),
            "Finpension-Import: Keine Positionen oder Buchungen erkannt."
        );
        // A bare value from the file after the last colon is never shown.
        assert_eq!(
            import_error_text("Ungültiger Export: Zeile 3: 4711"),
            INVALID_EXPORT
        );
        assert_eq!(
            import_error_text("2026-01-02;Kauf;\"Fonds\""),
            INVALID_EXPORT
        );
        assert_eq!(import_error_text("{\"iban\"} kaputt"), INVALID_EXPORT);
        assert_eq!(import_error_text(""), INVALID_EXPORT);
    }

    #[test]
    fn import_errors_never_carry_an_isin() {
        // The fixed core texts keep their reason.
        assert_eq!(
            import_error_text("Ungültige Eingabe: Finpension: missing name in a holding"),
            "Finpension-Import: missing name in a holding"
        );
        assert_eq!(
            import_error_text("Ungültige Eingabe: Finpension: negative figures in a holding"),
            "Finpension-Import: negative figures in a holding"
        );
        // Fallback: even a message that quotes an ISIN is dropped.
        for core in [
            "Ungültige Eingabe: Finpension: missing name for DE0007164600",
            "Ungültige Eingabe: Finpension: negative figures for US0378331005.",
        ] {
            assert_eq!(import_error_text(core), INVALID_EXPORT, "{core}");
        }
    }

    #[test]
    fn fixed_value_errors_are_shown_without_file_content() {
        // The core's fixed reasons for bad values reach the user unchanged.
        for reason in [
            "unsupported currency",
            "invalid number",
            "invalid date",
            "invalid ISIN in a holding",
        ] {
            assert_eq!(
                import_error_text(&format!("Ungültige Eingabe: Finpension: {reason}")),
                format!("Finpension-Import: {reason}")
            );
        }
        // The old form with the raw value: nothing after the quote's first line may slip through
        // as file content once a value carries a colon and a line break.
        let old = "Ungültige Eingabe: Finpension: unsupported currency 'x:geheim\nrest'";
        let shown = import_error_text(old);
        assert!(!shown.contains("rest") && !shown.contains('\n'), "{shown}");
    }
}
