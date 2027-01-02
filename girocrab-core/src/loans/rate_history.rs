//! Rates of a bank or offline loan that are paid from another account (#3376). The bank reports
//! the loan's balance itself; the rates leave e.g. the Girokonto and carry the loan number in their
//! text. The loan's search expression (`loan_match_rules`) links them (`loan_links`, source
//! `rule`), so the history of the loan reaches back as far as the paying account does. A bare loan
//! number in the expression matches as a whole number ([`effective`]). Extra repayments keep their
//! own table, created on first write; reads check it exists.
//!
//! [`Vault::loan_rate_history`] lists the linked rates per due month. A rate booked in the first
//! week of a month counts for the month before (a rate due on the 30th booked on the 2nd). A month
//! between the first and the last rate without one counts as paid with the rate before it: the
//! paying account may miss weeks (bank migrations), the loan does not. With the loan amount, the
//! principal is the amount minus the bank's balance and the interest the rest of what was paid.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{Connection, OptionalExtension, params};

use super::SAME_CURRENCY_SQL;
use super::conditions::require_loan;
use crate::dates::{add_days, next_version_stamp, parse_iso};
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;
use crate::schema::has_table;
use crate::vault::Vault;

use super::LoanExtraPayment;

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS loan_extra_repayments (
    account_id  INTEGER PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    entries     TEXT    NOT NULL DEFAULT '',   -- YYYY-MM-DD=cents;… oldest first
    updated_ms  INTEGER NOT NULL DEFAULT 0
);";

/// Most extra repayments per loan.
const MAX_EXTRAS: usize = 100;

/// A rate booked up to this many days into a month counts for the month before.
const LATE_DAYS: i64 = 7;

/// One linked rate.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LoanPayment {
    pub transaction_id: i64,
    pub booking_date: String,
    /// Paid to the lender (positive); a refund is negative.
    pub amount_cents: i64,
    pub account_name: String,
    pub text: String,
}

/// The rates of a bank loan from the paying account.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LoanPaymentHistory {
    /// Newest first.
    pub payments: Vec<LoanPayment>,
    /// Sum of `payments`.
    pub paid_cents: i64,
    /// Due months (`YYYY-MM`) between the first and the last rate without one, oldest first.
    pub assumed_months: Vec<String>,
    /// Those months at the rate before each of them.
    pub assumed_cents: i64,
    /// First and last due month (`YYYY-MM`), empty without rates.
    pub first_month: String,
    pub last_month: String,
    /// Interest in the rates (paid and assumed): per month the rate minus the principal the bank
    /// writes in the text ("Tilgung 121,46"), else interest on the remaining debt at the nominal
    /// rate. `None` without a loan amount, or without a rate for a month that needs one.
    pub interest_cents: Option<i64>,
    /// The rates minus their interest.
    pub principal_cents: Option<i64>,
    /// Months whose interest was computed, not read from the text.
    pub computed_months: u32,
    /// Repaid besides the rates and the entered extra repayments (grants, unknown extras): loan
    /// amount minus the bank's balance minus `principal_cents` minus `extras_cents`, when at least
    /// 1 % of the loan amount.
    pub extra_principal_cents: Option<i64>,
    /// Sum of the entered extra repayments ([`Vault::set_loan_extra_payments`]).
    pub extras_cents: i64,
}

/// The expression of a bank or offline loan as the matcher gets it: a bare number (the loan number, spaces allowed) matches
/// as a whole number, also next to punctuation ("Darlehen 4711)"), never inside a longer one.
pub(super) fn effective(expr: &str) -> String {
    let digits: String = expr.chars().filter(|c| !c.is_whitespace()).collect();
    if digits.len() >= 4 && digits.chars().all(|c| c.is_ascii_digit()) {
        format!("/(?:^|[^0-9]){digits}(?:[^0-9]|$)/")
    } else {
        expr.to_string()
    }
}

/// Hands the extra repayments of a folded twin on to its bank account; the newer edit wins. The
/// expression goes with `match_rule::pass_on`.
pub(crate) fn pass_on(conn: &Connection, from: i64, to: i64) -> CoreResult<()> {
    if has_table(conn, "main", "loan_extra_repayments")? {
        conn.execute(
            "INSERT INTO loan_extra_repayments(account_id, entries, updated_ms)
             SELECT ?2, entries, updated_ms FROM loan_extra_repayments WHERE account_id = ?1
             ON CONFLICT(account_id) DO UPDATE SET entries = excluded.entries, updated_ms = excluded.updated_ms
              WHERE excluded.updated_ms > loan_extra_repayments.updated_ms",
            params![from, to],
        )?;
        conn.execute(
            "DELETE FROM loan_extra_repayments WHERE account_id = ?1",
            [from],
        )?;
    }
    Ok(())
}

