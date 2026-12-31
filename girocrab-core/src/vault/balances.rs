//! Running balance in the booking list (GiroCrab/GiroCrab#577): the balance
//! after each booking and at the end of each day, so imports and syncs can be
//! checked against the bank statement.
//!
//! Like `balance_history` it walks back from the current balance, so the
//! newest value is the sidebar balance and each step is one booking. It always
//! covers every booking of the chosen accounts, whatever the list filter hides.
//! Within a day the walk follows the list order (`id`), which need not be the
//! bank's; the end-of-day value does not depend on it.
//!
//! Which bookings move the balance (`counts_sql`) follows how it is kept: a
//! balance from the bank excludes pending bookings and is as of `balance_date`
//! (later bookings are added); a computed one (`balance_derived`) counts
//! pending bookings, only the account currency and, with an opening balance
//! (#212), only bookings from its date on. Before that date the balance is
//! unknown: those days get none. A card balance calculated by the connector
//! has a date like a bank balance, but includes active holds (#3420). So does a
//! balance the fetch noted as one with holds (#4439).

use std::collections::HashMap;

use rusqlite::{Connection, params, params_from_iter};

use super::PENDING_SQL;
use crate::bank_balance::{HOLDS_IN_BALANCE, REPORTED_CARD_ZERO};
use crate::error::CoreError;
use crate::models::{Booking, BookingBalance, DailyBalance};
use crate::opening_balance::DERIVED_SQL;
use crate::vault::accounts::IN_TOTAL_SQL;

/// Tables `counts_sql` reads: a booking `t`, its account `a` and its opening balance `o`.
pub(crate) const COUNTED_FROM: &str = "FROM transactions t JOIN accounts a ON a.id = t.account_id
     LEFT JOIN opening_balances o ON o.account_id = a.id AND o.opening_cents IS NOT NULL";

/// Moving a dated balance forward and walking it back must count the same
/// rows. Only the calculated card amount already includes pending holds.
fn counts_for_synced_balance_sql() -> String {
    format!("(NOT ({PENDING_SQL}) OR (a.kind = 'credit_card' AND a.card_balance_derived = 1))")
}

/// A hold the bank balance of its account already has in it, whatever the balance's date
/// ([`HOLDS_IN_BALANCE`], #4439). Walking back takes it out on its day, moving forward must not
/// add it again.
fn hold_in_balance_sql() -> String {
    format!(
        "(t.external_id LIKE 'pending-hold-%' AND a.card_balance_derived = 0 AND {HOLDS_IN_BALANCE})"
    )
}

/// SQL condition over `COUNTED_FROM`: booking `t` moves the balance of its account.
/// Only bookings in the account's own currency (or empty currency) ever move its balance (#2335).
pub(crate) fn counts_sql() -> String {
    format!(
        "((t.currency = '' OR upper(t.currency) = upper(a.currency))
          AND CASE WHEN {DERIVED_SQL}
                   THEN (o.opening_date IS NULL OR o.opening_date = '' OR t.booking_date >= o.opening_date)
                   ELSE ({} OR {}) END
          AND NOT (t.external_id LIKE 'pending-%' AND EXISTS (
              SELECT 1 FROM bank_connections c WHERE c.id = a.connection_id
                  AND c.connector = 'enablebanking:amazonvisa')))",
        counts_for_synced_balance_sql(),
        hold_in_balance_sql()
    )
}

/// Sum of the counted bookings after a synced balance's date: what
/// moves that balance to the newest booking the list shows. 0 without a full date.
pub(crate) fn booked_after(
    db: &Connection,
    account_id: i64,
    balance_date: &str,
) -> Result<i64, CoreError> {
    booked_between(db, account_id, balance_date, None)
}

