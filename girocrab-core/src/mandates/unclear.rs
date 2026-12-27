//! Collections of which nobody knows whether the bank accepted them: the connection dropped after
//! sending, or the bank executed them and the vault could not store it.
//!
//! Kept apart from `last_collected`, which decides the sequence type and blocks a one-off mandate:
//! an unclear collection must change neither. One setting per mandate, `mandate.unclear.<id>` =
//! `<stamp ms>|<due date>`. Once settled the date is empty and the stamp stays, so the vault merge
//! (newest stamp wins) does not bring the open state back from another device.

use rusqlite::{Connection, params};
use std::collections::HashMap;

use crate::connectors::DebitSubmission;
use crate::dates::now_ms;
use crate::error::CoreResult;
use crate::vault::Vault;

/// Due date of the unclear collection of a row of `mandates`: `''` once settled, NULL if there was none.
pub(super) const DUE_COLUMN: &str = "(SELECT substr(value, instr(value, '|') + 1) FROM settings
      WHERE key = 'mandate.unclear.' || mandates.id)";

impl Vault {
    /// Remembers the mandates of `d`; of two unclear collections the later due date counts.
    pub(crate) fn record_unclear_debit(&self, d: &DebitSubmission) -> CoreResult<()> {
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        for id in &d.mandate_ids {
            tx.execute(
                "INSERT INTO settings(key, value) VALUES ('mandate.unclear.' || ?1, ?2 || '|' || ?3)
                 ON CONFLICT(key) DO UPDATE SET
                   value = ?2 || '|' || max(substr(value, instr(value, '|') + 1), ?3)",
                params![id, now_ms(), d.job.collection_date],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

/// The mandate was collected for certain: nothing is unclear any more.
pub(crate) fn settle(db: &Connection, mandate_id: i64) -> CoreResult<()> {
    db.execute(
        "UPDATE settings SET value = ?2 || '|'
         WHERE key = 'mandate.unclear.' || ?1 AND value NOT LIKE '%|'",
        params![mandate_id, now_ms()],
    )?;
    Ok(())
}

/// Vault merge, after the mandates themselves: the newest stamp per mandate wins.
pub(super) fn merge(conn: &Connection, acc_map: &HashMap<i64, i64>) -> CoreResult<()> {
    let rows: Vec<(i64, String, String)> = conn
        .prepare(
            "SELECT m.account_id, m.reference, s.value FROM other.mandates m
             JOIN other.settings s ON s.key = 'mandate.unclear.' || m.id",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    for (account, reference, value) in rows {
        let Some(local) = acc_map.get(&account) else {
            continue;
        };
        // CAST reads the stamp in front of the `|`
        conn.execute(
            "INSERT INTO main.settings(key, value)
             SELECT 'mandate.unclear.' || id, ?3 FROM main.mandates
              WHERE account_id = ?1 AND reference = ?2
             ON CONFLICT(key) DO UPDATE SET value = excluded.value
              WHERE CAST(excluded.value AS INTEGER) > CAST(settings.value AS INTEGER)",
            params![local, reference, value],
        )?;
    }
    Ok(())
}
