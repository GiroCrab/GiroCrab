//! „Tresor sichern / wiederherstellen“: a password-protected copy of the vault
//! that opens on any device, also without this device's keychain.
//!
//! The backup is an ordinary SQLCipher database keyed with the password
//! (SQLCipher derives the key with PBKDF2), so no extra crypto is needed.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use rusqlite::backup::Backup;
use rusqlite::{Connection, params};
use zeroize::Zeroizing;

use super::Vault;
use super::free_space::{
    BACKUP_SUFFIX, LEGACY_CHECK_SUFFIX, RESTORE_SUFFIX, refuse_reserved_name, staging_path,
};
use crate::app_log::{AppLogCause, AppLogEvent, record_beside};
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;
use crate::schema::has_table;
use crate::secret::raw_key_sql;

pub(super) mod replaced;

/// Shortest password `write_backup` accepts (the macOS dialog requires the same).
pub(crate) const MIN_BACKUP_PASSWORD_CHARS: usize = 8;

/// Settings that belong to this device, not to the data: where logins are sent,
/// stored PINs, RAH-10 key files and counters, the TAN medium and TAN choice,
/// portal session cookies, the unattended-fetch interval and the local API share
/// (#136). A backup is written without them, and a restore keeps this device's
/// values and drops what an older backup still holds, so a backup file can never
/// repoint a bank endpoint that later receives a PIN, hand out a RAH-10 private
/// key or portal session to anyone with the backup password, nor bring back a
/// local API key that was revoked or replaced after the backup was written.
/// Also the browser data of deleted logins the app still has to remove on this device.
/// `_` is a single-character wildcard in LIKE, so literal underscores in the
/// key names are escaped (`ESCAPE '!'`), or look-alike keys would be stripped.
const DEVICE_SETTINGS_WHERE: &str = concat!(
    "key LIKE 'fints.url.%' ESCAPE '!' OR key LIKE 'fints.tan!_medium.%' ESCAPE '!' ",
    "OR key LIKE 'fints.tan!_function.%' ESCAPE '!' OR key LIKE 'fints.customer!_id.%' ESCAPE '!' ",
    "OR key LIKE 'fints.rah10.%' ESCAPE '!' OR key LIKE 'paypal.%' ESCAPE '!' ",
    "OR key LIKE 'web.secret!_cookies.%' ESCAPE '!' OR key LIKE 'pin.%' ESCAPE '!' ",
    "OR key = 'sync.psd2_auto_hours' OR key = 'local_api.scope' ",
    // Keep Enable Banking removals and the first observation of an unused key on this device.
    "OR key GLOB 'enablebanking.removal.*' OR key GLOB 'enablebanking.last_deletion.*' ",
    "OR key IN ('enablebanking.forgotten_logins', 'enablebanking.unused_apps') ",
    "OR key IN ('web.portal_store.removed', 'web.portal_store.removed_orders')"
);

/// All RAH-10 keys, as still found in a backup written by an older app.
const RAH10_SETTINGS_WHERE: &str = "key LIKE 'fints.rah10.%' ESCAPE '!'";

/// Shared message when folded destination logins collide on one restore target.
/// A single literal (no line continuation) keeps the i18n scanner working on CRLF.
const RESTORE_LOGIN_COLLISION: &str = "Die Sicherung kann nicht wiederhergestellt werden: zwei Bankzugänge dieses Tresors treffen auf denselben Zugang der Sicherung.";

/// Confirmation prompt for adopting device-bound RAH-10 keys from a legacy
/// backup. Single-line literal: the i18n scanner breaks on CRLF continuations.
const LEGACY_RAH10_CONFIRM_PROMPT: &str = "Diese ältere Sicherung enthält gerätegebundene RAH-10-Schlüssel. Nur für eindeutig passende Bankverbindungen ohne eigenen Schlüssel übernehmen? Vorhandene Schlüssel bleiben unverändert.";

/// Notice when legacy RAH-10 keys were not adopted, so the user knows that the
/// remaining data was restored but a bank connection may need to be set up again.
/// Single-line literal: the i18n scanner breaks on CRLF continuations.
const RESTORE_RAH10_RESETUP_NOTICE: &str = "Einige oder alle gerätegebundenen RAH-10-Schlüssel aus dieser älteren Sicherung wurden nicht übernommen. Die übrigen Daten sind wiederhergestellt; für betroffene Bankverbindungen kann eine erneute Einrichtung erforderlich sein.";

/// Test-only hook invoked while `restore_via` holds the vault connection, right
/// after reading this device's settings (interleaving tests).
#[cfg(test)]
static RESTORE_LOCK_HOOK: std::sync::Mutex<Option<Box<dyn Fn(&str) + Send>>> =
    std::sync::Mutex::new(None);

