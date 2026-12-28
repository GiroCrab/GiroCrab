//! Schema step 50 (#1715, #2114): bookings that a FinTS account stored twice
//! because it switched between MT940 and camt before such a switch was
//! recognised. The fetch then stored the same booking under both ids.
//! Schema step 65 (#2404) brings back what step 50 as it shipped took for such
//! a copy although a camt document had delivered it as a booking of its own.

use std::cmp::Reverse;
use std::collections::HashMap;

use rusqlite::{Connection, params};

use super::*;

/// Merges each such pair into one row. Pairs are found as a fetch finds them
/// ([`switched_source_candidates`], one-to-one): same account, booking and
/// value date, amount, purpose and counterparty. The MT940 row (`c…`) goes and
/// the camt row stays. An MT940 row that carries data a merge cannot move
/// (split parts, a newer removal of split parts, documents, refund links,
/// offline-loan payments) stays beside it, and so does a `c…` row that a camt
/// document delivered as a booking of its own ([`units`], #2404).
/// A later fetch skips the deleted id, so the booking is not stored again.
/// A pair a fetch matches only by the original counterparty (#1721) is not
/// found: the vault does not store that name, so both rows stay.
/// Category, note, check mark and tags move like a sync merge moves them: the
/// newer edit stamp wins. The stamps stay as they were, so two devices that run
/// this step agree, and an edit made after the step on any device still wins.
/// Loan and securities links move to the camt row too.
pub(crate) fn merge_switched_duplicates(conn: &Connection) -> CoreResult<()> {
    merge_pairs(conn, false)
}

/// Schema step 58 (#2610): the pairs step 50 could not find because the MT940
/// row carries the SEPA purpose code in front of its purpose (`OTHR text`)
/// where camt names it apart (#2278). Merged like step 50, but only a pair
/// whose purposes match once that code is removed: two real, identical
/// bookings (`camt:R` + `c…`, #2404) have the same purpose and stay.
pub(crate) fn merge_coded_duplicates(conn: &Connection) -> CoreResult<()> {
    merge_pairs(conn, true)
}

fn merge_pairs(conn: &Connection, coded: bool) -> CoreResult<()> {
    let camt = camt_rows(conn, coded, None)?;
    let lists = candidate_lists(conn, &camt, coded, true, None)?;
    let units = units(conn, &camt, &lists, &[], &HashSet::new())?;
    let lists = without_kept(&lists, &units);
    for ((camt_id, ..), mt940_id) in camt.iter().zip(assign_one_to_one(&lists)) {
        let Some(mt940_id) = mt940_id else { continue };
        // The camt row always stays: it holds the bank reference (camt export)
        // and no device's link data decides which row goes, so a merge cannot
        // hide both.
        if !fixed_data(conn, mt940_id, *camt_id, coded)? {
            merge_into(conn, mt940_id, *camt_id)?;
        }
    }
    Ok(())
}

/// Step 50 shipped in builds from 2026-11-28 on: a row deleted earlier was
/// deleted for another reason (a withdrawn entry, a card hold).
const STEP_50_SINCE_MS: i64 = 1_795_824_000_000;

/// The row was deleted by merging a possible duplicate by hand
/// (`merge_possible_duplicate`, #2576), not by step 50: that merge pairs two
/// rows with the same account, day, amount, counterparty and purpose, and
/// stamps every edit of the one it keeps with its time just before it deletes
/// the other. A later edit only raises a stamp, so the lowest one is that time
/// until all four have been edited. Step 50 left the stamps as they were.
/// Only a booking with the deleted row's text shows the merge: once its text
/// is edited, it is no longer told apart from another booking of that day, and
/// the row is treated like step 50's (in doubt the booking comes back).
const MERGED_BY_HAND: &str = "EXISTS (SELECT 1 FROM transactions k
     WHERE k.account_id = transactions.account_id AND k.booking_date = transactions.booking_date
       AND k.amount_cents = transactions.amount_cents AND k.deleted_ms IS NULL
       AND k.counterparty = transactions.counterparty
       AND trim(k.purpose) = trim(transactions.purpose)
       AND min(k.text_ms, k.category_ms, k.note_ms, k.checked_ms)
           BETWEEN transactions.deleted_ms - 10000 AND transactions.deleted_ms)";

/// Schema step 65 (#2404): step 50 as it shipped compared without the proof of
/// [`units`] and without end-to-end ids. Where a camt document gave the bank
/// reference to one of several bookings (ING reuses it, #445), it took the
/// others for MT940 copies and deleted them. This replays step 50 as it is now
/// on the rows that step compared, the deleted ones included: a deleted row it
/// keeps comes back with its own category, note and tags (what step 50 moved
/// to the camt row stays there), and where one comes back, the MT940 copy the
/// old step left in its place goes.
/// A row comes back only on evidence: its unit keeps it, or its end-to-end id
/// rules out the camt row it was paired with. Losing its pair alone does not
/// bring it back. A row the user merged away by hand ([`MERGED_BY_HAND`])
/// stays deleted while the booking kept has its text.
/// For the iCloud merge, `restored_ms` marks the other `c…` rows deleted since
/// step 50 shipped as deleted before this step (-1): they may be step 50's, even
/// where this step no longer finds their camt row (an edited purpose). A row
/// that comes back keeps the deletion it came back from there (> 0), and on
/// every device that outranks the marked deletions, never one made since. A
/// snapshot of another device is migrated before a merge, so this runs on it
/// too.
pub(crate) fn restore_separate_bookings(conn: &Connection) -> CoreResult<()> {
    conn.execute(
        &format!(
            "UPDATE transactions SET restored_ms = -1
              WHERE deleted_ms >= ?1 AND restored_ms = 0 AND external_id GLOB ?2
                AND NOT {MERGED_BY_HAND}"
        ),
        params![
            STEP_50_SINCE_MS,
            format!("{CONTENT_ID_PREFIX}{}", "[0-9a-f]".repeat(16))
        ],
    )?;
    let since = Some(STEP_50_SINCE_MS);
    let camt = camt_rows(conn, false, since)?;
    let shipped = candidate_lists(conn, &camt, false, false, since)?;
    // card holds an older version stored as bookings (#2113) are deleted by a
    // fetch, not by step 50
    let mut is_deleted = conn.prepare(&format!(
        "SELECT deleted_ms IS NOT NULL
                AND NOT (booking_text = 'Kartenumsatz'
                         AND (purpose LIKE 'Vorgemerkt%' OR counterparty LIKE 'Vorgemerkt%'))
                AND NOT {MERGED_BY_HAND}
           FROM transactions WHERE id = ?1"
    ))?;
    let mut deleted = HashSet::new();
    for &id in shipped.iter().flatten() {
        if is_deleted.query_row([id], |r| r.get(0))? {
            deleted.insert(id);
        }
    }
    if deleted.is_empty() {
        return Ok(());
    }
    let lists = candidate_lists(conn, &camt, false, true, since)?;
    let units = units(conn, &camt, &lists, &shipped, &deleted)?;
    let kept: HashSet<i64> = units.iter().flat_map(|u| u.keep.iter().copied()).collect();
    let matched: HashSet<i64> = lists.iter().flatten().copied().collect();
    let mut goes = HashMap::new();
    let pairs = assign_one_to_one(&without_kept(&lists, &units));
    for ((camt_id, ..), id) in camt.iter().zip(pairs) {
        if let Some(id) = id
            && !fixed_data(conn, id, *camt_id, true)?
        {
            goes.insert(id, *camt_id);
        }
    }
    for unit in units {
        let back: Vec<i64> = unit
            .rows
            .iter()
            .copied()
            .filter(|id| deleted.contains(id) && (kept.contains(id) || !matched.contains(id)))
            .collect();
        if back.is_empty() {
            continue;
        }
        for id in back {
            conn.execute(
                "UPDATE transactions SET restored_ms = deleted_ms, deleted_ms = NULL WHERE id = ?1",
                [id],
            )?;
        }
        for id in unit.rows.iter().filter(|id| !deleted.contains(id)) {
            if let Some(&camt_id) = goes.get(id) {
                merge_into(conn, *id, camt_id)?;
            }
        }
    }
    Ok(())
}

