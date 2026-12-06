//! Automatic interest credits for offline savings accounts (GiroCrab/GiroCrab#1785).
//!
//! A user configures a nominal rate p.a., a credit interval and a start date on
//! an offline account of kind `savings`. Interest accrues day by day
//! (actual/365) on the account balance and is booked at each period end as an
//! ordinary booking ("Zinsgutschrift") in the same account, so it compounds
//! and the balance stays `opening balance + Σ bookings`.
//!
//! Booked credits are history: changing the rate later only affects the
//! interest that is not booked yet. Each credit's `external_id` is derived
//! from the account key and the credit date, so two devices that compute the
//! same credit create the same booking and the vault merge keeps one.

use std::collections::HashMap;

use jiff::civil::Date;
use rusqlite::{Connection, OptionalExtension, params};

use crate::dates::{add_days, days_between, iso, parse_iso, today};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};
use crate::models::AccountKind;
use crate::schema::has_table;
use crate::vault::Vault;

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS savings_terms (
    account_id INTEGER PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    rate_ppm   INTEGER NOT NULL,                     -- nominal rate p.a. in millionths (3.5 % = 35000)
    interval   TEXT    NOT NULL DEFAULT 'monthly',   -- monthly | quarterly | yearly
    start_date TEXT    NOT NULL,                     -- YYYY-MM-DD, first day of the accrual
    active     INTEGER NOT NULL DEFAULT 1,           -- 0 = interest switched off (syncs like an edit)
    updated_ms INTEGER NOT NULL DEFAULT 0            -- newest edit wins on merge
);";

/// Highest accepted savings rate (100 % p.a.).
const MAX_RATE_PPM: i64 = 1_000_000;

/// How often the accrued interest is booked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SavingsInterval {
    #[default]
    Monthly,
    Quarterly,
    Yearly,
}

impl SavingsInterval {
    pub fn as_str(&self) -> &'static str {
        match self {
            SavingsInterval::Monthly => "monthly",
            SavingsInterval::Quarterly => "quarterly",
            SavingsInterval::Yearly => "yearly",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "monthly" => Some(SavingsInterval::Monthly),
            "quarterly" => Some(SavingsInterval::Quarterly),
            "yearly" => Some(SavingsInterval::Yearly),
            _ => None,
        }
    }
}

/// What the user configures for the automatic interest credits.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SavingsSetup {
    /// Nominal rate p.a. in millionths (3.5 % = 35_000).
    pub rate_ppm: i64,
    pub interval: SavingsInterval,
    /// `YYYY-MM-DD`; interest accrues from this day on.
    pub start_date: String,
}

/// Computed state of an offline savings account.
#[derive(Debug, Clone, PartialEq, Eq, Default, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SavingsStatus {
    /// Balance of the account with the interest credits booked so far.
    pub balance_cents: i64,
    /// Sum of all interest credits booked into the account.
    pub credited_cents: i64,
    /// Number of booked interest credits.
    pub credited_count: u32,
    /// Date of the last booked credit ("" when there is none).
    pub last_credit_date: String,
    /// Interest accrued since the last booked credit, including periods whose
    /// credit is due but not booked yet.
    pub accrued_cents: i64,
    /// Next period end that will book a credit.
    pub next_credit_date: String,
    /// Interest the next credit is expected to pay if nothing changes.
    pub next_credit_cents: i64,
    /// The day the numbers refer to.
    pub as_of_date: String,
}

/// A configured savings account with its current state.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SavingsAccountInfo {
    pub account_id: i64,
    pub setup: SavingsSetup,
    pub status: SavingsStatus,
}

/// Which boundary ends a period (`monthly` = month end, `quarterly` = Mar/Jun/Sep/Dec end,
/// `yearly` = 31 December).
fn is_period_end(interval: SavingsInterval, d: Date) -> bool {
    let last = crate::dates::clamped_ymd(d.year() as i32, d.month() as u32, 31).map(|x| x.day());
    let Some(last) = last else { return false };
    if d.day() != last {
        return false;
    }
    match interval {
        SavingsInterval::Monthly => true,
        SavingsInterval::Quarterly => matches!(d.month(), 3 | 6 | 9 | 12),
        SavingsInterval::Yearly => d.month() == 12,
    }
}

/// First period end strictly after `from`.
fn next_period_end(interval: SavingsInterval, from: Date) -> Option<Date> {
    let mut d = from;
    for _ in 0..=370 {
        d = add_days(d, 1)?;
        if is_period_end(interval, d) {
            return Some(d);
        }
    }
    None
}

