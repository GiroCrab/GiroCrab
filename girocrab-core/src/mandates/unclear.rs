//! Collections of which nobody knows whether the bank accepted them: the connection dropped after
//! sending, the bank executed them and the vault could not store it, or they are in an imported file
//! that is not due yet.
//!
//! Kept apart from `last_collected`, which decides the sequence type and blocks a one-off mandate:
//! an unclear collection must change neither. One setting per mandate, `mandate.unclear.<id>` =
//! `<due date>|<stamp ms>|<settled ms>`: the open collection (no date = none) and when the mandate
//! was last collected for certain, so the vault merge does not bring back from another device what
//! was settled since.
//!
//! While a collection is at the bank and its answer is missing, `mandate.sending.<id>` = `<due date>`
//! says so. No front end sees it and the vault merge leaves it alone. If the app ends before the answer,
//! the next `Vault::open` makes it an unclear collection: the vault lock rules out a session still running.

use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;

use crate::connectors::DebitSubmission;
use crate::dates::now_ms;
use crate::error::CoreResult;
use crate::vault::Vault;

/// Due date of the unclear collection of a row of `mandates`: `''` once settled, NULL if there was none.
pub(super) const DUE_COLUMN: &str = "(SELECT substr(value, 1, instr(value, '|') - 1) FROM settings
      WHERE key = 'mandate.unclear.' || mandates.id)";

#[derive(Clone, Default, PartialEq)]
struct Marker {
    /// `""` = nothing is unclear
    due: String,
    stamp: i64,
    settled: i64,
}

fn parse(value: &str) -> Marker {
    let mut parts = value.split('|');
    let due = parts.next().unwrap_or_default().to_string();
    let mut ms = || parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    Marker {
        due,
        stamp: ms(),
        settled: ms(),
    }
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

fn write(db: &Connection, mandate_id: i64, m: &Marker) -> CoreResult<()> {
    db.execute(
        "INSERT INTO main.settings(key, value) VALUES ('mandate.unclear.' || ?1, ?2 || '|' || ?3 || '|' || ?4)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![mandate_id, m.due, m.stamp, m.settled],
    )?;
    Ok(())
}

/// A stamp newer than the stored ones, even if they came from a clock that ran ahead.
fn next_stamp(m: &Marker) -> i64 {
    now_ms().max(m.stamp.max(m.settled).saturating_add(1))
}

/// Of two unclear collections the later due date counts.
fn mark_unclear(db: &Connection, mandate_id: i64, due: String) -> CoreResult<()> {
    let mut m = read(db, mandate_id)?.unwrap_or_default();
    m.stamp = next_stamp(&m);
    m.due = m.due.max(due);
    write(db, mandate_id, &m)?;
    forget_sending(db, mandate_id)
}

/// The mandate is in an imported file due on `due`, unless that collection is known to be certain.
pub(super) fn mark_imported(db: &Connection, mandate_id: i64, due: &str) -> CoreResult<()> {
    let certain: bool = db.query_row(
        "SELECT COALESCE(last_collected >= ?2, 0) FROM main.mandates WHERE id = ?1",
        params![mandate_id, due],
        |r| r.get(0),
    )?;
    if certain {
        return Ok(());
    }
    mark_unclear(db, mandate_id, due.into())
}

fn forget_sending(db: &Connection, mandate_id: i64) -> CoreResult<()> {
    db.execute(
        "DELETE FROM main.settings WHERE key = 'mandate.sending.' || ?1",
        [mandate_id],
    )?;
    Ok(())
}

/// On opening the vault: the app ended before it knew what became of these collections.
pub(crate) fn recover_sending(db: &Connection) -> CoreResult<()> {
    let tx = db.unchecked_transaction()?;
    let rows: Vec<(i64, String)> = tx
        .prepare(
            "SELECT CAST(substr(key, length('mandate.sending.') + 1) AS INTEGER), value
             FROM main.settings WHERE key GLOB 'mandate.sending.*'",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (id, due) in rows {
        mark_unclear(&tx, id, due)?;
    }
    tx.commit()?;
    Ok(())
}

impl Vault {
    /// Before `d`, or its TAN, leaves for the bank.
    pub(crate) fn record_sending_debit(&self, d: &DebitSubmission) -> CoreResult<()> {
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        for id in &d.mandate_ids {
            tx.execute(
                "INSERT OR REPLACE INTO main.settings(key, value) VALUES ('mandate.sending.' || ?1, ?2)",
                params![id, d.job.collection_date],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The bank certainly did not take `d`. An older unclear collection stays as it is.
    pub(crate) fn withdraw_sending_debit(&self, d: &DebitSubmission) -> CoreResult<()> {
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        for id in &d.mandate_ids {
            forget_sending(&tx, *id)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Remembers the mandates of `d` as unclear.
    pub(crate) fn record_unclear_debit(&self, d: &DebitSubmission) -> CoreResult<()> {
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        for id in &d.mandate_ids {
            mark_unclear(&tx, *id, d.job.collection_date.clone())?;
        }
        tx.commit()?;
        Ok(())
    }
}

/// The mandate was collected for certain: nothing is unclear any more. Also noted when nothing was:
/// another device may still know of an unclear collection from before.
pub(crate) fn settle(db: &Connection, mandate_id: i64) -> CoreResult<()> {
    forget_sending(db, mandate_id)?;
    let mut m = read(db, mandate_id)?.unwrap_or_default();
    m.settled = next_stamp(&m);
    m.due.clear();
    write(db, mandate_id, &m)
}

/// Both sides reach the same result: what was open before the last settlement is over, of two open
/// markers the later due date counts.
fn merged(a: Marker, b: Marker) -> Marker {
    let settled = a.settled.max(b.settled);
    let open = [a, b]
        .into_iter()
        .filter(|m| !m.due.is_empty() && m.stamp > settled);
    let (due, stamp) = open.fold(Default::default(), |(due, stamp): (String, i64), m| {
        (due.max(m.due), stamp.max(m.stamp))
    });
    Marker {
        due,
        stamp,
        settled,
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
