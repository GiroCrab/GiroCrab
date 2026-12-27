//! Collections of which nobody knows whether the bank accepted them: the connection dropped after
//! sending, or the bank executed them and the vault could not store it.
//!
//! Kept apart from `last_collected`, which decides the sequence type and blocks a one-off mandate:
//! an unclear collection must change neither. One setting per mandate, `mandate.unclear.<id>` =
//! `<stamp ms>|<due date>`. Once settled the date is empty and the stamp stays, so the vault merge
//! does not bring the open state back from another device.

use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;

use crate::connectors::DebitSubmission;
use crate::dates::now_ms;
use crate::error::CoreResult;
use crate::vault::Vault;

/// Due date of the unclear collection of a row of `mandates`: `''` once settled, NULL if there was none.
pub(super) const DUE_COLUMN: &str = "(SELECT substr(value, instr(value, '|') + 1) FROM settings
      WHERE key = 'mandate.unclear.' || mandates.id)";

/// Stamp and due date (`""` = settled).
type Marker = (i64, String);

fn parse(value: &str) -> Marker {
    let (stamp, due) = value.split_once('|').unwrap_or_default();
    (stamp.parse().unwrap_or(0), due.to_string())
}

fn read(db: &Connection, mandate_id: i64) -> CoreResult<Option<Marker>> {
    let value: Option<String> = db
        .query_row(
            "SELECT value FROM main.settings WHERE key = 'mandate.unclear.' || ?1",
            [mandate_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(value.as_deref().map(parse))
}

fn write(db: &Connection, mandate_id: i64, (stamp, due): &Marker) -> CoreResult<()> {
    db.execute(
        "INSERT INTO main.settings(key, value) VALUES ('mandate.unclear.' || ?1, ?2 || '|' || ?3)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![mandate_id, stamp, due],
    )?;
    Ok(())
}

/// A stamp newer than the stored one, even if that came from a clock that ran ahead.
fn next_stamp(stored: i64) -> i64 {
    now_ms().max(stored.saturating_add(1))
}

impl Vault {
    /// Remembers the mandates of `d`; of two unclear collections the later due date counts.
    pub(crate) fn record_unclear_debit(&self, d: &DebitSubmission) -> CoreResult<()> {
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        for id in &d.mandate_ids {
            let (stamp, due) = read(&tx, *id)?.unwrap_or_default();
            let due = due.max(d.job.collection_date.clone());
            write(&tx, *id, &(next_stamp(stamp), due))?;
        }
        tx.commit()?;
        Ok(())
    }
}

/// The mandate was collected for certain: nothing is unclear any more.
pub(crate) fn settle(db: &Connection, mandate_id: i64) -> CoreResult<()> {
    match read(db, mandate_id)? {
        Some((stamp, due)) if !due.is_empty() => {
            write(db, mandate_id, &(next_stamp(stamp), String::new()))
        }
        _ => Ok(()),
    }
}

/// Both sides reach the same result: of two open markers the later due date, else the newer one
/// (on an equal stamp the open one).
fn merged(a: Marker, b: Marker) -> Marker {
    if a.1.is_empty() || b.1.is_empty() {
        a.max(b)
    } else {
        (a.0.max(b.0), a.1.max(b.1))
    }
}

/// Vault merge, after the mandates themselves.
pub(super) fn merge(conn: &Connection, acc_map: &HashMap<i64, i64>) -> CoreResult<()> {
    let rows: Vec<(i64, String, String)> = conn
        .prepare(
            "SELECT m.account_id, m.reference, s.value FROM other.mandates m
             JOIN other.settings s ON s.key = 'mandate.unclear.' || m.id",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    for (account, reference, value) in rows {
        let Some(account) = acc_map.get(&account) else {
            continue;
        };
        let id: Option<i64> = conn
            .query_row(
                "SELECT id FROM main.mandates WHERE account_id = ?1 AND reference = ?2",
                params![account, reference],
                |r| r.get(0),
            )
            .optional()?;
        let Some(id) = id else { continue };
        let (mine, theirs) = (read(conn, id)?, parse(&value));
        let new = merged(mine.clone().unwrap_or_default(), theirs);
        if mine.as_ref() != Some(&new) {
            write(conn, id, &new)?;
        }
    }
    Ok(())
}
