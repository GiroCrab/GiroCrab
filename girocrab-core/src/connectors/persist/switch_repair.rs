//! Schema step 50 (#1715, #2114): bookings that a FinTS account stored twice
//! because it switched between MT940 and camt before such a switch was
//! recognised. The fetch then stored the same booking under both ids.
//! Schema step 57 (#2404) brings back what step 50 removed from bookings a
//! camt document delivered more than once.

use std::cmp::Reverse;
use std::collections::HashMap;

use rusqlite::{Connection, params};

use super::*;

/// Merges each such pair into one row. Pairs are found as a fetch finds them
/// ([`switched_source_candidates`], one-to-one): same account, booking and
/// value date, amount, purpose and counterparty. The MT940 row (`c…`) goes and
/// the camt row stays. An MT940 row that carries data a merge cannot move
/// (split parts, a newer removal of split parts, documents, refund links,
/// offline-loan payments) stays beside it, and so does a row that proves a
/// booking of its own ([`proven_bookings`]).
/// A later fetch skips the deleted id, so the booking is not stored again.
/// A pair a fetch matches only by the original counterparty (#1721) is not
/// found: the vault does not store that name, so both rows stay.
/// Category, note, check mark and tags move like a sync merge moves them: the
/// newer edit stamp wins. The stamps stay as they were, so two devices that run
/// this step agree, and an edit made after the step on any device still wins.
/// Loan and securities links move to the camt row too.
pub(crate) fn merge_switched_duplicates(conn: &Connection) -> CoreResult<()> {
    let (camt, lists) = camt_rows_with_candidates(conn, false)?;
    let mut pairs = Vec::new();
    for (&camt_id, mt940_id) in camt.iter().zip(assign_one_to_one(&lists)) {
        let Some(mt940_id) = mt940_id else { continue };
        // The camt row always stays: it holds the bank reference (camt export)
        // and no device's link data decides which row goes, so a merge cannot
        // hide both.
        if !fixed_data(conn, mt940_id, camt_id)? {
            pairs.push((camt_id, mt940_id));
        }
    }
    let paired: HashSet<i64> = pairs.iter().map(|(_, id)| *id).collect();
    let mut kept = HashSet::new();
    for group in groups(&camt, &lists) {
        let rows = group_rows(conn, &group)?;
        let mut going: Vec<&GroupRow> = rows.iter().filter(|r| paired.contains(&r.id)).collect();
        let staying = rows.len() - going.len();
        sort_by_proof(&mut going, &rows);
        let short = proven_bookings(&rows).saturating_sub(staying);
        kept.extend(going.iter().take(short).map(|r| r.id));
    }
    for (camt_id, mt940_id) in pairs {
        if !kept.contains(&mt940_id) {
            merge_into(conn, mt940_id, camt_id)?;
        }
    }
    Ok(())
}

/// Schema step 57 (#2404): step 50 took a booking for an MT940 copy where a
/// camt document delivered two identical bookings and only one of them carried
/// the bank reference (ING reuses it, #445). This brings back deleted `c…` rows
/// until each group holds as many live rows as it proves bookings
/// ([`proven_bookings`]). The row comes back with its own category, note and
/// tags; what step 50 moved to the camt row stays there.
/// A snapshot of another device is migrated before a merge, so this runs there
/// too and the merge, where a deletion otherwise wins, keeps the row.
pub(crate) fn restore_separate_bookings(conn: &Connection) -> CoreResult<()> {
    let (camt, lists) = camt_rows_with_candidates(conn, true)?;
    for group in groups(&camt, &lists) {
        let rows = group_rows(conn, &group)?;
        let live = rows.iter().filter(|r| r.live).count();
        let mut deleted: Vec<&GroupRow> = rows.iter().filter(|r| !r.live).collect();
        sort_by_proof(&mut deleted, &rows);
        for r in deleted
            .iter()
            .take(proven_bookings(&rows).saturating_sub(live))
        {
            conn.execute(
                "UPDATE transactions SET deleted_ms = NULL WHERE id = ?1",
                [r.id],
            )?;
        }
    }
    Ok(())
}

