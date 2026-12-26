//! Two devices can have seen a booking and its reversal (#3705) in opposite
//! order, so the plain reference names the purchase on one and the refund on
//! the other. Before bookings are matched, both sides are brought to one form.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, params};

use crate::connectors::{REVERSAL_IN, REVERSAL_OUT};
use crate::error::CoreResult;

/// The booking fields that tell two bookings apart across devices: the fields of
/// `RemoteTransaction::content_key` plus the currency.
type Content = (String, String, i64, String, String, String);

/// Direction, amount, dates and currency of a booking, without its texts.
type NumericKey = (bool, i64, String, String, String);

fn numeric_key(c: &Content) -> NumericKey {
    (c.2 < 0, c.2, c.0.clone(), c.1.clone(), c.3.clone())
}

/// A user-edited text (`text_ms`) is no longer the bank's: if exactly one
/// unedited booking of the same day, amount and currency exists in the family,
/// the edited row is that booking for alignment purposes.
fn effective_content<'a>(
    r: &'a FamilyRow,
    by_numeric: &HashMap<NumericKey, HashSet<&'a Content>>,
) -> &'a Content {
    if r.text_ms == 0 {
        return &r.content;
    }
    match by_numeric.get(&numeric_key(&r.content)) {
        Some(candidates) if candidates.len() == 1 => candidates.iter().next().copied().unwrap(),
        _ => &r.content,
    }
}

struct FamilyRow {
    rowid: i64,
    id: String,
    debit: bool,
    text_ms: i64,
    content: Content,
}

/// The plain bank reference of an id, and whether the id is a generated one.
/// Escaped bank references hold `\u{1f}` in even runs; generated ids end in an
/// odd one followed by `in`/`out` and an optional number.
fn split_generated(id: &str) -> (&str, bool) {
    let Some((head, rest)) = id.rsplit_once('\u{1f}') else {
        return (id, false);
    };
    let Some(digits) = rest.strip_prefix("in").or_else(|| rest.strip_prefix("out")) else {
        return (id, false);
    };
    if !digits.chars().all(|c| c.is_ascii_digit()) || head.ends_with('\u{1f}') {
        return (id, false);
    }
    (head, true)
}

