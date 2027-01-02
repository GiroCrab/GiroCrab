//! Which Enable Banking application a bank login signs with, shared between
//! devices (#962).
//!
//! Settings are not part of the device merge (`sync_merge.rs`), and the local
//! connection id differs per device. The front ends therefore share the
//! assignment themselves (Apple: iCloud Keychain) under a key that is the same
//! on every device: a hash of `sync_merge::connection_key`, so no login name
//! leaves the vault. Each device remembers which assignment it last shared
//! (`enablebanking.synced_app.<conn>`), so it can tell whether a difference was
//! made here or on another device and never silently replaces either.

use std::sync::atomic::Ordering;

use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

use super::{connector_of, own_keys, uses_enable_banking};
use crate::error::CoreError;
use crate::error::CoreResult;
use crate::vault::Vault;

/// Settings key holding the assignment this device last shared for a login.
const SYNCED_PREFIX: &str = "enablebanking.synced_app";
/// Stored for "shared as the default application" (an empty value deletes the setting).
const SYNCED_DEFAULT: &str = "-";

fn synced_key(connection_id: i64) -> String {
    format!("{SYNCED_PREFIX}.{connection_id}")
}

/// The login's key across devices, without its login name.
pub(crate) fn sync_key(db: &Connection, connection_id: i64) -> CoreResult<String> {
    let key = crate::sync_merge::connection_key(db, connection_id)?;
    Ok(hex::encode(Sha256::digest(key.as_bytes())))
}

/// Removes the shared-state marker of a deleted or merged login.
pub(crate) fn forget(db: &Connection, connection_id: i64) -> CoreResult<()> {
    db.execute(
        "DELETE FROM settings WHERE key = ?1",
        [synced_key(connection_id)],
    )?;
    Ok(())
}

/// One Enable Banking login as the cross-device sync sees it. Never carries
/// the private key (see [`Vault::connection_enable_banking_key`]).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EnableBankingLoginApp {
    pub connection_id: i64,
    /// A re-added login can have the same sync key, but starts after the deletion.
    pub created_ms: i64,
    /// Only a witnessed deletion distinguishes a re-add from independent setup on two devices.
    pub previous_deleted_ms: Option<i64>,
    /// Same for this login on every device (hex SHA-256 of its merge key).
    pub sync_key: String,
    /// The login's own application; empty = it uses the default one.
    pub application_id: String,
    /// What this device last shared or took over; `None` = never, empty =
    /// the default application.
    pub synced_application_id: Option<String>,
}

/// One shared assignment to remove on this device. No login name or signing key.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EnableBankingLoginRemoval {
    pub sync_key: String,
    pub deleted_ms: i64,
    /// Current and last shared assignment, including "" for the default.
    pub application_ids: Vec<String>,
}

const REMOVAL: &str = "enablebanking.removal.";
const LAST_DELETION: &str = "enablebanking.last_deletion.";