/// Live camt rows that share account, dates and amount with a `c…` row (with
/// `deleted_since` also one deleted since then), as bookings to compare.
/// Step 58 (`coded`) takes only those that name a purpose code.
fn camt_rows(
    conn: &Connection,
    coded: bool,
    deleted_since: Option<i64>,
) -> CoreResult<Vec<(i64, i64, RemoteTransaction)>> {
    let mt940 = format!("{CONTENT_ID_PREFIX}{}", "[0-9a-f]".repeat(16));
    // `+m.external_id`: the GLOB's prefix `c` would otherwise range-scan the
    // `(account_id, external_id)` key, which also holds every `camt:` row.
    // Ordered by external id, which unlike the row id is the same on every
    // device, so devices pair identical twins alike.
    let mut camt_rows = conn.prepare(
        "SELECT c.id, c.account_id, c.external_id, c.booking_date, c.value_date,
                c.amount_cents, c.counterparty, c.counterparty_iban, c.purpose, c.currency,
                c.purpose_code, c.end_to_end_id
           FROM transactions c
          WHERE c.deleted_ms IS NULL AND c.external_id GLOB ?1
            AND (?3 = 0 OR c.purpose_code <> '')
            AND EXISTS (SELECT 1 FROM transactions m
                         WHERE m.account_id = c.account_id AND m.booking_date = c.booking_date
                           AND m.value_date = c.value_date AND m.amount_cents = c.amount_cents
                           AND (m.deleted_ms IS NULL OR m.deleted_ms >= ?4)
                           AND +m.external_id GLOB ?2)
          ORDER BY c.external_id",
    )?;
    let since = deleted_since.unwrap_or(i64::MAX);
    let rows = camt_rows
        .query_map(
            params![format!("{CAMT_ID_PREFIX}*"), mt940, coded, since],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    RemoteTransaction {
                        external_id: r.get(2)?,
                        booking_date: r.get(3)?,
                        value_date: r.get(4)?,
                        amount_cents: r.get(5)?,
                        counterparty: r.get(6)?,
                        counterparty_iban: r.get(7)?,
                        purpose: r.get(8)?,
                        currency: r.get(9)?,
                        // step 50 compared without the code, as it shipped
                        purpose_code: if coded { r.get(10)? } else { String::new() },
                        end_to_end_id: r.get(11)?,
                        ..Default::default()
                    },
                ))
            },
        )?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// The candidates of each camt row ([`switched_source_candidates`], best
/// first). Without `refs`, the end-to-end ids do not decide, as step 50
/// shipped.
fn candidate_lists(
    conn: &Connection,
    camt: &[(i64, i64, RemoteTransaction)],
    coded: bool,
    refs: bool,
    deleted_since: Option<i64>,
) -> CoreResult<Vec<Vec<i64>>> {
    let mut stored =
        conn.prepare("SELECT purpose, counterparty FROM transactions WHERE id = ?1")?;
    let mut lists = Vec::with_capacity(camt.len());
    for (_, account_id, t) in camt {
        let shipped;
        let t = if refs {
            t
        } else {
            shipped = RemoteTransaction {
                end_to_end_id: String::new(),
                ..t.clone()
            };
            &shipped
        };
        let mut ids = Vec::new();
        for (id, _) in
            switched_source_candidates(conn, *account_id, t, &HashSet::new(), false, deleted_since)?
        {
            // step 58: only a row that matched by removing the code, and
            // by the counterparty, not by the fallback for nameless MT940 rows
            let (purpose, party) = stored.query_row([id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            })?;
            if !coded
                || (switch_purpose(&purpose) != switch_purpose(&t.purpose)
                    && same_party(&party.unwrap_or_default(), &t.counterparty))
            {
                ids.push(id);
            }
        }
        lists.push(ids);
    }
    Ok(lists)
}

/// Rows the repair compares with each other: each camt row with its
/// candidates (in `pairing` or `shipped`), and with the `camt:` and `c…` rows
/// of the same day, amount, currency, counterparty and purpose on other value
/// dates, which the camt parser counts together. Another currency stays out
/// (as for candidates): the parser counts it too, so occurrences may run higher
/// than the unit holds, which keeps a row rather than losing one. A row is present when live or in `deleted`. `keep`: the
/// candidates of `pairing` that must stay so that the unit holds as many rows
/// as it proves bookings ([`proven_bookings`]), most clearly separate first.
struct Unit {
    rows: Vec<i64>,
    keep: Vec<i64>,
}

const UNIT_ROW: &str = "SELECT id, account_id, external_id, deleted_ms IS NULL, booking_date,
        value_date, amount_cents, counterparty, purpose, end_to_end_id, upper(currency)
   FROM transactions";

struct UnitRow {
    id: i64,
    account_id: i64,
    external_id: String,
    live: bool,
    /// The text a content id is made from, and the end-to-end id.
    content: RemoteTransaction,
}

fn unit_row(r: &rusqlite::Row) -> rusqlite::Result<UnitRow> {
    Ok(UnitRow {
        id: r.get(0)?,
        account_id: r.get(1)?,
        external_id: r.get(2)?,
        live: r.get(3)?,
        content: RemoteTransaction {
            booking_date: r.get(4)?,
            value_date: r.get(5)?,
            amount_cents: r.get(6)?,
            counterparty: r.get(7)?,
            purpose: r.get(8)?,
            end_to_end_id: r.get::<_, String>(9)?.trim().to_string(),
            currency: r.get(10)?,
            ..Default::default()
        },
    })
}

