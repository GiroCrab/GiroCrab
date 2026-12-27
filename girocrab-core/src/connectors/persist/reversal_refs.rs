//! Some banks give a booking and its reversal (purchase and refund) the same
//! reference (#3705). Stored under one id, one of the two would be dropped.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};

use super::*;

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
    date: String,
    /// Taken over from a file import: its date can differ from the bank's.
    imported: bool,
    cents: i64,
    currency: String,
    content: String,
}

/// Days an imported row can lie beside the bank booking that took it over
/// (`TWIN_CANDIDATES_SQL`).
const IMPORT_DAYS: i64 = 2;

/// Whether `row` lies before everything the fetch asked for, so the bank would not list
/// it and `t` is another booking (#4051). `since`: first day asked for, `None` = not known.
/// The dates of `t` count too: a bank may list more than was asked for, and a row can be
/// stored under the payment day (value date) of a card payment.
fn before_listing(row: &StoredRow, t: &RemoteTransaction, since: Option<&String>) -> bool {
    let Some(since) = since else { return false };
    let first = [&t.booking_date, &t.value_date]
        .into_iter()
        .filter(|d| !d.is_empty())
        .fold(since, |a, b| a.min(b));
    let days = if row.imported { IMPORT_DAYS } else { 0 };
    let last = crate::dates::parse_iso(&row.date).and_then(|d| crate::dates::add_days(d, days));
    last.is_some_and(|d| crate::dates::iso(d) < *first)
}

/// Stored rows of the plain reference and both direction series of `base`, in
/// slot order (plain, `<base><suffix>`, `<base><suffix>1`, …), stopping at the
/// first free slot of each series. Includes soft-deleted rows: they keep their id.
fn stored_rows(
    tx: &Connection,
    connection_id: i64,
    account_ref: &str,
    base: &str,
) -> CoreResult<Vec<StoredRow>> {
    let mut q = tx.prepare_cached(
        "SELECT t.booking_date, t.value_date, t.amount_cents,
                t.currency, t.counterparty, t.purpose, t.import_fp != ''
           FROM transactions t JOIN accounts a ON a.id = t.account_id
          WHERE a.connection_id = ?1 AND a.external_ref = ?2 AND t.external_id = ?3",
    )?;
    let mut read = |id: &str| -> CoreResult<Option<StoredRow>> {
        Ok(q.query_row(params![connection_id, account_ref, id], |r| {
            Ok(StoredRow {
                id: id.to_string(),
                date: r.get(0)?,
                imported: r.get(6)?,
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
        })
        .optional()?)
    };
    let mut out = Vec::new();
    if let Some(row) = read(base)? {
        out.push(row);
    }
    for suffix in [REVERSAL_IN, REVERSAL_OUT] {
        let mut n = 0usize;
        loop {
            let id = if n == 0 {
                format!("{base}{suffix}")
            } else {
                format!("{base}{suffix}{n}")
            };
            match read(&id)? {
                Some(row) => out.push(row),
                None => break,
            }
            n += 1;
        }
    }
    Ok(out)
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
    for t in transactions.iter() {
        let key = (t.account_ref.clone(), t.external_id.clone());
        if let std::collections::hash_map::Entry::Vacant(e) = by_base.entry(key) {
            let rows = stored_rows(tx, connection_id, &t.account_ref, &t.external_id)?;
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
    let by_amount = |t: &RemoteTransaction| {
        kind == ConnectorKind::EnableBanking && !t.external_id.starts_with("pending-")
    };
    // Then the slots of the same amount and currency, before a booking without a currency
    // may take one of them; those of the same day first, so that a changed text does not
    // hand the row of one refund to another.
    for same_day in [true, false] {
        for (i, t) in transactions.iter_mut().enumerate() {
            if matched[i] || !by_amount(t) {
                continue;
            }
            let key = (t.account_ref.clone(), t.external_id.clone());
            let row = by_base[&key].iter().find(|r| {
                r.cents == t.amount_cents
                    && same_currency(&r.currency, &t.currency)
                    && (!same_day || r.date == t.booking_date)
                    && !before_listing(r, t, since.get(&t.account_ref))
                    && !taken.contains(&(t.account_ref.clone(), r.id.clone()))
            });
            if let Some(row) = row {
                t.external_id = row.id.clone();
                taken.insert((t.account_ref.clone(), row.id.clone()));
                matched[i] = true;
            }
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
                && !before_listing(r, t, since.get(&t.account_ref))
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
