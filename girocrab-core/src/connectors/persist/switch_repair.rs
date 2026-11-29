//! Schema step 50 (#1715, #2114): bookings that a FinTS account stored twice
//! because it switched between MT940 and camt before such a switch was
//! recognised. The fetch then stored the same booking under both ids.

use rusqlite::{Connection, params};

use super::*;

/// Merges each such pair into one row. Pairs are found as a fetch finds them
/// ([`switched_source_candidates`], one-to-one): same account, booking and
/// value date, amount, purpose and counterparty. The MT940 row (`c…`) goes and
/// the camt row stays, unless only the MT940 row carries data a merge cannot
/// move (split parts, documents, refund or loan links): then the camt row goes.
/// If both carry such data, both stay. A later fetch skips the deleted id, so
/// the booking is not stored again, from either format.
/// Category, note, check mark and tags move like a sync merge moves them: the
/// newer edit stamp wins. The stamps stay as they were, so two devices that run
/// this step agree, and an edit made after the step on any device still wins.
pub(crate) fn merge_switched_duplicates(conn: &Connection) -> CoreResult<()> {
    let mt940 = format!("{CONTENT_ID_PREFIX}{}", "[0-9a-f]".repeat(16));
    // `+m.external_id`: the GLOB's prefix `c` would otherwise range-scan the
    // `(account_id, external_id)` key, which also holds every `camt:` row.
    let mut camt_rows = conn.prepare(
        "SELECT c.id, c.account_id, c.external_id, c.booking_date, c.value_date,
                c.amount_cents, c.counterparty, c.counterparty_iban, c.purpose
           FROM transactions c
          WHERE c.deleted_ms IS NULL AND c.external_id GLOB ?1
            AND EXISTS (SELECT 1 FROM transactions m
                         WHERE m.account_id = c.account_id AND m.booking_date = c.booking_date
                           AND m.value_date = c.value_date AND m.amount_cents = c.amount_cents
                           AND m.deleted_ms IS NULL AND +m.external_id GLOB ?2)
          ORDER BY c.id",
    )?;
    let camt: Vec<(i64, i64, RemoteTransaction)> = camt_rows
        .query_map(params![format!("{CAMT_ID_PREFIX}*"), mt940], |r| {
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
                    ..Default::default()
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut lists = Vec::with_capacity(camt.len());
    for (_, account_id, t) in &camt {
        let mut rows = Vec::new();
        for (id, _) in switched_source_candidates(conn, *account_id, t, &HashSet::new())? {
            let live: bool = conn.query_row(
                "SELECT deleted_ms IS NULL FROM transactions WHERE id = ?1",
                [id],
                |r| r.get(0),
            )?;
            if live {
                rows.push(id);
            }
        }
        lists.push(rows);
    }
    for ((camt_id, ..), mt940_id) in camt.iter().zip(assign_one_to_one(&lists)) {
        let Some(mt940_id) = mt940_id else { continue };
        match (fixed_data(conn, mt940_id)?, fixed_data(conn, *camt_id)?) {
            (false, _) => merge_into(conn, mt940_id, *camt_id)?,
            (true, false) => merge_into(conn, *camt_id, mt940_id)?,
            (true, true) => {}
        }
    }
    Ok(())
}

/// Whether booking `id` carries data that [`merge_into`] does not move.
fn fixed_data(conn: &Connection, id: i64) -> CoreResult<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM transaction_splits WHERE transaction_id = ?1)
             OR EXISTS (SELECT 1 FROM booking_documents WHERE booking_id = ?1)
             OR EXISTS (SELECT 1 FROM refund_links
                         WHERE (refund_id = ?1 OR original_id = ?1) AND deleted_ms IS NULL)
             OR EXISTS (SELECT 1 FROM loan_links WHERE transaction_id = ?1)
             OR EXISTS (SELECT 1 FROM offline_loan_payments
                         WHERE payment_id = ?1 OR source_id = ?1)",
        [id],
        |r| r.get(0),
    )?)
}

/// Moves the user's edits of booking `from` to `to` where `from`'s stamp is
/// newer, then soft-deletes `from`.
fn merge_into(conn: &Connection, from: i64, to: i64) -> CoreResult<()> {
    let newer_tags: bool = conn.query_row(
        "SELECT f.tags_ms > t.tags_ms FROM transactions f, transactions t
          WHERE f.id = ?1 AND t.id = ?2",
        params![from, to],
        |r| r.get(0),
    )?;
    if newer_tags {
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
    for (columns, stamp) in [
        (
            "category_id, category_source, rule_id, category_ms",
            "category_ms",
        ),
        ("note, note_ms", "note_ms"),
        ("checked, checked_ms", "checked_ms"),
        ("tags_ms", "tags_ms"),
    ] {
        conn.execute(
            &format!(
                "UPDATE transactions SET ({columns}) = (SELECT {columns} FROM transactions WHERE id = ?1)
                  WHERE id = ?2 AND {stamp} < (SELECT {stamp} FROM transactions WHERE id = ?1)"
            ),
            params![from, to],
        )?;
    }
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

    #[test]
    fn mt940_row_with_a_document_stays_and_the_camt_row_goes() {
        let conn = vault();
        let m = mt940(&conn, 1);
        camt(&conn, "R1");
        conn.execute(
            "INSERT INTO booking_documents(booking_id, account_id, pdf_bytes) VALUES (?1, 1, x'00')",
            [m],
        )
        .unwrap();
        merge_switched_duplicates(&conn).unwrap();
        assert_eq!(live(&conn), [m]);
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
}