/// Live camt rows that share account, dates and amount with a `c…` row (with
/// `with_deleted` also a deleted one), each with its candidates
/// ([`switched_source_candidates`], best first).
fn camt_rows_with_candidates(
    conn: &Connection,
    with_deleted: bool,
) -> CoreResult<(Vec<i64>, Vec<Vec<i64>>)> {
    let mt940 = format!("{CONTENT_ID_PREFIX}{}", "[0-9a-f]".repeat(16));
    // `+m.external_id`: the GLOB's prefix `c` would otherwise range-scan the
    // `(account_id, external_id)` key, which also holds every `camt:` row.
    // Ordered by external id, which unlike the row id is the same on every
    // device, so devices pair identical twins alike.
    let mut camt_rows = conn.prepare(
        "SELECT c.id, c.account_id, c.external_id, c.booking_date, c.value_date,
                c.amount_cents, c.counterparty, c.counterparty_iban, c.purpose, c.currency
           FROM transactions c
          WHERE c.deleted_ms IS NULL AND c.external_id GLOB ?1
            AND EXISTS (SELECT 1 FROM transactions m
                         WHERE m.account_id = c.account_id AND m.booking_date = c.booking_date
                           AND m.value_date = c.value_date AND m.amount_cents = c.amount_cents
                           AND (?3 OR m.deleted_ms IS NULL) AND +m.external_id GLOB ?2)
          ORDER BY c.external_id",
    )?;
    let camt: Vec<(i64, i64, RemoteTransaction)> = camt_rows
        .query_map(
            params![format!("{CAMT_ID_PREFIX}*"), mt940, with_deleted],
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
                        ..Default::default()
                    },
                ))
            },
        )?
        .collect::<rusqlite::Result<_>>()?;
    let mut lists = Vec::with_capacity(camt.len());
    for (_, account_id, t) in &camt {
        let rows = switched_source_candidates(conn, *account_id, t, &HashSet::new(), with_deleted)?;
        lists.push(rows.into_iter().map(|(id, _)| id).collect::<Vec<_>>());
    }
    Ok((camt.into_iter().map(|(id, ..)| id).collect(), lists))
}

/// The rows step 50 compares with each other: each camt row with its
/// candidates, joined where they share one (two identical MT940 bookings are
/// candidates of two camt rows).
fn groups(camt: &[i64], lists: &[Vec<i64>]) -> Vec<Vec<i64>> {
    let mut group_of: HashMap<i64, usize> = HashMap::new();
    let mut groups: Vec<Vec<i64>> = Vec::new();
    for (camt_id, list) in camt.iter().zip(lists) {
        if list.is_empty() {
            continue;
        }
        let mut joined: Vec<usize> = list
            .iter()
            .filter_map(|id| group_of.get(id).copied())
            .collect();
        joined.sort_unstable();
        joined.dedup();
        let target = joined.first().copied().unwrap_or(groups.len());
        if target == groups.len() {
            groups.push(Vec::new());
        }
        for &g in joined.iter().skip(1) {
            let moved = std::mem::take(&mut groups[g]);
            for id in &moved {
                group_of.insert(*id, target);
            }
            groups[target].extend(moved);
        }
        for &id in std::iter::once(camt_id).chain(list) {
            if group_of.insert(id, target) != Some(target) {
                groups[target].push(id);
            }
        }
    }
    groups.retain(|g| !g.is_empty());
    groups
}

/// A row of a group with what can prove it a booking of its own.
struct GroupRow {
    id: i64,
    external_id: String,
    live: bool,
    end_to_end_id: String,
    /// Which occurrence `n` its content id names
    /// ([`RemoteTransaction::content_id`]), recomputed from the stored row.
    /// `None` for other ids, or when the stored text is not the one the id was
    /// made from (an ultimate party in place of the delivered name, #1721).
    occurrence: Option<u32>,
}

