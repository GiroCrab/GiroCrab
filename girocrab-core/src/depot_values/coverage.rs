//! Coverage of the depot value history ("Datenlage"): which days a source or a position has a
//! value on, and where the series has gaps. The answer is spans and gaps, not daily points.
//!
//! Gap rule (only here, the apps do not repeat it): between two consecutive days with a value, the
//! days without one are a gap when they hold at least two working days in a row (Mon–Fri; a weekend
//! does not break the run and does not count). A crypto depot trades every day: every missing calendar day
//! is a gap. Before the first and after the last day there is no gap; a last day older than three
//! working days (crypto: three days) marks the series `stale`. Public holidays are not known, a
//! bank holiday between two fetches counts as a working day.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use rusqlite::Connection;

use super::observations::{day_text, position_key};
use super::positions::positions_with_days;
use crate::error::{CoreError, CoreResult};
use crate::vault::Vault;

/// A run of days with values that no gap interrupts.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CoverageSpan {
    pub from: String,
    pub to: String,
    /// Days with a value inside the span.
    pub days: u32,
}

/// Days without a value between two days with one.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CoverageGap {
    /// First and last day without a value.
    pub from: String,
    pub to: String,
    /// The days the rule counts: working days, calendar days for a crypto depot.
    pub missing_days: u32,
}

/// What one source (`fetch` / `import`) delivered for the depot total.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SourceCoverage {
    pub source: String,
    pub first_date: String,
    pub last_date: String,
    /// Days with a value.
    pub days: u32,
    /// Of these, days dated with the retrieval day because the bank named none.
    pub assumed_days: u32,
    /// Days the other source has a value on as well.
    pub overlap_days: u32,
    pub spans: Vec<CoverageSpan>,
    pub gaps: Vec<CoverageGap>,
}

/// A position with a value history, sold or no longer reported ones included.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PositionCoverage {
    /// ISIN, `cash` or `name:…`.
    pub position: String,
    pub name: String,
    pub currency: String,
    /// Series in another currency than the depot's (shown apart, not summed).
    pub foreign_currency: bool,
    /// In the depot's current holdings.
    pub held: bool,
    /// Last value is a confirmed 0.
    pub sold: bool,
    pub first_date: String,
    pub last_date: String,
    pub days: u32,
    /// A held position whose last day is too old.
    pub stale: bool,
    pub spans: Vec<CoverageSpan>,
    pub gaps: Vec<CoverageGap>,
}

/// A position in the current holdings that has no value history.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct HeldPosition {
    pub isin: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DepotCoverage {
    pub account_id: i64,
    pub name: String,
    pub currency: String,
    /// Crypto depot: the gap rule counts calendar days.
    pub crypto: bool,
    /// No value history at all (only the reported balance).
    pub balance_only: bool,
    /// Today, the reference of `stale`.
    pub today: String,
    /// First and last day of the depot total over all sources; empty without one.
    pub first_date: String,
    pub last_date: String,
    pub stale: bool,
    /// Depot total over all sources together.
    pub spans: Vec<CoverageSpan>,
    pub gaps: Vec<CoverageGap>,
    pub sources: Vec<SourceCoverage>,
    /// Other currencies the depot total was reported in: kept apart, not in the totals.
    pub foreign_currencies: Vec<String>,
    pub positions: Vec<PositionCoverage>,
    /// Held positions without any value history.
    pub held_without_history: Vec<HeldPosition>,
}

fn date_of(key: u32) -> Option<Date> {
    Date::new(
        i16::try_from(key / 10_000).ok()?,
        i8::try_from(key / 100 % 100).ok()?,
        i8::try_from(key % 100).ok()?,
    )
    .ok()
}

fn key_of(d: Date) -> u32 {
    d.year() as u32 * 10_000 + d.month() as u32 * 100 + d.day() as u32
}

fn is_workday(d: Date) -> bool {
    d.weekday().to_monday_zero_offset() < 5
}

/// The days the rule counts strictly between `a` and `b`, with the first and last day without a
/// value; `None` when none is missing.
fn missing(a: u32, b: u32, crypto: bool) -> Option<(u32, u32, u32)> {
    let (mut d, end) = (date_of(a)?.tomorrow().ok()?, date_of(b)?);
    let (first, mut last, mut counted) = (key_of(d), 0, 0);
    while d < end {
        last = key_of(d);
        counted += u32::from(crypto || is_workday(d));
        d = d.tomorrow().ok()?;
    }
    (last != 0).then_some((first, last, counted))
}

