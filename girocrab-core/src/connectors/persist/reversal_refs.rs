//! Some banks give a booking and its reversal (purchase and refund) the same
//! reference (#3705). Stored under one id, one of the two would be dropped.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};

use super::*;
use crate::dates::{BANK_DAY_SQL, days_between, parse_iso};

/// Appended to the reference of the second direction. The control character
/// keeps the id apart from any reference a bank sends.
pub(crate) const REVERSAL_IN: &str = "\u{1f}in";
pub(crate) const REVERSAL_OUT: &str = "\u{1f}out";

/// A bank reference that itself holds the control character gets it doubled, so
/// no reference can equal a generated id (`<reference>` + suffix): escaped
/// references hold the character only in even runs, generated ids end in an odd one.
fn escape_reference(reference: &str) -> String {
    reference.replace('\u{1f}', "\u{1f}\u{1f}")
}

/// The content a stored row or fetched booking is matched by: the fields of
/// [`RemoteTransaction::content_key`] plus the currency.
fn content_of(
    date: &str,
    value_date: &str,
    cents: i64,
    currency: &str,
    counterparty: &str,
    purpose: &str,
) -> String {
    format!(
        "{date}\u{1f}{value_date}\u{1f}{cents}\u{1f}{counterparty}\u{1f}{purpose}\u{1f}{currency}"
    )
}

