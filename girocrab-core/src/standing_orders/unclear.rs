//! New standing orders of which nobody knows whether the bank accepted them (#4314). Without a note
//! the user may create the same order again, and both run every month.
//!
//! Kept apart from the table `standing_orders`: every fetch replaces it, and an unclear order must not
//! count in the forecast. One setting per order, `standing_order.unclear.<account id>.<uuid>`, since
//! the bank has given it no number yet; the value is a [`Note`] as JSON.
//!
//! A note only moves on, `sending` → `open` → `settled`, so the vault merge needs no stamps: the later
//! state wins. `sending` says that the order is at the bank and its answer is missing. No front end
//! sees it and the merge leaves it alone, so it is removed while the bank waits for a TAN typed here
//! and executes nothing. If the app ends before the answer, the next `Vault::open` makes it `open`: the
//! vault lock rules out a session still running.
//!
//! An opened copy of the vault, such as a restored backup, makes it `open` too, even while the order is
//! still on its way. So a note is never removed at the end, only marked as `settled`, or the next merge
//! would bring the `open` one back.
//!
//! A clear answer of the bank settles a note, or the user. A fetch does not: an identical order that
//! existed before would look like the confirmation.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

use crate::connectors::StandingOrderJob;
use crate::error::{CoreError, CoreResult};
use crate::vault::Vault;

const PREFIX: &str = "standing_order.unclear.";

/// In the order a note goes through them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum State {
    Sending,
    Open,
    Settled,
}

#[derive(Serialize, Deserialize)]
struct Note {
    state: State,
    /// Dropped once settled: the merge needs only the state.
    #[serde(skip_serializing_if = "Option::is_none")]
    order: Option<SentStandingOrder>,
}

/// A new standing order as it was sent to the bank.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record, Serialize, Deserialize)]
pub struct SentStandingOrder {
    pub sent_ms: i64,
    pub recipient_name: String,
    pub recipient_iban: String,
    /// Positive = outgoing.
    pub amount_cents: i64,
    pub purpose: String,
    pub first_date: String,
    pub last_date: Option<String>,
    pub time_unit: String,
    pub interval: u32,
    pub exec_day: u32,
}

/// A new standing order that the bank may or may not have accepted.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record, Serialize, Deserialize)]
pub struct UnclearStandingOrder {
    /// The handle for [`Vault::settle_unclear_standing_order`].
    pub id: String,
    pub account_id: i64,
    pub order: SentStandingOrder,
}

struct Stored {
    account_id: i64,
    id: String,
    note: Note,
}

fn key(account_id: i64, id: &str) -> String {
    format!("{PREFIX}{account_id}.{id}")
}

/// The notes of `schema`. What is no note is left out, so it stops neither the opening nor a merge.
fn read(db: &Connection, schema: &str) -> CoreResult<Vec<Stored>> {
    let rows: Vec<(String, String)> = db
        .prepare(&format!(
            "SELECT key, value FROM {schema}.settings WHERE key GLOB '{PREFIX}*' ORDER BY key"
        ))?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let parse = |(key, value): (String, String)| {
        let (account_id, id) = key.strip_prefix(PREFIX)?.split_once('.')?;
        Some(Stored {
            account_id: account_id.parse().ok()?,
            id: id.into(),
            note: serde_json::from_str(&value).ok()?,
        })
    };
    Ok(rows.into_iter().filter_map(parse).collect())
}

/// By its id alone: a merge may have moved the note to another account since the order began.
fn find(db: &Connection, id: &str) -> CoreResult<Option<Stored>> {
    Ok(read(db, "main")?.into_iter().find(|n| n.id == id))
}

fn write(db: &Connection, n: &Stored) -> CoreResult<()> {
    let value = serde_json::to_string(&n.note)?;
    Vault::set_setting_inner(db, &key(n.account_id, &n.id), &value)
}

/// Only forward: another device may have settled the note while the order was still running here.
fn move_to(db: &Connection, mut n: Stored, state: State) -> CoreResult<()> {
    if n.note.state >= state {
        return Ok(());
    }
    n.note.state = state;
    if state == State::Settled {
        n.note.order = None;
    }
    write(db, &n)
}

/// On opening the vault: the app ended before it knew what became of these orders.
pub(crate) fn recover_sending(db: &Connection) -> CoreResult<()> {
    for n in read(db, "main")? {
        if n.note.state == State::Sending {
            move_to(db, n, State::Open)?;
        }
    }
    Ok(())
}