#[cfg(test)]
#[test]
fn restoring_a_backup_never_imports_another_devices_login_removals() {
    let dir = crate::test_support::TempDir::new("eb-removal-restore");
    let open = |name| Vault::open(dir.join(name).display().to_string(), vec![7; 32]).unwrap();
    let (a, b) = (open("a.db"), open("b.db"));
    let key = format!("enablebanking.removal.{}", "a".repeat(64));
    let stamp = format!("enablebanking.last_deletion.{}", "a".repeat(64));
    a.set_setting(stamp.clone(), "10".into()).unwrap();
    a.set_setting(key.clone(), r#"[10,["old"]]"#.into())
        .unwrap();
    let legacy = "enablebanking.forgotten_logins".to_string();
    a.set_setting(legacy.clone(), r#"{"gone":["old"]}"#.into())
        .unwrap();
    let dates = "enablebanking.unused_apps".to_string();
    b.set_setting(dates.clone(), r#"{"here":123}"#.into())
        .unwrap();
    let path = dir.join("a.bak").display().to_string();
    a.write_backup(path.clone(), "password-123".into()).unwrap();
    b.restore_backup(path, "password-123".into()).unwrap();
    assert_eq!(b.get_setting(key).unwrap(), None);
    assert_eq!(b.get_setting(stamp).unwrap(), None);
    assert_eq!(b.get_setting(legacy).unwrap(), None);
    assert_eq!(
        b.get_setting(dates).unwrap().as_deref(),
        Some(r#"{"here":123}"#)
    );
}

#[cfg(test)]
#[test]
fn restore_keeps_the_devices_local_api_key() {
    let dir = std::env::temp_dir().join(format!("gc-restore-api-key-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let v = Vault::open(dir.join("v.girocrab").display().to_string(), vec![7; 32]).unwrap();
    v.create_local_api_token().unwrap();
    let revoked = v.local_api_scope().unwrap().token_sha256;
    let backup = dir.join("old.backup").display().to_string();
    v.write_backup(backup.clone(), "password-123".into())
        .unwrap();
    v.create_local_api_token().unwrap();
    let live = v.local_api_scope().unwrap().token_sha256;
    assert_ne!(revoked, live);
    v.restore_backup(backup, "password-123".into()).unwrap();
    let after = v.local_api_scope().unwrap().token_sha256;
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        after, live,
        "an older backup must not bring back a revoked key"
    );
}

fn not_a_backup() -> CoreError {
    CoreError::invalid(tr("Falsches Passwort oder keine GiroCrab-Sicherung."))
}

/// The password opened the file, but it is another app's database (which may
/// also have `accounts` and `transactions` tables).
fn other_apps_database() -> CoreError {
    CoreError::invalid(tr(
        "Diese Datei ist keine GiroCrab-Sicherung, sondern die Datenbank einer anderen App. Zum Übernehmen bitte als Art des Imports diese App wählen.",
    ))
}

/// Drops every trigger and view in `schema`. The app defines neither, so any
/// found came from outside its own code paths (for example a crafted backup) and
/// could rewrite rows on later writes, such as repointing a FinTS endpoint
/// after the device-settings carve-out ran.
pub(crate) fn drop_triggers_and_views(conn: &Connection, schema: &str) -> CoreResult<()> {
    let objects: Vec<(String, String)> = conn
        .prepare(&format!(
            "SELECT type, name FROM {schema}.sqlite_master WHERE type IN ('trigger', 'view')"
        ))?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (kind, name) in objects {
        let name = name.replace('"', "\"\"");
        let kind = if kind == "view" { "VIEW" } else { "TRIGGER" };
        conn.execute_batch(&format!("DROP {kind} IF EXISTS {schema}.\"{name}\""))?;
    }
    Ok(())
}

/// Removes this device's settings from the backup at `path`: a restore keeps the
/// device's own values anyway (`restore_via`). `secure_delete` overwrites the rows in
/// the file. A connection of its own, so the open vault does not count as changed.
fn drop_device_settings(path: &str, password: &str) -> CoreResult<()> {
    let copy = Connection::open(path)?;
    copy.pragma_update(None, "key", password)?;
    copy.execute_batch(&format!(
        "PRAGMA secure_delete = ON; DELETE FROM settings WHERE {DEVICE_SETTINGS_WHERE};"
    ))?;
    copy.close().map_err(|(_, e)| e.into())
}

/// Copies `from` to `dest`, readable by the owner only. An earlier `dest` is replaced once the
/// copy is complete: a full disk or an unplugged drive must not cost the backup that was there.
/// Only in a folder that takes no new file it is overwritten in place, without that safety.
fn copy_private(from: &str, dest: &str) -> CoreResult<()> {
    let target = std::path::Path::new(dest);
    // a short name of its own: `dest` may be as long as the file system allows
    let tmp = target.with_file_name(format!("{}.tmp", uuid::Uuid::new_v4()));
    let res = std::fs::File::open(from).and_then(|mut source| {
        let (mut file, beside) = match crate::fsutil::create_private(&tmp) {
            Ok(file) => (file, true),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                let file = crate::fsutil::create_private(target)?;
                // it keeps the mode it had; only the owner may change that
                #[cfg(unix)]
                let _ = file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600));
                (file, false)
            }
            Err(e) => return Err(e),
        };
        std::io::copy(&mut source, &mut file)?;
        file.sync_all()?;
        drop(file); // Windows renames no open file
        if beside {
            std::fs::rename(&tmp, target)?;
        }
        Ok(())
    });
    let _ = std::fs::remove_file(&tmp);
    res.map_err(|e| CoreError::Database {
        message: format!("{dest}: {e}"),
    })?;
    // left over from whatever had the earlier file open
    for suffix in SIDECARS {
        let _ = std::fs::remove_file(format!("{dest}{suffix}"));
    }
    Ok(())
}

/// The settings in [`DEVICE_SETTINGS_WHERE`] that belong to one login. Every
/// login-id-keyed prefix is listed here so none is copied verbatim into a
/// restored vault where the numeric id can belong to another login.
const LOGIN_SETTING_PREFIXES: [&str; 13] = [
    "pin.conn.",
    "fints.tan_medium.",
    "fints.customer_id.",
    "fints.tan_function.",
    "fints.rah10.private.",
    "fints.rah10.counter.",
    "fints.rah10.bank_keys.",
    "web.secret_cookies.",
    "paypal.client_id.conn.",
    "paypal.client_secret.conn.",
    "paypal.api_username.conn.",
    "paypal.api_password.conn.",
    "paypal.api_signature.conn.",
];

/// `pin.conn.7.login` → (`pin.conn.`, 7, `.login`); `None` for any other key.
/// The id is `None` where the number is not written the way the app writes it
/// (`pin.conn.01`): no login reads such a key.
fn split_login_key(key: &str) -> Option<(&'static str, Option<i64>, &str)> {
    let prefix = LOGIN_SETTING_PREFIXES
        .into_iter()
        .find(|p| key.starts_with(p))?;
    let tail = &key[prefix.len()..];
    let digits = tail
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(tail.len());
    let rest = &tail[digits..];
    if !rest.is_empty() && !rest.starts_with('.') {
        return None;
    }
    let id = tail[..digits].parse::<i64>().ok();
    Some((
        prefix,
        id.filter(|id| id.to_string() == tail[..digits]),
        rest,
    ))
}

/// The login key behind `id` among live logins, if that id is present.
fn login_key_of(id: i64, logins: &[(i64, String)]) -> Option<&str> {
    logins
        .iter()
        .find(|(i, _)| *i == id)
        .map(|(_, key)| key.as_str())
}

/// Where a RAH-10 setting of the login `id` here belongs in `there`. Of several live
/// logins that are the same but for the case, `Vault::repair` keeps the first (lowest)
/// one after the restore, so the bundle goes there at once: two bundles for one
/// login meet on the same target and are refused, instead of one being dropped later.
fn rah10_login_id_there(id: i64, here: &[(i64, String)], there: &[(i64, String)]) -> Option<i64> {
    let key = login_key_of(id, here)?;
    there
        .iter()
        .filter(|(_, k)| k.eq_ignore_ascii_case(key))
        .map(|(i, _)| *i)
        .min()
}

/// The live logins of `conn`'s main database: row id and what makes them the same
/// login on any device (connector, login name, bank code). The two comdirect routes
/// count as one login there, whatever the bank code (`key_of_connection`, #486).
fn login_ids(conn: &Connection) -> CoreResult<Vec<(i64, String)>> {
    let live = if crate::schema::has_column(conn, "main", "bank_connections", "deleted_ms")? {
        "WHERE deleted_ms IS NULL"
    } else {
        ""
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT id, connector, login_name, bank_code FROM main.bank_connections {live}"
    ))?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let (connector, login, bank): (String, String, String) = (r.get(1)?, r.get(2)?, r.get(3)?);
        let key = crate::sync_merge::key_of_connection(&connector, &login, &bank);
        out.push((r.get(0)?, key));
    }
    Ok(out)
}

