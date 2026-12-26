//! Which imported row belongs to which bank booking when several bookings of one amount
//! compete for them (#2884).
//!
//! Taken one by one, each booking picks the nearest free row. In a series of equal payments
//! on consecutive days that goes wrong when the import carries the payment day and the bank
//! posts days later: a booking takes the row of a later payment, and at the end one row and
//! one booking are left over, stored as a duplicate. Here the bookings are matched together:
//! as many as possible, then as close in date as possible.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, hash_map::Entry};

use rusqlite::{Connection, OptionalExtension, params};

use super::{
    Twin, UNTOUCHED_BANK_ROW_SQL, bank_booking_closer, e2e_ref, fingerprint, loan_link_kept,
    names_to_match, same_twin, twin_hits,
};
use crate::connectors::RemoteTransaction;
use crate::dates::parse_iso;
use crate::error::CoreResult;

/// The planned answer for one booking of a fetch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlannedTwin {
    /// The stored row of the booking; `None` = new to the vault.
    pub(crate) stored: Option<i64>,
    /// The imported row it belongs to; `None` = none is left for it.
    pub(crate) import: Option<i64>,
}

impl PlannedTwin {
    /// Whether the imported row is still free. It always should be; a row another booking has
    /// taken over must not get a second bank id.
    pub(crate) fn holds(&self, conn: &Connection) -> CoreResult<bool> {
        let Some(import) = self.import else {
            return Ok(true);
        };
        Ok(conn
            .prepare_cached(
                "SELECT 1 FROM transactions
                  WHERE id = ?1 AND external_id LIKE 'mm-%' AND deleted_ms IS NULL",
            )?
            .exists([import])?)
    }
}

/// A booking of a fetch that may belong to an imported row.
#[derive(Clone, Copy)]
pub(crate) struct Fetched<'a> {
    pub(crate) index: usize,
    pub(crate) account: i64,
    pub(crate) booking: &'a RemoteTransaction,
    /// The stored row that gets this booking's id with this fetch.
    pub(crate) renamed: Option<i64>,
    /// A stored row whose text the user edited does not give way to an imported one.
    pub(crate) keeps_edited_text: bool,
}

/// Plans the bookings of a fetch that compete for imported rows;
/// the others are not in the result and are matched one by one as before. No holds.
pub(crate) fn plan_twins<'a>(
    conn: &Connection,
    bookings: impl Iterator<Item = Fetched<'a>>,
) -> CoreResult<HashMap<usize, PlannedTwin>> {
    let mut groups: HashMap<(i64, i64), Vec<Fetched>> = HashMap::new();
    for f in bookings {
        let key = (f.account, f.booking.amount_cents);
        groups.entry(key).or_default().push(f);
    }
    groups.retain(|_, g| g.len() > 1 && g.iter().any(|f| payment_day(f.booking).is_some()));
    let mut has_import: HashMap<i64, bool> = HashMap::new();
    let mut plan = HashMap::new();
    for ((account, _), group) in groups {
        let imported = match has_import.get(&account) {
            Some(known) => *known,
            None => {
                let found = has_imported_rows(conn, account)?;
                has_import.insert(account, found);
                found
            }
        };
        if imported && let Some(planned) = plan_group(conn, account, &group)? {
            plan.extend(planned);
        }
    }
    Ok(plan)
}

/// The day of a card payment the bank posted later.
fn payment_day(t: &RemoteTransaction) -> Option<&str> {
    Some(t.value_date.as_str()).filter(|v| !v.is_empty() && *v < t.booking_date.as_str())
}

fn has_imported_rows(conn: &Connection, account: i64) -> CoreResult<bool> {
    // a range instead of LIKE: it uses the unique index (account_id, external_id)
    Ok(conn
        .prepare_cached(
            "SELECT 1 FROM transactions WHERE account_id = ?1
              AND external_id >= 'mm-' AND external_id < 'mm.' AND deleted_ms IS NULL",
        )?
        .exists([account])?)
}

