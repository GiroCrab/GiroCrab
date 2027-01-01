//! Collections of which nobody knows whether the bank accepted them: the connection dropped after
//! sending, the bank executed them and the vault could not store it, or they are in an imported file
//! that is not due yet.
//!
//! Kept apart from `last_collected`, which decides the sequence type and blocks a one-off mandate:
//! an unclear collection must change neither. One setting per mandate, `mandate.unclear.<id>`, with an
//! entry per due date: `<due date> <stamp ms> open|settled`, joined by `,`. The mandate's next certain
//! collection settles the entries this device knew when that order began. One that another device
//! noted after the entry known here stays open: that is another collection, and the user has not been told.
//!
//! A deleted mandate, also one that got another reference, leaves its marker under account and reference
//! (`KEPT`, with the stamp of the deletion): the id is gone, and a copy that another device edited later comes back.
//!
//! While a collection is at the bank and its answer is missing, `mandate.sending.<id>` = `<due date>`
//! says so. No front end sees it and the vault merge leaves it alone. If the app ends before the answer,
//! the next `Vault::open` makes it an unclear collection: the vault lock rules out a session still running.

use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{BTreeMap, HashMap};

use crate::connectors::DebitSubmission;
use crate::dates::{days, iso, next_version_stamp, today, today_iso};
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;
use crate::vault::Vault;

/// The marker of a row of `mandates`, for [`dues`].
pub(super) const MARKER_COLUMN: &str = "(SELECT value FROM settings
      WHERE key = 'mandate.unclear.' || mandates.id)";

/// The due dates that are unclear and have not passed, the latest one last.
pub(super) fn dues(marker: &str, last_collected: Option<&str>) -> Vec<String> {
    open_dues(&parse(marker), last_collected)
}

fn open_dues(marker: &Marker, last_collected: Option<&str>) -> Vec<String> {
    let today = today_iso();
    marker
        .iter()
        .filter(|(due, (_, open))| *open && **due >= today && Some(due.as_str()) != last_collected)
        .map(|(due, _)| due.clone())
        .collect()
}

/// By due date: when this was noted, and whether it is still open.
type Marker = BTreeMap<String, (i64, bool)>;

fn parse(value: &str) -> Marker {
    let entry = |entry: &str| {
        let mut parts = entry.split(' ');
        let (due, stamp, state) = (parts.next()?, parts.next()?, parts.next()?);
        Some((due.to_string(), (stamp.parse().ok()?, state == "open")))
    };
    value.split(',').filter_map(entry).collect()
}