/// Takes over the extra repayments of an attached vault (`other`): the newer `updated_ms` wins.
pub(crate) fn merge_attached(conn: &Connection, acc_map: &HashMap<i64, i64>) -> CoreResult<()> {
    if !has_table(conn, "other", "loan_extra_repayments")? {
        return Ok(());
    }
    // the own table may not exist yet: an unqualified name would then write into `other`
    conn.execute_batch(SCHEMA)?;
    let rows: Vec<(i64, String, i64)> = conn
        .prepare("SELECT account_id, entries, updated_ms FROM other.loan_extra_repayments")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    for (oid, entries, stamp) in rows {
        if let Some(&mapped) = acc_map.get(&oid) {
            let id = crate::sync_merge::twins::folded_into(conn, mapped)?.unwrap_or(mapped);
            conn.execute(
                "INSERT INTO main.loan_extra_repayments(account_id, entries, updated_ms) VALUES (?1, ?2, ?3)
                 ON CONFLICT(account_id) DO UPDATE SET entries = excluded.entries, updated_ms = excluded.updated_ms
                  WHERE excluded.updated_ms > loan_extra_repayments.updated_ms",
                params![id, entries, stamp],
            )?;
        }
    }
    Ok(())
}

fn parse_extras(s: &str) -> Vec<LoanExtraPayment> {
    s.split(';')
        .filter_map(|e| {
            let (d, c) = e.split_once('=')?;
            Some(LoanExtraPayment {
                date: d.to_string(),
                amount_cents: c.parse().ok()?,
            })
        })
        .collect()
}

pub(super) fn extras_stored(
    conn: &Connection,
    account_id: i64,
) -> CoreResult<Option<(Vec<LoanExtraPayment>, i64)>> {
    if !has_table(conn, "main", "loan_extra_repayments")? {
        return Ok(None);
    }
    Ok(conn
        .query_row(
            "SELECT entries, updated_ms FROM loan_extra_repayments WHERE account_id = ?1",
            [account_id],
            |r| Ok((parse_extras(&r.get::<_, String>(0)?), r.get(1)?)),
        )
        .optional()?)
}