/// Where the settings of the login `id` here belong in the backup: at the one
/// login that is the same there. Where several share what identifies them, only
/// a login that kept its row id is known to be the same.
/// Logins that differ only by case are one login to the app (`deduplicate`), but the
/// one written the same way comes first: where this device holds both spellings,
/// neither gets what belongs to the other.
fn login_id_there(id: i64, here: &[(i64, String)], there: &[(i64, String)]) -> Option<i64> {
    let key = login_key_of(id, here)?;
    let ids = |logins: &[(i64, String)], same: fn(&str, &str) -> bool| -> Vec<i64> {
        let ids = logins.iter().filter(|(_, k)| same(k, key));
        ids.map(|(i, _)| *i).collect()
    };
    let exact: fn(&str, &str) -> bool = |a, b| a == b;
    match (ids(here, exact).as_slice(), ids(there, exact).as_slice()) {
        (_, []) => {}
        ([_], [one]) => return Some(*one),
        (_, ids) => return ids.contains(&id).then_some(id),
    }
    let folded = str::eq_ignore_ascii_case;
    match (ids(here, folded).as_slice(), ids(there, folded).as_slice()) {
        ([_], [one]) => Some(*one),
        ([_], ids) => ids.contains(&id).then_some(id),
        _ => None,
    }
}

/// What SQLite may keep next to a database file.
const SIDECARS: [&str; 3] = ["-wal", "-shm", "-journal"];

/// Where a setting key of `from`'s vault belongs in `to`'s, or `None` if it is
/// tied to a login with no counterpart there. Non-login keys keep their name.
fn remap_login_key(key: &str, from: &[(i64, String)], to: &[(i64, String)]) -> Option<String> {
    match split_login_key(key) {
        Some((prefix, id, rest)) => Some(format!(
            "{prefix}{}{rest}",
            id.and_then(|id| login_id_there(id, from, to))?
        )),
        None => Some(key.to_string()),
    }
}

/// Whether the live login `id` has its own PayPal credential set on this device.
fn paypal_own_set(device: &[(String, String, i64)], id: i64) -> bool {
    device.iter().any(|(k, v, _)| {
        !v.is_empty()
            && crate::vault::paypal_logins::KEYS
                .iter()
                .any(|field| k == &crate::vault::paypal_logins::own_key(field, id))
    })
}

pub(super) fn remove_with_sidecars(path: &str) {
    for suffix in ["", SIDECARS[0], SIDECARS[1], SIDECARS[2]] {
        let _ = std::fs::remove_file(format!("{path}{suffix}"));
    }
}

/// Where a RAH-10 setting key points: `(login id, prefix)` for the login-id-keyed
/// prefixes, `None` for any other setting.
fn rah10_key(k: &str) -> Option<(i64, &'static str)> {
    match split_login_key(k) {
        Some((prefix, Some(id), "")) if prefix.starts_with("fints.rah10.") => Some((id, prefix)),
        _ => None,
    }
}

/// This device's settings and the live logins they belong to, read under one lock.
fn device_settings_and_logins(
    conn: &Connection,
) -> CoreResult<(Vec<(String, String, i64)>, Vec<(i64, String)>)> {
    let mut stmt = conn.prepare(&format!(
        "SELECT key, value, is_secret FROM settings WHERE {DEVICE_SETTINGS_WHERE}"
    ))?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let rows: Vec<_> = rows.collect::<Result<_, _>>()?;
    drop(stmt);
    Ok((rows, login_ids(conn)?))
}