/// As [`booked_after`], up to `until` (inclusive): what moves a bank balance to that day. The
/// histories end today, so a booking the bank dates later must not be part of today's value.
/// Older rows can include a time. Compare against the next day's start so the whole
/// balance day is already covered and the whole last day is included.
pub(crate) fn booked_between(
    db: &Connection,
    account_id: i64,
    balance_date: &str,
    until: Option<&str>,
) -> Result<i64, CoreError> {
    let date = balance_date.trim();
    if date.len() != 10 {
        return Ok(0);
    }
    Ok(db.query_row(
        &format!(
            "SELECT COALESCE(SUM(t.amount_cents), 0)
               FROM transactions t JOIN accounts a ON a.id = t.account_id
              WHERE t.account_id = ?1 AND t.booking_date >= date(?2, '+1 day')
                AND (?3 IS NULL OR t.booking_date < date(?3, '+1 day'))
                AND t.deleted_ms IS NULL AND {}
                AND (t.currency = '' OR upper(t.currency) = upper(a.currency))",
            counts_for_synced_balance_sql()
        ),
        params![account_id, date, until],
        |r| r.get(0),
    )?)
}

/// The holds a balance has in it ([`hold_in_balance_sql`]) that are dated after `day`: like
/// bookings the bank dates later, they are no part of that day's balance.
pub(crate) fn holds_in_balance_after(
    db: &Connection,
    account_id: i64,
    day: &str,
) -> Result<i64, CoreError> {
    Ok(db.query_row(
        &format!(
            "SELECT COALESCE(SUM(t.amount_cents), 0)
               FROM transactions t JOIN accounts a ON a.id = t.account_id
              WHERE t.account_id = ?1 AND t.booking_date >= date(?2, '+1 day')
                AND t.deleted_ms IS NULL AND {}
                AND (t.currency = '' OR upper(t.currency) = upper(a.currency))",
            hold_in_balance_sql()
        ),
        params![account_id, day],
        |r| r.get(0),
    )?)
}

