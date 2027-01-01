//! Web logins (WebLoginSheet.qml): the browser profile's cookies and the core
//! calls of the portal flows (PortalUI.swift, AmazonUI.swift, FnzUI.swift,
//! QuirionUI.swift, SchwaebischHallUI.swift, EquatePlusUI.swift, AdvanziaWorkflow.swift,
//! ConnectionsUI.swift › WebLoginSheet, ScalablePostboxUI.swift › ScalableWebLoginSheet).
//!
//! Cookies are read from the QtWebEngine cookie store (cpp/webcookies.cpp) and
//! go straight into the vault; they never travel through QML / JavaScript and
//! are never written to a plain file. The browser profile is off the record;
//! the portal's cookies are kept per login in the encrypted vault (setting
//! `web.secret_cookies.<connection_id>`, flagged secret) and put back into the
//! profile before the next login page loads – what WKWebsiteDataStore.default()
//! does on the Mac, without a cookie file on disk.
//!
//! Scalable Capital's mailbox login (#4543) is the exception: its cookies are never kept
//! in `web.secret_cookies.<id>`. They go once to the core's own encrypted session
//! (`set_scalable_web_session`, kept until Scalable rejects it on a fetch or it is cleared) and
//! leave the profile when the window closes, like the Mac's `WKWebsiteDataStore.nonPersistent()`.

use std::sync::Arc;

use base64::Engine;
use girocrab_core::Vault;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::Zeroizing;

type R = Result<Value, String>;

unsafe extern "C" {
    fn girocrab_web_attach() -> bool;
    fn girocrab_web_cookies_json() -> *mut std::os::raw::c_char;
    fn girocrab_web_free(s: *mut std::os::raw::c_char);
    fn girocrab_web_set_cookie(json: *const std::os::raw::c_char) -> bool;
    fn girocrab_web_delete_cookie(
        domain: *const std::os::raw::c_char,
        name: *const std::os::raw::c_char,
        path: *const std::os::raw::c_char,
    );
}

/// The `Core.call` methods of this module.
pub fn handles(method: &str) -> bool {
    matches!(
        method,
        "web_attach"
            | "web_has_cookie"
            | "web_clear_cookies"
            | "web_save_cookies"
            | "web_restore_cookies"
            | "web_forget_cookies"
            | "apply_web_session"
            | "web_has_scalable_session"
            | "apply_scalable_web_session"
            | "import_portal_capture"
            | "import_portal_capture_cards"
            | "preview_portal_capture"
            | "portal_statement_dates"
            | "import_portal_statements"
            | "portal_statement_listing"
            | "portal_signed_pdf"
            | "import_statement_file"
            | "import_amazon_orders"
            | "import_fnz_overview"
            | "pending_fnz_documents"
            | "import_fnz_document"
            | "import_quirion_snapshot"
            | "pending_quirion_documents"
            | "import_quirion_document"
            | "import_sharinbox_snapshot"
            | "import_axashareplan_snapshot"
            | "import_berghauscie_snapshot"
            | "import_raisin_snapshot"
            | "pending_sharinbox_documents"
            | "import_sharinbox_document"
            | "import_unioninvestment_snapshot"
            | "pending_unioninvestment_documents"
            | "import_unioninvestment_document"
            | "import_schwaebisch_hall_snapshot"
            | "pending_schwaebisch_hall_documents"
            | "import_schwaebisch_hall_document"
            | "import_equateplus_snapshot"
            | "pending_equateplus_documents"
            | "import_equateplus_document"
            | "advanzia_profile"
            | "advanzia_has_saved_card"
            | "import_advanzia_capture"
            | "advanzia_statements_enabled"
            | "pending_advanzia_statements"
            | "import_advanzia_statement"
    )
}

fn arg<T: DeserializeOwned>(a: &Value, name: &str) -> Result<T, String> {
    serde_json::from_value(a.get(name).cloned().unwrap_or(Value::Null))
        .map_err(|e| format!("argument `{name}`: {e}"))
}

fn ok<T: serde::Serialize>(v: T) -> R {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

fn err(e: girocrab_core::CoreError) -> String {
    e.to_string()
}

fn equateplus_import_error(error: girocrab_core::CoreError) -> String {
    match error {
        girocrab_core::CoreError::Bank { code, message } if code.starts_with("EQUATEPLUS_") => {
            format!(
                "\u{1}{}",
                serde_json::json!({ "kind": "Bank", "code": code, "message": message })
            )
        }
        other => err(other),
    }
}

/// The card shown in the portal has an account of its own on this login, so its statements
/// cannot land on another card's account: with the card's digits (at least four) an account
/// whose number ends in them, else (digits unknown) the login's only account. A single account
/// without a number (taken over before the card numbers were read) still counts.
fn card_account_known(v: &Vault, connection_id: i64, card_number: &str) -> Result<(), String> {
    let accounts: Vec<_> = v
        .list_accounts()
        .map_err(err)?
        .into_iter()
        .filter(|a| a.connection_id == Some(connection_id) && a.archived_unix.is_none())
        .map(|a| digits(&a.account_number))
        .collect();
    if card_has_account(&accounts, &digits(card_number)) {
        Ok(())
    } else {
        Err("no account for this card yet".into())
    }
}

fn digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

/// `card_account_known` on the digits of the login's account numbers.
fn card_has_account(accounts: &[String], card: &str) -> bool {
    match accounts {
        [] => false,
        [only] if only.is_empty() => true,
        _ if card.len() >= 4 => accounts.iter().any(|n| n.ends_with(card)),
        _ => accounts.len() == 1,
    }
}

fn bytes(a: &Value) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(arg::<String>(a, "bytes_base64")?)
        .map_err(|e| e.to_string())
}