/// All rows of one account, including soft-deleted ones: they keep their id.
fn load_rows(conn: &Connection, schema: &str, account: i64) -> CoreResult<Vec<FamilyRow>> {
    let mut q = conn.prepare(&format!(
        "SELECT id, external_id, booking_date, value_date, amount_cents, currency,
                counterparty, purpose, COALESCE(text_ms, 0)
           FROM {schema}.transactions WHERE account_id = ?1"
    ))?;
    let rows = q.query_map([account], |r| {
        let cents: i64 = r.get(4)?;
        Ok(FamilyRow {
            rowid: r.get(0)?,
            id: r.get(1)?,
            debit: cents < 0,
            text_ms: r.get(8)?,
            content: (r.get(2)?, r.get(3)?, cents, r.get(5)?, r.get(6)?, r.get(7)?),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Where the two sides disagree, bring all bookings of one bank reference to one
/// canonical id on both sides: the debit takes the plain reference, the other
/// direction and further bookings take `<reference>` + [`REVERSAL_IN`] or
/// [`REVERSAL_OUT`], numbered from the second one on. Ids are matched by stable
/// booking content, so a numbered suffix on one side cannot be mistaken for the
/// plain reference on the other and occupied target slots are resolved by
/// staging renames through temporary ids.
pub(crate) fn align_reversal_ids(conn: &Connection, acc_map: &HashMap<i64, i64>) -> CoreResult<()> {
    for (&theirs, &ours) in acc_map {
        // includes soft-deleted rows, they keep their id
        let enable_banking: bool = conn
            .query_row(
                "SELECT c.connector LIKE 'enablebanking%' FROM main.accounts a
                   JOIN main.bank_connections c ON c.id = a.connection_id
                  WHERE a.id = ?1",
                [ours],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !enable_banking {
            continue;
        }
        align_account(conn, ours, theirs)?;
    }
    Ok(())
}

fn align_account(conn: &Connection, ours: i64, theirs: i64) -> CoreResult<()> {
    let main = load_rows(conn, "main", ours)?;
    let other = load_rows(conn, "other", theirs)?;
    let mut main_by: HashMap<String, Vec<&FamilyRow>> = HashMap::new();
    let mut other_by: HashMap<String, Vec<&FamilyRow>> = HashMap::new();
    for r in &main {
        main_by
            .entry(split_generated(&r.id).0.to_string())
            .or_default()
            .push(r);
    }
    for r in &other {
        other_by
            .entry(split_generated(&r.id).0.to_string())
            .or_default()
            .push(r);
    }
    let bases: HashSet<String> = main_by.keys().chain(other_by.keys()).cloned().collect();
    for base in bases {
        let mine = main_by.get(&base).map(Vec::as_slice).unwrap_or_default();
        let yours = other_by.get(&base).map(Vec::as_slice).unwrap_or_default();
        let generated = mine
            .iter()
            .chain(yours.iter())
            .any(|r| split_generated(&r.id).1);
        // Two devices can also disagree on a plain reference alone, before
        // either has fetched the reversal. Only an opposite direction is a
        // conflict here: a text edit on one side merges by the same key.
        let conflict = mine
            .iter()
            .any(|a| yours.iter().any(|b| a.id == b.id && a.debit != b.debit));
        if generated || conflict {
            align_family(conn, &base, &mine, &yours)?;
        }
    }
    Ok(())
}

fn align_family(
    conn: &Connection,
    base: &str,
    main: &[&FamilyRow],
    other: &[&FamilyRow],
) -> CoreResult<()> {
    // A text edit on one device does not create a second booking: pair it with
    // the only unedited booking of the same day, amount and currency.
    let mut by_numeric: HashMap<NumericKey, HashSet<&Content>> = HashMap::new();
    for r in main.iter().chain(other.iter()) {
        if r.text_ms == 0 {
            by_numeric
                .entry(numeric_key(&r.content))
                .or_default()
                .insert(&r.content);
        }
    }

    // Every content present on either side needs its own id; identical bookings
    // on one side stay distinct occurrences.
    let mut counts: HashMap<&Content, usize> = HashMap::new();
    for rows in [main, other] {
        let mut per: HashMap<&Content, usize> = HashMap::new();
        for r in rows {
            *per.entry(effective_content(r, &by_numeric)).or_default() += 1;
        }
        for (c, n) in per {
            counts
                .entry(c)
                .and_modify(|v| *v = (*v).max(n))
                .or_insert(n);
        }
    }
    let mut contents: Vec<&Content> = counts.keys().copied().collect();
    // Debit first (it owns the plain reference), then by stable content.
    contents.sort_by_key(|c| (c.2 >= 0, *c));

    let mut canonical: HashMap<(&Content, usize), String> = HashMap::new();
    let mut used: HashSet<String> = HashSet::new();
    for c in contents {
        let suffix = if c.2 < 0 { REVERSAL_OUT } else { REVERSAL_IN };
        for occurrence in 0..counts[c] {
            let id = if occurrence == 0 && !used.contains(base) {
                base.to_string()
            } else {
                let mut n = 0usize;
                loop {
                    let id = if n == 0 {
                        format!("{base}{suffix}")
                    } else {
                        format!("{base}{suffix}{n}")
                    };
                    if !used.contains(&id) {
                        break id;
                    }
                    n += 1;
                }
            };
            used.insert(id.clone());
            canonical.insert((c, occurrence), id);
        }
    }

    for (schema, rows) in [("main", main), ("other", other)] {
        let mut seen: HashMap<&Content, usize> = HashMap::new();
        let mut renames: Vec<(i64, String, String)> = Vec::new();
        for r in rows {
            let content = effective_content(r, &by_numeric);
            let occurrence = seen.entry(content).or_default();
            let target = canonical[&(content, *occurrence)].clone();
            *occurrence += 1;
            if target != r.id {
                renames.push((r.rowid, r.id.clone(), target));
            }
        }
        if !renames.is_empty() {
            let mut forbidden: HashSet<String> = used.clone();
            for r in rows {
                forbidden.insert(r.id.clone());
            }
            apply_renames(conn, schema, &renames, &forbidden)?;
        }
    }
    Ok(())
}

/// Stage every rename of one schema through a fresh temporary id, so swapping
/// two occupied slots (or rotating a whole series) never hits UNIQUE(account_id,
/// external_id) half way through.
fn apply_renames(
    conn: &Connection,
    schema: &str,
    renames: &[(i64, String, String)],
    forbidden: &HashSet<String>,
) -> CoreResult<()> {
    let mut staged = Vec::new();
    let mut tmp = 0usize;
    for (rowid, _, target) in renames {
        loop {
            let id = format!("\u{1f}align-tmp:{tmp}");
            tmp += 1;
            if !forbidden.contains(&id) {
                staged.push((*rowid, id, target.clone()));
                break;
            }
        }
    }
    for (rowid, temp, _) in &staged {
        conn.execute(
            &format!("UPDATE {schema}.transactions SET external_id = ?2 WHERE id = ?1"),
            params![rowid, temp],
        )?;
    }
    for (rowid, _, target) in &staged {
        conn.execute(
            &format!("UPDATE {schema}.transactions SET external_id = ?2 WHERE id = ?1"),
            params![rowid, target],
        )?;
    }
    Ok(())
}
