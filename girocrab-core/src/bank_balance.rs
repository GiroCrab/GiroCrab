//! The last bank-reported account balance (#2602). Keep its provenance separate
//! from the display balance: imports and locally calculated values write that too.
use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::CoreResult;
use crate::vault::balances::booked_between;

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS bank_balance_observations (
    account_id INTEGER PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    fetched_ms INTEGER NOT NULL,
    balance_date TEXT NOT NULL,
    balance_cents INTEGER NOT NULL,
    currency TEXT NOT NULL
);";

/// A card zero is a bank balance only while the stored value still matches
/// the observation (#3419). Imports and local calculations can also write zero.
pub(crate) const REPORTED_CARD_ZERO: &str = "EXISTS (
    SELECT 1 FROM bank_balance_observations b
     WHERE b.account_id = a.id AND a.kind = 'credit_card' AND a.balance_cents = 0
       AND a.connection_id IS NOT NULL AND a.external_ref NOT LIKE 'moneymoney-db:%'
       AND a.balance_derived = 0 AND a.card_balance_derived = 0
       AND (a.balance_date, a.balance_cents, a.currency) = (b.balance_date, b.balance_cents, b.currency))";

/// The stored balance of account `a` has the stored holds in it: noted by the fetch that brought
/// both (#4439), for exactly this balance, so any other one ends it. Device-local: without the
/// note the holds count as outside, as for every bank.
pub(crate) const HOLDS_IN_BALANCE: &str = "EXISTS (
    SELECT 1 FROM settings s WHERE s.key = 'balance.holds_in.' || a.id
       AND s.value = a.balance_date || '|' || a.balance_cents || '|' || a.currency)";

/// Notes or forgets [`HOLDS_IN_BALANCE`] for the balance just stored.
pub(crate) fn note_holds(conn: &Connection, id: i64, holds_in: bool) -> CoreResult<()> {
    conn.execute(
        "DELETE FROM settings WHERE key = 'balance.holds_in.' || ?1",
        [id],
    )?;
    if holds_in {
        conn.execute(
            "INSERT INTO settings(key, value)
             SELECT 'balance.holds_in.' || id, balance_date || '|' || balance_cents || '|' || currency
               FROM accounts WHERE id = ?1",
            [id],
        )?;
    }
    Ok(())
}

/// The stored holds of every account with the note [`HOLDS_IN_BALANCE`].
pub(crate) fn noted_holds(conn: &Connection) -> CoreResult<HashMap<i64, String>> {
    let mut st = conn.prepare(&format!(
        "SELECT a.id, (SELECT IFNULL(group_concat(h.hold), '') FROM (
                    SELECT t.id || ':' || t.amount_cents || ':' || t.booking_date AS hold
                      FROM transactions t
                     WHERE t.account_id = a.id AND t.deleted_ms IS NULL
                       AND t.external_id LIKE 'pending-hold-%' ORDER BY t.id) h)
           FROM accounts a WHERE {HOLDS_IN_BALANCE}"
    ))?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// After a merge: a balance is only known to have the holds in it that it was fetched with, so
/// the note goes where the merge added, changed or removed one.
pub(crate) fn forget_changed_holds(
    conn: &Connection,
    before: &HashMap<i64, String>,
) -> CoreResult<()> {
    for (id, holds) in noted_holds(conn)? {
        if before.get(&id) != Some(&holds) {
            note_holds(conn, id, false)?;
        }
    }
    Ok(())
}

pub(crate) fn record(conn: &Connection, id: i64) -> CoreResult<()> {
    conn.execute(
        "INSERT INTO bank_balance_observations(account_id, fetched_ms, balance_date, balance_cents, currency)
         SELECT id, next_version_stamp(0), balance_date, balance_cents, currency FROM accounts WHERE id = ?1
         ON CONFLICT(account_id) DO UPDATE SET fetched_ms = next_version_stamp(fetched_ms),
             balance_date = excluded.balance_date, balance_cents = excluded.balance_cents,
             currency = excluded.currency",
        [id],
    )?;
    Ok(())
}

/// Whether the current stored balance is backed by a matching bank observation,
/// rather than a locally derived balance or a later import.
pub(crate) fn matches_stored(conn: &Connection, id: i64) -> CoreResult<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM bank_balance_observations b
           JOIN accounts a ON a.id = b.account_id
           WHERE a.id = ?1 AND a.balance_derived = 0 AND a.card_balance_derived = 0
             AND (a.balance_date, a.balance_cents, a.currency) =
                 (b.balance_date, b.balance_cents, b.currency))",
        [id],
        |r| r.get(0),
    )?)
}