/// Per booking day the sum of the bookings of `ids` after `after` (up to `until`) that move their
/// balances: the same ones as in the list's running balance (#577), so a computed balance counts
/// pending ones and starts at its opening date.
pub(crate) fn booked_per_day(
    db: &Connection,
    ids: &[i64],
    after: &str,
    until: Option<&str>,
) -> Result<HashMap<String, i64>, CoreError> {
    if ids.is_empty() {
        return Ok(Default::default());
    }
    let list = (0..ids.len())
        .map(|n| format!("?{}", n + 3))
        .collect::<Vec<_>>()
        .join(",");
    let mut stmt = db.prepare(&format!(
        "SELECT substr(t.booking_date, 1, 10), SUM(t.amount_cents) {COUNTED_FROM}
          WHERE t.account_id IN ({list}) AND t.booking_date >= date(?1, '+1 day')
            AND (?2 IS NULL OR t.booking_date < date(?2, '+1 day'))
            AND t.deleted_ms IS NULL AND {}
          GROUP BY substr(t.booking_date, 1, 10)",
        counts_sql()
    ))?;
    let args: Vec<rusqlite::types::Value> =
        [after.to_string().into(), until.map(str::to_string).into()]
            .into_iter()
            .chain(ids.iter().map(|&i| i.into()))
            .collect();
    let rows = stmt.query_map(rusqlite::params_from_iter(args), |r| {
        Ok((r.get(0)?, r.get(1)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Per account the sum of counted bookings after `after` (up to `until`), using the exact
/// same `COUNTED_FROM` and `counts_sql()` as `booked_per_day` / `balance_history`.
pub(crate) fn sum_counted_per_account(
    db: &Connection,
    ids: &[i64],
    after: &str,
    until: Option<&str>,
) -> Result<HashMap<i64, i64>, CoreError> {
    if ids.is_empty() || until.is_some_and(|u| after >= u) {
        return Ok(HashMap::new());
    }
    let list = (0..ids.len())
        .map(|n| format!("?{}", n + 3))
        .collect::<Vec<_>>()
        .join(",");
    let mut stmt = db.prepare(&format!(
        "SELECT t.account_id, COALESCE(SUM(t.amount_cents), 0) {COUNTED_FROM}
          WHERE t.account_id IN ({list}) AND t.booking_date >= date(?1, '+1 day')
            AND (?2 IS NULL OR t.booking_date < date(?2, '+1 day'))
            AND t.deleted_ms IS NULL AND {}
          GROUP BY t.account_id",
        counts_sql()
    ))?;
    let args: Vec<rusqlite::types::Value> =
        [after.to_string().into(), until.map(str::to_string).into()]
            .into_iter()
            .chain(ids.iter().map(|&i| i.into()))
            .collect();
    let rows = stmt.query_map(rusqlite::params_from_iter(args), |r| {
        Ok((r.get(0)?, r.get(1)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// A card whose read zero is a genuine one, never shown as an open amount
/// (`derives_open_card_balance`).
const GENUINE_CARD_ZERO_SQL: &str = "EXISTS (SELECT 1 FROM bank_connections c
     WHERE c.id = a.connection_id AND c.connector IN ('advanzia', 'advanzia:gebuhrenfrei', 'airplus'))";

/// What the walk needs of one chosen account.
struct Chosen {
    id: i64,
    /// Current balance, moved to today for a bank balance of an older date.
    balance: i64,
    /// Opening date of a computed balance; `""` = none or before the first booking.
    opening: String,
}

/// Accounts the balance sums, as in `balance_history`: one account in any
/// currency, several (or all counted ones) only in EUR. Depots and Sachwerte
/// (market value) and loans (anchored outstanding amount) are left out: their
/// balance does not follow their bookings. Reads only the account rows, not
/// the counts `list_accounts` adds.
fn chosen(db: &Connection, ids: &[i64]) -> Result<Vec<Chosen>, CoreError> {
    let excluded = crate::user_groups::excluded_from_total(db)?;
    let mut stmt = db.prepare_cached(&format!(
        "SELECT a.id, a.kind = 'credit_card', a.currency = 'EUR', a.balance_cents, a.balance_date,
                {DERIVED_SQL},
                CASE WHEN {DERIVED_SQL} THEN IFNULL(o.opening_date, '') ELSE '' END,
                {IN_TOTAL_SQL}, a.user_group_uuid,
                a.card_balance_derived OR {REPORTED_CARD_ZERO} OR {GENUINE_CARD_ZERO_SQL}
           FROM accounts a
           LEFT JOIN opening_balances o ON o.account_id = a.id AND o.opening_cents IS NOT NULL
           LEFT JOIN user_groups g ON g.uuid = a.user_group_uuid AND g.deleted_ms IS NULL
          WHERE a.deleted_ms IS NULL AND a.balance_unknown = 0
            AND a.kind NOT IN ('brokerage', 'loan')"
    ))?;
    let single = ids.len() == 1;
    let today = crate::dates::today_iso();
    let mut out = Vec::new();
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        let wanted = if ids.is_empty() {
            r.get::<_, bool>(7)?
                && !r
                    .get::<_, Option<String>>(8)?
                    .is_some_and(|g| excluded.contains(&g))
        } else {
            ids.contains(&id)
        };
        if !wanted || !(single || r.get::<_, bool>(2)?) {
            continue;
        }
        let (derived, dated_card_balance): (bool, bool) = (r.get(5)?, r.get(9)?);
        let mut balance: i64 = r.get(3)?;
        if !derived {
            let mut date: String = r.get(4)?;
            // An unconfirmed zero stands for the open amount, as in `bank_balance_today`: it is
            // the sum of the bookings up to today, only later ones move it (#4440). A dated
            // zero (derived or reported) moves forward from its date.
            if r.get::<_, bool>(1)? && balance == 0 && !dated_card_balance {
                balance =
                    crate::connectors::card_open_balance_until(db, id, Some(&today))?.unwrap_or(0);
                date.clone_from(&today);
            }
            balance += booked_after(db, id, &date)?;
        }
        out.push(Chosen {
            id,
            balance,
            opening: r.get(6)?,
        });
    }
    Ok(out)
}

/// Balances for one page of `list_transactions` (sorted newest first), read
/// under the same lock as the page. Only the page's days are walked: what is
/// newer comes from one SQL sum, so deep pages stay as cheap as the first.
pub(crate) fn page_balances(
    db: &Connection,
    account_ids: &[i64],
    page: &[Booking],
) -> Result<(Vec<BookingBalance>, Vec<DailyBalance>), CoreError> {
    let (Some(newest), Some(oldest)) = (page.first(), page.last()) else {
        return Ok((Vec::new(), Vec::new()));
    };
    let (newest, oldest) = (newest.booking_date.as_str(), oldest.booking_date.as_str());
    let chosen = chosen(db, account_ids)?;
    if chosen.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    // before the latest opening date the sum misses that account's balance
    let known_from = chosen
        .iter()
        .map(|c| c.opening.as_str())
        .max()
        .unwrap_or("");

    // `?{first}`, `?{first+1}`, … for the chosen account ids
    let ids = |first: usize| {
        (0..chosen.len())
            .map(|n| format!("?{}", n + first))
            .collect::<Vec<_>>()
            .join(",")
    };
    let id_args = || chosen.iter().map(|c| rusqlite::types::Value::from(c.id));
    let counts = counts_sql();
    // balance at the end of the page's newest day
    let newer: i64 = db.query_row(
        &format!(
            "SELECT COALESCE(SUM(t.amount_cents), 0) {COUNTED_FROM}
              WHERE t.account_id IN ({}) AND t.booking_date > ?1 AND t.deleted_ms IS NULL AND {counts}",
            ids(2)
        ),
        params_from_iter(std::iter::once(newest.to_string().into()).chain(id_args())),
        |r| r.get(0),
    )?;
    let mut running = chosen.iter().map(|c| c.balance).sum::<i64>() - newer;

    let mut stmt = db.prepare(&format!(
        "SELECT t.id, t.booking_date, t.amount_cents, {PENDING_SQL}, {counts}
           {COUNTED_FROM}
          WHERE t.account_id IN ({}) AND t.booking_date >= ?1 AND t.booking_date <= ?2
            AND t.deleted_ms IS NULL
          ORDER BY t.booking_date DESC, t.id DESC",
        ids(3)
    ))?;
    let args: Vec<rusqlite::types::Value> = [oldest, newest]
        .into_iter()
        .map(|d| d.to_string().into())
        .chain(id_args())
        .collect();
    let mut rows = stmt.query(params_from_iter(args))?;

    let mut days: Vec<&str> = page.iter().map(|b| b.booking_date.as_str()).collect();
    days.dedup();
    let known = |date: &str| date >= known_from;
    let mut day_balances = Vec::new();
    let mut end_of = |day: &str, cents: i64| {
        if known(day) {
            day_balances.push(DailyBalance {
                date: day.to_string(),
                balance_cents: cents,
            });
        }
    };
    let mut after: HashMap<i64, i64> = HashMap::new();
    let mut next_day = 0;
    while let Some(r) = rows.next()? {
        let date: String = r.get(1)?;
        // a day's end: before its own bookings are walked back
        while next_day < days.len() && days[next_day] >= date.as_str() {
            end_of(days[next_day], running);
            next_day += 1;
        }
        if !r.get::<_, bool>(3)? {
            after.insert(r.get(0)?, running);
        }
        if r.get::<_, bool>(4)? {
            running -= r.get::<_, i64>(2)?;
        }
    }
    for day in &days[next_day..] {
        end_of(day, running);
    }

    let balances = page
        .iter()
        .filter(|b| known(&b.booking_date))
        .filter_map(|b| {
            after.get(&b.id).map(|&cents| BookingBalance {
                booking_id: b.id,
                balance_cents: cents,
            })
        })
        .collect();
    Ok((balances, day_balances))
}

#[cfg(test)]
mod tests;