pub fn call(method: &str, a: &Value, vault: fn() -> Result<Arc<Vault>, String>) -> R {
    let id = || arg::<i64>(a, "connection_id");
    let pinned_vault = || {
        let identity: String = arg(a, "vault_identity")?;
        let v = vault()?;
        if !crate::dispatch::is_pinned_vault(&v, &identity) {
            return Err(crate::i18n::tr("Tresor ist gesperrt"));
        }
        Ok(v)
    };
    // the pin is held until the write is done: a restore waits instead of slipping in between
    let pinned_write = |write: &dyn Fn(Arc<Vault>) -> R| -> R {
        let identity: String = arg(a, "vault_identity")?;
        let v = vault()?;
        crate::dispatch::with_pinned_vault(&v, &identity, || write(v.clone()))
    };
    match method {
        // SAFETY: Core.call runs on the GUI thread, where the QML objects live.
        "web_attach" => ok(unsafe { girocrab_web_attach() }),
        "web_has_cookie" => {
            let domains: Vec<String> = arg(a, "domains")?;
            let name: String = arg(a, "name")?;
            ok(cookies()
                .iter()
                .any(|c| c.name == name && domain_matches(&c.domain, &domains)))
        }
        "web_clear_cookies" => {
            let domains: Vec<String> = arg(a, "domains")?;
            let name: Option<String> = arg(a, "name")?;
            // with a login: its cookies kept in the vault go as well
            if let Some(id) = arg::<Option<i64>>(a, "connection_id")? {
                forget(vault()?.as_ref(), id)?;
            }
            let mut n = 0;
            for c in cookies() {
                if domain_matches(&c.domain, &domains) && name.as_ref().is_none_or(|w| *w == c.name)
                {
                    delete(&c);
                    n += 1;
                }
            }
            ok(n)
        }
        // After a login and when the sheet closes: the portal's cookies -> vault.
        "web_save_cookies" => {
            let domains: Vec<String> = arg(a, "domains")?;
            // Scalable Capital keeps its session in the core only (see the module docs)
            if is_scalable_login(&domains) {
                return ok(false);
            }
            // SAFETY: GUI thread (see above).
            if !unsafe { girocrab_web_attach() } {
                return ok(false); // no browser profile: keep what is stored
            }
            let skip: Vec<String> = arg::<Option<_>>(a, "skip_names")?.unwrap_or_default();
            let mut all = cookies();
            all.retain(|c| !skip.contains(&c.name));
            let json = to_store(&all, &domains, now());
            vault()?
                .set_setting(stored_key(id()?), json.to_string())
                .map_err(err)?;
            ok(true)
        }
        // Before the first page of a login loads: vault -> browser profile.
        "web_restore_cookies" => {
            let domains: Vec<String> = arg(a, "domains")?;
            if is_scalable_login(&domains) {
                return ok(0);
            }
            let skip: Vec<String> = arg::<Option<_>>(a, "skip_names")?.unwrap_or_default();
            let stored = vault()?.get_setting(stored_key(id()?)).map_err(err)?;
            let stored = Zeroizing::new(stored.unwrap_or_default());
            let mut n = 0;
            for c in from_store(&stored, &domains, now(), &skip) {
                let json = Zeroizing::new(serde_json::to_string(&c).map_err(|e| e.to_string())?);
                let Ok(cs) = std::ffi::CString::new(json.as_str()) else {
                    continue;
                };
                // SAFETY: GUI thread; the string outlives the call.
                if unsafe { girocrab_web_set_cookie(cs.as_ptr()) } {
                    n += 1;
                }
                let mut bytes = cs.into_bytes();
                zeroize::Zeroize::zeroize(&mut bytes);
            }
            ok(n)
        }
        "web_forget_cookies" => {
            forget(vault()?.as_ref(), id()?)?;
            ok(())
        }
        "apply_web_session" => {
            let domains: Vec<String> = arg(a, "domains")?;
            let header = cookie_header(&cookies(), &domains);
            vault()?
                .set_connection_session(id()?, header.to_string())
                .map_err(err)?;
            ok(())
        }
        // ScalableWebLoginSheet: a usable Scalable session is in the profile. Only yes or no
        // leaves Rust, never a cookie.
        "web_has_scalable_session" => ok(scalable_cookie_header(&cookies(), now()).is_some()),
        // ScalableWebLoginSheet.handOver -> AppModel+Documents.swift › applyScalableWebSession:
        // the Scalable cookies of the profile -> the core's web session of this login,
        // only in the vault the login window was opened for.
        "apply_scalable_web_session" => pinned_write(&|v| {
            let id = id()?;
            let header = scalable_cookie_header(&cookies(), now())
                .ok_or_else(|| crate::i18n::tr("Keine Scalable-Sitzung im Browser-Fenster gefunden. Bitte melden Sie sich erneut an."))?;
            v.set_scalable_web_session(id, header.to_string())
                .map_err(err)?;
            ok(())
        }),
        "import_portal_capture" => ok(vault()?
            .import_portal_capture(id()?, arg(a, "json_bodies")?, arg(a, "dom_rows_json")?)
            .map_err(err)?),
        // PortalUI.swift › importPortalCapture (#243): one account per card of the login;
        // `card_keys` runs parallel to `json_bodies` (hash of the card token, "" = unknown).
        "import_portal_capture_cards" => ok(vault()?
            .import_portal_capture_cards(
                id()?,
                arg(a, "json_bodies")?,
                arg(a, "card_keys")?,
                arg(a, "cards")?,
                arg(a, "dom_rows_json")?,
            )
            .map_err(err)?),
        "preview_portal_capture" => ok(vault()?
            .preview_portal_capture(id()?, arg(a, "json_bodies")?, arg(a, "dom_rows_json")?)
            .map_err(err)?),
        // PortalUI.swift › importPortalStatementPDFs (#1925): the closing dates the card has
        // already, then the statement PDFs the signed-in page downloaded. Both run in the vault the
        // download started in and only for a card with an account of its own (else retried later).
        "portal_statement_dates" => {
            let v = pinned_vault()?;
            let number: String = arg(a, "card_number")?;
            card_account_known(&v, id()?, &number)?;
            ok(v.portal_statement_dates(id()?, arg(a, "card_key")?, number)
                .map_err(err)?)
        }
        "import_portal_statements" => {
            let v = pinned_vault()?;
            let number: String = arg(a, "card_number")?;
            card_account_known(&v, id()?, &number)?;
            ok(v.import_portal_statements(
                id()?,
                arg(a, "card_key")?,
                number,
                downloaded_statements(arg(a, "statements")?),
            )
            .map_err(err)?)
        }
        // Amazon Visa (#1925): a captured response read as a statement list, schema-agnostic –
        // its PDF links (`listing`, also whether it is a list at all) and its document ids
        // (`refs`, the PDF of each comes from a second request)
        "portal_statement_listing" => {
            use girocrab_core::importers::portal_statements as ps;
            let body: String = arg(a, "body")?;
            ok(serde_json::json!({
                "listing": ps::parse_portal_statement_listing(&body),
                "refs": ps::parse_portal_statement_refs(&body),
            }))
        }
        "portal_signed_pdf" => ok(signed_statement_pdf(&arg::<String>(a, "url")?)?),
        "import_statement_file" => {
            let path: String = arg(a, "path")?;
            let path = path.strip_prefix("file://").unwrap_or(&path).to_string();
            let data = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
            let name = std::path::Path::new(&path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            // pdf_text_hint: empty, the core extracts the PDF text itself
            ok(vault()?
                .import_statement(id()?, name, data, String::new())
                .map_err(err)?)
        }
        "import_amazon_orders" => ok(vault()?
            .import_amazon_orders(id()?, arg(a, "orders_json")?)
            .map_err(err)?),
        "import_fnz_overview" => ok(vault()?
            .import_fnz_overview(id()?, arg(a, "overview_json")?)
            .map_err(err)?),
        "pending_fnz_documents" => ok(vault()?
            .pending_fnz_documents(id()?, arg(a, "documents_json")?)
            .map_err(err)?),
        "import_fnz_document" => ok(vault()?
            .import_fnz_document(id()?, arg(a, "document_json")?, bytes(a)?)
            .map_err(err)?),
        "import_quirion_snapshot" => ok(vault()?
            .import_quirion_snapshot(id()?, arg(a, "snapshot_json")?)
            .map_err(err)?),
        "pending_quirion_documents" => ok(vault()?
            .pending_quirion_documents(id()?, arg(a, "documents_json")?)
            .map_err(err)?),
        "import_quirion_document" => ok(vault()?
            .import_quirion_document(id()?, arg(a, "document_json")?, bytes(a)?)
            .map_err(err)?),
        "import_axashareplan_snapshot" => ok(vault()?
            .import_axashareplan_snapshot(id()?, arg(a, "snapshot_json")?)
            .map_err(err)?),
        "import_berghauscie_snapshot" => ok(vault()?
            .import_berghauscie_snapshot(id()?, arg(a, "snapshot_json")?)
            .map_err(err)?),
        "import_raisin_snapshot" => ok(vault()?
            .import_raisin_snapshot(id()?, arg(a, "snapshot_json")?)
            .map_err(err)?),
        "import_sharinbox_snapshot" => ok(vault()?
            .import_sharinbox_snapshot(id()?, arg(a, "snapshot_json")?)
            .map_err(err)?),
        "pending_sharinbox_documents" => ok(vault()?
            .pending_sharinbox_documents(id()?, arg(a, "documents_json")?)
            .map_err(err)?),
        "import_sharinbox_document" => ok(vault()?
            .import_sharinbox_document(id()?, arg(a, "document_json")?, bytes(a)?)
            .map_err(err)?),
        "import_unioninvestment_snapshot" => ok(pinned_vault()?
            .import_unioninvestment_snapshot(id()?, arg(a, "snapshot_json")?)
            .map_err(err)?),
        "pending_unioninvestment_documents" => ok(pinned_vault()?
            .pending_unioninvestment_documents(id()?, arg(a, "documents_json")?)
            .map_err(err)?),
        "import_unioninvestment_document" => ok(pinned_vault()?
            .import_unioninvestment_document(id()?, arg(a, "document_json")?, bytes(a)?)
            .map_err(err)?),
        "import_schwaebisch_hall_snapshot" => ok(vault()?
            .import_schwaebisch_hall_snapshot(id()?, arg(a, "snapshot_json")?)
            .map_err(err)?),
        "pending_schwaebisch_hall_documents" => ok(vault()?
            .pending_schwaebisch_hall_documents(id()?, arg(a, "documents_json")?)
            .map_err(err)?),
        "import_schwaebisch_hall_document" => ok(vault()?
            .import_schwaebisch_hall_document(id()?, arg(a, "document_json")?, bytes(a)?)
            .map_err(err)?),
        "import_equateplus_snapshot" => pinned_write(&|v| {
            ok(
                v.import_equateplus_snapshot(id()?, arg(a, "snapshot_json")?)
                    .map_err(equateplus_import_error)?,
            )
        }),
        "pending_equateplus_documents" => ok(pinned_vault()?
            .pending_equateplus_documents(id()?, arg(a, "documents_json")?)
            .map_err(err)?),
        "import_equateplus_document" => pinned_write(&|v| {
            ok(
                v.import_equateplus_document(id()?, arg(a, "document_json")?, bytes(a)?)
                    .map_err(err)?,
            )
        }),
        // AdvanziaWorkflow.swift (#935): the login's profile and the import of one capture.
        // The release method (`set_advanzia_auth_method`) only steers the Mac's login
        // automation, which Linux leaves out: the user confirms in the browser window.
        "advanzia_profile" => ok(vault()?.advanzia_profile(id()?).map_err(err)?),
        // „Aktualisieren“ of the selected card (#3116): read only, creates no profile
        "advanzia_has_saved_card" => ok(vault()?.advanzia_has_saved_card(id()?).map_err(err)?),
        "import_advanzia_capture" => ok(vault()?
            .import_advanzia_capture(
                id()?,
                arg(a, "bank_account_id")?,
                arg(a, "profile_id")?,
                arg(a, "json_bodies")?,
                arg(a, "balance_json_number")?,
                arg(a, "target_account_id")?,
            )
            .map_err(|e| invalid_input_json(&e))?),
        "advanzia_statements_enabled" => ok(vault()?
            .advanzia_statements_enabled(
                id()?,
                arg(a, "bank_account_id")?,
                arg(a, "profile_id")?,
                arg(a, "target_account_id")?,
            )
            .map_err(err)?),
        "pending_advanzia_statements" => ok(vault()?
            .pending_advanzia_statements(
                id()?,
                arg(a, "bank_account_id")?,
                arg(a, "profile_id")?,
                arg(a, "target_account_id")?,
                arg(a, "listing")?,
                arg(a, "months")?,
            )
            .map_err(err)?),
        "import_advanzia_statement" => ok(vault()?
            .import_advanzia_statement(
                id()?,
                arg(a, "bank_account_id")?,
                arg(a, "profile_id")?,
                arg(a, "target_account_id")?,
                arg(a, "statement")?,
                arg(a, "pdf")?,
            )
            .map_err(err)?),
        _ => Err(format!("unknown core method `{method}`")),
    }
}

/// AdvanziaWorkflow.importCapture shows the core's own text of an `InvalidInput`
/// (`AppModel.parseCoreError` reads `kind` and `message`), any other error generically.
fn invalid_input_json(e: &girocrab_core::CoreError) -> String {
    let v = match e {
        girocrab_core::CoreError::InvalidInput { message } => {
            serde_json::json!({ "kind": "InvalidInput", "message": message })
        }
        other => serde_json::json!({ "kind": "Other", "message": other.to_string() }),
    };
    format!("\u{1}{v}")
}

/// One browser cookie, as cpp/webcookies.cpp reads and writes it.
#[derive(Serialize, Deserialize)]
struct Cookie {
    domain: String,
    name: String,
    value: String,
    path: String,
    /// Unix seconds; `None` = session cookie.
    #[serde(default)]
    expiry: Option<i64>,
    #[serde(default)]
    secure: bool,
    #[serde(default)]
    http_only: bool,
    #[serde(default)]
    same_site: String,
}

impl Drop for Cookie {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.value);
    }
}