/// Spans and gaps of the sorted days `days` ([`day_key`](super::observations::day_key)s).
pub(crate) fn spans_and_gaps(days: &[u32], crypto: bool) -> (Vec<CoverageSpan>, Vec<CoverageGap>) {
    let (mut spans, mut gaps) = (Vec::new(), Vec::new());
    let Some(&first) = days.first() else {
        return (spans, gaps);
    };
    // a crypto depot trades every day: each missing day is a gap
    let min_gap = if crypto { 1 } else { 2 };
    let (mut start, mut count) = (first, 1_u32);
    for w in days.windows(2) {
        match missing(w[0], w[1], crypto) {
            Some((from, to, counted)) if counted >= min_gap => {
                spans.push(CoverageSpan {
                    from: day_text(start),
                    to: day_text(w[0]),
                    days: count,
                });
                gaps.push(CoverageGap {
                    from: day_text(from),
                    to: day_text(to),
                    missing_days: counted,
                });
                (start, count) = (w[1], 1);
            }
            _ => count += 1,
        }
    }
    spans.push(CoverageSpan {
        from: day_text(start),
        to: day_text(days[days.len() - 1]),
        days: count,
    });
    (spans, gaps)
}

/// The last day is older than three working days (crypto: three days) before `today`.
fn is_stale(last: u32, today: Date, crypto: bool) -> bool {
    let Some(mut d) = date_of(last).and_then(|d| d.tomorrow().ok()) else {
        return false;
    };
    let mut n = 0;
    while d <= today {
        n += u32::from(crypto || is_workday(d));
        d = match d.tomorrow() {
            Ok(next) => next,
            Err(_) => break,
        };
    }
    n > 3
}

fn is_crypto_depot(conn: &Connection, account_id: i64) -> CoreResult<bool> {
    if crate::crypto::is_crypto(conn, account_id)? {
        return Ok(true);
    }
    // a Bitcoin wallet stays a crypto depot when it is empty (its holdings are removed then)
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM accounts a JOIN bank_connections b ON b.id = a.connection_id
                        WHERE a.id = ?1 AND b.connector IN ('bitcoin', 'bitcoincore'))
            OR (EXISTS (SELECT 1 FROM holdings WHERE account_id = ?1)
                AND NOT EXISTS (SELECT 1 FROM holdings h
                                LEFT JOIN holding_classifications c ON c.holding_id = h.id
                                WHERE h.account_id = ?1 AND COALESCE(c.direct_crypto, 0) = 0))",
        [account_id],
        |r| r.get(0),
    )?)
}

