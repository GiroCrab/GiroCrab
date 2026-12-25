//! The last bank-reported account balance (#2602). Keep its provenance separate
//! from the display balance: imports and locally calculated values write that too.
use std::collections::HashMap;

use rusqlite::{Connection, params};

use crate::error::CoreResult;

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

pub(crate) fn record(conn: &Connection, id: i64, ms: i64) -> CoreResult<()> {
    conn.execute(
        "INSERT INTO bank_balance_observations(account_id, fetched_ms, balance_date, balance_cents, currency)
         SELECT id, ?2, balance_date, balance_cents, currency FROM accounts WHERE id = ?1
         ON CONFLICT(account_id) DO UPDATE SET fetched_ms = max(fetched_ms + 1, excluded.fetched_ms),
             balance_date = excluded.balance_date, balance_cents = excluded.balance_cents,
             currency = excluded.currency",
        params![id, ms],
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