fn group_rows(conn: &Connection, ids: &[i64]) -> CoreResult<Vec<GroupRow>> {
    let mut q = conn.prepare_cached(
        "SELECT external_id, deleted_ms IS NULL, end_to_end_id, booking_date, value_date,
                amount_cents, counterparty, purpose
           FROM transactions WHERE id = ?1",
    )?;
    let mut rows = Vec::with_capacity(ids.len());
    for &id in ids {
        rows.push(q.query_row([id], |r| {
            let external_id: String = r.get(0)?;
            let content = RemoteTransaction {
                booking_date: r.get(3)?,
                value_date: r.get(4)?,
                amount_cents: r.get(5)?,
                counterparty: r.get(6)?,
                purpose: r.get(7)?,
                ..Default::default()
            };
            // Each identical booking of a document is a row of the group, so
            // an id names no occurrence beyond the group's row count.
            let occurrence = is_content_id(&external_id, CONTENT_ID_PREFIX)
                .then(|| (0..ids.len() as u32).find(|n| content.content_id(*n) == external_id))
                .flatten();
            Ok(GroupRow {
                id,
                external_id,
                live: r.get(1)?,
                end_to_end_id: r.get(2)?,
                occurrence,
            })
        })?);
    }
    Ok(rows)
}

/// How many bookings a group proves (#2404). A camt document gives its bank
/// reference to one booking only when the bank reuses it, and content ids to
/// the identical others, which look like MT940 ids. Two proofs hold whichever
/// format a row came from:
/// - a content id counts identical bookings within one document, so occurrence
///   `n` proves `n + 1` (an MT940 copy of a camt booking has `n = 0`);
/// - different end-to-end ids are different bookings, and MT940 rows carry none.
fn proven_bookings(rows: &[GroupRow]) -> usize {
    let by_occurrence = rows
        .iter()
        .filter_map(|r| r.occurrence)
        .max()
        .map_or(0, |n| n as usize + 1);
    let refs: HashSet<&str> = rows
        .iter()
        .map(|r| r.end_to_end_id.as_str())
        .filter(|e| !e.is_empty())
        .collect();
    by_occurrence.max(refs.len())
}

/// Most clearly a booking of its own first: an end-to-end id no camt row of
/// the group has, then the higher occurrence. Ties go by external id, the same
/// on every device.
fn sort_by_proof(subset: &mut [&GroupRow], group: &[GroupRow]) {
    let camt_refs: HashSet<&str> = group
        .iter()
        .filter(|r| r.external_id.starts_with(CAMT_ID_PREFIX))
        .map(|r| r.end_to_end_id.as_str())
        .collect();
    subset.sort_by_key(|r| {
        let own_ref = !r.end_to_end_id.is_empty() && !camt_refs.contains(r.end_to_end_id.as_str());
        (
            Reverse(own_ref),
            Reverse(r.occurrence),
            r.external_id.clone(),
        )
    });
}