fn units(
    conn: &Connection,
    camt: &[(i64, i64, RemoteTransaction)],
    pairing: &[Vec<i64>],
    shipped: &[Vec<i64>],
    deleted: &HashSet<i64>,
) -> CoreResult<Vec<Unit>> {
    let mut parent: HashMap<i64, i64> = HashMap::new();
    for lists in [pairing, shipped] {
        for ((camt_id, ..), list) in camt.iter().zip(lists) {
            for &id in list {
                join(&mut parent, *camt_id, id);
            }
        }
    }
    let mut rows: HashMap<i64, UnitRow> = HashMap::new();
    let mut by_id = conn.prepare_cached(&format!("{UNIT_ROW} WHERE id = ?1"))?;
    for &id in parent.keys() {
        let row = by_id.query_row([id], unit_row)?;
        if row.live || deleted.contains(&id) {
            rows.insert(id, row);
        }
    }
    let mut same_text = conn.prepare_cached(&format!(
        "{UNIT_ROW} WHERE account_id = ?1 AND booking_date = ?2 AND amount_cents = ?3
                      AND counterparty = ?4 AND purpose = ?5 AND upper(currency) = ?6"
    ))?;
    let mut seen = HashSet::new();
    let known: Vec<i64> = rows.keys().copied().collect();
    for id in known {
        let (account_id, t) = (rows[&id].account_id, rows[&id].content.clone());
        let class = (
            account_id,
            t.booking_date.clone(),
            t.amount_cents,
            t.counterparty.clone(),
            t.purpose.clone(),
            t.currency.clone(),
        );
        if !seen.insert(class) {
            continue;
        }
        let params = params![
            account_id,
            t.booking_date,
            t.amount_cents,
            t.counterparty,
            t.purpose,
            t.currency
        ];
        for mate in same_text.query_map(params, unit_row)? {
            let mate = mate?;
            let booked = mate.external_id.starts_with(CAMT_ID_PREFIX)
                || is_content_id(&mate.external_id, CONTENT_ID_PREFIX);
            if booked && (mate.live || deleted.contains(&mate.id)) {
                join(&mut parent, id, mate.id);
                rows.entry(mate.id).or_insert(mate);
            }
        }
    }
    let mut groups: HashMap<i64, Vec<i64>> = HashMap::new();
    for &id in rows.keys() {
        groups.entry(root(&parent, id)).or_default().push(id);
    }
    let pairable: HashSet<i64> = pairing.iter().flatten().copied().collect();
    let mut bucket = conn.prepare_cached(
        "SELECT count(*) FROM transactions
          WHERE account_id = ?1 AND booking_date = ?2 AND amount_cents = ?3",
    )?;
    let mut units = Vec::with_capacity(groups.len());
    for ids in groups.into_values() {
        // a unit shares account, day and amount; every booking a document
        // counted is a row of that day and amount, so no occurrence is higher
        let first = &rows[&ids[0]];
        let size: u32 = bucket.query_row(
            params![
                first.account_id,
                first.content.booking_date,
                first.content.amount_cents
            ],
            |r| r.get(0),
        )?;
        let members: Vec<Member> = ids.iter().map(|id| Member::of(&rows[id], size)).collect();
        let (mut candidates, staying): (Vec<&Member>, Vec<&Member>) =
            members.iter().partition(|m| pairable.contains(&m.id));
        let short = proven_bookings(&members).saturating_sub(staying.len());
        sort_by_proof(&mut candidates, &members);
        units.push(Unit {
            keep: candidates.iter().take(short).map(|m| m.id).collect(),
            rows: ids,
        });
    }
    Ok(units)
}

fn root(parent: &HashMap<i64, i64>, mut id: i64) -> i64 {
    while let Some(&up) = parent.get(&id) {
        if up == id {
            break;
        }
        id = up;
    }
    id
}

fn join(parent: &mut HashMap<i64, i64>, a: i64, b: i64) {
    for id in [a, b] {
        parent.entry(id).or_insert(id);
    }
    let (a, b) = (root(parent, a), root(parent, b));
    if a != b {
        parent.insert(a.max(b), a.min(b));
    }
}

/// The candidate lists without the rows their units keep.
fn without_kept(lists: &[Vec<i64>], units: &[Unit]) -> Vec<Vec<i64>> {
    let kept: HashSet<i64> = units.iter().flat_map(|u| u.keep.iter().copied()).collect();
    lists
        .iter()
        .map(|l| l.iter().copied().filter(|id| !kept.contains(id)).collect())
        .collect()
}

/// A row of a unit with what can prove it a booking of its own.
struct Member {
    id: i64,
    external_id: String,
    camt: bool,
    end_to_end_id: String,
    /// Which occurrence `n` its content id names
    /// ([`RemoteTransaction::content_id`]), recomputed from the stored row.
    /// `None` for other ids, or when the stored text is not the one the id was
    /// made from (an ultimate party in place of the delivered name, #1721, or
    /// a text the user edited).
    occurrence: Option<u32>,
}

impl Member {
    fn of(row: &UnitRow, size: u32) -> Self {
        let occurrence = is_content_id(&row.external_id, CONTENT_ID_PREFIX)
            .then(|| (0..size).find(|n| row.content.content_id(*n) == row.external_id))
            .flatten();
        Self {
            id: row.id,
            external_id: row.external_id.clone(),
            camt: row.external_id.starts_with(CAMT_ID_PREFIX),
            end_to_end_id: row.content.end_to_end_id.clone(),
            occurrence,
        }
    }
}

/// How many bookings a unit proves (#2404). A camt document gives its bank
/// reference to one booking only when the bank reuses it, and content ids to
/// the identical others, which look like MT940 ids. What proves bookings,
/// whichever format a row came from:
/// - a camt row is one booking;
/// - a content id counts identical bookings within one document (all value
///   dates), so occurrence `n` proves `n + 1`;
/// - rows with different end-to-end ids are different bookings, so those
///   counts add up per end-to-end id. MT940 rows carry none: the rows without
///   one may all be MT940 copies of the bookings that have one, and then add
///   nothing, when they hold no camt row and prove no more bookings than
///   those. Otherwise whether they overlap cannot be told, and they count on
///   top, so no proven camt booking goes for a copy.
fn proven_bookings(members: &[Member]) -> usize {
    let count = |m: &Member| match m.occurrence {
        Some(n) => n as usize + 1,
        None => usize::from(m.camt),
    };
    let mut by_ref: HashMap<&str, (usize, usize)> = HashMap::new();
    let (mut plain_camt, mut plain) = (0, 0);
    for m in members {
        if m.end_to_end_id.is_empty() {
            if m.camt {
                plain_camt += 1;
            }
            plain = plain.max(count(m));
        } else {
            let (camt, most) = by_ref.entry(&m.end_to_end_id).or_default();
            *camt += usize::from(m.camt);
            *most = (*most).max(count(m)).max(1);
        }
    }
    let with_refs: usize = by_ref.values().map(|(camt, most)| (*camt).max(*most)).sum();
    let plain = plain_camt.max(plain);
    if with_refs > 0 && plain_camt == 0 && plain <= with_refs {
        with_refs
    } else {
        with_refs + plain
    }
}

