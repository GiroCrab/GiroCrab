//! „Tresor sichern / wiederherstellen“: a password-protected copy of the vault
//! that opens on any device, also without this device's keychain.
//!
//! The backup is an ordinary SQLCipher database keyed with the password
//! (SQLCipher derives the key with PBKDF2), so no extra crypto is needed.

use std::time::Duration;

use rusqlite::backup::Backup;
use rusqlite::{Connection, params};
use zeroize::Zeroizing;

use super::Vault;
use super::free_space::{BACKUP_SUFFIX, RESTORE_SUFFIX, refuse_reserved_name, staging_path};
use crate::app_log::{AppLogCause, AppLogEvent, record_beside};
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;
use crate::schema::has_table;
use crate::secret::raw_key_sql;

pub(super) mod replaced;

/// Shortest password `write_backup` accepts (the macOS dialog requires the same).
pub(crate) const MIN_BACKUP_PASSWORD_CHARS: usize = 8;

/// Settings that belong to this device, not to the data: where logins are sent,
/// stored PINs, the unattended-fetch interval and the local API share (#136). A
/// backup is written without them, and a restore keeps this device's values and
/// drops what an older backup still holds, so a backup file can
/// never repoint a bank endpoint that later receives a PIN, nor bring back a local
/// API key that was revoked or replaced after the backup was written.
// Browser-store removals and Enable Banking cleanup (including older queues
// and the first observation of an unused key) belong to this device too.
const DEVICE_SETTINGS_WHERE: &str = "key LIKE 'fints.url.%' OR key LIKE 'fints.tan_medium.%' \
     OR key LIKE 'fints.customer_id.%' \
     OR key LIKE 'pin.%' OR key = 'sync.psd2_auto_hours' OR key = 'local_api.scope' \
     OR key IN ('web.portal_store.removed', 'web.portal_store.removed_orders') \
     OR key GLOB 'enablebanking.removal.*' OR key GLOB 'enablebanking.last_deletion.*' \
     OR key IN ('enablebanking.forgotten_logins', 'enablebanking.unused_apps')";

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

/// The settings in [`DEVICE_SETTINGS_WHERE`] that belong to one login.
const LOGIN_SETTING_PREFIXES: [&str; 3] = ["pin.conn.", "fints.tan_medium.", "fints.customer_id."];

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
fn login_id_there(id: i64, here: &[(i64, String)], there: &[(i64, String)]) -> Option<i64> {
    let key = &here.iter().find(|(i, _)| *i == id)?.1;
    let same = |logins: &[(i64, String)]| -> Vec<i64> {
        let ids = logins.iter().filter(|(_, k)| k == key);
        ids.map(|(i, _)| *i).collect()
    };
    match (same(here).as_slice(), same(there).as_slice()) {
        ([_], [one]) => Some(*one),
        (_, ids) => ids.contains(&id).then_some(id),
    }
}

/// What SQLite may keep next to a database file.
const SIDECARS: [&str; 3] = ["-wal", "-shm", "-journal"];

pub(super) fn remove_with_sidecars(path: &str) {
    for suffix in ["", SIDECARS[0], SIDECARS[1], SIDECARS[2]] {
        let _ = std::fs::remove_file(format!("{path}{suffix}"));
    }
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
    pub fn restore_confirmed_backup(
        &self,
        backup_path: String,
        password: String,
        expected_state: String,
    ) -> CoreResult<bool> {
        self.restore(&backup_path, password, &expected_state)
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

    fn restore(&self, backup_path: &str, password: String, confirmed: &str) -> CoreResult<bool> {
        let password = Zeroizing::new(password);
        let staging = self.working_copy(RESTORE_SUFFIX);
        remove_with_sidecars(&staging);
        let res = self.restore_via(&staging, backup_path, &password, confirmed);
        remove_with_sidecars(&staging);
        res
    }

    /// Copies the backup into `staging` under the device key and brings it up to date there,
    /// then copies it over the open vault (SQLite backup API, same key on both sides; a copy
    /// that breaks off is rolled back).
    fn restore_via(
        &self,
        staging: &str,
        backup_path: &str,
        password: &str,
        confirmed: &str,
    ) -> CoreResult<bool> {
        let mut tmp = Connection::open(staging)?;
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
        // Device-owned settings stay as they are on this device.
        // Read together with the logins they belong to, and held until the copy: an
        // edit in between must neither hand a stored PIN to another login nor be
        // overwritten by the value read here.
        let mut main = self.db()?;
        if !self.may_restore(&main, confirmed)? {
            return Ok(false);
        }
        let (device, here): (Vec<(String, String, i64)>, _) = {
            let mut stmt = main.prepare(&format!(
                "SELECT key, value, is_secret FROM settings WHERE {DEVICE_SETTINGS_WHERE}"
            ))?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            let rows: Vec<_> = rows.collect::<Result<_, _>>()?;
            drop(stmt);
            (rows, login_ids(&main)?)
        };
        tmp.execute(
            &format!("DELETE FROM main.settings WHERE {DEVICE_SETTINGS_WHERE}"),
            [],
        )?;
        // Settings of one login carry its row id, and the backup numbers its logins
        // itself: they follow their login to its id there, or go with it.
        let there = login_ids(&tmp)?;
        for (k, v, secret) in device {
            let k = match split_login_key(&k) {
                Some((prefix, id, rest)) => {
                    match id.and_then(|id| login_id_there(id, &here, &there)) {
                        Some(new_id) => format!("{prefix}{new_id}{rest}"),
                        None => continue,
                    }
                }
                None => k,
            };
            tmp.execute(
                "INSERT INTO main.settings(key, value, is_secret) VALUES (?1, ?2, ?3)",
                params![k, v, secret],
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
        Ok(true)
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