/// The RAH-10 settings still held by a backup written by an older app.
fn legacy_rah10_settings(conn: &Connection) -> CoreResult<Vec<(String, String, i64)>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT key, value, is_secret FROM main.settings WHERE {RAH10_SETTINGS_WHERE}"
    ))?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    rows.collect::<Result<_, _>>().map_err(Into::into)
}

/// Guards for adopting device-bound RAH-10 keys from a legacy backup (GCI-FD-2).
///
/// Returns the backup login ids whose complete legacy RAH-10 bundle may be
/// adopted. Adoption is allowed only after explicit user confirmation (`confirm`),
/// never overwrites a non-empty local key, and only attaches a legacy bundle to
/// one unambiguously matching live bank connection: the login identity must be
/// unique among live logins in the backup and must not be duplicated on this
/// device either.
fn legacy_rah10_adoption(
    device: &[(String, String, i64)],
    here: &[(i64, String)],
    there: &[(i64, String)],
    legacy_rah10: &[(String, String, i64)],
    confirm: bool,
) -> HashSet<i64> {
    let own_rah10_keys: HashSet<String> = device
        .iter()
        .filter(|(k, v, _)| !v.is_empty() && rah10_key(k).is_some())
        .filter_map(|(k, _, _)| {
            let (id, _) = rah10_key(k)?;
            login_key_of(id, here).map(|key| key.to_ascii_lowercase())
        })
        .collect();
    let own_rah10: HashSet<i64> = device
        .iter()
        .filter(|(k, v, _)| !v.is_empty() && rah10_key(k).is_some())
        .filter_map(|(k, _, _)| {
            let (id, _) = rah10_key(k)?;
            rah10_login_id_there(id, here, there)
        })
        .collect();
    let mut adoptable = HashSet::new();
    if confirm {
        let mut there_counts: HashMap<String, usize> = HashMap::new();
        for (_, key) in there {
            *there_counts.entry(key.to_ascii_lowercase()).or_default() += 1;
        }
        let mut here_counts: HashMap<String, usize> = HashMap::new();
        for (_, key) in here {
            *here_counts.entry(key.to_ascii_lowercase()).or_default() += 1;
        }
        let legacy_private: HashSet<i64> = legacy_rah10
            .iter()
            .filter(|(_, v, _)| !v.is_empty())
            .filter_map(|(k, _, _)| rah10_id(k))
            .collect();
        for (id, identity) in there {
            let identity = identity.to_ascii_lowercase();
            if there_counts.get(&identity).copied().unwrap_or(0) != 1
                || here_counts.get(&identity).copied().unwrap_or(0) > 1
                || own_rah10.contains(id)
                || own_rah10_keys.contains(&identity)
                || !legacy_private.contains(id)
                || login_id_there(*id, there, there) != Some(*id)
            {
                continue;
            }
            adoptable.insert(*id);
        }
    }
    adoptable
}

fn rah10_id(k: &str) -> Option<i64> {
    match rah10_key(k) {
        Some((id, "fints.rah10.private.")) => Some(id),
        _ => None,
    }
}

/// Whether a non-empty legacy private key was left out although this device has
/// no own key for its login identity — the user may have to set it up again.
fn legacy_rah10_skipped_without_local_key(
    legacy_rah10: &[(String, String, i64)],
    adoptable: &HashSet<i64>,
    device: &[(String, String, i64)],
    here: &[(i64, String)],
    there: &[(i64, String)],
) -> bool {
    let own_rah10_keys: HashSet<String> = device
        .iter()
        // Only a real private-key row means this device owns a key; a counter or
        // bank-key override without a key file must still produce the notice.
        .filter(|(k, v, _)| !v.is_empty() && rah10_id(k).is_some())
        .filter_map(|(k, _, _)| {
            let id = rah10_id(k)?;
            login_key_of(id, here).map(|key| key.to_ascii_lowercase())
        })
        .collect();
    legacy_rah10.iter().any(|(k, v, _)| {
        let Some(id) = rah10_id(k) else {
            return false;
        };
        !v.is_empty()
            && !adoptable.contains(&id)
            && login_key_of(id, there)
                .is_some_and(|key| !own_rah10_keys.contains(&key.to_ascii_lowercase()))
    })
}

/// Outcome of one restore attempt: whether the vault pages were replaced,
/// plus a localized notice when legacy RAH-10 keys were skipped (GCI-FD-2).
struct RestoreOutcome {
    replaced: bool,
    notice: String,
}

/// Result of a confirmed restore that also asked about legacy RAH-10 keys.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ConfirmedRestoreOutcome {
    /// Whether the vault pages were replaced. `false` means the vault changed
    /// since the preview shown to the user and must be previewed again.
    pub replaced: bool,
    /// Localized re-setup notice when legacy RAH-10 keys were not adopted.
    pub notice: String,
}

#[uniffi::export]
impl Vault {
    /// Writes a consistent copy of this vault to `dest_path` (replacing it),
    /// encrypted with `password` instead of the device key.
    pub fn write_backup(&self, dest_path: String, password: String) -> CoreResult<()> {
        let password = Zeroizing::new(password);
        refuse_reserved_name(&dest_path)?;
        if password.is_empty() {
            return Err(CoreError::invalid(tr(
                "Bitte ein Passwort für die Sicherung angeben.",
            )));
        }
        // The backup is only as strong as this password (PBKDF2 over a guessable
        // string is cheap to brute-force), so every front end gets the same floor.
        if password.chars().count() < MIN_BACKUP_PASSWORD_CHARS {
            return Err(CoreError::invalid(tr(
                "Das Passwort für die Sicherung muss mindestens 8 Zeichen lang sein.",
            )));
        }
        // Finished next to the vault, then copied: the chosen file never holds what
        // belongs to this device, not even when writing it breaks off.
        static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one_at_a_time = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let staging = self.working_copy(BACKUP_SUFFIX);
        let res = self
            .db()
            .and_then(|conn| Self::export_to(&conn, &staging, &password))
            .and_then(|()| drop_device_settings(&staging, &password))
            .and_then(|()| copy_private(&staging, &dest_path));
        remove_with_sidecars(&staging);
        res
    }