/// Most clearly a booking of its own first: an end-to-end id no camt row of
/// the unit has, then the higher occurrence. Ties go by external id, the same
/// on every device.
fn sort_by_proof(subset: &mut [&Member], unit: &[Member]) {
    let camt_refs: HashSet<&str> = unit
        .iter()
        .filter(|m| m.camt)
        .map(|m| m.end_to_end_id.as_str())
        .collect();
    subset.sort_by_key(|m| {
        let own_ref = !m.end_to_end_id.is_empty() && !camt_refs.contains(m.end_to_end_id.as_str());
        (
            Reverse(own_ref),
            Reverse(m.occurrence),
            m.external_id.clone(),
        )
    });
}

/// Whether the MT940 row `id` carries data that [`merge_into`] does not move:
/// links, split parts, or a newer split edit that removed the parts the camt
/// row `camt` still has (a sync merge would take that empty list).
/// Steps 58 and 65 (`receipts`) also keep an MT940 row with a linked receipt,
/// which [`merge_into`] does not move; step 50 checks it as it shipped.
fn fixed_data(conn: &Connection, id: i64, camt: i64, receipts: bool) -> CoreResult<bool> {
    // step 50 runs before step 51 creates `document_links`: name it only later
    let linked = if receipts {
        " OR EXISTS (SELECT 1 FROM document_links WHERE booking_id = ?1 AND deleted_ms IS NULL)"
    } else {
        ""
    };
    Ok(conn.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM transaction_splits WHERE transaction_id = ?1)
             OR EXISTS (SELECT 1 FROM booking_documents WHERE booking_id = ?1)
             OR EXISTS (SELECT 1 FROM refund_links
                         WHERE (refund_id = ?1 OR original_id = ?1) AND deleted_ms IS NULL)
             OR EXISTS (SELECT 1 FROM offline_loan_payments
                         WHERE payment_id = ?1 OR source_id = ?1)
             OR ((SELECT splits_ms FROM transactions WHERE id = ?1)
                     > (SELECT splits_ms FROM transactions WHERE id = ?2)
                 AND EXISTS (SELECT 1 FROM transaction_splits WHERE transaction_id = ?2)){linked}"
        ),
        params![id, camt],
        |r| r.get(0),
    )?)
}

/// Field groups with their edit stamp, and when `from` (`f`) also wins at an
/// equal stamp: only where `to` (`t`) has nothing of its own, or only an
/// automatic category against a manual one. Older versions wrote these values
/// without a stamp (0), so equal stamps are common.
const GROUPS: [(&str, &str, &str); 4] = [
    (
        "category_id, category_source, rule_id, category_ms",
        "category_ms",
        "f.category_id IS NOT NULL AND (t.category_id IS NULL
             OR (f.category_source = 'manual' AND t.category_source != 'manual'))",
    ),
    (
        "note, note_ms",
        "note_ms",
        "trim(t.note) = '' AND trim(f.note) != ''",
    ),
    (
        "checked, checked_ms",
        "checked_ms",
        "t.checked = 0 AND f.checked = 1",
    ),
    (
        "tags_ms",
        "tags_ms",
        "NOT EXISTS (SELECT 1 FROM transaction_tags WHERE transaction_id = t.id)
             AND EXISTS (SELECT 1 FROM transaction_tags WHERE transaction_id = f.id)",
    ),
];