fn same_currency(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// A stored row that shares a bank reference with the fetched bookings.
struct StoredRow {
    id: String,
    /// The day the bank gave this booking when it last listed it ([`remember_bank_dates`]).
    /// None: not listed since the app keeps it, or the bank gave none; the stored date may be
    /// another (import, day of the fetch).
    bank_date: Option<String>,
    cents: i64,
    currency: String,
    content: String,
}

/// The place of `id` in the series of `base`: plain, `<base><suffix>`, `<base><suffix>1`, …
fn slot(base: &str, id: &str) -> Option<(usize, usize)> {
    let rest = id.strip_prefix(base)?;
    if rest.is_empty() {
        return Some((0, 0));
    }
    [REVERSAL_IN, REVERSAL_OUT]
        .iter()
        .enumerate()
        .find_map(|(series, suffix)| {
            let number = rest.strip_prefix(suffix)?;
            let n: usize = if number.is_empty() {
                0
            } else {
                // only the numbers given out below: `in01` is an id of the bank
                number
                    .parse()
                    .ok()
                    .filter(|n: &usize| *n > 0 && n.to_string() == number)?
            };
            Some((series + 1, n))
        })
}

/// Stored rows of the plain reference and both direction series of `base`, in slot order. A merge
/// can leave free slots in a series. Includes soft-deleted rows: they keep their id.
fn stored_rows(
    tx: &Connection,
    connection_id: i64,
    account_ref: &str,
    base: &str,
) -> CoreResult<Vec<StoredRow>> {
    let mut q = tx.prepare_cached(&format!(
        "SELECT t.booking_date, t.value_date, t.amount_cents,
                t.currency, t.counterparty, t.purpose, {BANK_DAY_SQL}, t.external_id
           FROM transactions t JOIN accounts a ON a.id = t.account_id
          WHERE a.connection_id = ?1 AND a.external_ref = ?2
            AND (t.external_id = ?3
                 OR t.external_id > ?3 || char(31) AND t.external_id < ?3 || char(32))"
    ))?;
    let rows = q
        .query_map(params![connection_id, account_ref, base], |r| {
            Ok(StoredRow {
                id: r.get(7)?,
                bank_date: r.get(6)?,
                cents: r.get(2)?,
                currency: r.get(3)?,
                content: content_of(
                    &r.get::<_, String>(0)?,
                    &r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    &r.get::<_, String>(3)?,
                    &r.get::<_, String>(4)?,
                    &r.get::<_, String>(5)?,
                ),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut rows: Vec<_> = rows
        .into_iter()
        .filter_map(|r| Some((slot(base, &r.id)?, r)))
        .collect();
    rows.sort_by_key(|(slot, _)| *slot);
    Ok(rows.into_iter().map(|(_, r)| r).collect())
}

/// Gives every booking that shares a bank reference its own id. The plain
/// reference names the first booking of its direction; the other direction, and
/// any further booking of the same direction, gets `<reference>` + [`REVERSAL_IN`]
/// or [`REVERSAL_OUT`], numbered from the second one on (`...in1`, `...in2`, ...).
/// Stored rows keep their id, whatever the order or window of a later fetch.
/// `since`: account (external ref) → first day the fetch asked for, where known.
pub(super) fn separate_reversals(
    tx: &Connection,
    kind: ConnectorKind,
    connection_id: i64,
    since: &HashMap<String, String>,
    transactions: &mut [RemoteTransaction],
) -> CoreResult<()> {
    let mut stored = tx.prepare_cached(
        // includes soft-deleted rows, they keep their id
        "SELECT t.amount_cents < 0 FROM transactions t JOIN accounts a ON a.id = t.account_id
          WHERE a.connection_id = ?1 AND a.external_ref = ?2 AND t.external_id = ?3",
    )?;
    for t in transactions.iter_mut() {
        if t.external_id.contains('\u{1f}') {
            let raw = std::mem::take(&mut t.external_id);
            let escaped = escape_reference(&raw);
            let mut exists = |id: &str| -> CoreResult<bool> {
                Ok(stored
                    .query_row(params![connection_id, t.account_ref, id], |_| Ok(()))
                    .optional()?
                    .is_some())
            };
            // A row stored before the escaping keeps its id and deletion state, unless the
            // raw id has the shape of a generated one.
            let generated = raw.ends_with(REVERSAL_IN) || raw.ends_with(REVERSAL_OUT);
            let keep_raw = !generated && !exists(&escaped)? && exists(&raw)?;
            t.external_id = if keep_raw { raw } else { escaped };
        }
    }

    // stored rows of both direction series per (account, bank reference)
    let mut by_base: HashMap<(String, String), Vec<StoredRow>> = HashMap::new();
    // how often this fetch lists each of them
    let mut listed: HashMap<(String, String), usize> = HashMap::new();
    for t in transactions.iter() {
        let key = (t.account_ref.clone(), t.external_id.clone());
        *listed.entry(key.clone()).or_default() += 1;
        if let std::collections::hash_map::Entry::Vacant(e) = by_base.entry(key) {
            let mut rows = stored_rows(tx, connection_id, &t.account_ref, &t.external_id)?;
            rows.sort_by(|a, b| a.bank_date.cmp(&b.bank_date));
            e.insert(rows);
        }
    }
    // (account, id) already given to a booking in this fetch
    let mut taken: HashSet<(String, String)> = HashSet::new();
    let mut matched = vec![false; transactions.len()];
    // Reserve every id whose stored row holds the same booking (direction and
    // stable content) before giving out any other id, in both direction series.
    for (i, t) in transactions.iter_mut().enumerate() {
        let key = (t.account_ref.clone(), t.external_id.clone());
        let content = content_of(
            &t.booking_date,
            &t.value_date,
            t.amount_cents,
            &t.currency,
            &t.counterparty,
            &t.purpose,
        );
        let row = by_base[&key].iter().find(|r| {
            r.content == content && !taken.contains(&(t.account_ref.clone(), r.id.clone()))
        });
        if let Some(row) = row {
            let id = row.id.clone();
            t.external_id = id.clone();
            taken.insert((t.account_ref.clone(), id));
            matched[i] = true;
        }
    }
    let by_amount = |t: &RemoteTransaction| keeps_bank_date(kind, t);
    // Whether the bank last dated the row before the first day asked for: the booking listed now is
    // that one with a corrected date, or another one of the same amount (#4051). Only two days of
    // the bank say so.
    let before_start = |r: &StoredRow, t: &RemoteTransaction| {
        let days = r.bank_date.as_deref().zip(t.bank_day());
        since
            .get(&t.account_ref)
            .is_some_and(|s| days.is_some_and(|(old, new)| old < s.as_str() && new >= s.as_str()))
    };
    // The connector asks the bank for a listing that shows both (`let_the_bank_count`), so this is
    // left for a bank that gave none and for rows older than it shows: from a week apart it counts
    // as another one. Only for a reference known to name several bookings: a single one keeps its
    // row, whatever date the bank moves it to.
    // Limits then: the later of two equal refunds is taken for the first when they are less than
    // a week apart, when the first is the only stored row (purchase never fetched) or when its
    // bank date is not known. A correction by a week or more across the start adds a row, and so
    // does one that puts a refund on the day another one had before the bank moved that one: the
    // first pass goes by the stored date. Going by the bank's day there instead would keep two
    // refunds swapped for good, which this pass puts right as soon as a fetch lists both.
    let another = |r: &StoredRow, t: &RemoteTransaction| {
        let key = (t.account_ref.clone(), t.external_id.clone());
        (by_base[&key].len() > 1 || listed[&key] > 1)
            && before_start(r, t)
            && days_apart(r.bank_date.as_deref(), &t.booking_date).is_some_and(|days| days >= 7)
    };
    // Then the slots of the same amount and currency, before a booking without a currency
    // may take one of them. First every row whose bank day is listed goes to a booking of that day,
    // then the oldest booking takes the oldest row, so that a changed text or date does not hand
    // the row of one refund to another. A booking the bank gave no day goes to a row without one.
    let mut by_date: Vec<usize> = (0..transactions.len()).collect();
    by_date.sort_by(|&a, &b| {
        transactions[a]
            .booking_date
            .cmp(&transactions[b].booking_date)
    });
    let rounds = [true, false]
        .into_iter()
        .flat_map(|same_day| by_date.iter().map(move |&i| (same_day, i)));
    for (same_day, i) in rounds {
        let t = &mut transactions[i];
        if matched[i] || !by_amount(t) {
            continue;
        }
        let key = (t.account_ref.clone(), t.external_id.clone());
        // a row that needs no corrected date goes first, then the oldest
        let row = by_base[&key]
            .iter()
            .filter(|r| {
                r.cents == t.amount_cents
                    && same_currency(&r.currency, &t.currency)
                    && (!same_day || r.bank_date.as_deref() == t.bank_day())
                    && !another(r, t)
                    && !taken.contains(&(t.account_ref.clone(), r.id.clone()))
            })
            .min_by_key(|r| before_start(r, t));
        if let Some(row) = row {
            t.external_id = row.id.clone();
            taken.insert((t.account_ref.clone(), row.id.clone()));
            matched[i] = true;
        }
    }
    // Unmatched bookings (the bank or the user changed a text or date) take a still-free
    // stored slot first, then a fresh id (plain before direction-specific suffixes).
    // A card portal's id names one booking whose amount may change on posting, so the
    // direction decides, as for open holds. Enable Banking can give several partial refunds
    // one reference: there another amount is another booking, also when the fetch no longer
    // lists the earlier one.
    let same_slot = |r: &StoredRow, t: &RemoteTransaction| {
        if by_amount(t) {
            // the same currency was matched above
            r.cents == t.amount_cents
                && (r.currency.trim().is_empty() || t.currency.trim().is_empty())
                && !another(r, t)
        } else {
            (r.cents < 0) == (t.amount_cents < 0)
        }
    };
    for (i, t) in transactions.iter_mut().enumerate() {
        if matched[i] {
            continue;
        }
        let debit = t.amount_cents < 0;
        let base = t.external_id.clone();
        let suffix = if debit { REVERSAL_OUT } else { REVERSAL_IN };
        let rows = &by_base[&(t.account_ref.clone(), base.clone())];
        let taken_by = |id: &str| taken.contains(&(t.account_ref.clone(), id.to_string()));
        let stored_free = rows
            .iter()
            .find(|r| same_slot(r, t) && !taken_by(&r.id))
            .map(|r| r.id.clone());
        let chosen = match stored_free {
            Some(id) => id,
            None if !rows.iter().any(|r| r.id == base) && !taken_by(&base) => base,
            None => {
                let mut n = 0usize;
                loop {
                    let id = if n == 0 {
                        format!("{base}{suffix}")
                    } else {
                        format!("{base}{suffix}{n}")
                    };
                    if !rows.iter().any(|r| r.id == id) && !taken_by(&id) {
                        break id;
                    }
                    n += 1;
                }
            }
        };
        t.external_id = chosen.clone();
        taken.insert((t.account_ref.clone(), chosen));
    }
    Ok(())
}

fn days_apart(from: Option<&str>, to: &str) -> Option<i64> {
    let (from, to) = (from.and_then(parse_iso)?, parse_iso(to)?);
    Some(days_between(from, to))
}

/// The bookings matched by amount: each has its own row and keeps the bank's date, if it gave one.
fn keeps_bank_date(kind: ConnectorKind, t: &RemoteTransaction) -> bool {
    kind == ConnectorKind::EnableBanking && !t.external_id.starts_with("pending-")
}

/// Keeps the day the bank gave each listed booking, in `date_ms`: the start moves on with every
/// fetch, and a booking stored under an older date would later count as one from before it. Runs
/// after storing, when new and adopted rows have their id. The stored date stays: by it another
/// device recognises the booking.
pub(super) fn remember_bank_dates(
    tx: &Connection,
    kind: ConnectorKind,
    connection_id: i64,
    transactions: &[RemoteTransaction],
) -> CoreResult<()> {
    let mut remember = tx.prepare_cached(
        "UPDATE transactions SET date_ms = strftime('%s', ?4) * 1000
          WHERE account_id = (SELECT id FROM accounts WHERE connection_id = ?1 AND external_ref = ?2)
            AND external_id = ?3 AND date_ms <> strftime('%s', ?4) * 1000",
    )?;
    for t in transactions.iter().filter(|t| keeps_bank_date(kind, t)) {
        if let Some(day) = t.bank_day() {
            remember.execute(params![connection_id, t.account_ref, t.external_id, day])?;
        }
    }
    Ok(())
}

/// The bookings a listing is compared with ([`ConnectContext::stored_bookings`]), as far back as
/// banks show them without an approval, oldest first. Soft-deleted ones too: the bank still lists
/// them. Imported ones not: they do not show what the bank listed. The bank's day counts; the
/// stored one, which has the index, can be older (a year at most).
pub(super) fn stored_bookings(
    db: &Connection,
    kind: ConnectorKind,
    connection_id: i64,
    skipped: &[String],
    today: jiff::civil::Date,
) -> CoreResult<Vec<RemoteTransaction>> {
    if kind != ConnectorKind::EnableBanking {
        return Ok(Vec::new());
    }
    let oldest = today - crate::dates::days(crate::connectors::history::QUIET_MAX_DAYS);
    let mut q = db.prepare(&format!(
        "SELECT a.external_ref, t.external_id, t.amount_cents, t.currency,
                COALESCE({BANK_DAY_SQL}, t.booking_date) AS bank_day
           FROM transactions t JOIN accounts a ON a.id = t.account_id
          WHERE a.connection_id = ?1 AND t.booking_date >= date(?2, '-1 year')
            AND bank_day >= ?2 AND t.external_id NOT LIKE 'pending-%'
            AND t.external_id NOT LIKE 'mm-%'
          ORDER BY bank_day"
    ))?;
    let rows = q.query_map(params![connection_id, crate::dates::iso(oldest)], |r| {
        let id: String = r.get(1)?;
        Ok(RemoteTransaction {
            account_ref: r.get(0)?,
            external_id: crate::sync_merge::split_generated(&id).0.to_string(),
            amount_cents: r.get(2)?,
            currency: r.get(3)?,
            booking_date: r.get(4)?,
            ..Default::default()
        })
    })?;
    let mut out = rows.collect::<Result<Vec<_>, _>>()?;
    out.retain(|t| !skipped.contains(&t.account_ref));
    Ok(out)
}