    /// Replaces this vault's contents with the backup at `backup_path`
    /// (written by [`Vault::write_backup`], opened with `password`). The data
    /// stays under this device's key; an older backup is migrated, one from a
    /// newer app is refused. Nothing changes if the backup cannot be read or migrated.
    ///
    /// `expected_state` is the `RestorePreview::state` the user has confirmed. `false`: the vault holds
    /// data and has changed since, nothing is replaced; show the new preview and ask again (#4049).
    ///
    /// Device-bound RAH-10 keys from a legacy backup are **not** adopted here
    /// (GCI-FD-2): callers that want to offer adoption have to ask the user for
    /// explicit confirmation, show [`Vault::legacy_rah10_confirmation_message`] and then
    /// call [`Vault::restore_confirmed_backup_with_legacy_rah10_confirmation`].
    pub fn restore_confirmed_backup(
        &self,
        backup_path: String,
        password: String,
        expected_state: String,
    ) -> CoreResult<bool> {
        self.restore(&backup_path, password, &expected_state, false)
            .map(|r| r.replaced)
    }

    /// Confirmed restore that combines both protections: `expected_state` must
    /// still match the vault the user was shown (#4049), otherwise nothing is
    /// replaced; `confirm_legacy_rah10` is the explicit user decision on legacy
    /// device-bound RAH-10 keys (GCI-FD-2) and is honored only after that check.
    /// Returns whether the pages were replaced and the localized re-setup notice.
    pub fn restore_confirmed_backup_with_legacy_rah10_confirmation(
        &self,
        backup_path: String,
        password: String,
        expected_state: String,
        confirm_legacy_rah10: bool,
    ) -> CoreResult<ConfirmedRestoreOutcome> {
        self.restore(
            &backup_path,
            password,
            &expected_state,
            confirm_legacy_rah10,
        )
        .map(|r| ConfirmedRestoreOutcome {
            replaced: r.replaced,
            notice: r.notice,
        })
    }

    /// Localized text for the confirmation dialog before adopting device-bound
    /// RAH-10 keys from a legacy backup, or an empty string when the backup
    /// holds no legacy key that could be adopted unambiguously (GCI-FD-2).
    /// The file is only read, never modified.
    pub fn legacy_rah10_confirmation_message(
        &self,
        backup_path: String,
        password: String,
    ) -> CoreResult<String> {
        let password = Zeroizing::new(password);
        let staging = self.working_copy(LEGACY_CHECK_SUFFIX);
        remove_with_sidecars(&staging);
        let res = (|| {
            let (tmp, _) = self.open_staged_backup(&staging, &backup_path, &password)?;
            let main = self.db()?;
            let (device, here) = device_settings_and_logins(&main)?;
            let there = login_ids(&tmp)?;
            let legacy_rah10 = legacy_rah10_settings(&tmp)?;
            let adoptable = legacy_rah10_adoption(&device, &here, &there, &legacy_rah10, true);
            Ok(if adoptable.is_empty() {
                String::new()
            } else {
                tr(LEGACY_RAH10_CONFIRM_PROMPT).to_string()
            })
        })();
        remove_with_sidecars(&staging);
        res
    }
}

#[cfg(test)]
impl Vault {
    /// Restores over whatever the vault holds now.
    pub(crate) fn restore_backup(&self, backup_path: String, password: String) -> CoreResult<()> {
        let state = self.restore_preview()?.state;
        assert!(self.restore_confirmed_backup(backup_path, password, state)?);
        Ok(())
    }

    /// The same with the user's decision on the RAH-10 keys of a legacy backup; the notice.
    pub(crate) fn restore_backup_with_legacy_rah10_confirmation(
        &self,
        backup_path: String,
        password: String,
        confirm_legacy_rah10: bool,
    ) -> CoreResult<String> {
        let state = self.restore_preview()?.state;
        let outcome = self.restore_confirmed_backup_with_legacy_rah10_confirmation(
            backup_path,
            password,
            state,
            confirm_legacy_rah10,
        )?;
        assert!(outcome.replaced);
        Ok(outcome.notice)
    }
}

/// Setting key marking that the one-time safety copy before the built-in FinTS
/// registration (0.8.0) was handled (made, or not needed for an empty vault).
pub(crate) const PRE_FINTS_REG_BACKUP_KEY: &str = "pre_0_8_0_fints_backup_done";

impl Vault {
    /// Path of the safety copy next to the vault file.
    pub(crate) fn pre_fints_reg_backup_path(vault_path: &str) -> String {
        format!("{vault_path}.pre-0.8.0-fints.bak")
    }