/// Moves the user's edits of booking `from` to `to` where `from`'s stamp is
/// newer or wins the tie ([`GROUPS`]), then soft-deletes `from`.
fn merge_into(conn: &Connection, from: i64, to: i64) -> CoreResult<()> {
    for (columns, stamp, tie) in GROUPS {
        let takes: bool = conn.query_row(
            &format!(
                "SELECT f.{stamp} > t.{stamp} OR (f.{stamp} = t.{stamp} AND ({tie}))
                   FROM transactions f, transactions t WHERE f.id = ?1 AND t.id = ?2"
            ),
            params![from, to],
            |r| r.get(0),
        )?;
        if !takes {
            continue;
        }
        if stamp == "tags_ms" {
            conn.execute(
                "DELETE FROM transaction_tags WHERE transaction_id = ?1",
                [to],
            )?;
            // `from` is never split (`fixed_data`): its tags are the whole booking's
            conn.execute(
                "INSERT OR IGNORE INTO transaction_tags(transaction_id, tag_id)
                 SELECT ?2, tag_id FROM transaction_tags WHERE transaction_id = ?1",
                params![from, to],
            )?;
            // a split `to` carries them on its parts (#2773); steps 50, 58 and 65 run before
            // step 68 adds `part_uuid`, which then moves them
            if crate::schema::has_column(conn, "main", "transaction_tags", "part_uuid")? {
                crate::tags::normalize_part_tags(conn, Some(to))?;
            }
            // step 82 adds the parts' own stamps
            if crate::schema::has_column(conn, "main", "transaction_splits", "tags_ms")? {
                crate::tags::parts_follow_booking(conn, to)?;
            }
        }
        conn.execute(
            &format!(
                "UPDATE transactions SET ({columns}) = (SELECT {columns} FROM transactions WHERE id = ?1)
                  WHERE id = ?2"
            ),
            params![from, to],
        )?;
    }
    // The salary override has no stamp: the kept row takes it when it has none.
    conn.execute(
        "UPDATE transactions SET salary_flag = (SELECT salary_flag FROM transactions WHERE id = ?1)
          WHERE id = ?2 AND salary_flag IS NULL",
        params![from, to],
    )?;
    // Loan and securities links move instead of keeping `from`: whether a
    // device knows such a link must not decide which row goes. Another device
    // may delete `from` without it, and that deletion would drop the link here.
    // One loan link per booking: a user decision of `from` (manual link or
    // exclusion) replaces an automatic rule link of `to`; of two user
    // decisions, `to`'s stays.
    // Step 50 runs before step 57 adds `loan_links.part_uuid` (#2345).
    if crate::schema::has_column(conn, "main", "loan_links", "part_uuid")? {
        conn.execute(
            "DELETE FROM loan_links WHERE transaction_id = ?2 AND part_uuid = '' AND source = 'rule'
                AND EXISTS (SELECT 1 FROM loan_links WHERE transaction_id = ?1 AND part_uuid = '' AND source != 'rule')",
            params![from, to],
        )?;
    } else {
        conn.execute(
            "DELETE FROM loan_links WHERE transaction_id = ?2 AND source = 'rule'
                AND EXISTS (SELECT 1 FROM loan_links WHERE transaction_id = ?1 AND source != 'rule')",
            params![from, to],
        )?;
    }
    conn.execute(
        "UPDATE OR IGNORE loan_links SET transaction_id = ?2 WHERE transaction_id = ?1",
        params![from, to],
    )?;
    conn.execute(
        "UPDATE security_transactions SET cash_transaction_id = ?2 WHERE cash_transaction_id = ?1",
        params![from, to],
    )?;
    crate::sync_merge::soft_delete_booking(conn, from)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fetch decides through `Stored::read` whether a booking is new, deleted
    /// or known (`store_fetch` skips `deleted`). After the repair the removed
    /// MT940 id reads as deleted and the camt id as live, so neither format
    /// stores the booking again.
    #[test]
    fn later_fetch_sees_the_removed_id_as_deleted() {
        let conn = vault();
        conn.execute_batch(
            "INSERT INTO accounts(id, group_id, external_ref, name)
                 VALUES (90, 1, 'switch-repair-fetch', 'Fetch');
             INSERT INTO transactions(account_id, external_id, booking_date, value_date,
                                      amount_cents, counterparty, purpose)
                 VALUES (90, 'c0123456789abcdef', '2026-03-02', '2026-03-02', -1999,
                         'Stadtwerke', 'Abschlag Maerz'),
                        (90, 'camt:REF-FETCH-1', '2026-03-02', '2026-03-02', -1999,
                         'Stadtwerke', 'Abschlag Maerz');",
        )
        .unwrap();
        merge_switched_duplicates(&conn).unwrap();
        let deleted = |external_id: &str| {
            super::super::Stored::read(&conn, 90, external_id)
                .unwrap()
                .map(|s| s.deleted)
        };
        assert_eq!(deleted("c0123456789abcdef"), Some(true));
        assert_eq!(deleted("camt:REF-FETCH-1"), Some(false));
    }

    fn coded_pair(conn: &Connection, mt940_purpose: &str, camt_purpose: &str, code: &str) -> i64 {
        let mt940 = insert(conn, "c00000000000b2610", "Bank AG", mt940_purpose);
        let camt = insert(conn, "camt:REF-B2610", "Bank AG", camt_purpose);
        conn.execute(
            "UPDATE transactions SET purpose_code = ?1 WHERE id = ?2",
            params![code, camt],
        )
        .unwrap();
        mt940
    }

    #[test]
    fn step_58_keeps_an_mt940_row_with_a_linked_receipt() {
        let conn = vault();
        let mt940 = coded_pair(&conn, "OTHR Miete Dezember", "Miete Dezember", "OTHR");
        conn.execute(
            "INSERT INTO document_links(uuid, booking_id, url) VALUES ('l2610', ?1, 'https://example.org/r')",
            [mt940],
        )
        .unwrap();
        merge_coded_duplicates(&conn).unwrap();
        assert_eq!(live(&conn).len(), 2);
    }

    /// The fallback that pairs a nameless MT940 row by the other fields alone
    /// stays for fetches; step 58 needs the same counterparty.
    #[test]
    fn step_58_keeps_a_pair_without_the_same_counterparty() {
        let conn = vault();
        let mt940 = coded_pair(&conn, "OTHR Miete Dezember", "Miete Dezember", "OTHR");
        conn.execute(
            "UPDATE transactions SET counterparty = '' WHERE id = ?1",
            [mt940],
        )
        .unwrap();
        merge_coded_duplicates(&conn).unwrap();
        assert_eq!(live(&conn).len(), 2);
    }

    #[test]
    fn another_purpose_code_in_front_keeps_both_rows() {
        let conn = vault();
        coded_pair(&conn, "PENS Rente Dezember", "Rente Dezember", "OTHR");
        merge_coded_duplicates(&conn).unwrap();
        assert_eq!(live(&conn).len(), 2);
    }

    /// #2404: two real, identical bookings under a reused camt reference are
    /// `camt:R` + `c…` with the same purpose; step 58 leaves them alone.
    #[test]
    fn identical_bookings_with_the_same_purpose_stay_for_step_58() {
        let conn = vault();
        coded_pair(&conn, "Kartenentgelt", "Kartenentgelt", "OTHR");
        merge_coded_duplicates(&conn).unwrap();
        assert_eq!(live(&conn).len(), 2);
    }

    fn vault() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::schema::migrate(&mut conn).unwrap();
        conn.execute_batch(
            "INSERT INTO account_groups(id, name) VALUES (1, 'G');
             INSERT INTO accounts(id, group_id, external_ref, name) VALUES (1, 1, 'a', 'Giro');
             INSERT INTO categories(id, name) VALUES (7, 'Abos'), (8, 'Freizeit');
             INSERT INTO tags(id, uuid, name) VALUES (5, 'u5', 'Urlaub');",
        )
        .unwrap();
        conn
    }

    /// The same booking as MT940 has it: purpose without SEPA tags, name cut.
    fn mt940(conn: &Connection, n: u64) -> i64 {
        insert(
            conn,
            &format!("{CONTENT_ID_PREFIX}{n:016x}"),
            "Muster Versand GmbH Niederl",
            "Abo 11/2026",
        )
    }

    fn camt(conn: &Connection, reference: &str) -> i64 {
        insert(
            conn,
            &format!("camt:{reference}"),
            "Muster Versand GmbH Niederlassung Nord",
            "EREF+E1 SVWZ+Abo 11/2026",
        )
    }

    fn insert(conn: &Connection, external_id: &str, counterparty: &str, purpose: &str) -> i64 {
        conn.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, value_date,
                 amount_cents, counterparty, purpose)
             VALUES (1, ?1, '2026-11-20', '2026-11-20', -1299, ?2, ?3)",
            params![external_id, counterparty, purpose],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn live(conn: &Connection) -> Vec<i64> {
        let mut q = conn
            .prepare("SELECT id FROM transactions WHERE deleted_ms IS NULL ORDER BY id")
            .unwrap();
        q.query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    #[test]
    fn identical_twins_pair_one_each_and_a_third_camt_booking_stays() {
        let conn = vault();
        mt940(&conn, 1);
        mt940(&conn, 2);
        let camt_ids = [camt(&conn, "R1"), camt(&conn, "R2"), camt(&conn, "R3")];
        merge_switched_duplicates(&conn).unwrap();
        assert_eq!(live(&conn), camt_ids);
    }

    #[test]
    fn other_amount_or_counterparty_iban_is_no_duplicate() {
        let conn = vault();
        let m1 = mt940(&conn, 1);
        let m2 = mt940(&conn, 2);
        let c1 = camt(&conn, "R1");
        let c2 = camt(&conn, "R2");
        conn.execute_batch(&format!(
            "UPDATE transactions SET counterparty_iban = 'DE02100100100000000001'
              WHERE id IN ({m1}, {c1});
             UPDATE transactions SET amount_cents = -1300 WHERE id = {c1};
             UPDATE transactions SET counterparty_iban = 'DE02100100100000000002' WHERE id = {m2};
             UPDATE transactions SET counterparty_iban = 'DE02100100100000000003' WHERE id = {c2};"
        ))
        .unwrap();
        merge_switched_duplicates(&conn).unwrap();
        assert_eq!(live(&conn), [m1, m2, c1, c2]);
    }

    /// The MT940 row's manual category, note and tags are newer than the camt
    /// row's automatic category: they move. The camt row's later check mark stays.
    #[test]
    fn newer_edits_move_with_their_stamps() {
        let conn = vault();
        let m = mt940(&conn, 1);
        let c = camt(&conn, "R1");
        conn.execute_batch(&format!(
            "UPDATE transactions SET category_id = 7, category_source = 'manual', category_ms = 100,
                 note = 'Jahresabo', note_ms = 110, checked = 1, checked_ms = 120, tags_ms = 130
              WHERE id = {m};
             INSERT INTO transaction_tags(transaction_id, tag_id) VALUES ({m}, 5);
             UPDATE transactions SET category_id = 8, category_source = 'rule', checked = 0,
                 checked_ms = 200 WHERE id = {c};"
        ))
        .unwrap();
        merge_switched_duplicates(&conn).unwrap();
        assert_eq!(live(&conn), [c]);
        let row: String = conn
            .query_row(
                "SELECT category_id || ' ' || category_source || ' ' || category_ms || ' ' || note
                        || ' ' || note_ms || ' ' || checked || ' ' || checked_ms || ' ' || tags_ms
                        || ' ' || (SELECT group_concat(tag_id) FROM transaction_tags
                                    WHERE transaction_id = transactions.id)
                   FROM transactions WHERE id = ?1",
                [c],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(row, "7 manual 100 Jahresabo 110 0 200 130 5");
    }

    /// Unstamped values (0) of the MT940 row move where the camt row has none;
    /// a manual category beats an automatic one; the camt row's own note stays.
    #[test]
    fn unstamped_mt940_values_fill_what_the_camt_row_lacks() {
        let conn = vault();
        let m = mt940(&conn, 1);
        let m2 = mt940(&conn, 2);
        let c = camt(&conn, "R1");
        let c2 = camt(&conn, "R2");
        conn.execute_batch(&format!(
            "UPDATE transactions SET category_id = 7, category_source = 'manual', checked = 1,
                 note = 'Alt' WHERE id IN ({m}, {m2});
             INSERT INTO transaction_tags(transaction_id, tag_id) VALUES ({m}, 5);
             UPDATE transactions SET category_id = 8, category_source = 'rule' WHERE id = {c};
             UPDATE transactions SET note = 'Eigene' WHERE id = {c2};"
        ))
        .unwrap();
        merge_switched_duplicates(&conn).unwrap();
        assert_eq!(live(&conn), [c, c2]);
        let row = |id: i64| -> String {
            conn.query_row(
                "SELECT category_id || ' ' || category_source || ' ' || checked || ' ' || note
                        || ' ' || ifnull((SELECT group_concat(tag_id) FROM transaction_tags
                                          WHERE transaction_id = transactions.id), '-')
                   FROM transactions WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(row(c), "7 manual 1 Alt 5");
        assert_eq!(row(c2), "7 manual 1 Eigene -");
    }

    /// An MT940 row with a document stays, and so does the camt row with the
    /// bank reference.
    #[test]
    fn mt940_row_with_a_document_stays_beside_the_camt_row() {
        let conn = vault();
        let m = mt940(&conn, 1);
        let c = camt(&conn, "R1");
        conn.execute(
            "INSERT INTO booking_documents(booking_id, account_id, pdf_bytes) VALUES (?1, 1, x'00')",
            [m],
        )
        .unwrap();
        merge_switched_duplicates(&conn).unwrap();
        assert_eq!(live(&conn), [m, c]);
    }

    /// A manual loan link and a securities cash link move to the camt row, so
    /// a device that knows them decides like one that does not: the MT940 row
    /// goes on both, and no deletion from another device drops the links.
    #[test]
    fn loan_and_securities_links_move_to_the_camt_row() {
        let conn = vault();
        let m = mt940(&conn, 1);
        let c = camt(&conn, "R1");
        conn.execute_batch(&format!(
            "INSERT INTO accounts(id, group_id, external_ref, name) VALUES (2, 1, 'l', 'Darlehen');
             INSERT INTO loan_links(transaction_id, loan_account_id, source) VALUES ({m}, 2, 'manual');
             INSERT INTO security_transactions(account_id, external_id, booking_date,
                 cash_transaction_id) VALUES (1, 'wp-1', '2026-11-20', {m});"
        ))
        .unwrap();
        merge_switched_duplicates(&conn).unwrap();
        assert_eq!(live(&conn), [c]);
        let links: (i64, i64) = conn
            .query_row(
                "SELECT (SELECT transaction_id FROM loan_links WHERE loan_account_id = 2),
                        (SELECT cash_transaction_id FROM security_transactions)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(links, (c, c));
    }

    /// #2345: step 50 (`merge_switched_duplicates`) runs before step 57 adds `loan_links.part_uuid`;
    /// upgrading a schema-49 vault with a switch duplicate pair and loan links must succeed.
    #[test]
    fn pre_v50_upgrade_merges_switch_duplicates_before_part_uuid_exists() {
        let mut conn = crate::schema::tests::schema_at(49);
        conn.execute_batch(
            "INSERT INTO account_groups(id, name) VALUES (1, 'G');
             INSERT INTO accounts(id, group_id, external_ref, name) VALUES
               (1, 1, 'a', 'Giro'), (2, 1, 'l', 'Darlehen'), (3, 1, 'k', 'Kredit');",
        )
        .unwrap();
        let m = mt940(&conn, 1);
        let c = camt(&conn, "R1");
        conn.execute_batch(&format!(
            "INSERT INTO loan_links(transaction_id, loan_account_id, source)
                 VALUES ({m}, 2, 'manual'), ({c}, 3, 'rule');"
        ))
        .unwrap();
        crate::schema::migrate(&mut conn).unwrap();
        assert_eq!(live(&conn), [c]);
        let row: (i64, String, i64, String) = conn
            .query_row(
                "SELECT transaction_id, part_uuid, loan_account_id, source FROM loan_links",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(row, (c, String::new(), 2, "manual".into()));
    }

    /// The camt row only has an automatic rule link; the MT940 row carries the
    /// user's manual link to another loan. The user's decision wins.
    #[test]
    fn manual_loan_link_replaces_a_rule_link_of_the_camt_row() {
        let conn = vault();
        let m = mt940(&conn, 1);
        let c = camt(&conn, "R1");
        conn.execute_batch(&format!(
            "INSERT INTO accounts(id, group_id, external_ref, name)
                 VALUES (2, 1, 'l', 'Darlehen'), (3, 1, 'k', 'Kredit');
             INSERT INTO loan_links(transaction_id, loan_account_id, source)
                 VALUES ({m}, 2, 'manual'), ({c}, 3, 'rule');"
        ))
        .unwrap();
        merge_switched_duplicates(&conn).unwrap();
        let link: (i64, i64, String) = conn
            .query_row(
                "SELECT transaction_id, loan_account_id, source FROM loan_links",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(link, (c, 2, "manual".into()));
    }

    /// The MT940 row's split parts were removed after the camt row was split:
    /// the merge moves no split state, so both rows stay and the removal
    /// survives.
    #[test]
    fn newer_split_removal_on_the_mt940_row_keeps_both_rows() {
        let conn = vault();
        let m = mt940(&conn, 1);
        let c = camt(&conn, "R1");
        conn.execute_batch(&format!(
            "UPDATE transactions SET splits_ms = 20 WHERE id = {m};
             UPDATE transactions SET splits_ms = 10 WHERE id = {c};
             INSERT INTO transaction_splits(transaction_id, amount_cents, uuid, position)
                 VALUES ({c}, -1299, 's1', 0);"
        ))
        .unwrap();
        merge_switched_duplicates(&conn).unwrap();
        assert_eq!(live(&conn), [m, c]);
    }

    /// Same amount in another currency is another payment.
    #[test]
    fn other_currency_is_no_duplicate() {
        let conn = vault();
        let m = mt940(&conn, 1);
        let c = camt(&conn, "R1");
        conn.execute(
            "UPDATE transactions SET currency = 'USD' WHERE id = ?1",
            [m],
        )
        .unwrap();
        merge_switched_duplicates(&conn).unwrap();
        assert_eq!(live(&conn), [m, c]);
    }

    /// The vault keeps only the ultimate party of a camt booking, not the
    /// original one a fetch can match by (#1721): two different names stay two
    /// rows.
    #[test]
    fn pair_known_only_by_the_original_party_stays() {
        let conn = vault();
        let m = insert(
            &conn,
            &format!("{CONTENT_ID_PREFIX}{:016x}", 1),
            "Hausverwaltung Muster",
            "Abo 11/2026",
        );
        let c = camt(&conn, "R1");
        merge_switched_duplicates(&conn).unwrap();
        assert_eq!(live(&conn), [m, c]);
    }

    /// A deleted MT940 row (an earlier run, a bank-side removal) is no partner:
    /// the camt row pairs with the live one.
    #[test]
    fn deleted_mt940_row_is_skipped() {
        let conn = vault();
        let deleted = mt940(&conn, 1);
        mt940(&conn, 2);
        let c = camt(&conn, "R1");
        conn.execute(
            "UPDATE transactions SET deleted_ms = 1 WHERE id = ?1",
            [deleted],
        )
        .unwrap();
        merge_switched_duplicates(&conn).unwrap();
        assert_eq!(live(&conn), [c]);
    }

    /// The user's salary override ("never salary") moves to the kept row.
    #[test]
    fn salary_override_moves_to_the_kept_row() {
        let conn = vault();
        let m = mt940(&conn, 1);
        let c = camt(&conn, "R1");
        conn.execute("UPDATE transactions SET salary_flag = 0 WHERE id = ?1", [m])
            .unwrap();
        merge_switched_duplicates(&conn).unwrap();
        let flag: Option<i64> = conn
            .query_row(
                "SELECT salary_flag FROM transactions WHERE id = ?1",
                [c],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(flag, Some(0));
    }

    /// Identical twins pair by external id, not by local row order: another
    /// device that stored the camt rows the other way round pairs them alike.
    #[test]
    fn identical_twins_pair_by_external_id() {
        let conn = vault();
        let m1 = mt940(&conn, 1);
        mt940(&conn, 2);
        let r2 = camt(&conn, "R2");
        let r1 = camt(&conn, "R1");
        conn.execute(
            "UPDATE transactions SET note = 'Erste', note_ms = 5 WHERE id = ?1",
            [m1],
        )
        .unwrap();
        merge_switched_duplicates(&conn).unwrap();
        let note = |id: i64| -> String {
            conn.query_row("SELECT note FROM transactions WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .unwrap()
        };
        assert_eq!((note(r1), note(r2)), ("Erste".into(), String::new()));
    }

    /// After the repair a new identical camt booking finds no row to take: the
    /// deleted MT940 row is no candidate, so a fetch stores the booking as new.
    #[test]
    fn new_identical_camt_booking_does_not_take_the_deleted_row() {
        let conn = vault();
        mt940(&conn, 1);
        camt(&conn, "R1");
        merge_switched_duplicates(&conn).unwrap();
        let new = RemoteTransaction {
            external_id: "camt:R2".into(),
            booking_date: "2026-11-20".into(),
            value_date: "2026-11-20".into(),
            amount_cents: -1299,
            counterparty: "Muster Versand GmbH Niederlassung Nord".into(),
            purpose: "EREF+E2 SVWZ+Abo 11/2026".into(),
            ..Default::default()
        };
        let rows =
            switched_source_candidates(&conn, 1, &new, &HashSet::new(), false, None).unwrap();
        assert!(rows.is_empty(), "{rows:?}");
    }

    /// A row as the camt parser stores it on 18 Nov (purpose with the SEPA
    /// tags), under `camt:<reference>` or the content id of occurrence `n`.
    /// Without an end-to-end id the text is the same as MT940 has it, so this
    /// also stores an MT940 row.
    fn parsed(conn: &Connection, value_day: u8, id: Result<&str, u32>, end_to_end_id: &str) -> i64 {
        let t = RemoteTransaction {
            booking_date: "2026-11-18".into(),
            value_date: format!("2026-11-{value_day}"),
            amount_cents: -750,
            counterparty: "Muster Verein".into(),
            purpose: if end_to_end_id.is_empty() {
                "Beitrag".into()
            } else {
                format!("EREF+{end_to_end_id} SVWZ+Beitrag")
            },
            ..Default::default()
        };
        let external_id = match id {
            Ok(reference) => format!("{CAMT_ID_PREFIX}{reference}"),
            Err(n) => t.content_id(n),
        };
        conn.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, value_date,
                 amount_cents, counterparty, purpose, end_to_end_id)
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                external_id,
                t.booking_date,
                t.value_date,
                t.amount_cents,
                t.counterparty,
                t.purpose,
                end_to_end_id
            ],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    /// Builds the state step 50 as shipped left (`removed`: the rows it
    /// deleted), runs step 65 and checks which rows are deleted then.
    fn after_step_65(build: impl FnOnce(&Connection) -> (Vec<i64>, Vec<i64>)) -> Connection {
        let conn = vault();
        let (removed, expected) = build(&conn);
        for id in removed {
            conn.execute(
                "UPDATE transactions SET deleted_ms = ?1 WHERE id = ?2",
                params![STEP_50_SINCE_MS + 1, id],
            )
            .unwrap();
        }
        restore_separate_bookings(&conn).unwrap();
        let deleted: Vec<i64> = conn
            .prepare("SELECT id FROM transactions WHERE deleted_ms IS NOT NULL ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(deleted, expected);
        conn
    }

    /// Bookings a camt document delivered more than once come back (#2404).
    #[test]
    fn step_65_brings_back_separate_bookings() {
        // two identical, the second under occurrence 1
        after_step_65(|c| {
            parsed(c, 18, Ok("P"), "");
            (vec![parsed(c, 18, Err(1), "")], vec![])
        });
        // end-to-end ids A, A, B: either removed one comes back
        for removed in [1, 2] {
            after_step_65(|c| {
                let rows = [
                    parsed(c, 18, Ok("P"), "LOS-A"),
                    parsed(c, 18, Err(1), "LOS-A"),
                    parsed(c, 18, Err(0), "LOS-B"),
                ];
                (vec![rows[removed]], vec![])
            });
        }
        // counted over value dates: the third on the 18th is occurrence 2
        after_step_65(|c| {
            parsed(c, 18, Ok("P"), "");
            parsed(c, 17, Err(1), "");
            (vec![parsed(c, 18, Err(2), "")], vec![])
        });
        // one with an end-to-end id, two without: the two count on top
        after_step_65(|c| {
            parsed(c, 18, Ok("P"), "LOS-A");
            parsed(c, 18, Err(1), "");
            (vec![parsed(c, 18, Err(0), "")], vec![])
        });
        // 65 identical
        after_step_65(|c| {
            parsed(c, 18, Ok("P"), "");
            let last = (1..=64).map(|n| parsed(c, 18, Err(n), "")).last();
            (last.into_iter().collect(), vec![])
        });
    }

    /// A booking in another currency with the same text is no booking the
    /// occurrence of the twin can stand for.
    #[test]
    fn booking_in_another_currency_does_not_count() {
        let conn = vault();
        parsed(&conn, 18, Ok("P"), "");
        parsed(&conn, 18, Err(1), "");
        let usd = parsed(&conn, 18, Ok("R2"), "");
        conn.execute(
            "UPDATE transactions SET currency = 'USD' WHERE id = ?1",
            [usd],
        )
        .unwrap();
        merge_switched_duplicates(&conn).unwrap();
        assert_eq!(live(&conn).len(), 3);
    }

    /// Step 50 took booking B (another end-to-end id) for the copy and left
    /// the MT940 copy of A. B comes back with its note, the copy goes.
    #[test]
    fn step_65_swaps_a_removed_booking_for_the_copy_left_in_its_place() {
        let (mut b, mut copy) = (0, 0);
        let conn = after_step_65(|c| {
            parsed(c, 18, Ok("R"), "E-A");
            b = parsed(c, 18, Err(0), "E-B");
            copy = parsed(c, 18, Err(0), "");
            c.execute(
                "UPDATE transactions SET note = 'Beleg B' WHERE id = ?1",
                [b],
            )
            .unwrap();
            (vec![b], vec![copy])
        });
        let note: String = conn
            .query_row("SELECT note FROM transactions WHERE id = ?1", [b], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(note, "Beleg B");
    }

    /// Copies step 50 rightly removed stay removed, and so does a row deleted
    /// before step 50 shipped.
    #[test]
    fn step_65_leaves_copies_and_older_deletions() {
        // the iCloud merge's mark on what stays deleted: -1 since step 50 shipped
        let marks = |c: &Connection| -> Vec<i64> {
            c.prepare("SELECT restored_ms FROM transactions WHERE deleted_ms IS NOT NULL")
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };
        // a camt booking stored a second time under occurrence 0
        let c = after_step_65(|c| {
            parsed(c, 18, Ok("P"), "");
            let copy = parsed(c, 18, Err(0), "");
            (vec![copy], vec![copy])
        });
        assert_eq!(marks(&c), [-1]);
        // two identical MT940 bookings beside their two camt bookings
        after_step_65(|c| {
            parsed(c, 18, Ok("R1"), "E1");
            parsed(c, 18, Ok("R2"), "E2");
            let copies = vec![parsed(c, 18, Err(0), ""), parsed(c, 18, Err(1), "")];
            (copies.clone(), copies)
        });
        // no evidence: the copy keeps its pair, which only its linked receipt
        // stops from going now
        after_step_65(|c| {
            parsed(c, 18, Ok("P"), "");
            let copy = parsed(c, 18, Err(0), "");
            c.execute(
                "INSERT INTO document_links(uuid, booking_id, url) VALUES ('l', ?1, 'https://example.org/r')",
                [copy],
            )
            .unwrap();
            (vec![copy], vec![copy])
        });
        // a card hold an older version stored as a booking (#2113), with an
        // edited text (#2622, matched by day and amount) and occurrence 1
        after_step_65(|c| {
            parsed(c, 18, Ok("P"), "");
            let hold = RemoteTransaction {
                booking_date: "2026-11-18".into(),
                value_date: "2026-11-18".into(),
                amount_cents: -750,
                counterparty: "Vorgemerkt".into(),
                purpose: "Beitrag".into(),
                ..Default::default()
            };
            c.execute(
                "INSERT INTO transactions(account_id, external_id, booking_date, value_date,
                     amount_cents, counterparty, purpose, booking_text, text_ms)
                 VALUES (1, ?1, '2026-11-18', '2026-11-18', -750, 'Vorgemerkt', 'Beitrag',
                         'Kartenumsatz', 1)",
                [hold.content_id(1)],
            )
            .unwrap();
            let hold = c.last_insert_rowid();
            (vec![hold], vec![hold])
        });
        let c = after_step_65(|c| {
            parsed(c, 18, Ok("P"), "");
            let older = parsed(c, 18, Err(1), "");
            c.execute(
                "UPDATE transactions SET deleted_ms = 1 WHERE id = ?1",
                [older],
            )
            .unwrap();
            (vec![], vec![older])
        });
        assert_eq!(marks(&c), [0]);
    }

    fn giro(conn: &Connection) {
        conn.execute_batch(
            "INSERT INTO account_groups(id, name) VALUES (1, 'G');
             INSERT INTO accounts(id, group_id, external_ref, name) VALUES (1, 1, 'a', 'Giro');",
        )
        .unwrap();
    }

    /// A vault that ran step 50 as shipped (schema 61) gets the booking back on
    /// the upgrade; one from before step 50 (schema 49) never loses it.
    #[test]
    fn upgrade_keeps_or_brings_back_identical_camt_bookings() {
        let mut conn = crate::schema::tests::schema_at(61);
        giro(&conn);
        parsed(&conn, 18, Ok("P"), "");
        let twin = parsed(&conn, 18, Err(1), "");
        conn.execute(
            "UPDATE transactions SET deleted_ms = ?1 WHERE id = ?2",
            params![STEP_50_SINCE_MS + 86_400_000, twin],
        )
        .unwrap();
        crate::schema::migrate(&mut conn).unwrap();
        assert_eq!(live(&conn).len(), 2);
        // the deletion it came back from, for the iCloud merge
        let restored: i64 = conn
            .query_row(
                "SELECT restored_ms FROM transactions WHERE id = ?1",
                [twin],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(restored, STEP_50_SINCE_MS + 86_400_000);

        let mut conn = crate::schema::tests::schema_at(49);
        giro(&conn);
        parsed(&conn, 18, Ok("P"), "");
        parsed(&conn, 18, Err(1), "");
        crate::schema::migrate(&mut conn).unwrap();
        assert_eq!(live(&conn).len(), 2);
    }
}