fn cookies() -> Vec<Cookie> {
    // SAFETY: GUI thread (see `call`); the string is freed by its allocator.
    unsafe {
        girocrab_web_attach();
        let p = girocrab_web_cookies_json();
        if p.is_null() {
            return Vec::new();
        }
        let json = Zeroizing::new(std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned());
        girocrab_web_free(p);
        serde_json::from_str(&json).unwrap_or_default()
    }
}

fn stored_key(connection_id: i64) -> String {
    // "secret" in the key flags the setting as a secret (vault/settings.rs)
    format!("web.secret_cookies.{connection_id}")
}

fn forget(v: &Vault, connection_id: i64) -> Result<(), String> {
    v.set_setting(stored_key(connection_id), String::new())
        .map_err(err)
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn alive(c: &Cookie, now: i64) -> bool {
    c.expiry.is_none_or(|e| e > now)
}

/// JSON of the portal's live cookies for the vault ("" = nothing to keep, deletes the setting).
fn to_store(cookies: &[Cookie], domains: &[String], now: i64) -> Zeroizing<String> {
    let keep: Vec<&Cookie> = cookies
        .iter()
        .filter(|c| domain_matches(&c.domain, domains) && alive(c, now) && !c.name.is_empty())
        .collect();
    Zeroizing::new(if keep.is_empty() {
        String::new()
    } else {
        serde_json::to_string(&keep).unwrap_or_default()
    })
}

/// Stored cookies to put back: only the portal's domains, not expired, not in `skip`.
fn from_store(json: &str, domains: &[String], now: i64, skip: &[String]) -> Vec<Cookie> {
    let all: Vec<Cookie> = serde_json::from_str(json).unwrap_or_default();
    all.into_iter()
        .filter(|c| domain_matches(&c.domain, domains) && alive(c, now) && !skip.contains(&c.name))
        .collect()
}

fn delete(c: &Cookie) {
    let cs = |s: &str| std::ffi::CString::new(s).unwrap_or_default();
    let (d, n, p) = (cs(&c.domain), cs(&c.name), cs(&c.path));
    // SAFETY: GUI thread; the strings outlive the call.
    unsafe { girocrab_web_delete_cookie(d.as_ptr(), n.as_ptr(), p.as_ptr()) };
}

/// WebLoginSheet.isTradeRepublicHost / PortalDomains.allows: the cookie domain
/// is one of `domains` or a subdomain (`.traderepublic.com` matches,
/// `nottraderepublic.com` and `traderepublic.com.evil.io` do not).
fn domain_matches(domain: &str, domains: &[String]) -> bool {
    let d = domain
        .trim_start_matches('.')
        .trim_end_matches('.')
        .to_lowercase();
    !d.is_empty()
        && domains.iter().any(|w| {
            let w = w.to_lowercase();
            d == w || d.ends_with(&format!(".{w}"))
        })
}

/// WebLoginSheet.trCookies: "name=value; …" of the matching cookies.
fn cookie_header(cookies: &[Cookie], domains: &[String]) -> Zeroizing<String> {
    let mut s = Zeroizing::new(String::new());
    for c in cookies
        .iter()
        .filter(|c| domain_matches(&c.domain, domains))
    {
        if !s.is_empty() {
            s.push_str("; ");
        }
        s.push_str(&c.name);
        s.push('=');
        s.push_str(&c.value);
    }
    s
}

/// ScalableWebLoginSheet.isScalableCookieHost: exactly `scalable.capital` or
/// `de.scalable.capital` (a leading or trailing dot aside), no other subdomain.
const SCALABLE_COOKIE_HOSTS: [&str; 2] = ["scalable.capital", "de.scalable.capital"];

fn is_scalable_cookie_host(domain: &str) -> bool {
    let h = domain.to_ascii_lowercase();
    let h = h.strip_prefix('.').unwrap_or(&h);
    let h = h.strip_suffix('.').unwrap_or(h);
    SCALABLE_COOKIE_HOSTS.contains(&h)
}

/// The domains of a `web_save_cookies` / `web_restore_cookies` call name Scalable Capital.
fn is_scalable_login(domains: &[String]) -> bool {
    domains.iter().any(|d| is_scalable_cookie_host(d))
}

/// ScalableWebLoginSheet.cookieHeader: "name=value; …" of the live cookies on the Scalable
/// hosts. None without any, or while `auth0Session=false` says the sign-in is not done; a
/// cookie whose name or value would break the header (CR, LF, NUL, `;`, `=` in the name) is
/// left out.
fn scalable_cookie_header(cookies: &[Cookie], now: i64) -> Option<Zeroizing<String>> {
    let matching: Vec<&Cookie> = cookies
        .iter()
        .filter(|c| is_scalable_cookie_host(&c.domain) && alive(c, now))
        .collect();
    if matching
        .iter()
        .any(|c| c.name == "auth0Session" && c.value.trim().eq_ignore_ascii_case("false"))
    {
        return None;
    }
    let mut s = Zeroizing::new(String::new());
    for c in matching {
        let name = c.name.trim();
        let value = c.value.trim();
        if name.is_empty()
            || name.contains(['\r', '\n', '\0', ';', '='])
            || value.contains(['\r', '\n', '\0', ';'])
        {
            continue;
        }
        if !s.is_empty() {
            s.push_str("; ");
        }
        s.push_str(name);
        s.push('=');
        s.push_str(value);
    }
    (!s.is_empty()).then_some(s)
}

/// A statement PDF the portal page downloaded: it leaves the page as base64 text.
#[derive(Deserialize)]
struct DownloadedStatement {
    date: String,
    pdf: String,
}

/// The downloads as the core's statements; one that does not decode is left out, like the
/// core leaves out what is no PDF.
fn downloaded_statements(
    downloads: Vec<DownloadedStatement>,
) -> Vec<girocrab_core::importers::portal_statements::PortalStatement> {
    downloads
        .into_iter()
        .filter_map(|d| {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(d.pdf)
                .ok()?;
            Some(
                girocrab_core::importers::portal_statements::PortalStatement {
                    date: d.date,
                    bytes,
                },
            )
        })
        .collect()
}

/// PortalSignedURL.isAllowed: the signed document URL the Amazon Visa portal answers is
/// downloaded by the app itself – only https on the portal's storage host, no user info.
const SIGNED_PDF_HOST: &str = "s3.eu-west-1.amazonaws.com";
fn signed_url_allowed(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|h| {
            let h = h.to_ascii_lowercase();
            h == SIGNED_PDF_HOST || h.ends_with(&format!(".{SIGNED_PDF_HOST}"))
        })
}