pub(crate) fn depot_coverage(
    conn: &Connection,
    account_id: i64,
    name: String,
    currency: String,
    today: Date,
) -> CoreResult<DepotCoverage> {
    let crypto = is_crypto_depot(conn, account_id)?;
    // days of the derived depot total per source (one value per day and source)
    let mut by_source: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    {
        let mut q = conn.prepare(
            "SELECT source, value_date FROM depot_values WHERE account_id = ?1
             ORDER BY source, value_date",
        )?;
        let rows = q.query_map([account_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (source, date) = row?;
            let key = super::observations::day_key(&date);
            if key != 0 {
                by_source.entry(source).or_default().push(key);
            }
        }
    }
    let assumed: BTreeSet<u32> = {
        let mut q = conn.prepare(
            "SELECT DISTINCT o.value_date FROM depot_observations o
             JOIN depot_values v ON v.account_id = o.account_id AND v.value_date = o.value_date
                  AND v.source = 'fetch' AND v.observed_ms = o.observed_ms
             WHERE o.account_id = ?1 AND o.kind = 'total' AND o.date_assumed = 1
                  AND o.currency = ?2 AND o.source = 'fetch'",
        )?;
        let rows = q.query_map(rusqlite::params![account_id, currency], |r| {
            r.get::<_, String>(0)
        })?;
        let mut set = BTreeSet::new();
        for d in rows {
            set.insert(super::observations::day_key(&d?));
        }
        set
    };
    let mut sources = Vec::new();
    for (source, days) in &by_source {
        let (spans, gaps) = spans_and_gaps(days, crypto);
        let is_fetch = source == super::observations::SOURCE_FETCH;
        sources.push(SourceCoverage {
            source: source.clone(),
            first_date: day_text(days[0]),
            last_date: day_text(days[days.len() - 1]),
            days: days.len() as u32,
            assumed_days: if is_fetch {
                days.iter().filter(|d| assumed.contains(d)).count() as u32
            } else {
                0
            },
            // days another source has a value on as well
            overlap_days: days
                .iter()
                .filter(|d| {
                    by_source
                        .iter()
                        .any(|(o, other)| o != source && other.binary_search(d).is_ok())
                })
                .count() as u32,
            spans,
            gaps,
        });
    }
    // fetch before import
    sources.sort_by_key(|s| super::observations::source_rank(&s.source));
    let all: Vec<u32> = by_source
        .values()
        .flatten()
        .copied()
        .collect::<BTreeSet<u32>>()
        .into_iter()
        .collect();
    let (spans, gaps) = spans_and_gaps(&all, crypto);
    let last = all.last().copied();
    let foreign_currencies: Vec<String> = {
        let mut q = conn.prepare(
            "SELECT DISTINCT currency FROM depot_observations
             WHERE account_id = ?1 AND kind = 'total' AND currency <> ?2 ORDER BY currency",
        )?;
        let rows = q.query_map(rusqlite::params![account_id, currency], |r| r.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    let mut positions = Vec::new();
    let mut with_history = BTreeSet::new();
    for (p, days) in positions_with_days(conn, account_id)? {
        let keys: Vec<u32> = days.iter().map(|(d, _)| *d).collect();
        let (spans, gaps) = spans_and_gaps(&keys, crypto);
        let last_day = keys.last().copied().unwrap_or(0);
        with_history.insert(p.position.clone());
        positions.push(PositionCoverage {
            foreign_currency: p.currency != currency,
            sold: p.last_value_cents == 0,
            stale: p.held && p.last_value_cents != 0 && is_stale(last_day, today, crypto),
            days: keys.len() as u32,
            position: p.position,
            name: p.name,
            currency: p.currency,
            held: p.held,
            first_date: p.first_date,
            last_date: p.last_date,
            spans,
            gaps,
        });
    }
    let mut held_without_history = Vec::new();
    {
        let mut q = conn.prepare(
            "SELECT isin, name FROM holdings WHERE account_id = ?1 ORDER BY lower(name), id",
        )?;
        let rows = q.query_map([account_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (isin, name) = row?;
            if position_key(&isin, &name).is_some_and(|k| !with_history.contains(&k)) {
                held_without_history.push(HeldPosition { isin, name });
            }
        }
    }
    let has_observations: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM depot_observations WHERE account_id = ?1)",
        [account_id],
        |r| r.get(0),
    )?;
    Ok(DepotCoverage {
        account_id,
        name,
        currency,
        crypto,
        balance_only: !has_observations && all.is_empty(),
        today: crate::dates::iso(today),
        first_date: all.first().map(|d| day_text(*d)).unwrap_or_default(),
        last_date: last.map(day_text).unwrap_or_default(),
        stale: last.is_some_and(|d| is_stale(d, today, crypto)),
        spans,
        gaps,
        sources,
        foreign_currencies,
        positions,
        held_without_history,
    })
}

#[uniffi::export]
impl Vault {
    /// Coverage of the value history of the securities depots among `account_ids` (empty = all),
    /// in the order of the accounts: spans and gaps of the depot total per source and of each
    /// position, the held positions without a history. Read-only; no per-day points.
    pub fn depot_history_coverage(
        &self,
        account_ids: Vec<i64>,
    ) -> Result<Vec<DepotCoverage>, CoreError> {
        let today = crate::dates::today();
        // one guard for the accounts and their coverage; no `list_accounts` (it refreshes balances)
        let conn = self.db()?;
        let depots: Vec<(i64, String, String)> = {
            let mut q = conn.prepare(
                "SELECT id, name, currency FROM accounts
                 WHERE kind = 'brokerage' AND deleted_ms IS NULL ORDER BY sort_order, id",
            )?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        depots
            .into_iter()
            .filter(|(id, _, _)| account_ids.is_empty() || account_ids.contains(id))
            .map(|(id, name, currency)| depot_coverage(&conn, id, name, currency, today))
            .collect()
    }
}

#[cfg(test)]
mod tests;