fn read(db: &Connection, mandate_id: i64) -> CoreResult<Marker> {
    let value: Option<String> = db
        .query_row(
            "SELECT value FROM main.settings WHERE key = 'mandate.unclear.' || ?1",
            [mandate_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(value.as_deref().map(parse).unwrap_or_default())
}

fn text(marker: &Marker) -> String {
    let entry = |(due, (stamp, open)): (&String, &(i64, bool))| {
        format!("{due} {stamp} {}", if *open { "open" } else { "settled" })
    };
    marker.iter().map(entry).collect::<Vec<_>>().join(",")
}

fn write(db: &Connection, mandate_id: i64, marker: &Marker) -> CoreResult<()> {
    db.execute(
        "INSERT INTO main.settings(key, value) VALUES ('mandate.unclear.' || ?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![mandate_id, text(marker)],
    )?;
    Ok(())
}

/// A stamp newer than the stored ones, even if they came from a clock that ran ahead.
fn next_stamp(marker: &Marker) -> i64 {
    next_version_stamp(marker.values().map(|(stamp, _)| *stamp).max().unwrap_or(0))
}

fn mark_unclear(db: &Connection, mandate_id: i64, due: String) -> CoreResult<()> {
    add_unclear(db, mandate_id, due.clone())?;
    forget_sending(db, mandate_id, &due)
}

/// What is long over needs no entry any more. Not right after the due date: the clock may be
/// days ahead, and the entry of a collection still due would be gone for good.
fn oldest() -> String {
    iso(today() + days(-30))
}

fn add_unclear(db: &Connection, mandate_id: i64, due: String) -> CoreResult<()> {
    let mut marker = read(db, mandate_id)?;
    marker.retain(|due, _| *due >= oldest());
    let stamp = next_stamp(&marker);
    marker.insert(due, (stamp, true));
    write(db, mandate_id, &marker)
}

/// The mandate is in an imported file due on `due`, unless that collection is known to be certain.
/// Another collection of the mandate may be at the bank right now: its note stays.
pub(super) fn mark_imported(db: &Connection, mandate_id: i64, due: &str) -> CoreResult<()> {
    let certain: bool = db.query_row(
        "SELECT COALESCE(last_collected >= ?2, 0) FROM main.mandates WHERE id = ?1",
        params![mandate_id, due],
        |r| r.get(0),
    )?;
    if certain {
        return Ok(());
    }
    add_unclear(db, mandate_id, due.into())
}

/// Only the note for `due`: a collection with another due date may still be at the bank.
fn forget_sending(db: &Connection, mandate_id: i64, due: &str) -> CoreResult<()> {
    db.execute(
        "DELETE FROM main.settings WHERE key = 'mandate.sending.' || ?1 AND value = ?2",
        params![mandate_id, due],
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

/// What is known of the collections of one mandate.
pub(crate) struct CollectionStatus {
    last_collected: Option<String>,
    /// The entries that are open.
    open: Marker,
}

impl Vault {
    pub(crate) fn collection_status(
        &self,
        mandate_ids: impl IntoIterator<Item = i64>,
    ) -> CoreResult<HashMap<i64, CollectionStatus>> {
        let db = self.db()?;
        let mut known = HashMap::new();
        for id in mandate_ids {
            let last_collected = db
                .query_row(
                    "SELECT last_collected FROM main.mandates WHERE id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(last_collected) = last_collected else {
                continue;
            };
            let mut open = read(&db, id)?;
            open.retain(|_, (_, open)| *open);
            let status = CollectionStatus {
                last_collected,
                open,
            };
            known.insert(id, status);
        }
        Ok(known)
    }

    /// Right before `d` leaves for the bank: refuses if a mandate is gone or has a collection, certain
    /// or unclear, that was not known when the order was started, or if it would no longer give the
    /// collection that is about to leave (another debtor, IBAN or creditor ID, not active any more).
    pub(crate) fn ensure_collections_unchanged(&self, d: &DebitSubmission) -> CoreResult<()> {
        let now = self.collection_status(d.mandate_ids.iter().copied())?;
        let same = d.mandate_ids.iter().all(|id| {
            let (Some(now), Some(known)) = (now.get(id), d.known.get(id)) else {
                return false;
            };
            now.last_collected == known.last_collected
                && open_dues(&now.open, now.last_collected.as_deref())
                    .iter()
                    .all(|due| known.open.contains_key(due))
        });
        // not `invalid`: nothing was entered wrongly
        let changed = |message: &str| {
            Err(CoreError::BankingBlocked {
                message: message.into(),
            })
        };
        if !same {
            return changed(tr(
                "Der Status eines Mandats hat sich geändert. Bitte die Auswahl prüfen.",
            ));
        }
        let mut still_right = d.mandate_ids.len() == d.job.collections.len();
        for (id, collection) in d.mandate_ids.iter().zip(&d.job.collections) {
            still_right &= match self.mandate(*id)? {
                Some(m) => {
                    m.still_gives(collection, &d.job)
                        && self.creditor_id(m.account_id)? == d.job.creditor_id
                }
                None => false,
            };
        }
        if !still_right {
            return changed(tr(
                "Die Mandate haben sich seit dem Erzeugen der Dateien geändert. Bitte die Dateien neu erzeugen.",
            ));
        }
        Ok(())
    }

    /// Before `d`, or its TAN, leaves for the bank, and at each question about its approval: writes only what is missing.
    pub(crate) fn record_sending_debit(&self, d: &DebitSubmission) -> CoreResult<()> {
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        for id in &d.mandate_ids {
            tx.execute(
                "INSERT INTO main.settings(key, value) VALUES ('mandate.sending.' || ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value WHERE value <> excluded.value",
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
            forget_sending(&tx, *id, &d.job.collection_date)?;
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

/// The mandate was collected for certain with the due date `collected`: settles that date, which the
/// session itself may have noted before a late answer, and what was `known` to be unclear when the order
/// began and has not been noted anew since. Marked by hand (`None`), only the date of that file.
pub(crate) fn settle(
    db: &Connection,
    mandate_id: i64,
    collected: &str,
    known: Option<&CollectionStatus>,
) -> CoreResult<()> {
    let settles = |due: &String, entry: &(i64, bool)| {
        due == collected || known.is_some_and(|k| k.open.get(due) == Some(entry))
    };
    forget_sending(db, mandate_id, collected)?;
    let mut marker = read(db, mandate_id)?;
    let stamp = next_stamp(&marker);
    let mut changed = false;
    for (due, entry) in &mut marker {
        if entry.1 && settles(due, entry) {
            // Another due date: just above the entry this device knew, so that one another device
            // noted since, unknown here, wins the merge.
            let stamp = if due == collected {
                stamp
            } else {
                entry.0.saturating_add(1)
            };
            *entry = (stamp, false);
            changed = true;
        }
    }
    if changed {
        write(db, mandate_id, &marker)?;
    }
    Ok(())
}

/// Per due date the newer entry, on an equal stamp the open one: a warning too many does no harm.
fn merged(mut a: Marker, b: Marker) -> Marker {
    for (due, theirs) in b {
        let mine = a.entry(due).or_insert(theirs);
        *mine = (*mine).max(theirs);
    }
    a
}

const KEPT: &str = "mandate.unclear.deleted.";

fn kept_key(account: i64, reference: &str) -> String {
    format!("{KEPT}{account}.{reference}")
}

/// Stamp of the deletion and marker, from `<stamp>|<marker>`.
fn parse_kept(value: &str) -> Option<(i64, Marker)> {
    let (until, marker) = value.split_once('|')?;
    Some((until.parse().ok()?, parse(marker)))
}

/// Account, reference and what is kept of each deleted mandate in the vault `schema`.
fn all_kept(db: &Connection, schema: &str) -> CoreResult<Vec<(i64, String, i64, Marker)>> {
    let rows: Vec<(String, String)> = db
        .prepare(&format!(
            "SELECT key, value FROM {schema}.settings WHERE key GLOB '{KEPT}*'"
        ))?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let kept = |(key, value): (String, String)| {
        let (account, reference) = key.strip_prefix(KEPT)?.split_once('.')?;
        let (until, marker) = parse_kept(&value)?;
        Some((account.parse().ok()?, reference.to_string(), until, marker))
    };
    Ok(rows.into_iter().filter_map(kept).collect())
}

/// The mandate was deleted with the stamp `until`: its marker stays for a copy that comes back.
fn keep(
    db: &Connection,
    account: i64,
    reference: &str,
    until: i64,
    marker: Marker,
) -> CoreResult<()> {
    let key = kept_key(account, reference);
    let known: Option<String> = db
        .query_row(
            "SELECT value FROM main.settings WHERE key = ?1",
            [&key],
            |r| r.get(0),
        )
        .optional()?;
    let (stamp, old) = known.as_deref().and_then(parse_kept).unwrap_or_default();
    let mut marker = merged(old, marker);
    marker.retain(|due, _| *due >= oldest());
    let value = format!("{}|{}", stamp.max(until), text(&marker));
    if marker.is_empty() {
        db.execute("DELETE FROM main.settings WHERE key = ?1", [key])?;
    } else if known.as_ref() != Some(&value) {
        db.execute(
            "INSERT OR REPLACE INTO main.settings(key, value) VALUES (?1, ?2)",
            [key, value],
        )?;
    }
    Ok(())
}

/// The same for the mandate `mandate_id` of this vault.
pub(super) fn keep_of(
    db: &Connection,
    mandate_id: i64,
    account: i64,
    reference: &str,
    until: i64,
) -> CoreResult<()> {
    keep(db, account, reference, until, read(db, mandate_id)?)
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
        match find(conn, *account, &reference)? {
            Some((id, _)) => add(conn, id, parse(&value))?,
            // deleted here
            None => {
                if let Some((until, _)) = super::merge::deletion(conn, *account, &reference)? {
                    keep(conn, *account, &reference, until, parse(&value))?;
                }
            }
        }
    }
    for (account, reference, until, marker) in all_kept(conn, "other")? {
        if let Some(account) = acc_map.get(&account) {
            keep(conn, *account, &reference, until, marker)?;
        }
    }
    // a mandate entered again after the deletion is another one
    for (account, reference, until, marker) in all_kept(conn, "main")? {
        if let Some((id, created)) = find(conn, account, &reference)?
            && created < until
        {
            add(conn, id, marker)?;
        }
    }
    Ok(())
}

/// Id and creation of the mandate under this key.
fn find(conn: &Connection, account: i64, reference: &str) -> CoreResult<Option<(i64, i64)>> {
    Ok(conn
        .query_row(
            "SELECT id, created_ms FROM main.mandates WHERE account_id = ?1 AND reference = ?2",
            params![account, reference],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

fn add(conn: &Connection, mandate_id: i64, theirs: Marker) -> CoreResult<()> {
    let mine = read(conn, mandate_id)?;
    let new = merged(mine.clone(), theirs);
    if new != mine {
        write(conn, mandate_id, &new)?;
    }
    Ok(())
}
