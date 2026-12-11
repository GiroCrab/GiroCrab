//! Schema step 50 (#1715, #2114): bookings that a FinTS account stored twice
//! because it switched between MT940 and camt before such a switch was
//! recognised. The fetch then stored the same booking under both ids.

use rusqlite::{Connection, params};

use super::*;

/// Merges each such pair into one row. Pairs are found as a fetch finds them
/// ([`switched_source_candidates`], one-to-one): same account, booking and
/// value date, amount, purpose and counterparty. The MT940 row (`c…`) goes and
/// the camt row stays. An MT940 row that carries data a merge cannot move
/// (split parts, a newer removal of split parts, documents, refund links,
/// offline-loan payments) stays beside it.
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
    let mt940 = format!("{CONTENT_ID_PREFIX}{}", "[0-9a-f]".repeat(16));
    // `+m.external_id`: the GLOB's prefix `c` would otherwise range-scan the
    // `(account_id, external_id)` key, which also holds every `camt:` row.
    // Ordered by external id, which unlike the row id is the same on every
    // device, so devices pair identical twins alike.
    let mut camt_rows = conn.prepare(
        "SELECT c.id, c.account_id, c.external_id, c.booking_date, c.value_date,
                c.amount_cents, c.counterparty, c.counterparty_iban, c.purpose, c.currency,
                c.purpose_code
           FROM transactions c
          WHERE c.deleted_ms IS NULL AND c.external_id GLOB ?1
            AND (?3 = 0 OR c.purpose_code <> '')
            AND EXISTS (SELECT 1 FROM transactions m
                         WHERE m.account_id = c.account_id AND m.booking_date = c.booking_date
                           AND m.value_date = c.value_date AND m.amount_cents = c.amount_cents
                           AND m.deleted_ms IS NULL AND +m.external_id GLOB ?2)
          ORDER BY c.external_id",
    )?;
    let camt: Vec<(i64, i64, RemoteTransaction)> = camt_rows
        .query_map(params![format!("{CAMT_ID_PREFIX}*"), mt940, coded], |r| {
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
                    ..Default::default()
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut stored =
        conn.prepare("SELECT purpose, counterparty FROM transactions WHERE id = ?1")?;
    let mut lists = Vec::with_capacity(camt.len());
    for (_, account_id, t) in &camt {
        let mut ids = Vec::new();
        for (id, _) in switched_source_candidates(conn, *account_id, t, &HashSet::new(), false)? {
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

/// Whether the MT940 row `id` carries data that [`merge_into`] does not move:
/// links, split parts, or a newer split edit that removed the parts the camt
/// row `camt` still has (a sync merge would take that empty list).
/// Step 58 (`coded`) also keeps an MT940 row with a linked receipt, which
/// [`merge_into`] does not move; step 50 checks it as it shipped.
fn fixed_data(conn: &Connection, id: i64, camt: i64, coded: bool) -> CoreResult<bool> {
    // step 50 runs before step 51 creates `document_links`: name it only in step 58
    let linked = if coded {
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
        let rows = switched_source_candidates(&conn, 1, &new, &HashSet::new(), false).unwrap();
        assert!(rows.is_empty(), "{rows:?}");
    }
}