/// `None`: something else than the date tells these bookings or rows apart, which the
/// one-by-one search decides ([`super::pick_twin`]).
fn plan_group(
    conn: &Connection,
    account: i64,
    group: &[Fetched],
) -> CoreResult<Option<Vec<(usize, PlannedTwin)>>> {
    let mut ids = HashSet::new();
    if group
        .iter()
        .map(|f| f.booking)
        .any(|t| e2e_ref(&t.end_to_end_id).is_some() || !ids.insert(&t.external_id))
    {
        return Ok(None);
    }
    let mut seats: Vec<(usize, Option<i64>, &str)> = Vec::new();
    let mut edges: Vec<Vec<(usize, i64)>> = Vec::new();
    let mut rows: Vec<Candidate> = Vec::new();
    let mut row_of: HashMap<i64, usize> = HashMap::new();
    // new bookings without any row: stored ones are seen by `bank_booking_closer`
    let mut unmatched: Vec<&RemoteTransaction> = Vec::new();
    // many equal payments on one day ask the same questions
    let mut known = HashMap::new();
    let mut closer = HashMap::new();
    for f in group {
        let t = f.booking;
        let stored: Option<(i64, bool, bool)> = conn
            .prepare_cached(
                // includes soft-deleted rows: a deleted booking is no new one
                "SELECT id, deleted_ms IS NOT NULL, text_ms != 0 FROM transactions
                  WHERE id = coalesce(?3, (SELECT id FROM transactions
                                            WHERE account_id = ?1 AND external_id = ?2))",
            )?
            .query_row(params![account, t.external_id, f.renamed], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?;
        let stored = match stored {
            Some((_, true, _)) => return Ok(None),
            Some((id, false, edited_text)) => {
                // edited, or an imported row already taken over: it stays as it is
                if edited_text && f.keeps_edited_text
                    || !conn.prepare_cached(UNTOUCHED_BANK_ROW_SQL)?.exists([id])?
                {
                    continue;
                }
                Some(id)
            }
            None => None,
        };
        let question = (
            stored,
            (&t.booking_date, &t.value_date, &t.currency, &t.purpose),
            (&t.counterparty, &t.original_counterparty),
            &t.counterparty_iban,
        );
        let twins = match known.entry(question) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => match candidates(conn, account, stored, t, &mut closer)? {
                Some(twins) => e.insert(twins),
                None => return Ok(None),
            },
        };
        let mut mine = Vec::new();
        for twin in &*twins {
            let row = *row_of.entry(twin.id).or_insert_with(|| {
                rows.push(twin.clone());
                rows.len() - 1
            });
            mine.push((row, twin.cost));
        }
        if mine.is_empty() && stored.is_none() {
            unmatched.push(t);
        }
        seats.push((f.index, stored, t.currency.as_str()));
        edges.push(mine);
    }
    let mut theirs = Vec::new();
    for t in unmatched {
        let day = parse_iso(&t.booking_date);
        theirs.extend(day.map(|day| (day, t.currency.as_str())));
    }
    for ((_, _, currency), mine) in seats.iter().zip(&mut edges) {
        if theirs.is_empty() {
            break;
        }
        // a row nearer to another payment of the amount is no match, see `bank_booking_closer`
        mine.retain(|(row, cost)| {
            let row = parse_iso(&rows[*row].date);
            !theirs.iter().any(|(day, other)| {
                let same = currency.is_empty() || other.is_empty();
                (same || currency.eq_ignore_ascii_case(other))
                    && row.is_some_and(|row| days_between(row, *day) < cost / DAY)
            })
        });
    }
    let mut matched = assign(&edges, rows.len());
    // a free row that fits as well but says something else: no guess. The row given up is free
    // for the others then, so this goes on until nothing changes.
    loop {
        let taken: HashSet<usize> = matched.iter().flatten().copied().collect();
        let unsure = |own: usize, mine: &[(usize, i64)]| {
            let cost = mine.iter().find(|(r, _)| *r == own).map(|(_, cost)| *cost);
            mine.iter().any(|(other, c)| {
                Some(*c) == cost
                    && !taken.contains(other)
                    && !rows[*other].says_the_same(&rows[own])
            })
        };
        let mut changed = false;
        for (row, mine) in matched.iter_mut().zip(&edges) {
            if row.is_some_and(|own| unsure(own, mine)) {
                *row = None;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    Ok(Some(
        seats
            .into_iter()
            .zip(matched)
            .map(|((i, stored, _), row)| {
                let import = row.map(|r| rows[r].id);
                (i, PlannedTwin { stored, import })
            })
            .collect(),
    ))
}

/// Cost of one day of distance; what else counts only decides between equal distances.
const DAY: i64 = 8;

/// An imported row a booking may belong to.
#[derive(Clone)]
struct Candidate {
    id: i64,
    date: String,
    category: i64,
    note: String,
    cost: i64,
}

impl Candidate {
    /// What the user entered or chose is the same.
    fn says_the_same(&self, other: &Self) -> bool {
        self.category == other.category && self.note == other.note
    }
}

/// All rows of [`super::IMPORTED_BY_FP_SQL`], for bookings without an end-to-end reference.
const EXACT_ROWS_SQL: &str = "SELECT id, booking_date, value_date, IFNULL(category_id, 0),
        trim(IFNULL(note, '')) FROM transactions
     WHERE account_id = ?1 AND import_fp = ?2 AND import_fp != ''
       AND external_id LIKE 'mm-%' AND external_id NOT LIKE 'mm-switch-pending-hold-%'
       AND (?3 = '' OR currency = '' OR upper(currency) = upper(?3))
       AND deleted_ms IS NULL";

fn days_between(a: jiff::civil::Date, b: jiff::civil::Date) -> i64 {
    a.duration_since(b).as_hours().abs() / 24
}

/// The imported rows `t` may belong to, with the cost of each: the distance in days first;
/// then a row that carries the same two dates (the import may swap them); then a row found
/// by the booking date; then one with exactly the booking's text. `None`: several rows of one day differ in content. `closer` keeps the
/// answers of [`bank_booking_closer`] for this account and amount.
fn candidates(
    conn: &Connection,
    account: i64,
    stored: Option<i64>,
    t: &RemoteTransaction,
    closer: &mut HashMap<(Option<i64>, String, i64, String), bool>,
) -> CoreResult<Option<Vec<Candidate>>> {
    let mut found: Vec<Candidate> = Vec::new();
    let mut add =
        |mut c: Candidate, value_date: &str, days: i64, by_payment_day: i64, similar: i64| {
            let (a, b) = (c.date.as_str(), value_date);
            let (booked, value) = (t.booking_date.as_str(), t.value_date.as_str());
            let same_dates = (a, b) == (booked, value) || (a, b) == (value, booked);
            c.cost = days * DAY + i64::from(!same_dates) * 4 + by_payment_day * 2 + similar;
            match found.iter_mut().find(|known| known.id == c.id) {
                Some(known) => known.cost = known.cost.min(c.cost),
                None => found.push(c),
            }
        };
    // a loan holds on to the stored row unless the imported one is linked to it, too
    let linked = match stored {
        Some(id) => conn
            .prepare_cached("SELECT 1 FROM loan_links WHERE transaction_id = ?1")?
            .exists([id])?,
        None => false,
    };
    let days =
        std::iter::once((t.booking_date.as_str(), 0)).chain(payment_day(t).map(|day| (day, 1)));
    for (day, by_payment_day) in days {
        for name in names_to_match(&t.counterparty, &t.original_counterparty) {
            let hits = twin_hits(
                conn,
                account,
                stored,
                day,
                t.amount_cents,
                &t.currency,
                &t.counterparty_iban,
                name,
                &t.purpose,
            )?;
            let mut by_day: HashMap<&str, &Twin> = HashMap::new();
            for hit in &hits {
                if !same_twin(by_day.entry(&hit.date).or_insert(hit), hit) {
                    return Ok(None);
                }
            }
            for hit in &hits {
                if linked
                    && let Some(id) = stored
                    && !loan_link_kept(conn, id, hit.id)?
                {
                    continue;
                }
                if hit.days > 0 {
                    let key = (stored, hit.date.clone(), hit.days, t.currency.clone());
                    let is_closer = match closer.entry(key) {
                        Entry::Occupied(e) => *e.get(),
                        Entry::Vacant(e) => *e.insert(bank_booking_closer(
                            conn,
                            account,
                            stored,
                            &hit.date,
                            hit.days,
                            t.amount_cents,
                            &t.currency,
                        )?),
                    };
                    if is_closer {
                        continue;
                    }
                }
                let candidate = Candidate {
                    id: hit.id,
                    date: hit.date.clone(),
                    category: hit.category,
                    note: hit.note.clone(),
                    cost: 0,
                };
                add(candidate, &hit.value_date, hit.days, by_payment_day, 1);
            }
            // a new booking also finds the rows of exactly its own text, however short
            if stored.is_none() {
                let text = (&t.counterparty_iban, &t.purpose);
                let fp = fingerprint(day, t.amount_cents, text.0, name, text.1);
                let mut exact = conn.prepare_cached(EXACT_ROWS_SQL)?;
                let mut exact = exact.query(params![account, fp, t.currency])?;
                while let Some(r) = exact.next()? {
                    let candidate = Candidate {
                        id: r.get(0)?,
                        date: r.get(1)?,
                        category: r.get(3)?,
                        note: r.get(4)?,
                        cost: 0,
                    };
                    add(candidate, &r.get::<_, String>(2)?, 0, by_payment_day, 0);
                }
            }
        }
    }
    found.sort_by(|a, b| (&a.date, a.id).cmp(&(&b.date, b.id)));
    Ok(Some(found))
}

/// One row (`0..rows`) or none for every booking: as many as possible, at the lowest total
/// cost (none negative). `edges[booking]` lists its rows with their costs.
///
/// Bookings are added one at a time along the cheapest path that lets others move to another
/// row (Hungarian method, Dijkstra with potentials). It stops at the first free row, so a long
/// series only looks at its neighbours. A booking may also stay alone, at a cost above all others.
fn assign(edges: &[Vec<(usize, i64)>], rows: usize) -> Vec<Option<usize>> {
    const ALONE: i64 = 1 << 32;
    let bookings = edges.len();
    // the places `rows..` stand for "alone", one per booking
    let mut owner: Vec<Option<usize>> = vec![None; rows + bookings];
    let mut place: Vec<Option<usize>> = vec![None; bookings];
    let mut booking_price = vec![0i64; bookings];
    let mut row_price = vec![0i64; rows + bookings];
    for start in 0..bookings {
        // row -> (distance, booking it was reached from)
        let mut reached: HashMap<usize, (i64, usize)> = HashMap::new();
        let mut done: Vec<(usize, i64)> = Vec::new();
        let mut heap = BinaryHeap::new();
        let (mut booking, mut so_far) = (start, 0);
        let (end, length) = loop {
            let alone = (rows + booking, ALONE);
            for (row, cost) in edges[booking].iter().copied().chain([alone]) {
                let there = so_far + cost - booking_price[booking] - row_price[row];
                if reached.get(&row).is_none_or(|(known, _)| there < *known) {
                    reached.insert(row, (there, booking));
                    heap.push(Reverse((there, row)));
                }
            }
            // never empty: the place of `start` for "alone" is free
            let Some(Reverse((distance, row))) = heap.pop() else {
                break (rows + start, so_far);
            };
            if distance > reached[&row].0 {
                continue;
            }
            match owner[row] {
                None => break (row, distance),
                Some(other) => {
                    done.push((row, distance));
                    (booking, so_far) = (other, distance);
                }
            }
        };
        booking_price[start] += length;
        for (row, distance) in done {
            row_price[row] -= length - distance;
            if let Some(other) = owner[row] {
                booking_price[other] += length - distance;
            }
        }
        let mut row = end;
        loop {
            let booking = reached[&row].1;
            owner[row] = Some(booking);
            match place[booking].replace(row) {
                Some(before) => row = before,
                None => break,
            }
        }
    }
    place
        .into_iter()
        .map(|p| p.filter(|row| *row < rows))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::assign;

    /// Every small case against trying all matchings.
    #[test]
    fn assign_matches_the_most_at_the_lowest_cost() {
        fn best(edges: &[Vec<(usize, i64)>], used: u32) -> (i64, i64) {
            let Some((first, rest)) = edges.split_first() else {
                return (0, 0);
            };
            // (unmatched, cost): smaller is better
            let (n, c) = best(rest, used);
            let mut result = (n + 1, c);
            for (row, cost) in first {
                if used & (1 << row) == 0 {
                    let (n, c) = best(rest, used | (1 << row));
                    result = result.min((n, c + cost));
                }
            }
            result
        }
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for _ in 0..3000 {
            let (bookings, rows) = (1 + next(6) as usize, 1 + next(6) as usize);
            let edges: Vec<Vec<(usize, i64)>> = (0..bookings)
                .map(|_| {
                    (0..rows)
                        .filter(|_| next(5) < 3)
                        .map(|r| (r, r as i64 % 2 + 3))
                        .collect::<Vec<_>>()
                })
                .collect();
            let edges: Vec<Vec<(usize, i64)>> = edges
                .into_iter()
                .map(|e| {
                    e.into_iter()
                        .map(|(r, c)| (r, c + next(9) as i64))
                        .collect()
                })
                .collect();
            let got = assign(&edges, rows);
            let mut seen = std::collections::HashSet::new();
            let (mut open, mut cost) = (0, 0);
            for (b, row) in got.iter().enumerate() {
                match row {
                    Some(r) => {
                        assert!(seen.insert(*r), "row given twice: {edges:?}");
                        cost += edges[b].iter().find(|(x, _)| x == r).unwrap().1;
                    }
                    None => open += 1,
                }
            }
            assert_eq!((open, cost), best(&edges, 0), "{edges:?}");
        }
    }

    #[test]
    fn assign_keeps_a_long_series_in_place() {
        // payment day and posting day three days apart, both within reach
        let day = |b: usize, r: usize| r.abs_diff(b).min(r.abs_diff(b + 3));
        let edges: Vec<Vec<(usize, i64)>> = (0..2000usize)
            .map(|b| {
                (b.saturating_sub(2)..(b + 6).min(2000))
                    .filter(|r| day(b, *r) <= 2)
                    .map(|r| (r, day(b, r) as i64 * 4 + i64::from(r != b)))
                    .collect()
            })
            .collect();
        let own: Vec<_> = (0..2000).map(Some).collect();
        assert_eq!(assign(&edges, 2000), own);
    }
}