/// Rounded interest from the per-day numerator (`Σ balance · rate`).
fn from_numerator(numerator: i128) -> i64 {
    let den = 1_000_000i128 * 365;
    if numerator <= 0 {
        return 0;
    }
    ((numerator + den / 2) / den) as i64
}

fn credit_id(account_key: &str, date: Date) -> String {
    let identity = format!("{account_key}|{}", iso(date));
    format!(
        "savings-interest-{}",
        uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, identity.as_bytes())
    )
}

fn is_credit_key(external_id: &str) -> bool {
    external_id.starts_with("savings-interest-")
}

/// Bookings and opening balance the simulation walks through.
struct Ledger {
    opening_cents: i64,
    opening_date: Option<Date>,
    /// Normal bookings per day (interest credits are separate).
    bookings: HashMap<Date, i64>,
    /// Live booked interest credits per day.
    credits: HashMap<Date, i64>,
    /// Every credit key of the account, deleted ones included: a deleted credit
    /// must not come back on the next refresh.
    known: HashMap<String, bool>,
    /// Newest credit day of the account, deleted ones included. Interest is
    /// only computed after it, so changed terms never rewrite booked periods.
    last_known: Option<Date>,
    credited_cents: i64,
    credited_count: u32,
    last_credit_date: Option<Date>,
}