impl Vault {
    fn enable_banking_logins(
        db: &Connection,
        only: Option<i64>,
    ) -> CoreResult<Vec<EnableBankingLoginApp>> {
        let logins: Vec<(i64, String, i64)> = {
            let mut st = db.prepare(
                "SELECT id, connector, created_ms FROM bank_connections
                 WHERE deleted_ms IS NULL AND (?1 IS NULL OR id = ?1) ORDER BY id",
            )?;
            st.query_map([only], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<_, _>>()?
        };
        let mut out = Vec::new();
        for (id, connector, created_ms) in logins {
            if !uses_enable_banking(db, &connector)? {
                continue;
            }
            let synced = Vault::setting_inner(db, &synced_key(id))?.map(|v| {
                if v == SYNCED_DEFAULT {
                    String::new()
                } else {
                    v
                }
            });
            let application_id = db
                .query_row(
                    "SELECT value FROM settings WHERE key = ?1
                     AND EXISTS (SELECT 1 FROM settings WHERE key = ?2 AND value <> '')",
                    own_keys(id),
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or_default();
            let sync_key = sync_key(db, id)?;
            let previous_deleted_ms =
                Self::setting_inner(db, &format!("{LAST_DELETION}{sync_key}"))?
                    .and_then(|s| s.parse::<i64>().ok())
                    .filter(|&stamp| stamp >= 0 && stamp < created_ms);
            out.push(EnableBankingLoginApp {
                connection_id: id,
                created_ms,
                previous_deleted_ms,
                sync_key,
                application_id,
                synced_application_id: synced,
            });
        }
        Ok(out)
    }

    /// Snapshot local live assignments before the deletion or merge purges their settings.
    /// Only a winning tombstone counts, never an imported dead login or a folded duplicate.
    pub(crate) fn track_enable_banking_deletions<T>(
        &self,
        db: &Connection,
        only: Option<i64>,
        change: impl FnOnce() -> CoreResult<T>,
    ) -> CoreResult<T> {
        if !self.enable_banking_login_cleanup.load(Ordering::Relaxed) {
            return change();
        }
        let before = Self::enable_banking_logins(db, only)?;
        let result = change()?;
        for login in before {
            let deleted: Option<i64> = db
                .query_row(
                    "SELECT deleted_ms FROM bank_connections WHERE id = ?1 AND deleted_ms IS NOT NULL",
                    [login.connection_id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(stamp) = deleted
                && sync_key(db, login.connection_id)? == login.sync_key
            {
                let mut apps = vec![login.application_id];
                apps.extend(login.synced_application_id);
                apps.dedup();
                // Acknowledging the removal clears the queue. Keep the deletion
                // time separately: reviving the row clears its deleted_ms too.
                Self::set_setting_inner(
                    db,
                    &format!("{LAST_DELETION}{}", login.sync_key),
                    &stamp.to_string(),
                )?;
                Self::set_setting_inner(
                    db,
                    &format!("{REMOVAL}{}", login.sync_key),
                    &serde_json::to_string(&(stamp, apps))?,
                )?;
            }
        }
        Ok(result)
    }

    /// A restore, merge or local re-add cancels any earlier request for the same login.
    pub(crate) fn keep_enable_banking_assignments(db: &Connection) -> CoreResult<()> {
        if db.query_row(
            "SELECT EXISTS(SELECT 1 FROM settings WHERE key GLOB 'enablebanking.removal.*')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            // A card can have switched back to its portal since the deletion.
            let mut live =
                db.prepare("SELECT id FROM bank_connections WHERE deleted_ms IS NULL")?;
            for id in live.query_map([], |r| r.get(0))? {
                let key = sync_key(db, id?)?;
                Self::set_setting_inner(db, &format!("{REMOVAL}{key}"), "")?;
            }
        }
        Ok(())
    }
}

#[uniffi::export]
impl Vault {
    /// Every login that signs with Enable Banking, with its cross-device key
    /// and the application it uses.
    pub fn list_enable_banking_logins(&self) -> Result<Vec<EnableBankingLoginApp>, CoreError> {
        Self::enable_banking_logins(&*self.db()?, None)
    }

    /// Enabled only while this device shares login assignments. Off on every open.
    pub fn set_enable_banking_login_cleanup(&self, enabled: bool) {
        self.enable_banking_login_cleanup
            .store(enabled, Ordering::Relaxed);
    }

    pub fn enable_banking_login_removals(
        &self,
    ) -> Result<Vec<EnableBankingLoginRemoval>, CoreError> {
        let db = self.db()?;
        Self::keep_enable_banking_assignments(&db)?;
        let mut st = db.prepare(
            "SELECT key, value FROM settings WHERE key GLOB 'enablebanking.removal.*' ORDER BY key",
        )?;
        let mut rows = st.query([])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let key: String = row.get(0)?;
            let (deleted_ms, application_ids) = serde_json::from_str(&row.get::<_, String>(1)?)?;
            out.push(EnableBankingLoginRemoval {
                sync_key: key[REMOVAL.len()..].to_string(),
                deleted_ms,
                application_ids,
            });
        }
        Ok(out)
    }

    /// An older run must not acknowledge a second deletion of the same login.
    pub fn acknowledge_enable_banking_login_removals(
        &self,
        removals: Vec<EnableBankingLoginRemoval>,
    ) -> Result<(), CoreError> {
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        for removal in removals {
            tx.execute(
                "DELETE FROM settings WHERE key = ?1 AND value = ?2",
                params![
                    format!("{REMOVAL}{}", removal.sync_key),
                    serde_json::to_string(&(removal.deleted_ms, removal.application_ids))?
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Remembers that the login's assignment `application_id` (empty = the
    /// default application) is now the shared one.
    pub fn mark_enable_banking_login_synced(
        &self,
        connection_id: i64,
        application_id: String,
    ) -> Result<(), CoreError> {
        let db = self.db()?;
        connector_of(&db, connection_id)?;
        let id = application_id.trim();
        let value = if id.is_empty() { SYNCED_DEFAULT } else { id };
        Vault::set_setting_inner(&db, &synced_key(connection_id), value)
    }
}