fn linked_payments(conn: &Connection, loan_id: i64) -> CoreResult<Vec<LoanPayment>> {
    let mut st = conn.prepare(&format!(
        "SELECT t.id, t.booking_date,
                SUM(CASE WHEN l.part_uuid = '' THEN t.amount_cents ELSE sp.amount_cents END),
                ta.name, t.counterparty, t.purpose, t.booking_text
           FROM loan_links l
           JOIN transactions t ON t.id = l.transaction_id
           JOIN accounts ta ON ta.id = t.account_id
           JOIN accounts la ON la.id = l.loan_account_id
           LEFT JOIN transaction_splits sp
             ON l.part_uuid != '' AND sp.transaction_id = l.transaction_id AND sp.uuid = l.part_uuid
          WHERE l.loan_account_id = ?1
            AND l.source != 'excluded'
            AND t.deleted_ms IS NULL
            AND (l.part_uuid = '' OR sp.id IS NOT NULL)
            AND {SAME_CURRENCY_SQL}
          GROUP BY t.id
          ORDER BY t.booking_date DESC, t.id DESC"
    ))?;
    let rows = st.query_map([loan_id], |r| {
        let parts: Vec<String> = [r.get::<_, String>(4)?, r.get(5)?, r.get(6)?]
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        Ok(LoanPayment {
            transaction_id: r.get(0)?,
            booking_date: r.get(1)?,
            amount_cents: -r.get::<_, i64>(2)?,
            account_name: r.get(3)?,
            text: parts.join(" "),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// `YYYY-MM` a rate booked on `date` is due for.
fn due_month(date: &str) -> Option<(i32, u32)> {
    let d = parse_iso(date)?;
    let d = add_days(d, -LATE_DAYS)
        .filter(|_| i64::from(d.day()) <= LATE_DAYS)
        .unwrap_or(d);
    Some((i32::from(d.year()), d.month() as u32))
}

fn next_month((y, m): (i32, u32)) -> (i32, u32) {
    if m == 12 { (y + 1, 1) } else { (y, m + 1) }
}

fn month_str((y, m): (i32, u32)) -> String {
    format!("{y:04}-{m:02}")
}

/// The principal a bank writes in a rate's text ("Tilgung 142,30", "TILGUNG: 1.084,17 EUR"); not a
/// percentage ("Tilgung 2,00 %") and not within a longer word ("Sondertilgung").
pub(super) fn principal_in_text(text: &str) -> Option<i64> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(
            r"(?i)(?:^|[^\p{L}])tilgung:?\s*(\d{1,3}(?:\.\d{3})*|\d+),(\d{2})(\s*%|\d)?",
        )
        .expect("regex")
    });
    // "Sondertilgung" or "Tilgung 2,00 %" is no principal of the rate
    re.captures_iter(text).find_map(|c| {
        if c.get(3).is_some() {
            return None;
        }
        let euros: i64 = c[1].replace('.', "").parse().ok()?;
        let cents: i64 = c[2].parse().ok()?;
        euros.checked_mul(100)?.checked_add(cents)
    })
}

/// What the history is computed from.
pub(super) struct HistoryInput {
    pub payments: Vec<LoanPayment>,
    pub original: Option<i64>,
    pub remaining: i64,
    pub rate_ppm: Option<i64>,
    /// Entered extra repayments (date, cents), any order.
    pub extras: Vec<LoanExtraPayment>,
    /// Date of `remaining` (`YYYY-MM-DD`); extras after it are not in that balance. Empty: all are.
    pub balance_date: String,
    /// Earliest own booking of the loan account (`YYYY-MM-DD`), empty if unknown. Rates that
    /// start more than [`START_SLACK_MONTHS`] later miss the debt repaid before them: no split.
    pub start_date: String,
}

/// Months a first linked rate may follow the loan account's first own booking.
const START_SLACK_MONTHS: i32 = 2;

/// Which payments are entered extra repayments: the same amount, at most [`LATE_DAYS`] apart, the
/// nearest one (a rate of the same amount days later is not the extra).
fn paid_extras(payments: &[LoanPayment], extras: &[LoanExtraPayment]) -> Vec<bool> {
    let mut hit = vec![false; payments.len()];
    for e in extras {
        let Some(ed) = parse_iso(&e.date) else {
            continue;
        };
        let nearest = payments
            .iter()
            .enumerate()
            .filter(|(i, p)| !hit[*i] && p.amount_cents == e.amount_cents)
            .filter_map(|(i, p)| {
                let days = parse_iso(&p.booking_date)?.since(ed).ok()?.get_days().abs();
                (i64::from(days) <= LATE_DAYS).then_some((days, i))
            })
            .min();
        if let Some((_, i)) = nearest {
            hit[i] = true;
        }
    }
    hit
}

/// Rates per due month, the months without one and the split into interest and principal
/// (pure, for the tests).
pub(super) fn history_from(input: HistoryInput) -> LoanPaymentHistory {
    let HistoryInput {
        payments,
        original,
        remaining,
        rate_ppm,
        extras,
        balance_date,
        start_date,
    } = input;
    let mut extra_by_month: BTreeMap<(i32, u32), i64> = BTreeMap::new();
    for e in &extras {
        if let Some(d) = parse_iso(&e.date) {
            *extra_by_month
                .entry((i32::from(d.year()), d.month() as u32))
                .or_default() += e.amount_cents;
        }
    }
    let extras_cents: i64 = extras.iter().map(|e| e.amount_cents).sum();
    // only the extras on or before the balance date are in the bank's balance
    let extras_in_balance: i64 = extras
        .iter()
        .filter(|e| balance_date.is_empty() || e.date <= balance_date)
        .map(|e| e.amount_cents)
        .sum();
    // A linked payment that is an entered extra repayment (same amount, at most LATE_DAYS
    // apart) is that extra, not a rate: counted once, as the extra.
    let as_extra = paid_extras(&payments, &extras);
    let matched_extras: i64 = payments
        .iter()
        .zip(&as_extra)
        .filter(|(_, x)| **x)
        .map(|(p, _)| p.amount_cents)
        .sum();
    // per due month: the rates paid in it (the positive payments summed: two part payments make
    // the month's rate), the sum with refunds, the principal read from the texts (None as soon as
    // one rate of the month has none)
    let mut last: BTreeMap<(i32, u32), i64> = BTreeMap::new();
    let mut sum: BTreeMap<(i32, u32), i64> = BTreeMap::new();
    let mut read: BTreeMap<(i32, u32), Option<i64>> = BTreeMap::new();
    for (p, _) in payments.iter().zip(&as_extra).filter(|(_, x)| !**x) {
        let Some(m) = due_month(&p.booking_date) else {
            continue;
        };
        // a refund lowers its month's sum; that month's principal is then computed
        *sum.entry(m).or_default() += p.amount_cents;
        if p.amount_cents > 0 {
            *last.entry(m).or_default() += p.amount_cents;
            let t = principal_in_text(&p.text).filter(|t| *t <= p.amount_cents);
            let e = read.entry(m).or_insert(Some(0));
            *e = e.zip(t).map(|(a, b)| a + b);
        } else {
            read.insert(m, None);
        }
    }
    let paid_cents = payments.iter().map(|p| p.amount_cents).sum();
    let mut h = LoanPaymentHistory {
        paid_cents,
        extras_cents,
        ..Default::default()
    };
    // the loop runs to the last month with any payment: a later refund raises the debt again
    let (Some((&first, _)), Some((&end, _))) = (last.first_key_value(), sum.last_key_value())
    else {
        h.payments = payments;
        return h;
    };
    let end = end.max(first);
    // only up to the last rate is a month without one taken as paid; a later refund brings none
    let last_paid = last.last_key_value().map_or(first, |(m, _)| *m);
    h.first_month = month_str(first);
    // the last month with a rate; a refund after it does not move it
    h.last_month = last
        .last_key_value()
        .map(|(m, _)| month_str(*m))
        .unwrap_or_default();
    let original = original.filter(|o| *o > 0);
    // extra repayments before the first rate lower the debt from the start
    let mut balance =
        original.unwrap_or(0) - extra_by_month.range(..first).map(|(_, c)| c).sum::<i64>();
    let mut interest = Some(0i64);
    // the rate a month without payment is assumed at: the last month's net payment (two part
    // payments are one rate, a refunded and repaid one counts once)
    let mut rate = sum
        .get(&first)
        .copied()
        .filter(|s| *s > 0)
        .unwrap_or(last[&first]);
    // principal repaid up to the balance date, for the comparison with the bank's balance
    let bal_month = parse_iso(&balance_date).map(|d| (i32::from(d.year()), d.month() as u32));
    let mut principal_to_balance = 0i64;
    let mut m = first;
    loop {
        let pay = match sum.get(&m) {
            Some(s) => {
                if *s > 0 {
                    rate = *s;
                }
                // a refund may leave the month below zero: the debt rises by it
                *s
            }
            None if m > last_paid => 0,
            None => {
                h.assumed_months.push(month_str(m));
                h.assumed_cents += rate;
                rate
            }
        };
        let month_interest = match read.get(&m).copied().flatten() {
            Some(principal) => Some(pay - principal),
            None => {
                h.computed_months += 1;
                rate_ppm
                    .map(|r| ((balance as i128 * r as i128 + 6_000_000) / 12_000_000) as i64)
                    .map(|i| i.clamp(0, pay.max(0)))
            }
        };
        interest = interest.zip(month_interest).map(|(a, b)| a + b);
        let month_principal = pay - month_interest.unwrap_or(0);
        if bal_month.is_none_or(|b| m <= b) {
            principal_to_balance += month_principal;
        }
        balance -= month_principal + extra_by_month.get(&m).copied().unwrap_or(0);
        if m >= end {
            break;
        }
        m = next_month(m);
    }
    let index = |(y, m): (i32, u32)| y * 12 + m as i32;
    let late_start = parse_iso(&start_date).is_some_and(|d| {
        index(first) > index((i32::from(d.year()), d.month() as u32)) + START_SLACK_MONTHS
    });
    if let (Some(o), Some(i), false) = (original, interest, late_start) {
        let principal = h.paid_cents + h.assumed_cents - i - matched_extras;
        h.interest_cents = Some(i);
        h.principal_cents = Some(principal);
        let extra = o - remaining.max(0) - principal_to_balance - extras_in_balance;
        h.extra_principal_cents = Some(extra).filter(|e| *e * 100 >= o);
    }
    h.payments = payments;
    h
}

/// The rate of the latest due month with a rate (positive), for a plan without a stored payment.
pub(super) fn last_rate(conn: &Connection, loan_id: i64) -> CoreResult<Option<i64>> {
    let extras = extras_stored(conn, loan_id)?
        .map(|s| s.0)
        .unwrap_or_default();
    let h = history_from(HistoryInput {
        payments: linked_payments(conn, loan_id)?,
        original: None,
        remaining: 0,
        rate_ppm: None,
        extras: extras.clone(),
        balance_date: String::new(),
        start_date: String::new(),
    });
    // that month's payments net: two part payments make one rate, a refund takes one back
    let as_extra = paid_extras(&h.payments, &extras);
    let month: i64 = h
        .payments
        .iter()
        .zip(&as_extra)
        .filter(|(_, extra)| !**extra)
        .map(|(p, _)| p)
        .filter(|p| {
            due_month(&p.booking_date).map(month_str).as_deref() == Some(h.last_month.as_str())
        })
        .map(|p| p.amount_cents)
        .sum();
    Ok(Some(month).filter(|m| *m > 0))
}

/// A nominal rate in a booking text ("Sollzinssatz 1,1500%", "ZINSSATZ 2,15"), in millionths.
/// Only a whole label counts ("Effektivzinssatz", "Sollzinsen", "Sollzinsbindung" do not), and only
/// a number of at most two whole digits and one decimal separator; a date ("ab 01.02.2026") is passed
/// over, an amount ("12,34 EUR") ends the label.
pub(super) fn rate_in_text(text: &str) -> Option<i64> {
    let low = text.to_lowercase();
    for key in ["sollzinssatz", "zinssatz", "sollzins"] {
        let mut from = 0;
        while let Some(i) = low[from..].find(key) {
            let at = from + i;
            from = at + key.len();
            let rest = &low[from..];
            if low[..at]
                .chars()
                .next_back()
                .is_some_and(char::is_alphabetic)
                || rest.chars().next().is_some_and(char::is_alphabetic)
            {
                continue;
            }
            if let Some(ppm) = rate_after_label(rest) {
                return Some(ppm);
            }
        }
    }
    None
}

/// The rate in the first characters after a label (see [`rate_in_text`]).
fn rate_after_label(rest: &str) -> Option<i64> {
    const WINDOW: usize = 16;
    let is_num = |c: char| c.is_ascii_digit() || c == ',' || c == '.';
    let mut pos = 0;
    while pos < rest.len() {
        let start = pos + rest[pos..].find(|c: char| c.is_ascii_digit())?;
        if start > WINDOW {
            return None;
        }
        let len = rest[start..]
            .find(|c: char| !is_num(c))
            .unwrap_or(rest.len() - start);
        pos = start + len;
        let token = rest[start..pos].trim_end_matches([',', '.']);
        let after = rest[start + token.len()..]
            .trim_start_matches([',', '.'])
            .trim_start();
        let (whole, frac) = token.split_once([',', '.']).unwrap_or((token, ""));
        // part of a date like 2026-02-01
        let dash = |s: Option<char>, d: Option<char>| {
            s == Some('-') && d.is_some_and(|c| c.is_ascii_digit())
        };
        let mut before = rest[..start].chars().rev();
        let mut behind = rest[pos..].chars();
        let in_date = dash(before.next(), before.next()) || dash(behind.next(), behind.next());
        let valid = !in_date
            && (1..=2).contains(&whole.len())
            && frac.len() <= 4
            && !frac.contains([',', '.'])
            && (token.len() == whole.len() || !frac.is_empty());
        if !valid {
            continue; // a date or another number: look at the next one
        }
        if after.starts_with("eur") || after.starts_with('€') {
            return None;
        }
        let w: i64 = whole.parse().ok()?;
        let f: i64 = format!("{frac:0<4}").parse().ok()?;
        let ppm = w * 10_000 + f;
        return (1..=super::MAX_RATE_PPM).contains(&ppm).then_some(ppm);
    }
    None
}

/// The rate in the newest booking text of the loan account or of its linked rates.
pub(super) fn rate_from_texts(conn: &Connection, loan_id: i64) -> CoreResult<Option<i64>> {
    let mut texts: Vec<(String, String)> = conn
        .prepare(
            "SELECT booking_date, counterparty || ' ' || purpose || ' ' || booking_text FROM transactions
              WHERE account_id = ?1 AND deleted_ms IS NULL ORDER BY booking_date DESC, id DESC LIMIT 24",
        )?
        .query_map([loan_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    texts.extend(
        linked_payments(conn, loan_id)?
            .into_iter()
            .take(24)
            .map(|p| (p.booking_date, p.text)),
    );
    texts.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(texts.iter().find_map(|(_, t)| rate_in_text(t)))
}

#[uniffi::export]
impl Vault {
    /// The rates of a loan from the paying accounts, with the months they miss counted as paid.
    pub fn loan_rate_history(&self, account_id: i64) -> Result<LoanPaymentHistory, CoreError> {
        let db = self.db()?;
        require_loan(&db, account_id)?;
        // a manual loan stores its anchor balance as opening balance when no loan amount was
        // entered (stamp 0): no loan amount then
        let (balance, initial, balance_date, manual, unknown): (
            i64,
            Option<i64>,
            String,
            bool,
            bool,
        ) = db.query_row(
            "SELECT balance_cents,
                    CASE WHEN initial_balance_ms = 0
                          AND EXISTS (SELECT 1 FROM loan_terms l WHERE l.account_id = accounts.id)
                         THEN NULL ELSE initial_balance_cents END,
                    balance_date,
                    EXISTS (SELECT 1 FROM loan_terms l WHERE l.account_id = accounts.id),
                    balance_unknown
               FROM accounts WHERE id = ?1",
            [account_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )?;
        // a bank loan's own bookings come from the bank; a manual loan's may be mirrored rates
        let start_date: String = if manual {
            String::new()
        } else {
            db.query_row(
                "SELECT COALESCE(MIN(booking_date), '') FROM transactions
                  WHERE account_id = ?1 AND deleted_ms IS NULL",
                [account_id],
                |r| r.get(0),
            )?
        };
        let stored_rate = match super::load_setup(&db, account_id)? {
            Some(setup) => setup.interest_rate_ppm,
            None => super::conditions::stored(&db, account_id)?.and_then(|c| c.0.interest_rate_ppm),
        };
        let rate_ppm = match stored_rate {
            Some(r) => Some(r),
            None => rate_from_texts(&db, account_id)?,
        };
        let mut h = history_from(HistoryInput {
            payments: linked_payments(&db, account_id)?,
            original: initial.map(i64::abs),
            remaining: -balance,
            rate_ppm,
            extras: extras_stored(&db, account_id)?
                .map(|e| e.0)
                .unwrap_or_default(),
            balance_date,
            start_date,
        });
        if unknown {
            // measured against the bank's balance, and there is none yet
            h.extra_principal_cents = None;
        }
        Ok(h)
    }

    /// The extra repayments entered for a loan, oldest first.
    pub fn loan_extra_payments(&self, account_id: i64) -> Result<Vec<LoanExtraPayment>, CoreError> {
        let db = self.db()?;
        require_loan(&db, account_id)?;
        Ok(extras_stored(&db, account_id)?
            .map(|e| e.0)
            .unwrap_or_default())
    }

    /// Stores the extra repayments of a loan (replacing the list); an empty list clears it. They
    /// only refine the split of [`Vault::loan_rate_history`], never the balance.
    pub fn set_loan_extra_payments(
        &self,
        account_id: i64,
        extras: Vec<LoanExtraPayment>,
    ) -> Result<(), CoreError> {
        if extras.len() > MAX_EXTRAS {
            return Err(CoreError::invalid(tr("Zu viele Sondertilgungen.")));
        }
        let mut list = extras;
        for e in &list {
            if !parse_iso(&e.date).is_some_and(|d| d.to_string() == e.date) {
                return Err(CoreError::invalid(tr(
                    "Ungültiges Datum einer Sondertilgung.",
                )));
            }
            if e.amount_cents <= 0 {
                return Err(CoreError::invalid(tr(
                    "Eine Sondertilgung muss größer als 0 sein.",
                )));
            }
        }
        list.sort_by(|a, b| {
            a.date
                .cmp(&b.date)
                .then(a.amount_cents.cmp(&b.amount_cents))
        });
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        require_loan(&tx, account_id)?;
        let old = extras_stored(&tx, account_id)?;
        if old.as_ref().map_or(list.is_empty(), |o| o.0 == list) {
            return Ok(());
        }
        tx.execute_batch(SCHEMA)?;
        let entries: Vec<String> = list
            .iter()
            .map(|e| format!("{}={}", e.date, e.amount_cents))
            .collect();
        let stamp = next_version_stamp(old.map_or(0, |o| o.1));
        tx.execute(
            "INSERT INTO loan_extra_repayments(account_id, entries, updated_ms) VALUES (?1, ?2, ?3)
             ON CONFLICT(account_id) DO UPDATE SET entries = ?2, updated_ms = ?3",
            params![account_id, entries.join(";"), stamp],
        )?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "rate_history_tests.rs"]
mod tests;