fn load_ledger(conn: &Connection, account_id: i64) -> CoreResult<Ledger> {
    let (opening_cents, opening_date): (i64, String) = conn
        .query_row(
            "SELECT IFNULL(ob.opening_cents, 0), IFNULL(ob.opening_date, '')
               FROM accounts a LEFT JOIN opening_balances ob ON ob.account_id = a.id
              WHERE a.id = ?1",
            [account_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .unwrap_or((0, String::new()));
    let opening_date = parse_iso(&opening_date);

    let mut bookings: HashMap<Date, i64> = HashMap::new();
    let mut credits: HashMap<Date, i64> = HashMap::new();
    let mut known = HashMap::new();
    let mut credited_cents = 0i64;
    let mut credited_count = 0u32;
    let mut last_credit_date: Option<Date> = None;
    let mut st = conn.prepare(
        "SELECT t.booking_date, t.amount_cents, t.external_id
           FROM transactions t JOIN accounts a ON a.id = t.account_id
          WHERE t.account_id = ?1 AND t.deleted_ms IS NULL
            AND (t.currency = '' OR upper(t.currency) = upper(a.currency))",
    )?;
    let rows = st.query_map([account_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    for row in rows {
        let (date, amount, external_id) = row?;
        let Some(date) = parse_iso(&date) else {
            continue;
        };
        if is_credit_key(&external_id) {
            *credits.entry(date).or_insert(0) += amount;
            credited_cents += amount;
            credited_count += 1;
            last_credit_date = last_credit_date.max(Some(date));
        } else {
            *bookings.entry(date).or_insert(0) += amount;
        }
    }
    drop(st);
    // Deleted credits count as known too: the user removed the booking on purpose.
    let mut last_known = last_credit_date;
    let mut st = conn.prepare(
        "SELECT t.external_id, t.booking_date FROM transactions t
          WHERE t.account_id = ?1 AND t.external_id LIKE 'savings-interest-%'",
    )?;
    for row in st.query_map([account_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (key, date) = row?;
        if let Some(date) = parse_iso(&date) {
            last_known = last_known.max(Some(date));
        }
        known.insert(key, false);
    }
    Ok(Ledger {
        opening_cents,
        opening_date,
        bookings,
        credits,
        known,
        last_known,
        credited_cents,
        credited_count,
        last_credit_date,
    })
}

struct Simulation {
    due: Vec<(Date, i64)>,
    balance_cents: i64,
    accrued_cents: i64,
    next_credit_date: Option<Date>,
    next_credit_cents: i64,
}

/// Walks the account from the start date to `upto` and collects the credits
/// that are due. Pure: it neither reads nor writes a booking, so the same walk
/// serves the preview and the posting.
fn simulate(ledger: &Ledger, setup: &SavingsSetup, account_key: &str, upto: Date) -> Simulation {
    let rate = setup.rate_ppm.max(0);
    let start = parse_iso(&setup.start_date).unwrap_or(upto);
    let opening = ledger.opening_date.unwrap_or(Date::MIN);
    let mut walk_start = start.max(opening);
    // Only the time after the newest credit accrues: changing rate, interval or
    // start date later must not rewrite periods that are already booked.
    if let Some(last) = ledger.last_known
        && last >= walk_start
    {
        walk_start = add_days(last, 1).unwrap_or(walk_start);
    }
    let first_credit = next_period_end(setup.interval, walk_start);

    // Balance at the start of `walk_start`: the opening balance plus the normal
    // bookings between the opening date and the walk start.
    let mut balance = ledger.opening_cents;
    for (date, amount) in &ledger.bookings {
        if *date < walk_start && *date >= opening {
            balance = balance.saturating_add(*amount);
        }
    }
    // Interest credits booked before the walk start are part of the balance
    // too (e.g. after the start date was moved forward).
    for (date, amount) in &ledger.credits {
        if *date < walk_start && *date >= opening {
            balance = balance.saturating_add(*amount);
        }
    }

    let mut numerator = 0i128;
    let mut due = Vec::new();
    let mut day = walk_start;
    if walk_start <= upto {
        loop {
            if let Some(amount) = ledger.bookings.get(&day) {
                balance = balance.saturating_add(*amount);
            }
            numerator += balance.max(0) as i128 * rate as i128;
            // An existing credit is part of the balance from the day it was booked.
            if let Some(amount) = ledger.credits.get(&day) {
                balance = balance.saturating_add(*amount);
            }
            if is_period_end(setup.interval, day) {
                let after_start = first_credit.is_none_or(|first| day >= first);
                if after_start {
                    let key = credit_id(account_key, day);
                    let already =
                        ledger.credits.contains_key(&day) || ledger.known.contains_key(&key);
                    if !already {
                        let credit = from_numerator(numerator);
                        if credit > 0 {
                            due.push((day, credit));
                            balance = balance.saturating_add(credit);
                        }
                    }
                    numerator = 0;
                } else {
                    // the start day itself is never a credit day
                    numerator = 0;
                }
            }
            if day >= upto {
                break;
            }
            let Some(next) = add_days(day, 1) else { break };
            day = next;
        }
    }
    let due_sum: i64 = due.iter().map(|(_, c)| *c).sum();
    let current = from_numerator(numerator);
    // The first day that is not in `numerator` yet; a future start keeps the
    // days before it interest-free.
    let projected_start = if walk_start > upto {
        walk_start
    } else {
        add_days(upto, 1).unwrap_or(upto)
    };
    let next_credit_date =
        add_days(projected_start, -1).and_then(|before| next_period_end(setup.interval, before));
    let next_credit_cents = next_credit_date.map_or(0, |next| {
        let days = days_between(projected_start, next).max(0) as i128 + 1;
        let projected = numerator + balance.max(0) as i128 * rate as i128 * days;
        from_numerator(projected)
    });
    Simulation {
        due,
        balance_cents: balance.saturating_sub(due_sum),
        accrued_cents: due_sum.saturating_add(current),
        next_credit_date,
        next_credit_cents,
    }
}

/// Stores one due credit as an ordinary manual booking of the account.
fn insert_credit(
    conn: &Connection,
    account_id: i64,
    date: Date,
    amount_cents: i64,
    key: &str,
) -> CoreResult<()> {
    let setup = crate::offline::ManualBookingSetup {
        booking_date: iso(date),
        amount_cents,
        counterparty: tr("Zinsgutschrift").to_string(),
        purpose: tr("Zinsen auf das Guthaben").to_string(),
        category_id: None,
        note: String::new(),
    };
    crate::offline::insert_booking(conn, account_id, &setup, Some(key))?;
    Ok(())
}

fn status_in(conn: &Connection, account_id: i64) -> CoreResult<SavingsStatus> {
    let setup = require_setup(conn, account_id)?;
    let key = crate::sync_merge::account_key(conn, account_id)?;
    let ledger = load_ledger(conn, account_id)?;
    let day = today();
    let sim = simulate(&ledger, &setup, &key, day);
    Ok(SavingsStatus {
        balance_cents: sim.balance_cents,
        credited_cents: ledger.credited_cents,
        credited_count: ledger.credited_count,
        last_credit_date: ledger.last_credit_date.map(iso).unwrap_or_default(),
        accrued_cents: sim.accrued_cents,
        next_credit_date: sim.next_credit_date.map(iso).unwrap_or_default(),
        next_credit_cents: sim.next_credit_cents,
        as_of_date: iso(day),
    })
}

/// Books all credits whose period has ended. Returns the number of new bookings.
fn post_due_in(conn: &Connection, account_id: i64) -> CoreResult<u32> {
    let setup = require_setup(conn, account_id)?;
    let key = crate::sync_merge::account_key(conn, account_id)?;
    let ledger = load_ledger(conn, account_id)?;
    let sim = simulate(&ledger, &setup, &key, today());
    for (date, amount) in &sim.due {
        insert_credit(conn, account_id, *date, *amount, &credit_id(&key, *date))?;
    }
    Ok(sim.due.len() as u32)
}

fn validate(setup: &SavingsSetup) -> CoreResult<SavingsSetup> {
    let Some(rate) = Some(setup.rate_ppm).filter(|r| (0..=MAX_RATE_PPM).contains(r)) else {
        return Err(CoreError::invalid(tr(
            "Der Zinssatz muss zwischen 0 und 100 % liegen.",
        )));
    };
    let Some(date) = parse_iso(&setup.start_date) else {
        return Err(CoreError::invalid(tr("Ungültiges Startdatum.")));
    };
    Ok(SavingsSetup {
        rate_ppm: rate,
        interval: setup.interval,
        start_date: iso(date),
    })
}

fn load_setup(conn: &Connection, account_id: i64) -> CoreResult<Option<SavingsSetup>> {
    Ok(conn
        .query_row(
            "SELECT s.rate_ppm, s.interval, s.start_date
               FROM savings_terms s JOIN accounts a ON a.id = s.account_id
              WHERE s.account_id = ?1 AND s.active = 1 AND a.kind = 'savings'
                AND a.connection_id IS NULL AND a.deleted_ms IS NULL",
            [account_id],
            |r| {
                let interval: String = r.get(1)?;
                Ok(SavingsSetup {
                    rate_ppm: r.get(0)?,
                    interval: SavingsInterval::from_str(&interval).unwrap_or_default(),
                    start_date: r.get(2)?,
                })
            },
        )
        .optional()?)
}

fn require_setup(conn: &Connection, account_id: i64) -> CoreResult<SavingsSetup> {
    load_setup(conn, account_id)?.ok_or_else(|| CoreError::NotFound {
        what: trf("Zinskonto {0}", &[&account_id]),
    })
}

fn require_account(conn: &Connection, account_id: i64) -> CoreResult<()> {
    let row: Option<(Option<i64>, String, Option<i64>)> = conn
        .query_row(
            "SELECT connection_id, kind, deleted_ms FROM accounts WHERE id = ?1",
            [account_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    match row {
        None => Err(CoreError::NotFound {
            what: trf("Konto {0}", &[&account_id]),
        }),
        Some((None, kind, None)) if kind == AccountKind::Savings.as_str() => Ok(()),
        Some(_) => Err(CoreError::invalid(tr(
            "Zinsen lassen sich nur für eigene Tagesgeldkonten ohne Bankanbindung einrichten.",
        ))),
    }
}

fn savings_ids(conn: &Connection) -> CoreResult<Vec<i64>> {
    if !has_table(conn, "main", "savings_terms")? {
        return Ok(Vec::new());
    }
    let mut st = conn.prepare(
        "SELECT s.account_id FROM savings_terms s JOIN accounts a ON a.id = s.account_id
          WHERE s.active = 1 AND a.kind = 'savings' AND a.connection_id IS NULL
            AND a.deleted_ms IS NULL ORDER BY s.account_id",
    )?;
    let rows = st.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[uniffi::export]
impl Vault {
    /// Creates an offline savings account with automatic interest credits.
    pub fn create_savings_account(
        &self,
        name: String,
        currency: String,
        opening_cents: i64,
        setup: SavingsSetup,
    ) -> Result<i64, CoreError> {
        let setup = validate(&setup)?;
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        let id =
            crate::offline::create_in(&tx, &name, AccountKind::Savings, &currency, opening_cents)?;
        tx.execute(
            "INSERT INTO savings_terms(account_id, rate_ppm, interval, start_date, active, updated_ms)
             VALUES (?1, ?2, ?3, ?4, 1, ?5)",
            params![
                id,
                setup.rate_ppm,
                setup.interval.as_str(),
                setup.start_date,
                crate::dates::now_ms()
            ],
        )?;
        tx.commit()?;
        drop(db); // the booking below takes the lock itself
        // credits that already fell due for a backdated start date
        self.book_savings_interest(Some(id))?;
        Ok(id)
    }

    /// Sets or changes the rate, interval and start date of an offline savings
    /// account. Booked credits stay as they are.
    pub fn update_savings_setup(
        &self,
        account_id: i64,
        setup: SavingsSetup,
    ) -> Result<(), CoreError> {
        let setup = validate(&setup)?;
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        require_account(&tx, account_id)?;
        tx.execute(
            "INSERT INTO savings_terms(account_id, rate_ppm, interval, start_date, active, updated_ms)
             VALUES (?1, ?2, ?3, ?4, 1, ?5)
             ON CONFLICT(account_id) DO UPDATE SET
                 rate_ppm = excluded.rate_ppm,
                 interval = excluded.interval,
                 start_date = excluded.start_date,
                 active = 1,
                 updated_ms = excluded.updated_ms",
            params![
                account_id,
                setup.rate_ppm,
                setup.interval.as_str(),
                setup.start_date,
                crate::dates::now_ms()
            ],
        )?;
        tx.commit()?;
        drop(db);
        self.book_savings_interest(Some(account_id))?;
        Ok(())
    }

    /// Switches the automatic interest off. Already booked credits stay.
    pub fn clear_savings_setup(&self, account_id: i64) -> Result<(), CoreError> {
        let db = self.db()?;
        db.execute(
            "UPDATE savings_terms SET active = 0, updated_ms = ?2 WHERE account_id = ?1",
            params![account_id, crate::dates::now_ms()],
        )?;
        Ok(())
    }

    /// All offline savings accounts with automatic interest.
    pub fn list_savings_accounts(&self) -> Result<Vec<SavingsAccountInfo>, CoreError> {
        let db = self.db()?;
        let mut out = Vec::new();
        for id in savings_ids(&db)? {
            let Some(setup) = load_setup(&db, id)? else {
                continue;
            };
            out.push(SavingsAccountInfo {
                account_id: id,
                setup,
                status: status_in(&db, id)?,
            });
        }
        Ok(out)
    }

    /// Current state of one savings account (nothing is booked).
    pub fn savings_status(&self, account_id: i64) -> Result<SavingsStatus, CoreError> {
        let db = self.db()?;
        status_in(&db, account_id)
    }

    /// Books every interest credit whose period has ended, for one account or
    /// all (`None`). Idempotent: a credit is identified by its account and date.
    pub fn book_savings_interest(&self, account_id: Option<i64>) -> Result<u32, CoreError> {
        let db = self.db()?;
        let ids = match account_id {
            Some(id) => {
                require_setup(&db, id)?;
                vec![id]
            }
            None => savings_ids(&db)?,
        };
        if ids.is_empty() {
            return Ok(0);
        }
        let mut booked = 0u32;
        {
            let tx = db.unchecked_transaction()?;
            for id in ids {
                let n = post_due_in(&tx, id)?;
                if n > 0 {
                    crate::opening_balance::refresh(&tx, id)?;
                    booked += n;
                }
            }
            tx.commit()?;
        }
        if booked > 0 {
            // rules may categorise the new "Zinsgutschrift" bookings
            Vault::apply_rules_inner(&db, true)?;
        }
        Ok(booked)
    }
}

/// Copies the interest settings of accounts that the merge mapped.
pub(crate) fn merge_attached(conn: &Connection, acc_map: &HashMap<i64, i64>) -> CoreResult<()> {
    if !has_table(conn, "other", "savings_terms")? {
        return Ok(());
    }
    let rows: Vec<(i64, i64, String, String, i64, i64)> = conn
        .prepare(
            "SELECT account_id, rate_ppm, interval, start_date, active, updated_ms
               FROM other.savings_terms",
        )?
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    for (oid, rate, interval, start, active, updated) in rows {
        let Some(id) = acc_map.get(&oid) else {
            continue;
        };
        conn.execute(
            "INSERT INTO savings_terms(account_id, rate_ppm, interval, start_date, active, updated_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(account_id) DO UPDATE SET
                 rate_ppm = excluded.rate_ppm,
                 interval = excluded.interval,
                 start_date = excluded.start_date,
                 active = excluded.active,
                 updated_ms = excluded.updated_ms
             WHERE excluded.updated_ms > savings_terms.updated_ms",
            params![id, rate, interval, start, active, updated],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