/// A bank balance with the booked bookings around it, as of one day (#3770).
pub(crate) struct Reading {
    cents: i64,
    currency: String,
    date: String,
    /// Bookings after the balance's date: what the date says the balance does not cover yet.
    after: i64,
    /// All bookings.
    booked: i64,
}

fn reading(conn: &Connection, id: i64, today: &str) -> CoreResult<Option<Reading>> {
    let row = conn
        .query_row(
            "SELECT balance_cents, currency, balance_date FROM accounts
              WHERE id = ?1 AND kind NOT IN ('credit_card', 'brokerage', 'loan')",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?)),
        )
        .optional()?;
    let Some((cents, currency, date)) = row else {
        return Ok(None);
    };
    if !matches_stored(conn, id)? {
        return Ok(None);
    }
    Ok(Some(Reading {
        cents,
        currency,
        after: booked_between(conn, id, &date, Some(today))?,
        booked: booked_between(conn, id, "0001-01-01", Some(today))?,
        date,
    }))
}

/// The bank balances of a login before a fetch changes them, for [`date_current_balances`].
pub(crate) fn readings(
    conn: &Connection,
    connection_id: i64,
    today: &str,
) -> CoreResult<HashMap<i64, Reading>> {
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM accounts WHERE connection_id = ?1 AND deleted_ms IS NULL")?
        .query_map([connection_id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut out = HashMap::new();
    for id in ids {
        if let Some(r) = reading(conn, id, today)? {
            out.insert(id, r);
        }
    }
    Ok(out)
}

/// Some banks send the current amount with the date of an earlier booking day (#3770). Taken at
/// its word, that date adds the bookings since then a second time. Other banks really send an
/// older balance, so the date alone proves nothing: it is moved to `today` only if it contradicts
/// the previous balance plus the bookings this fetch brought, and the amount itself fits them.
/// Without such proof the bank's date stays.
pub(crate) fn date_current_balances(
    conn: &Connection,
    before: &HashMap<i64, Reading>,
    ids: impl Iterator<Item = i64>,
    today: &str,
) -> CoreResult<()> {
    for id in ids {
        let Some(old) = before.get(&id) else {
            continue;
        };
        let Some(new) = reading(conn, id, today)? else {
            continue;
        };
        let added = new.booked - old.booked;
        let expected = old.cents + old.after + added;
        if new.after == 0 || old.currency != new.currency || new.cents + new.after == expected {
            continue;
        }
        // Older bookings loaded only now can be in the previous balance already: without them the
        // bank's date may agree after all.
        let moved = booked_between(conn, id, &old.date, Some(today))?;
        if new.cents + new.after == old.cents + moved {
            continue;
        }
        // The second case: the previous balance was itself stored with too old a date.
        if new.cents == expected || new.cents == old.cents + added {
            conn.execute(
                "UPDATE accounts SET balance_date = ?2 WHERE id = ?1",
                params![id, today],
            )?;
            record(conn, id)?;
        }
    }
    Ok(())
}

/// Day (YYYY-MM-DD, UTC) of each account's last fetch that was stored, by
/// external ref. An account that is switched off or archived keeps its old day
/// while the login's sync time goes on.
pub(crate) fn last_fetch_days(
    conn: &Connection,
    connection_id: i64,
) -> CoreResult<HashMap<String, String>> {
    let mut st = conn.prepare(
        "SELECT a.external_ref, date(b.fetched_ms / 1000, 'unixepoch')
           FROM bank_balance_observations b JOIN accounts a ON a.id = b.account_id
          WHERE a.connection_id = ?1",
    )?;
    let rows = st.query_map([connection_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(crate) fn merge_attached(conn: &Connection, ids: &HashMap<i64, i64>) -> CoreResult<u32> {
    let mut read = conn.prepare(
        "SELECT b.account_id, b.fetched_ms, b.balance_date, b.balance_cents, b.currency
         FROM other.bank_balance_observations b JOIN other.accounts a ON a.id = b.account_id
         WHERE a.deleted_ms IS NULL AND a.connection_id IS NOT NULL AND a.balance_derived = 0
           AND (a.kind <> 'credit_card' OR (a.card_balance_derived = 0
                AND (a.balance_cents <> 0 OR a.external_ref NOT LIKE 'moneymoney-db:%')))
           AND (a.balance_date, a.balance_cents, a.currency) = (b.balance_date, b.balance_cents, b.currency)",
    )?;
    let mut rows = read.query([])?;
    let mut changed = 0;
    while let Some(row) = rows.next()? {
        let Some(&id) = ids.get(&row.get::<_, i64>(0)?) else {
            continue;
        };
        let ms: i64 = row.get(1)?;
        let date: String = row.get(2)?;
        let cents: i64 = row.get(3)?;
        let currency: String = row.get(4)?;
        // A tie on the fetch clock has the same winner in both merge directions.
        let won = conn.execute(
            "INSERT INTO bank_balance_observations(account_id, fetched_ms, balance_date, balance_cents, currency)
             SELECT id, ?2, ?3, ?4, ?5 FROM accounts
              WHERE id = ?1 AND deleted_ms IS NULL AND balance_derived = 0
                AND connection_id IS NOT NULL AND currency = ?5
             ON CONFLICT(account_id) DO UPDATE SET fetched_ms = excluded.fetched_ms,
                 balance_date = excluded.balance_date, balance_cents = excluded.balance_cents,
                 currency = excluded.currency
             WHERE (excluded.fetched_ms, excluded.balance_date, excluded.balance_cents)
                 > (fetched_ms, balance_date, balance_cents)",
            params![id, ms, date, cents, currency],
        )?;
        if won > 0 {
            // the other device's balance, also when it is the same amount of the same day
            note_holds(conn, id, false)?;
            changed += conn.execute(
                "UPDATE accounts SET balance_date = ?2, balance_cents = ?3, available_credit_cents = NULL,
                        card_balance_derived = 0, balance_unknown = 0
                 WHERE id = ?1 AND (balance_date <> ?2 OR balance_cents <> ?3
                                    OR card_balance_derived <> 0 OR balance_unknown <> 0)",
                params![id, date, cents],
            )? as u32;
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derived_card_observation_cannot_become_bank_backed_on_merge() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "ATTACH DATABASE ':memory:' AS other;
             CREATE TABLE accounts(id INTEGER PRIMARY KEY, deleted_ms INTEGER, connection_id INTEGER,
                 balance_derived INTEGER, card_balance_derived INTEGER, kind TEXT, external_ref TEXT,
                 balance_date TEXT, balance_cents INTEGER, currency TEXT, available_credit_cents INTEGER,
                 balance_unknown INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE other.accounts AS SELECT * FROM accounts;
             CREATE TABLE other.bank_balance_observations(account_id INTEGER PRIMARY KEY,
                fetched_ms INTEGER, balance_date TEXT, balance_cents INTEGER, currency TEXT);
             INSERT INTO accounts VALUES (1, NULL, 1, 0, 1, 'credit_card', 'card',
                '2025-04-03', -2000, 'EUR', NULL, 0);
             INSERT INTO other.accounts SELECT * FROM accounts;
             INSERT INTO other.bank_balance_observations VALUES (1, 10, '2025-04-03', -2000, 'EUR');",
        ).unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db.execute_batch("CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT)")
            .unwrap();
        let ids = HashMap::from([(1, 1)]);
        assert_eq!(merge_attached(&db, &ids).unwrap(), 0);
        let derived = || {
            db.query_row(
                "SELECT card_balance_derived FROM accounts WHERE id = 1",
                [],
                |r| r.get::<_, bool>(0),
            )
            .unwrap()
        };
        assert!(derived());
        // A genuine observation still wins, even with the same numerical value.
        db.execute("UPDATE other.accounts SET card_balance_derived = 0", [])
            .unwrap();
        assert_eq!(merge_attached(&db, &ids).unwrap(), 1);
        assert!(!derived());
    }

    #[test]
    fn merged_bank_balance_clears_unknown_flag() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "ATTACH DATABASE ':memory:' AS other;
             CREATE TABLE accounts(id INTEGER PRIMARY KEY, deleted_ms INTEGER, connection_id INTEGER,
                 balance_derived INTEGER, card_balance_derived INTEGER, kind TEXT, external_ref TEXT,
                 balance_date TEXT, balance_cents INTEGER, currency TEXT, available_credit_cents INTEGER,
                 balance_unknown INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE other.accounts AS SELECT * FROM accounts;
             CREATE TABLE other.bank_balance_observations(account_id INTEGER PRIMARY KEY,
                fetched_ms INTEGER, balance_date TEXT, balance_cents INTEGER, currency TEXT);
             INSERT INTO accounts VALUES (1, NULL, 1, 0, 0, 'checking', 'acc',
                '', 0, 'EUR', NULL, 1);
             INSERT INTO other.accounts VALUES (1, NULL, 1, 0, 0, 'checking', 'acc',
                '2026-12-24', 4200, 'EUR', NULL, 0);
             INSERT INTO other.bank_balance_observations VALUES (1, 100, '2026-12-24', 4200, 'EUR');",
        ).unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db.execute_batch("CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT)")
            .unwrap();
        assert_eq!(merge_attached(&db, &HashMap::from([(1, 1)])).unwrap(), 1);
        let (cents, date, unknown): (i64, String, bool) = db
            .query_row(
                "SELECT balance_cents, balance_date, balance_unknown FROM accounts WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!((cents, date.as_str(), unknown), (4200, "2026-12-24", false));
    }
}