/// The statement PDF behind a signed URL (the signature authenticates, no portal cookies), as
/// base64. No redirects (the host stays the allowed one), 60 s, at most 20 MiB, a PDF only.
/// Errors never name the URL: it is the signed document link.
fn signed_statement_pdf(url: &str) -> Result<String, String> {
    const MAX_BYTES: usize = 20 << 20;
    let url = reqwest::Url::parse(url).map_err(|_| "unparsable".to_string())?;
    if !signed_url_allowed(&url) {
        return Err("host not allowed".into());
    }
    let bytes = crate::sessions::RUNTIME.block_on(async {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| "client".to_string())?;
        let mut r = client
            .get(url)
            .send()
            .await
            .map_err(|_| "request failed".to_string())?;
        if !r.status().is_success() {
            return Err(format!("status={}", r.status().as_u16()));
        }
        if r.content_length().is_some_and(|n| n > MAX_BYTES as u64) {
            return Err("too large".into());
        }
        // read in chunks: a body without (or with a wrong) length stops at the limit
        let mut b = Vec::new();
        while let Some(chunk) = r.chunk().await.map_err(|_| "body".to_string())? {
            if b.len() + chunk.len() > MAX_BYTES {
                return Err("too large".into());
            }
            b.extend_from_slice(&chunk);
        }
        Ok(b)
    })?;
    if !bytes.starts_with(b"%PDF") {
        return Err("no PDF".into());
    }
    Ok(base64::engine::general_purpose::STANDARD.encode(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statements_only_for_a_card_with_its_own_account() {
        let acc = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // new connection: nowhere to put them
        assert!(!card_has_account(&[], "11111"));
        // card A saved, card B shown: B's PDFs must not go to A
        assert!(!card_has_account(&acc(&["11111"]), "22222"));
        assert!(card_has_account(&acc(&["11111", "22222"]), "22222"));
        // digits unknown: only an unambiguous login
        assert!(card_has_account(&acc(&["11111"]), ""));
        assert!(!card_has_account(&acc(&["11111", "22222"]), ""));
        // an older single account without a number
        assert!(card_has_account(&acc(&[""]), "22222"));
    }

    fn cookie(domain: &str, name: &str, value: &str) -> Cookie {
        Cookie {
            domain: domain.into(),
            name: name.into(),
            value: value.into(),
            path: "/".into(),
            expiry: None,
            secure: true,
            http_only: false,
            same_site: "Lax".into(),
        }
    }

    /// Save -> app restart (vault closed and reopened) -> restore; forgetting deletes it.
    #[test]
    fn cookies_survive_a_vault_reopen_encrypted() {
        let dir = std::env::temp_dir().join(format!("girocrab-webcookies-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.girocrab").display().to_string();
        let key = vec![7u8; 32];
        let amex = vec!["americanexpress.com".to_string()];
        let mut c = cookie(".americanexpress.com", "aat", "fake-session-value");
        c.expiry = Some(now() + 3600);
        {
            let v = Vault::open(path.clone(), key.clone()).unwrap();
            let json = to_store(&[c], &amex, now());
            v.set_setting(stored_key(42), json.to_string()).unwrap();
            v.checkpoint().unwrap();
        }
        // the value is not readable in the file
        let raw = std::fs::read(&path).unwrap();
        assert!(!raw.windows(18).any(|w| w == b"fake-session-value"));
        let v = Vault::open(path.clone(), key.clone()).unwrap();
        let stored = v.get_setting(stored_key(42)).unwrap().unwrap_or_default();
        let back = from_store(&stored, &amex, now(), &[]);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].value, "fake-session-value");
        forget(&v, 42).unwrap();
        assert!(v.get_setting(stored_key(42)).unwrap().is_none());
        drop(v);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stored_cookies_round_trip_without_expired_or_foreign_ones() {
        let now = 1_800_000_000;
        let mut session = cookie(".americanexpress.com", "aat", "s3cr3t");
        session.http_only = true;
        let mut lasting = cookie("global.americanexpress.com", "blueboxid", "abc");
        lasting.expiry = Some(now + 3600);
        lasting.path = "/activity".into();
        let mut expired = cookie(".americanexpress.com", "old", "x");
        expired.expiry = Some(now - 1);
        let foreign = cookie(".tracker.example", "id", "y");
        let amex = vec!["americanexpress.com".to_string(), "aexp.com".to_string()];
        let json = to_store(&[session, lasting, expired, foreign], &amex, now);
        let back = from_store(&json, &amex, now, &[]);
        let names: Vec<_> = back.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["aat", "blueboxid"]);
        assert!(back[0].http_only && back[0].secure && back[0].expiry.is_none());
        assert_eq!(back[0].same_site, "Lax");
        assert_eq!(back[1].expiry, Some(now + 3600));
        assert_eq!(back[1].path, "/activity");
        assert_eq!(back[1].domain, "global.americanexpress.com");
        // later: expired by then, or restored for another portal, or skipped by name
        assert_eq!(from_store(&json, &amex, now + 7200, &[]).len(), 1);
        assert!(from_store(&json, &["fnz.de".to_string()], now, &[]).is_empty());
        assert_eq!(from_store(&json, &amex, now, &["aat".to_string()]).len(), 1);
        // nothing left to keep: the setting is deleted
        assert!(to_store(&[], &amex, now).is_empty());
        assert!(from_store("", &amex, now, &[]).is_empty());
    }

    /// PortalSignedURL.isAllowed (#1925): only https on the portal's storage host.
    #[test]
    fn signed_statement_urls_stay_on_the_storage_host() {
        let allowed = |u: &str| signed_url_allowed(&reqwest::Url::parse(u).unwrap());
        assert!(allowed(
            "https://s3.eu-west-1.amazonaws.com/b/doc.pdf?X-Amz-Signature=1"
        ));
        assert!(allowed("https://bucket.S3.eu-west-1.amazonaws.com/doc.pdf"));
        assert!(!allowed("http://s3.eu-west-1.amazonaws.com/doc.pdf"));
        assert!(!allowed(
            "https://s3.eu-west-1.amazonaws.com.evil.example/doc.pdf"
        ));
        assert!(!allowed("https://evils3.eu-west-1.amazonaws.com/doc.pdf"));
        assert!(!allowed(
            "https://user:pw@s3.eu-west-1.amazonaws.com/doc.pdf"
        ));
        assert!(!allowed("https://s3.us-east-1.amazonaws.com/doc.pdf"));
        // refused before any request
        assert_eq!(
            signed_statement_pdf("https://example.com/doc.pdf").unwrap_err(),
            "host not allowed"
        );
        assert_eq!(signed_statement_pdf("not a url").unwrap_err(), "unparsable");
    }

    /// `portal_statement_listing` (#1925): PDF links and document ids of a captured list,
    /// and an unrelated response is no list.
    #[test]
    fn portal_statement_listing_reads_links_and_document_ids() {
        use serde_json::json;
        let no_vault = || -> Result<Arc<Vault>, String> { Err("no vault".into()) };
        let read = |body: &str| {
            call(
                "portal_statement_listing",
                &json!({ "body": body }),
                no_vault,
            )
            .unwrap()
        };
        let links = read(r#"[{"closingDate":"2026-10-25","pdfUrl":"/docs/a.pdf"}]"#);
        assert_eq!(links["listing"]["readable"], json!(true));
        assert_eq!(links["listing"]["items"][0]["date"], json!("2026-10-25"));
        let ids = read(r#"[{"statementDate":"2026-10-15","documentId":"D1","version":"2"}]"#);
        assert_eq!(ids["refs"][0]["document_id"], json!("D1"));
        assert_eq!(ids["refs"][0]["date"], json!("2026-10-15"));
        let other = read(r#"{"balance":12}"#);
        assert_eq!(other["listing"]["readable"], json!(false));
        assert_eq!(other["refs"], json!([]));
    }

    static STATEMENTS_VAULT: std::sync::OnceLock<Arc<Vault>> = std::sync::OnceLock::new();
    fn statements_vault() -> Result<Arc<Vault>, String> {
        STATEMENTS_VAULT
            .get()
            .cloned()
            .ok_or_else(|| "no vault".into())
    }

    /// PortalWebLoginFlow.qml › loadStatements (#1925): the dates the card has, then the PDFs
    /// the page downloaded (base64); a download that does not decode or is no PDF is left out,
    /// one stored before counts no more.
    #[test]
    fn portal_statements_round_trip() {
        use serde_json::json;
        let dir = std::env::temp_dir().join(format!("girocrab-portal-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let v = Vault::open(dir.join("t.girocrab").display().to_string(), vec![7; 32]).unwrap();
        let id = v
            .add_bank_connection(
                girocrab_core::ConnectorKind::AmericanExpress,
                "Test Amex".into(),
                "test".into(),
            )
            .unwrap();
        // the card account comes from a booking import (synthetic, as in the core's test)
        let tx = r#"{"transactions":[{"charge_date":"2026-11-03","amount":10,"description":"REWE","identifier":"A1"}]}"#;
        v.clone()
            .import_portal_capture(id, vec![tx.into()], "[]".into())
            .unwrap();
        assert!(STATEMENTS_VAULT.set(v.clone()).is_ok());
        let call_ok = |m: &str, a: Value| {
            call(m, &a, statements_vault).unwrap_or_else(|e| panic!("{m}: {e}"))
        };
        assert!(handles("portal_statement_dates") && handles("import_portal_statements"));
        let _serial = crate::dispatch::PIN_SERIAL
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // a request from another vault (or one opened meanwhile) is refused
        let stale = json!({ "connection_id": id, "card_key": "", "card_number": "", "vault_identity": "stale" });
        assert!(call("portal_statement_dates", &stale, statements_vault).is_err());
        let identity = crate::dispatch::pin_refund_target(&v);
        let card = json!({ "connection_id": id, "card_key": "", "card_number": "", "vault_identity": identity });
        assert_eq!(call_ok("portal_statement_dates", card.clone()), json!([]));
        let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        let mut args = card.clone();
        args["statements"] = json!([
            { "date": "2026-10-25", "pdf": b64(b"%PDF-1.4 October") },
            { "date": "2026-09-25", "pdf": "not base64 !" },
            { "date": "2026-08-25", "pdf": b64(b"{\"error\":1}") },
        ]);
        assert_eq!(call_ok("import_portal_statements", args.clone()), json!(1));
        assert_eq!(
            call_ok("portal_statement_dates", card),
            json!(["2026-10-25"])
        );
        assert_eq!(call_ok("import_portal_statements", args), json!(0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    static EQUATEPLUS_VAULT: std::sync::OnceLock<Arc<Vault>> = std::sync::OnceLock::new();
    fn equateplus_vault() -> Result<Arc<Vault>, String> {
        EQUATEPLUS_VAULT
            .get()
            .cloned()
            .ok_or_else(|| "no vault".into())
    }

    /// EquatePlusWebLoginFlow.qml: the three core calls with the JSON the flow sends
    /// (synthetic snapshot and library as in girocrab-core's equateplus tests).
    #[test]
    fn equateplus_calls_round_trip() {
        use serde_json::json;
        let dir = std::env::temp_dir().join(format!("girocrab-equateplus-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let v = Vault::open(dir.join("t.girocrab").display().to_string(), vec![7; 32]).unwrap();
        let id = v
            .add_bank_connection(
                girocrab_core::ConnectorKind::EquatePlus,
                "Test EquatePlus".into(),
                "test".into(),
            )
            .unwrap();
        let _serial = crate::dispatch::PIN_SERIAL
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let identity = crate::dispatch::pin_refund_target(&v);
        assert!(EQUATEPLUS_VAULT.set(v).is_ok());
        let call_ok = |m: &str, mut a: Value| {
            a["vault_identity"] = json!(identity);
            call(m, &a, equateplus_vault).unwrap_or_else(|e| panic!("{m}: {e}"))
        };
        assert!(handles("import_equateplus_snapshot"));
        let mut snapshot = json!({"version":2,"date":"2026-11-15","user":{"participant":{"userId":"test-user"},"reportingCurrency":{"code":"EUR"}},
          "plans":[{"id":"plan-a","moduleId":"module-a","name":"Test Programm","details":{"totals":[{"type":"TOTAL","quantity":{"amount":6.875},"value":{"amount":848.72}}],"entries":[{"entries":[{
            "marketPrice":{"amount":123.45,"unit":{"code":"EUR"}},"canTrade":true,
            "entries":[{"VEHICLE":"Test Aktien","QUANTITY":{"amount":2.5},"LOCKED_QTY":{"amount":3.25},"SELL_PURCHASE_PRICE":{"amount":100}},
                       {"VEHICLE":"Test RSU","LOCKED_PERF_QTY":{"amount":1.125}}]}]}]}}]});
        let s = call_ok(
            "import_equateplus_snapshot",
            json!({ "connection_id": id, "snapshot_json": snapshot.to_string() }),
        );
        assert_eq!(s["accounts_updated"], json!(1));
        let depot = equateplus_vault().unwrap().list_accounts().unwrap()[0].id;
        snapshot["plans"][0]["id"] = json!("new-session-plan");
        call_ok(
            "import_equateplus_snapshot",
            json!({ "connection_id": id, "snapshot_json": snapshot.to_string() }),
        );
        let accounts = equateplus_vault().unwrap().list_accounts().unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].id, depot);

        let encoded = equateplus_import_error(girocrab_core::CoreError::Bank {
            code: "EQUATEPLUS_PROGRAM_MAPPING".into(),
            message: "Zuordnung nötig.".into(),
        });
        assert_eq!(
            serde_json::from_str::<Value>(encoded.strip_prefix('\u{1}').unwrap()).unwrap(),
            json!({"kind": "Bank", "code": "EQUATEPLUS_PROGRAM_MAPPING", "message": "Zuordnung nötig."}),
        );
        let library =
            json!([{"id": "d1", "date": "2011-05-26T00:00:00", "description": "Test Bestätigung",
          "documentType": "Dividendenbestätigung", "plan": "Test Programm",
          "url": "/services/statements/download?documentId=d1"}])
            .to_string();
        let args = json!({ "connection_id": id, "documents_json": library });
        let pending = call_ok("pending_equateplus_documents", args.clone());
        let pending = pending.as_array().unwrap();
        assert_eq!(pending.len(), 1);
        let pdf = base64::engine::general_purpose::STANDARD.encode(b"%PDF-1.4 test");
        let stored = call_ok(
            "import_equateplus_document",
            json!({ "connection_id": id, "document_json": pending[0], "bytes_base64": pdf }),
        );
        assert_eq!(stored, json!(true));
        let again = call_ok("pending_equateplus_documents", args);
        assert!(again.as_array().unwrap().is_empty(), "stored once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    static ADVANZIA_VAULT: std::sync::OnceLock<Arc<Vault>> = std::sync::OnceLock::new();
    fn advanzia_vault() -> Result<Arc<Vault>, String> {
        ADVANZIA_VAULT
            .get()
            .cloned()
            .ok_or_else(|| "no vault".into())
    }

    /// AdvanziaWebLoginFlow.qml: profile and the import with the JSON the flow sends (synthetic body as in girocrab-core's advanzia
    /// tests), plus the InvalidInput text the flow shows.
    #[test]
    fn advanzia_calls_round_trip() {
        use serde_json::json;
        let dir = std::env::temp_dir().join(format!("girocrab-advanzia-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let v = Vault::open(dir.join("t.girocrab").display().to_string(), vec![7; 32]).unwrap();
        let id = v
            .add_bank_connection(
                girocrab_core::ConnectorKind::Advanzia,
                "Testkarte".into(),
                "fictional-login".into(),
            )
            .unwrap();
        assert!(ADVANZIA_VAULT.set(v).is_ok());
        let call_ok =
            |m: &str, a: Value| call(m, &a, advanzia_vault).unwrap_or_else(|e| panic!("{m}: {e}"));
        let conn = json!({ "connection_id": id });
        // „Aktualisieren“ (#3116): no saved card before the first import
        assert_eq!(
            call_ok("advanzia_has_saved_card", conn.clone()),
            json!(false)
        );
        let profile = call_ok("advanzia_profile", conn.clone());
        assert_eq!(profile["auth_method"], json!("sms"));
        assert_eq!(profile["has_account"], json!(false));
        let profile_id = profile["profile_id"].as_str().unwrap().to_string();
        // the same login keeps its profile (and so its browser session)
        assert_eq!(
            call_ok("advanzia_profile", conn.clone())["profile_id"],
            json!(profile_id)
        );
        // import: posted booking + balance, new credit card account (target 0 = none chosen)
        let body = r#"{"transactions":[{"amount":-12.34,"currency":"EUR","transactionDate":"2026-11-12T00:00:00","status":"APPROVED","reference":"r1","uniqueReference":"r1","merchantName":"TEST SHOP"}]}"#;
        let bank = "00000000-0000-4000-8000-000000000001";
        let args = |profile: &str| {
            json!({ "connection_id": id, "bank_account_id": bank, "profile_id": profile,
                    "json_bodies": [body], "balance_json_number": "-12.34", "target_account_id": null })
        };
        let s = call_ok("import_advanzia_capture", args(&profile_id));
        assert_eq!(s["transactions_imported"], json!(1));
        assert_eq!(
            call_ok("advanzia_profile", conn.clone())["bank_account_id"],
            json!(bank)
        );
        // the imported card is saved for this login: „Aktualisieren“ may fetch it
        assert_eq!(call_ok("advanzia_has_saved_card", conn), json!(true));
        // a stale profile id: the core's own text reaches the flow
        let e = call("import_advanzia_capture", &args("other"), advanzia_vault).unwrap_err();
        let e: Value = serde_json::from_str(e.strip_prefix('\u{1}').unwrap()).unwrap();
        assert_eq!(e["kind"], json!("InvalidInput"));
        assert!(e["message"].as_str().unwrap().starts_with("Advanzia: "));
        let _ = std::fs::remove_dir_all(&dir);
    }

    static AMEX_VAULT: std::sync::OnceLock<Arc<Vault>> = std::sync::OnceLock::new();
    fn amex_vault() -> Result<Arc<Vault>, String> {
        AMEX_VAULT.get().cloned().ok_or_else(|| "no vault".into())
    }

    /// PortalWebLoginFlow.qml (#243): two cards behind one Amex login, as in
    /// girocrab-core's `second_card_gets_its_own_account_after_the_choice`.
    #[test]
    fn amex_cards_round_trip() {
        use serde_json::json;
        let dir = std::env::temp_dir().join(format!("girocrab-amex-cards-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let v = Vault::open(dir.join("t.girocrab").display().to_string(), vec![7; 32]).unwrap();
        let id = v
            .add_bank_connection(
                girocrab_core::ConnectorKind::AmericanExpress,
                String::new(),
                "Amex".into(),
            )
            .unwrap();
        assert!(AMEX_VAULT.set(v.clone()).is_ok());
        let tx = |id: &str, text: &str| {
            format!(
                r#"{{"transactions":[{{"charge_date":"2026-11-03","amount":10,"description":"{text}","identifier":"{id}"}}]}}"#
            )
        };
        let call_ok =
            |m: &str, a: Value| call(m, &a, amex_vault).unwrap_or_else(|e| panic!("{m}: {e}"));
        call_ok(
            "import_portal_capture_cards",
            json!({ "connection_id": id, "json_bodies": [tx("A1", "REWE")], "card_keys": [], "cards": [], "dom_rows_json": "[]" }),
        );
        let cards = json!([
            { "key": "aaaa", "name": "American Express® Card", "number": "11111" },
            { "key": "bbbb", "name": "Amazon Business American Express® Card", "number": "22222" }
        ]);
        let s = call_ok(
            "import_portal_capture_cards",
            json!({ "connection_id": id, "json_bodies": [tx("B1", "OFFICE"), tx("A1", "REWE"), tx("A2", "BAKERY")],
                    "card_keys": ["bbbb", "aaaa", "aaaa"], "cards": cards, "dom_rows_json": "[]" }),
        );
        assert_eq!(s["transactions_imported"], json!(1));
        // the new card waits for "Welche Karten sollen abgerufen werden?"
        assert_eq!(v.pending_account_selection_connections().unwrap(), vec![id]);
        let choices = v.connection_account_choices(id).unwrap();
        let new_card = choices.iter().find(|c| c.pending).unwrap();
        assert!(new_card.existing_connection.is_empty());
        assert_eq!(new_card.number, "22222");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #4195: a portal the user signs in to in the browser window has a start page and hosts in
    /// AppModel.qml, or is listed there as unsupported. With neither, its window opens empty.
    #[test]
    fn every_browser_portal_has_a_start_page_or_is_listed_as_unsupported() {
        let qml = include_str!("../qml/AppModel.qml");
        let between = |start: &str, end: &str| {
            let rest = qml.split_once(start).expect(start).1;
            rest.split_once(end).expect(end).0
        };
        let urls = between("function portalURL(kind) {", "\n    }");
        let hosts = between("function portalHosts(kind) {", "\n    }");
        let mut unsupported: Vec<String> =
            serde_json::from_str(&format!("[{}]", between("unsupportedPortals: [", "]"))).unwrap();
        let mut without_page = Vec::new();
        for d in girocrab_core::bank_catalog() {
            // the core's label for a login that happens only in the portal's own page
            if d.secret_label != "(Anmeldung im Browser-Fenster)" {
                continue;
            }
            let kind = format!("{:?}", d.kind);
            let has_url = urls.contains(&format!("case \"{kind}\": return \"https://"));
            let has_hosts = hosts.contains(&format!("case \"{kind}\": return [\""));
            assert_eq!(has_url, has_hosts, "{kind}: portalURL and portalHosts");
            if !has_url {
                without_page.push(kind);
            }
        }
        without_page.sort();
        unsupported.sort();
        assert_eq!(without_page, unsupported);
    }

    #[test]
    fn trade_republic_host_on_label_boundaries() {
        let tr = vec!["traderepublic.com".to_string()];
        assert!(domain_matches("traderepublic.com", &tr));
        assert!(domain_matches(".traderepublic.com", &tr));
        assert!(domain_matches("app.TradeRepublic.com.", &tr));
        assert!(!domain_matches("nottraderepublic.com", &tr));
        assert!(!domain_matches("traderepublic.com.evil.io", &tr));
        assert!(!domain_matches("", &tr));
    }

    #[test]
    fn header_holds_only_the_portal_cookies() {
        let all = [
            cookie(".traderepublic.com", "tr_session", "a"),
            cookie("app.traderepublic.com", "tr_refresh", "b"),
            cookie(".americanexpress.com", "amex", "c"),
        ];
        let h = cookie_header(&all, &["traderepublic.com".to_string()]);
        assert_eq!(h.as_str(), "tr_session=a; tr_refresh=b");
        assert!(cookie_header(&all, &["fnz.de".to_string()]).is_empty());
    }

    /// ScalableWebLoginSheet.isScalableCookieHost (#4543): the two exact hosts, no other subdomain.
    #[test]
    fn scalable_cookie_hosts_are_exact() {
        for ok in [
            "scalable.capital",
            ".scalable.capital",
            "de.scalable.capital",
            ".de.scalable.capital",
            "DE.Scalable.Capital.",
        ] {
            assert!(is_scalable_cookie_host(ok), "{ok}");
        }
        for no in [
            "",
            ".",
            "tracker.scalable.capital",
            "at.scalable.capital",
            "x.de.scalable.capital",
            "notscalable.capital",
            "scalable.capital.evil.io",
            "de.scalable.capital.evil.io",
            "scalable.com",
        ] {
            assert!(!is_scalable_cookie_host(no), "{no}");
        }
        assert!(is_scalable_login(&[
            "de.scalable.capital".to_string(),
            "scalable.capital".to_string()
        ]));
        assert!(!is_scalable_login(&["traderepublic.com".to_string()]));
        assert!(!is_scalable_login(&[]));
    }

    #[test]
    fn scalable_header_holds_only_the_exact_hosts() {
        let now = 1_800_000_000;
        let mut expired = cookie("de.scalable.capital", "old", "x");
        expired.expiry = Some(now - 1);
        let all = [
            cookie(".scalable.capital", "session", "a"),
            cookie("de.scalable.capital", "auth0Session", "true"),
            cookie("tracker.scalable.capital", "other", "b"),
            cookie(".traderepublic.com", "tr_session", "c"),
            expired,
        ];
        let h = scalable_cookie_header(&all, now).unwrap();
        assert_eq!(h.as_str(), "session=a; auth0Session=true");
    }

    /// No session yet: nothing on the hosts, the sign-in is not done (`auth0Session=false`),
    /// or nothing usable is left.
    #[test]
    fn scalable_header_refuses_empty_or_unfinished_sessions() {
        let now = 1_800_000_000;
        assert!(scalable_cookie_header(&[], now).is_none());
        assert!(
            scalable_cookie_header(&[cookie("tracker.scalable.capital", "s", "a")], now).is_none()
        );
        let unfinished = [
            cookie(".scalable.capital", "session", "a"),
            cookie("de.scalable.capital", "auth0Session", " FALSE "),
        ];
        assert!(scalable_cookie_header(&unfinished, now).is_none());
        // a foreign host's `auth0Session=false` does not count
        let foreign = [
            cookie(".scalable.capital", "session", "a"),
            cookie("id.example.com", "auth0Session", "false"),
        ];
        assert_eq!(
            scalable_cookie_header(&foreign, now).unwrap().as_str(),
            "session=a"
        );
        assert!(scalable_cookie_header(&[cookie(".scalable.capital", " ", "a")], now).is_none());
    }

    /// The header never carries a line break, NUL or a split pair (ScalableWebLoginSheet.cookieHeader).
    #[test]
    fn scalable_header_drops_cookies_that_would_break_it() {
        let now = 1_800_000_000;
        let all = [
            cookie(".scalable.capital", "ok", " v1 "),
            cookie(".scalable.capital", "cr", "a\r\nSet-Cookie: x=y"),
            cookie(".scalable.capital", "nul", "a\0b"),
            cookie(".scalable.capital", "semi", "a;b=c"),
            cookie(".scalable.capital", "bad=name", "v"),
            cookie(".scalable.capital", "bad\nname", "v"),
            cookie("de.scalable.capital", "empty", ""),
        ];
        let h = scalable_cookie_header(&all, now).unwrap();
        assert_eq!(h.as_str(), "ok=v1; empty=");
        assert!(!h.contains(['\r', '\n', '\0']));
        let only_bad = [cookie(".scalable.capital", "cr", "a\r\nb")];
        assert!(scalable_cookie_header(&only_bad, now).is_none());
    }

    /// The session goes into the vault only while the login window's vault is still open (the
    /// stale and current identities: dispatch.rs › portal_imports_require_current_vault_identity).
    #[test]
    fn scalable_session_handoff_needs_the_current_vault() {
        let err = call(
            "apply_scalable_web_session",
            &serde_json::json!({ "connection_id": 1 }),
            statements_vault,
        )
        .unwrap_err();
        assert!(err.contains("argument `vault_identity`"), "{err}");
    }

    /// `web.secret_cookies.<id>` never holds Scalable cookies: both calls stop before the
    /// browser profile or the vault is touched (no vault here at all).
    #[test]
    fn scalable_cookies_are_never_saved_or_restored() {
        use serde_json::json;
        fn no_vault() -> Result<Arc<Vault>, String> {
            Err("vault touched".into())
        }
        for domains in [
            json!(["de.scalable.capital"]),
            json!(["scalable.capital"]),
            json!(["traderepublic.com", ".Scalable.Capital"]),
        ] {
            let args = json!({ "connection_id": 1, "domains": domains, "skip_names": [] });
            assert_eq!(call("web_save_cookies", &args, no_vault), Ok(json!(false)));
            assert_eq!(call("web_restore_cookies", &args, no_vault), Ok(json!(0)));
        }
        // other portals still reach the vault
        let other =
            json!({ "connection_id": 1, "domains": ["traderepublic.com"], "skip_names": [] });
        assert_eq!(
            call("web_restore_cookies", &other, no_vault),
            Err("vault touched".to_string())
        );
    }
}
