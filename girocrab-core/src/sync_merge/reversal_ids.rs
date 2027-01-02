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

struct NumericGroup<'a> {
    unedited: HashSet<&'a Content>,
    all: HashSet<&'a Content>,
    per_side: [usize; 2],
}

/// The representative content of each unambiguous numeric booking, used to
/// align a user-edited row with the booking it came from. An unedited copy names
/// the booking; if both devices edited their copy of a numeric booking that
/// occurs at most once on each side, no unedited copy exists, so both take the
/// same deterministic representative and `BookingEdits::merge` resolves the
/// text edits.
fn canonical_by_numeric<'a>(
    main: &[&'a FamilyRow],
    other: &[&'a FamilyRow],
) -> HashMap<NumericKey, &'a Content> {
    let mut groups: HashMap<NumericKey, NumericGroup<'a>> = HashMap::new();
    for (side, rows) in [(0usize, main), (1usize, other)] {
        for r in rows {
            let g = groups
                .entry(numeric_key(&r.content))
                .or_insert(NumericGroup {
                    unedited: HashSet::new(),
                    all: HashSet::new(),
                    per_side: [0, 0],
                });
            g.all.insert(&r.content);
            if r.text_ms == 0 {
                g.unedited.insert(&r.content);
            }
            g.per_side[side] += 1;
        }
    }
    groups
        .into_iter()
        .filter_map(|(key, g)| {
            let rep = if g.unedited.len() == 1 {
                g.unedited.into_iter().next()
            } else if g.unedited.is_empty() && g.per_side.iter().all(|&n| n <= 1) {
                g.all.into_iter().min()
            } else {
                None
            };
            rep.map(|c| (key, c))
        })
        .collect()
}

/// A user-edited text (`text_ms`) is no longer the bank's, but it keeps the
/// numeric identity of its booking in the family.
fn effective_content<'a>(
    r: &'a FamilyRow,
    by_numeric: &HashMap<NumericKey, &'a Content>,
) -> &'a Content {
    if r.text_ms == 0 {
        return &r.content;
    }
    by_numeric
        .get(&numeric_key(&r.content))
        .copied()
        .unwrap_or(&r.content)
}

struct FamilyRow {
    rowid: i64,
    id: String,
    debit: bool,
    text_ms: i64,
    content: Content,
}

/// Whether two rows with one id are certainly not the same booking: a purchase and a refund, or two
/// partial refunds. A bank can correct the amount or the date of one booking, so both must differ;
/// for a debit (tips, exchange rates) and a pending booking even that is no proof.
fn two_bookings(a: &FamilyRow, b: &FamilyRow) -> bool {
    let (x, y) = (&a.content, &b.content);
    a.debit != b.debit
        || (!a.debit && x.2 != y.2 && x.0 != y.0 && x.1 != y.1 && !a.id.starts_with("pending-"))
}

/// The plain bank reference of an id, and whether the id is a generated one.
/// Escaped bank references hold `\u{1f}` in even runs; generated ids end in an
/// odd one followed by `in`/`out` and an optional number.
pub(crate) fn split_generated(id: &str) -> (&str, bool) {
    let Some((head, rest)) = id.rsplit_once('\u{1f}') else {
        return (id, false);
    };
    let Some(digits) = rest.strip_prefix("in").or_else(|| rest.strip_prefix("out")) else {
        return (id, false);
    };
    // Count the whole run of separators before `in`/`out`, not just the one
    // that rsplit_once took: escaped references have even runs, so generated
    // ids have an odd run right before the suffix.
    let run = 1 + head.chars().rev().take_while(|&c| c == '\u{1f}').count();
    if !digits.chars().all(|c| c.is_ascii_digit()) || run % 2 == 0 {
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
        // either has fetched the rest of its bookings. A text edit on one side
        // is no conflict, it merges by the same key.
        let conflict = mine
            .iter()
            .any(|a| yours.iter().any(|b| a.id == b.id && two_bookings(a, b)));
        if generated || conflict {
            align_family(conn, ours, &base, mine, yours)?;
        }
    }
    Ok(())
}

fn align_family(
    conn: &Connection,
    account: i64,
    base: &str,
    main: &[&FamilyRow],
    other: &[&FamilyRow],
) -> CoreResult<()> {
    // A text edit on one or both devices does not create a second booking:
    // align by the unique numeric booking of the family.
    let by_numeric = canonical_by_numeric(main, other);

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
            apply_renames(conn, schema, account, &renames, &forbidden)?;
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
    account: i64,
    renames: &[(i64, String, String)],
    forbidden: &HashSet<String>,
) -> CoreResult<()> {
    // A temporary id must be free in the whole account: an upgraded vault can
    // still hold a raw `\u{1f}align-tmp:…` from another family via keep_raw.
    let mut taken: HashSet<String> = conn
        .prepare(&format!(
            "SELECT external_id FROM {schema}.transactions WHERE account_id = ?1"
        ))?
        .query_map([account], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    taken.extend(forbidden.iter().cloned());
    let mut staged = Vec::new();
    let mut tmp = 0usize;
    for (rowid, _, target) in renames {
        loop {
            let id = format!("\u{1f}align-tmp:{tmp}");
            tmp += 1;
            if !taken.contains(&id) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separator_runs_before_a_generated_suffix_have_odd_parity() {
        // plain reference, generated debit and numbered credit
        assert_eq!(split_generated("R\u{1f}out"), ("R", true));
        assert_eq!(split_generated("R\u{1f}in2"), ("R", true));
        // escaped reference `R\u{1f}` has base `R\u{1f}\u{1f}`; its generated
        // ids end in three separators, which is an odd run too
        assert_eq!(
            split_generated("R\u{1f}\u{1f}\u{1f}out"),
            ("R\u{1f}\u{1f}", true)
        );
        assert_eq!(
            split_generated("R\u{1f}\u{1f}\u{1f}in1"),
            ("R\u{1f}\u{1f}", true)
        );
        // an even run cannot be a generated id, and the escaped plain id has no suffix
        assert_eq!(
            split_generated("R\u{1f}\u{1f}out"),
            ("R\u{1f}\u{1f}out", false)
        );
        assert_eq!(split_generated("R\u{1f}\u{1f}"), ("R\u{1f}\u{1f}", false));
    }
}