/// Notes the new standing order `id` of this account as `state`. An error for one that is about to be
/// sent, but was settled on another device while the bank waited here: a lost answer would leave no trace.
pub(super) fn record(
    db: &Connection,
    account_id: i64,
    id: &str,
    job: &StandingOrderJob,
    state: State,
) -> CoreResult<()> {
    if let Some(n) = find(db, id)? {
        if state == State::Sending && n.note.state == State::Settled {
            return Err(CoreError::invalid("standing order already settled"));
        }
        return move_to(db, n, state);
    }
    // the account may have become part of another one while the bank asked for the TAN
    let account_id = db
        .query_row(
            "SELECT id FROM accounts
             WHERE deleted_ms IS NULL AND (id = ?1 OR iban = nullif(?2, ''))
             ORDER BY id != ?1, id LIMIT 1",
            params![account_id, job.source_iban],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(account_id);
    let order = (state != State::Settled).then(|| SentStandingOrder {
        sent_ms: crate::dates::now_ms(),
        recipient_name: job.recipient_name.clone(),
        recipient_iban: job.recipient_iban.clone(),
        amount_cents: job.amount_cents,
        purpose: job.purpose.clone(),
        first_date: job.first_date.clone(),
        last_date: job.last_date.clone(),
        time_unit: job.time_unit.clone(),
        interval: job.interval,
        exec_day: job.exec_day,
    });
    let n = Stored {
        account_id,
        id: id.into(),
        note: Note { state, order },
    };
    write(db, &n)
}

/// The account `from` becomes part of `to`: its notes go with it.
pub(crate) fn pass_on(db: &Connection, from: i64, to: i64) -> CoreResult<()> {
    db.execute(
        "UPDATE OR IGNORE main.settings SET key = ?2 || substr(key, length(?1) + 1)
         WHERE substr(key, 1, length(?1)) = ?1",
        params![key(from, ""), key(to, "")],
    )?;
    Ok(())
}

/// Vault merge: per order the later state wins. `acc_map` maps the other vault's account ids to ours.
pub(crate) fn merge_attached(conn: &Connection, acc_map: &HashMap<i64, i64>) -> CoreResult<()> {
    let mine: HashMap<String, (i64, State)> = read(conn, "main")?
        .into_iter()
        .map(|n| (n.id, (n.account_id, n.note.state)))
        .collect();
    let mut folded = HashMap::new();
    for mut n in read(conn, "other")? {
        if n.note.state == State::Sending {
            continue;
        }
        n.account_id = match (mine.get(&n.id), acc_map.get(&n.account_id)) {
            (Some((_, state)), _) if *state >= n.note.state => continue,
            (Some((account_id, _)), _) => *account_id,
            // the other device may not know yet that this account became part of another one
            (None, Some(&account_id)) => {
                crate::sync_merge::twins::folded_account(conn, account_id, &mut folded)?
                    .unwrap_or(account_id)
            }
            (None, None) => continue,
        };
        write(conn, &n)?;
    }
    Ok(())
}

impl Vault {
    /// See [`record`].
    pub(crate) fn note_standing_order(
        &self,
        account_id: i64,
        id: &str,
        job: &StandingOrderJob,
        state: State,
    ) -> CoreResult<()> {
        let db = self.db()?;
        record(&db, account_id, id, job, state)
    }

    /// The bank does not create the new standing order `id` before the next step from here. An `open`
    /// note stays.
    pub(crate) fn withdraw_standing_order(&self, id: &str) -> CoreResult<()> {
        let db = self.db()?;
        if let Some(n) = find(&db, id)?.filter(|n| n.note.state == State::Sending) {
            db.execute(
                "DELETE FROM main.settings WHERE key = ?1",
                [key(n.account_id, id)],
            )?;
        }
        Ok(())
    }
}

#[uniffi::export]
impl Vault {
    /// New standing orders of the given accounts (empty = all) that the bank may or may not have
    /// accepted, the oldest first. They are in neither [`Vault::list_standing_orders`] nor the forecast.
    pub fn list_unclear_standing_orders(
        &self,
        account_ids: Vec<i64>,
    ) -> Result<Vec<UnclearStandingOrder>, CoreError> {
        let db = self.db()?;
        let live: HashSet<i64> = db
            .prepare("SELECT id FROM accounts WHERE deleted_ms IS NULL")?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        let mut open: Vec<UnclearStandingOrder> = read(&db, "main")?
            .into_iter()
            .filter(|n| n.note.state == State::Open && live.contains(&n.account_id))
            .filter(|n| account_ids.is_empty() || account_ids.contains(&n.account_id))
            .filter_map(|n| {
                Some(UnclearStandingOrder {
                    id: n.id,
                    account_id: n.account_id,
                    order: n.note.order?,
                })
            })
            .collect();
        open.sort_by(|a, b| (a.order.sent_ms, &a.id).cmp(&(b.order.sent_ms, &b.id)));
        Ok(open)
    }

    /// The user has checked with the bank what became of this order. Nothing is sent, and the note
    /// does not come back from another device.
    pub fn settle_unclear_standing_order(&self, id: String) -> Result<(), CoreError> {
        let db = self.db()?;
        match find(&db, &id)? {
            Some(n) if n.note.state == State::Open => move_to(&db, n, State::Settled),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests;