    /// Before the first migration/open by an app with the built-in FinTS
    /// registration: copies an existing vault (with accounts or bookings) to
    /// `<vault>.pre-0.8.0-fints.bak`, encrypted with the device key, via a
    /// temporary file and an atomic rename. Never overwrites an existing copy.
    /// Returns true if the marker setting still has to be written after the
    /// migration (false: already done, or the connection cannot read the vault).
    /// Best effort: a failed copy never blocks opening the vault.
    pub(crate) fn pre_fints_reg_backup(conn: &Connection, vault_path: &str, key: &[u8]) -> bool {
        // Wrong key / not yet readable / no settings table yet (very old vault).
        let marker: Result<Option<String>, _> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                [PRE_FINTS_REG_BACKUP_KEY],
                |r| r.get(0),
            )
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                e => Err(e),
            });
        let marker = match marker {
            Ok(m) => m,
            // Cannot tell: probe sqlite_master; an unreadable vault is skipped,
            // a readable one without settings table still needs the backup.
            Err(_) => {
                if conn
                    .query_row("SELECT count(*) FROM sqlite_master", [], |r| {
                        r.get::<_, i64>(0)
                    })
                    .is_err()
                {
                    return false;
                }
                None
            }
        };
        if marker.is_some() {
            return false;
        }
        let count = |table: &str| -> i64 {
            conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap_or(0)
        };
        if count("accounts") == 0 && count("transactions") == 0 {
            return true; // new/empty vault: nothing to preserve
        }
        let dest = Self::pre_fints_reg_backup_path(vault_path);
        if std::path::Path::new(&dest).exists() {
            return true;
        }
        let tmp = format!("{dest}.tmp");
        remove_with_sidecars(&tmp);
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap_or(0);
        let hex_key = raw_key_sql("x'", key, "'");
        let copied = conn
            .execute(
                "ATTACH DATABASE ?1 AS prefints KEY ?2",
                params![tmp, &*hex_key],
            )
            .and_then(|_| Self::export_at_once(conn, "SELECT sqlcipher_export('prefints')"))
            .and_then(|_| conn.execute_batch(&format!("PRAGMA prefints.user_version = {version}")));
        let _ = conn.execute_batch("DETACH DATABASE prefints");
        let failure = match copied {
            Err(_) => Some(AppLogCause::Database),
            Ok(()) => std::fs::rename(&tmp, &dest)
                .err()
                .map(|e| AppLogCause::File {
                    code: e.raw_os_error(),
                }),
        };
        remove_with_sidecars(&tmp);
        if let Some(cause) = failure {
            eprintln!("vault: pre-FinTS safety backup failed");
            record_beside(vault_path, AppLogEvent::SafetyBackupFailed { cause });
        }
        failure.is_none()
    }

    /// Beside the vault, with a name no file of the user has. In memory there is no vault file.
    fn working_copy(&self, suffix: &str) -> String {
        staging_path(&self.path, suffix).unwrap_or_else(|| format!("{}{suffix}", self.path))
    }

    /// Runs a restore for the confirmed vault state and the legacy RAH-10
    /// decision; the staging copy is always removed afterwards.
    fn restore(
        &self,
        backup_path: &str,
        password: String,
        confirmed: &str,
        confirm_legacy_rah10: bool,
    ) -> CoreResult<RestoreOutcome> {
        let password = Zeroizing::new(password);
        let staging = self.working_copy(RESTORE_SUFFIX);
        remove_with_sidecars(&staging);
        let res = self.restore_via(
            &staging,
            backup_path,
            &password,
            confirmed,
            confirm_legacy_rah10,
        );
        remove_with_sidecars(&staging);
        res
    }

    /// Validates `backup_path` with `password` and copies it into `staging`
    /// under this device's key. The returned connection still has `bak`
    /// attached so the caller can read the backup's settings before replacing.
    fn open_staged_backup(
        &self,
        staging: &str,
        backup_path: &str,
        password: &str,
    ) -> CoreResult<(Connection, i64)> {
        let tmp = Connection::open(staging)?;
        Self::apply_key(&tmp, &self.kept_key())?;
        // wrong password or no database: the attach or the first read fails
        tmp.execute(
            "ATTACH DATABASE ?1 AS bak KEY ?2",
            params![backup_path, password],
        )
        .map_err(|_| not_a_backup())?;
        // every GiroCrab vault since the first release has these tables
        for table in ["accounts", "transactions", "settings", "bank_connections"] {
            if !has_table(&tmp, "bak", table).map_err(|_| not_a_backup())? {
                return Err(other_apps_database());
            }
        }
        let version: i64 = tmp.query_row("PRAGMA bak.user_version", [], |r| r.get(0))?;
        if version > super::SCHEMA_VERSION {
            return Err(CoreError::SchemaTooNew {
                vault_version: version,
                app_version: super::SCHEMA_VERSION,
            });
        }
        Self::export_at_once(&tmp, "SELECT sqlcipher_export('main', 'bak')")?;
        // The export copies the backup's whole schema; only data may come along.
        drop_triggers_and_views(&tmp, "main")?;
        Ok((tmp, version))
    }

    /// Copies the backup into `staging` under the device key, then over the
    /// open vault (SQLite backup API, same key on both sides). Returns whether
    /// the vault was replaced and the localized re-setup notice when legacy
    /// RAH-10 keys were skipped.
    fn restore_via(
        &self,
        staging: &str,
        backup_path: &str,
        password: &str,
        confirmed: &str,
        confirm_legacy_rah10: bool,
    ) -> CoreResult<RestoreOutcome> {
        let (mut tmp, version) = self.open_staged_backup(staging, backup_path, password)?;
        // Hold the vault connection from the device-settings read through the
        // replacement: a concurrent begin_sync must not reserve a counter range
        // that the restored pages then overwrite with the earlier value.
        // Device-owned settings stay as they are on this device.
        // Read together with the logins they belong to, and held until the copy: an
        // edit in between must neither hand a stored PIN to another login nor be
        // overwritten by the value read here.
        let mut main = self.db()?;
        if !self.may_restore(&main, confirmed)? {
            return Ok(RestoreOutcome {
                replaced: false,
                notice: String::new(),
            });
        }
        let (device, here) = device_settings_and_logins(&main)?;
        // A legacy backup still holds RAH-10 bundles under its own login ids.
        // Read them before removing the device settings: they are adopted only
        // after explicit user confirmation (GCI-FD-2), and this device's own
        // settings are written first and take precedence.
        let legacy_rah10 = legacy_rah10_settings(&tmp)?;
        #[cfg(test)]
        {
            let hook = RESTORE_LOCK_HOOK.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(hook) = hook.as_ref() {
                hook(&self.path);
            }
        }
        tmp.execute(
            &format!("DELETE FROM main.settings WHERE {DEVICE_SETTINGS_WHERE}"),
            [],
        )?;
        // Settings of one login carry its row id, and the backup numbers its logins
        // itself: they follow their login to its id there, or go with it.
        let there = login_ids(&tmp)?;
        // Choose the RAH-10 bundle source per login, not per setting. A valid
        // destination keyfile can carry its bank keys inside the file and have
        // no separate bank_keys row; inserting only that missing row from a
        // legacy backup would replace the destination's embedded bank keys on
        // the next fetch (FinTsConnector::begin). Any destination RAH-10 row
        // therefore owns the whole bundle for that login, including partial
        // state (a counter or bank-key override without a key file), and legacy
        // bundles are skipped by login key as well as by id: a backup with
        // several live logins under one key must not displace this device's key.
        let adoptable_legacy =
            legacy_rah10_adoption(&device, &here, &there, &legacy_rah10, confirm_legacy_rah10);
        let notice = if legacy_rah10_skipped_without_local_key(
            &legacy_rah10,
            &adoptable_legacy,
            &device,
            &here,
            &there,
        ) {
            tr(RESTORE_RAH10_RESETUP_NOTICE).to_string()
        } else {
            String::new()
        };
        // Map this device's RAH-10 rows to their target login in the backup. Two
        // distinct live logins here must never collapse onto one target setting:
        // that would abort the restore with a primary-key error (or silently drop
        // a private key). Fail with a clear message instead.
        let mut seen_targets: HashMap<i64, i64> = HashMap::new();
        for (k, v, _) in &device {
            if v.is_empty() {
                continue;
            }
            let Some((id, _)) = rah10_key(k) else {
                continue;
            };
            let Some(target) = rah10_login_id_there(id, &here, &there) else {
                continue;
            };
            if let Some(other) = seen_targets.insert(target, id)
                && other != id
            {
                return Err(CoreError::invalid(tr(RESTORE_LOGIN_COLLISION)));
            }
        }
        // If the same key file is present on both sides, the higher recorded
        // counter wins: restoring an older backup must not roll the counter back
        // and make a future fetch reserve ranges already used on the source.
        // Match legacy key files across the whole login identity group, because
        // duplicate backup logins may keep the matching key under another id.
        let mut counter_override: HashMap<i64, String> = HashMap::new();
        for (k, v, _) in &device {
            let Some((dest_id, "fints.rah10.private.")) = rah10_key(k) else {
                continue;
            };
            if v.is_empty() {
                continue;
            }
            let Some(target) = rah10_login_id_there(dest_id, &here, &there) else {
                continue;
            };
            let Some(dest_identity) = login_key_of(dest_id, &here) else {
                continue;
            };
            let legacy_private = |backup_id: i64| -> Option<&str> {
                legacy_rah10.iter().find_map(|(k, v, _)| {
                    (rah10_key(k) == Some((backup_id, "fints.rah10.private.")) && !v.is_empty())
                        .then_some(v.as_str())
                })
            };
            let mut best: Option<(u64, String)> = None;
            for (backup_id, identity) in &there {
                if !identity.eq_ignore_ascii_case(dest_identity)
                    || legacy_private(*backup_id) != Some(v.as_str())
                {
                    continue;
                }
                let Some((_, counter, _)) = legacy_rah10
                    .iter()
                    .find(|(k, _, _)| rah10_key(k) == Some((*backup_id, "fints.rah10.counter.")))
                else {
                    continue;
                };
                if let Ok(value) = counter.parse::<u64>()
                    && best.as_ref().is_none_or(|(cur, _)| value > *cur)
                {
                    best = Some((value, counter.clone()));
                }
            }
            let Some((_, candidate)) = best else {
                continue;
            };
            let dest_counter = device
                .iter()
                .find_map(|(k, v, _)| {
                    let (id, prefix) = rah10_key(k)?;
                    (prefix == "fints.rah10.counter."
                        && !v.is_empty()
                        && rah10_login_id_there(id, &here, &there) == Some(target))
                    .then_some(v.as_str())
                })
                .unwrap_or("0")
                .parse::<u64>()
                .unwrap_or(0);
            if candidate.parse::<u64>().unwrap_or(0) > dest_counter {
                counter_override.insert(target, candidate);
            }
        }
        let mut inserted_keys: HashSet<String> = HashSet::new();
        // Global PayPal credentials belong to this device's PayPal login(s) that
        // have no own set; restore scopes them to those matching logins instead of
        // leaving a global default that a different restored login could use.
        let paypal_globals: Vec<(String, String, i64)> = device
            .iter()
            .filter(|(k, v, _)| {
                !v.is_empty() && crate::vault::paypal_logins::KEYS.contains(&k.as_str())
            })
            .map(|(k, v, secret)| (k.clone(), v.clone(), *secret))
            .collect();
        let mut paypal_targets: Vec<i64> = Vec::new();
        for (id, identity) in &here {
            if !identity.starts_with("paypal|") || paypal_own_set(&device, *id) {
                continue;
            }
            if let Some(target) = login_id_there(*id, &here, &there)
                && !paypal_targets.contains(&target)
            {
                paypal_targets.push(target);
            }
        }
        for (k, v, secret) in &device {
            // Global PayPal credentials are written below only for the matching
            // local PayPal logins, not as a default for every restored login.
            if crate::vault::paypal_logins::KEYS.contains(&k.as_str()) {
                continue;
            }
            // Empty RAH-10 rows must not block a legacy bundle's private key via
            // ON CONFLICT DO NOTHING, and empty login-keyed rows cannot collide
            // with a folded look-alike login on restore.
            if v.is_empty() && (rah10_key(k).is_some() || split_login_key(k).is_some()) {
                continue;
            }
            let k = match rah10_key(k) {
                Some((id, prefix)) => rah10_login_id_there(id, &here, &there)
                    .map(|target| format!("{prefix}{target}")),
                None => remap_login_key(k, &here, &there),
            };
            let Some(k) = k else {
                continue;
            };
            let v = match rah10_key(&k) {
                Some((target, "fints.rah10.counter.")) => counter_override
                    .get(&target)
                    .cloned()
                    .unwrap_or_else(|| v.clone()),
                _ => v.clone(),
            };
            // Folded non-RAH-10 login keys (PIN, TAN choice, portal cookies)
            // must not collide on the settings primary key and abort the restore.
            if !inserted_keys.insert(k.clone()) {
                return Err(CoreError::invalid(tr(RESTORE_LOGIN_COLLISION)));
            }
            tmp.execute(
                "INSERT INTO main.settings(key, value, is_secret) VALUES (?1, ?2, ?3)",
                params![k, v, secret],
            )?;
        }
        // A destination with the same key file but no counter row still gets the
        // higher counter from the backup, so its next fetch starts beyond it.
        for (target, counter) in &counter_override {
            let key = format!("fints.rah10.counter.{target}");
            if !inserted_keys.contains(&key) {
                tmp.execute(
                    "INSERT INTO main.settings(key, value, is_secret) VALUES (?1, ?2, 0)",
                    params![key, counter],
                )?;
            }
        }
        for (field, value, secret) in &paypal_globals {
            for target in &paypal_targets {
                let key = crate::vault::paypal_logins::own_key(field, *target);
                if !inserted_keys.insert(key.clone()) {
                    continue;
                }
                tmp.execute(
                    "INSERT INTO main.settings(key, value, is_secret) VALUES (?1, ?2, ?3)",
                    params![key, value, secret],
                )?;
            }
        }
        for (k, v, secret) in legacy_rah10 {
            if v.is_empty() {
                continue;
            }
            let Some((prefix, Some(id), rest)) = split_login_key(&k) else {
                continue;
            };
            // Only a live login in the backup may own these settings, and its
            // identity must be unambiguous on both sides; `adoptable_legacy`
            // is empty unless the user explicitly confirmed adoption.
            let Some(id) = login_id_there(id, &there, &there) else {
                continue;
            };
            if !adoptable_legacy.contains(&id) {
                continue;
            }
            tmp.execute(
                "INSERT INTO main.settings(key, value, is_secret) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(key) DO NOTHING",
                params![format!("{prefix}{id}{rest}"), v, secret],
            )?;
        }
        tmp.execute_batch(&format!("PRAGMA main.user_version = {version}"))?;
        tmp.execute_batch("DETACH DATABASE bak")?;
        // Everything that can fail happens before the vault is touched (#4049).
        Self::migrate(&mut tmp)?;
        Self::restored_life_wins(&tmp)?;
        Self::keep_stores_in_use(&tmp)?;

        // with the connection held: a price load of the old state writes nothing into the restored one
        self.cancel_price_load();
        // a copy that breaks off is rolled back: nothing changed, nothing for a sync to write
        Backup::new(&tmp, &mut main)?.run_to_completion(256, Duration::ZERO, None)?;
        // the pages changed without moving the change count
        self.data_replaced();
        #[cfg(test)]
        {
            main.replaced = true;
        }
        Self::repair(&main);
        Ok(RestoreOutcome {
            replaced: true,
            notice,
        })
    }

    /// A restore says "this state counts" (#1090): the backup's live bank
    /// connections and accounts are created again now, so the sync merge
    /// (`join_life`) keeps them against a deletion another device made after
    /// the backup and brings them back there too. Their bookings deleted with
    /// them follow the account (cascade tombstones). Deletions made after the
    /// restore are newer and win as usual. Individually deleted bookings,
    /// categories, rules and tags have no creation stamp and stay deleted.
    ///
    /// Accounts the backup holds deleted under a live connection must stay
    /// deleted on the next fetch (`fetch_keeps_account_deleted`: deleted after
    /// the connection was created), so they and the bookings deleted with them
    /// move to just after the renewed creation.
    fn restored_life_wins(conn: &Connection) -> CoreResult<()> {
        let now = crate::dates::now_ms();
        let later = now + 1;
        let deleted_under_live = "SELECT id, deleted_ms FROM accounts
             WHERE deleted_ms IS NOT NULL AND deleted_ms < ?1
               AND connection_id IN (SELECT id FROM bank_connections WHERE deleted_ms IS NULL AND IFNULL(created_ms, 0) < accounts.deleted_ms)";
        // the cascade first: it is found by the account's old deletion stamp
        conn.execute(
            &format!(
                "UPDATE transactions SET deleted_ms = ?1 WHERE (account_id, deleted_ms) IN ({deleted_under_live})"
            ),
            [later],
        )?;
        conn.execute(
            &format!("UPDATE accounts SET deleted_ms = ?1 WHERE id IN (SELECT id FROM ({deleted_under_live}))"),
            [later],
        )?;
        conn.execute(
            "UPDATE bank_connections SET created_ms = ?1 WHERE deleted_ms IS NULL AND created_ms < ?1",
            [now],
        )?;
        conn.execute(
            "UPDATE accounts SET created_ms = ?1 WHERE deleted_ms IS NULL AND created_ms < ?1",
            [now],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