/// Whether the MT940 row `id` carries data that [`merge_into`] does not move:
/// links, split parts, or a newer split edit that removed the parts the camt
/// row `camt` still has (a sync merge would take that empty list).
fn fixed_data(conn: &Connection, id: i64, camt: i64) -> CoreResult<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM transaction_splits WHERE transaction_id = ?1)
             OR EXISTS (SELECT 1 FROM booking_documents WHERE booking_id = ?1)
             OR EXISTS (SELECT 1 FROM refund_links
                         WHERE (refund_id = ?1 OR original_id = ?1) AND deleted_ms IS NULL)
             OR EXISTS (SELECT 1 FROM offline_loan_payments
                         WHERE payment_id = ?1 OR source_id = ?1)
             OR ((SELECT splits_ms FROM transactions WHERE id = ?1)
                     > (SELECT splits_ms FROM transactions WHERE id = ?2)
                 AND EXISTS (SELECT 1 FROM transaction_splits WHERE transaction_id = ?2))",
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
            conn.execute(
                "INSERT INTO transaction_tags(transaction_id, tag_id)
                 SELECT ?2, tag_id FROM transaction_tags WHERE transaction_id = ?1",
                params![from, to],
            )?;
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
    conn.execute(
        "DELETE FROM loan_links WHERE transaction_id = ?2 AND source = 'rule'
            AND EXISTS (SELECT 1 FROM loan_links WHERE transaction_id = ?1 AND source != 'rule')",
        params![from, to],
    )?;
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
        let rows = switched_source_candidates(&conn, 1, &new, &HashSet::new(), false).unwrap();
        assert!(rows.is_empty(), "{rows:?}");
    }

    /// A booking as the camt parser stores it (purpose with the SEPA tags) on
    /// `date`: under `camt:<reference>`, or under the content id of occurrence
    /// `n`, as a booking whose reference came earlier in the document gets it.
    /// Without an end-to-end id the text is the same as MT940 has it.
    fn parsed(conn: &Connection, date: &str, id: Result<&str, u32>, end_to_end_id: &str) -> i64 {
        let t = RemoteTransaction {
            booking_date: date.into(),
            value_date: date.into(),
            amount_cents: -999,
            counterparty: "Parkhaus Mitte".into(),
            purpose: if end_to_end_id.is_empty() {
                "Parken".into()
            } else {
                format!("EREF+{end_to_end_id} SVWZ+Parken")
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
             VALUES (1, ?1, ?2, ?2, ?3, ?4, ?5, ?6)",
            params![
                external_id,
                date,
                t.amount_cents,
                t.counterparty,
                t.purpose,
                end_to_end_id
            ],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    /// Copies that step 50 rightly merges: a camt booking stored a second time
    /// under a content id (occurrence 0), and two identical MT940 bookings
    /// beside their two camt bookings. Step 57 leaves them merged.
    fn copies(conn: &Connection) -> [i64; 3] {
        parsed(conn, "2026-11-03", Ok("P3"), "");
        let copy = parsed(conn, "2026-11-03", Err(0), "");
        let mt940 = [
            parsed(conn, "2026-11-04", Err(0), ""),
            parsed(conn, "2026-11-04", Err(1), ""),
        ];
        parsed(conn, "2026-11-04", Ok("R1"), "E1");
        parsed(conn, "2026-11-04", Ok("R2"), "E2");
        [copy, mt940[0], mt940[1]]
    }

    fn deleted(conn: &Connection) -> Vec<i64> {
        let mut q = conn
            .prepare("SELECT id FROM transactions WHERE deleted_ms IS NOT NULL ORDER BY id")
            .unwrap();
        q.query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    #[test]
    fn step_50_still_merges_copies_and_step_57_keeps_them_merged() {
        let conn = vault();
        let copies = copies(&conn);
        merge_switched_duplicates(&conn).unwrap();
        assert_eq!(deleted(&conn), copies);
        restore_separate_bookings(&conn).unwrap();
        assert_eq!(deleted(&conn), copies);
    }

    /// The state an earlier step 50 left (#2404): it removed the second of two
    /// identical camt bookings (occurrence 1) and one with an end-to-end id of
    /// its own. Step 57 brings both back, the copies stay deleted.
    #[test]
    fn step_57_brings_back_what_step_50_took_for_copies() {
        let conn = vault();
        parsed(&conn, "2026-11-01", Ok("P1"), "");
        let second = parsed(&conn, "2026-11-01", Err(1), "");
        parsed(&conn, "2026-11-02", Ok("P2"), "E-A");
        let other_ref = parsed(&conn, "2026-11-02", Err(0), "E-B");
        // 65 identical bookings, the last one removed
        parsed(&conn, "2026-11-05", Ok("P5"), "");
        let last = (1..=64)
            .map(|n| parsed(&conn, "2026-11-05", Err(n), ""))
            .last();
        let copies = copies(&conn);
        conn.execute(
            "UPDATE transactions SET deleted_ms = 1 WHERE id IN (?1, ?2, ?3, ?4, ?5, ?6)",
            params![second, other_ref, last, copies[0], copies[1], copies[2]],
        )
        .unwrap();
        restore_separate_bookings(&conn).unwrap();
        assert_eq!(deleted(&conn), copies);
    }
}
