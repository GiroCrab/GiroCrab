use std::sync::Arc;

use rusqlite::params;

use super::super::Vault;

fn vault() -> (crate::test_support::TempDir, Arc<Vault>) {
    let dir = crate::test_support::TempDir::new("dup");
    let path = dir.join("v.db");
    let v = Vault::open(path.to_string_lossy().to_string(), vec![6u8; 32]).unwrap();
    (dir, v)
}

fn account(v: &Vault) -> i64 {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO account_groups(name) SELECT 'G' WHERE NOT EXISTS (SELECT 1 FROM account_groups)",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO accounts(group_id, external_ref, name)
         VALUES ((SELECT MIN(id) FROM account_groups), 'acc-' || (SELECT count(*) FROM accounts), 'Girokonto')",
        [],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn row(v: &Vault, acc: i64, ext: &str, date: &str, cents: i64, name: &str, purpose: &str) -> i64 {
    let db = v.db().unwrap();
    db.execute(
        // imported rows carry their import key, as the MoneyMoney import stores it
        "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose, import_fp)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, CASE WHEN ?2 LIKE 'mm-%' THEN 'fp-' || ?2 ELSE '' END)",
        params![acc, ext, date, cents, name, purpose],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn live(v: &Vault, acc: i64) -> Vec<(String, String)> {
    let db = v.db().unwrap();
    let mut st = db
        .prepare("SELECT external_id, note FROM transactions WHERE account_id = ?1 AND deleted_ms IS NULL ORDER BY id")
        .unwrap();
    st.query_map([acc], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(|x| x.unwrap())
        .collect()
}

#[test]
fn lists_bank_and_imported_rows_with_the_same_amount_close_by() {
    let (_d, v) = vault();
    let acc = account(&v);
    // the account fee as FinTS and as MoneyMoney (old key-file text) describe it
    let bank = row(
        &v,
        acc,
        "fints-1",
        "2026-05-29",
        -990,
        "Kontoführung",
        "Kontoführung Konto vom 01.05.2026 bis 31.05.2026",
    );
    let mm = row(
        &v,
        acc,
        "mm-1",
        "2026-05-29",
        -990,
        "Akto:12345678",
        "ABZR: 01.05.2026-31.05.2026",
    );
    // not a pair: other amount, too far apart, both imported, a reservation
    row(&v, acc, "fints-2", "2026-05-29", -991, "X", "");
    row(&v, acc, "mm-2", "2026-05-20", -990, "Y", "");
    row(&v, acc, "mm-3", "2026-06-10", -500, "Z", "");
    row(&v, acc, "mm-4", "2026-06-10", -500, "Z", "");
    row(
        &v,
        acc,
        "pending-hold-fints-x",
        "2026-05-29",
        -990,
        "Kontoführung",
        "",
    );
    let pairs = v.possible_duplicates().unwrap();
    assert_eq!(pairs.len(), 1, "{pairs:?}");
    assert_eq!(pairs[0].bank.booking_id, bank);
    assert_eq!(pairs[0].imported.booking_id, mm);
    assert_eq!(pairs[0].amount_cents, -990);
    assert_eq!(pairs[0].account_name, "Girokonto");
}

#[test]
fn merge_keeps_the_imported_row_under_the_bank_id() {
    let (_d, v) = vault();
    let acc = account(&v);
    let bank = row(
        &v,
        acc,
        "fints-1",
        "2026-01-12",
        -200,
        "UBER *TRIP",
        "UBER *TRIP 00:30:00",
    );
    let mm = row(
        &v,
        acc,
        "mm-1",
        "2026-01-11",
        -200,
        "UBER TRIP",
        "UBER TRIP 00:30:00 EREF: X",
    );
    // a note on the bank row the imported one lacks carries over
    v.update_transaction_note(bank, "Fahrt zum Bahnhof".into())
        .unwrap();
    v.merge_possible_duplicate(bank, mm, true).unwrap();
    assert_eq!(
        live(&v, acc),
        vec![("fints-1".into(), "Fahrt zum Bahnhof".into())]
    );
    // the imported row is the one that lives on, the bank row keeps its old id as tombstone
    let db = v.db().unwrap();
    let ext: String = db
        .query_row(
            "SELECT external_id FROM transactions WHERE id = ?1",
            [mm],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ext, "fints-1");
    let (tomb, deleted): (String, Option<i64>) = db
        .query_row(
            "SELECT external_id, deleted_ms FROM transactions WHERE id = ?1",
            [bank],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(tomb, "mm-1");
    assert!(deleted.is_some());
    drop(db);
    assert!(v.possible_duplicates().unwrap().is_empty());
    // a second merge of the same pair is refused
    assert!(v.merge_possible_duplicate(bank, mm, true).is_err());
}

#[test]
fn merge_takes_the_bank_texts_and_lets_the_rules_categorise() {
    let (_d, v) = vault();
    let acc = account(&v);
    let fee = v
        .create_category("Kontogebühren".into(), None, String::new(), String::new())
        .unwrap();
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO rules(name, category_id, pattern) VALUES ('Gebühr', ?1, 'Kontoführung')",
            [fee],
        )
        .unwrap();
    let bank = row(
        &v,
        acc,
        "fints-1",
        "2026-05-29",
        -990,
        "Kontoführung",
        "Kontoführung Konto vom 01.05.2026 bis 31.05.2026",
    );
    let mm = row(
        &v,
        acc,
        "mm-1",
        "2026-05-29",
        -990,
        "Akto:12345678",
        "ABZR: 01.05.2026-31.05.2026SPES: 9,9 S",
    );
    v.merge_possible_duplicate(bank, mm, true).unwrap();
    let (name, purpose, cat): (String, String, Option<i64>) = v
        .db()
        .unwrap()
        .query_row(
            "SELECT counterparty, purpose, category_id FROM transactions WHERE id = ?1",
            [mm],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(name, "Kontoführung");
    assert!(purpose.starts_with("Kontoführung Konto"));
    assert_eq!(cat, Some(fee));
}

#[test]
fn keeping_the_imported_entry_keeps_its_texts_and_category() {
    let (_d, v) = vault();
    let acc = account(&v);
    let mine = v
        .create_category("Fahrrad".into(), None, String::new(), String::new())
        .unwrap();
    let other = v
        .create_category("Sonstiges".into(), None, String::new(), String::new())
        .unwrap();
    let bank = row(
        &v,
        acc,
        "fints-1",
        "2026-03-23",
        1200,
        "Hannah Müller",
        "Fahrrad X3 Hannah Müller End-to-End-Ref.: NOTPROVIDED",
    );
    let mm = row(
        &v,
        acc,
        "mm-1",
        "2026-03-23",
        1200,
        "Hannah Muller",
        "Fahrrad X3",
    );
    v.set_transaction_category(bank, Some(other)).unwrap();
    v.set_transaction_category(mm, Some(mine)).unwrap();
    v.update_transaction_note(bank, "von der Bank".into())
        .unwrap();
    v.merge_possible_duplicate(bank, mm, false).unwrap();
    let (ext, name, purpose, cat, note): (String, String, String, Option<i64>, String) = v
        .db()
        .unwrap()
        .query_row(
            "SELECT external_id, counterparty, purpose, category_id, note FROM transactions WHERE id = ?1",
            [mm],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    // under the bank's id, MoneyMoney's texts and category; the bank's note fills the gap
    assert_eq!(ext, "fints-1");
    assert_eq!(
        (name.as_str(), purpose.as_str()),
        ("Hannah Muller", "Fahrrad X3")
    );
    assert_eq!(cat, Some(mine));
    assert_eq!(note, "von der Bank");
}

#[test]
fn a_category_by_hand_beats_a_rule_and_notes_are_joined() {
    let (_d, v) = vault();
    let acc = account(&v);
    let by_hand = v
        .create_category("Fahrrad".into(), None, String::new(), String::new())
        .unwrap();
    let by_rule = v
        .create_category("Sonstiges".into(), None, String::new(), String::new())
        .unwrap();
    let bank = row(
        &v,
        acc,
        "fints-1",
        "2026-03-23",
        1200,
        "Hannah Müller",
        "Fahrrad X3 End-to-End-Ref.: NOTPROVIDED",
    );
    let mm = row(
        &v,
        acc,
        "mm-1",
        "2026-03-23",
        1200,
        "Hannah Muller",
        "Fahrrad X3",
    );
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET category_id = ?2, category_source = 'rule' WHERE id = ?1",
            params![bank, by_rule],
        )
        .unwrap();
    v.set_transaction_category(mm, Some(by_hand)).unwrap();
    v.update_transaction_note(bank, "Anzahlung".into()).unwrap();
    v.update_transaction_note(mm, "Kunde Müller".into())
        .unwrap();
    // the bank's texts are kept, but the category by hand wins
    v.merge_possible_duplicate(bank, mm, true).unwrap();
    let (name, cat, src, note): (String, Option<i64>, String, String) = v
        .db()
        .unwrap()
        .query_row(
            "SELECT counterparty, category_id, category_source, note FROM transactions WHERE id = ?1",
            [mm],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(name, "Hannah Müller");
    assert_eq!((cat, src.as_str()), (Some(by_hand), "manual"));
    assert_eq!(note, "Anzahlung · Kunde Müller");
}

/// A linked receipt (#590) on the bank row is no reason to leave the pair
/// out: it goes along to the row that stays.
#[test]
fn a_linked_receipt_of_the_bank_row_moves_to_the_kept_row() {
    let (_d, v) = vault();
    let acc = account(&v);
    let bank = row(
        &v,
        acc,
        "fints-1",
        "2026-01-12",
        -200,
        "UBER *TRIP",
        "UBER *TRIP 00:30:00",
    );
    let mm = row(
        &v,
        acc,
        "mm-1",
        "2026-01-11",
        -200,
        "UBER TRIP",
        "UBER TRIP 00:30:00 EREF: X",
    );
    v.attach_document_link(bank, "https://archiv.example/1".into(), "Quittung".into())
        .unwrap();
    assert_eq!(v.possible_duplicates().unwrap().len(), 1);
    v.merge_possible_duplicate(bank, mm, false).unwrap();
    let urls: Vec<String> = v
        .list_documents_for_booking(mm)
        .unwrap()
        .into_iter()
        .map(|d| d.link_url)
        .collect();
    assert_eq!(urls, vec!["https://archiv.example/1".to_string()]);
    let left: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM document_links WHERE booking_id = ?1",
            [bank],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn merging_one_pair_resolves_the_competing_ones() {
    // two Uber rides of 2 € on neighbouring days: four candidate pairs
    let (_d, v) = vault();
    let acc = account(&v);
    let b1 = row(&v, acc, "fints-1", "2026-01-12", -200, "UBER", "00:30:00");
    let b2 = row(&v, acc, "fints-2", "2026-01-13", -200, "UBER", "18:31:00");
    let m1 = row(&v, acc, "mm-1", "2026-01-12", -200, "UBER", "00:30:00");
    let m2 = row(&v, acc, "mm-2", "2026-01-13", -200, "UBER", "18:31:00");
    assert_eq!(v.possible_duplicates().unwrap().len(), 4);
    v.merge_possible_duplicate(b1, m1, true).unwrap();
    let left = v.possible_duplicates().unwrap();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(
        (left[0].bank.booking_id, left[0].imported.booking_id),
        (b2, m2)
    );
}

#[test]
fn a_row_already_taken_over_by_the_bank_is_no_candidate() {
    let (_d, v) = vault();
    let acc = account(&v);
    // imported, then adopted by a fetch: bank id, but still the import key
    let adopted = row(&v, acc, "mm-1", "2026-02-02", -1500, "Miete", "Februar");
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET external_id = 'fints-9' WHERE id = ?1",
            [adopted],
        )
        .unwrap();
    row(
        &v,
        acc,
        "mm-2",
        "2026-02-03",
        -1500,
        "Miete",
        "Februar Nachzahlung",
    );
    assert!(v.possible_duplicates().unwrap().is_empty());
}

#[test]
fn tags_of_the_bank_row_carry_over() {
    let (_d, v) = vault();
    let acc = account(&v);
    let bank = row(
        &v,
        acc,
        "fints-1",
        "2026-01-22",
        -200,
        "UBER *TRIP, AMSTERDAM NL",
        "UBER *TRIP 18:31:00",
    );
    let mm = row(
        &v,
        acc,
        "mm-1",
        "2026-01-22",
        -200,
        "Uber Trip,/Amsterdam//NL",
        "UBER TRIP 18:31:00 EREF: X",
    );
    let tag = v.create_tag("doppel".into(), String::new()).unwrap().id;
    v.set_booking_tags(bank, vec![tag]).unwrap();
    // a tagged bank row is offered too, with its tags
    let pairs = v.possible_duplicates().unwrap();
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0].bank.tags, vec!["doppel".to_string()]);
    assert!(pairs[0].imported.tags.is_empty());
    v.merge_possible_duplicate(bank, mm, false).unwrap();
    let tags: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM transaction_tags WHERE transaction_id = ?1 AND tag_id = ?2",
            params![mm, tag],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tags, 1);
}

#[test]
fn dismissed_pairs_stay_hidden_and_bank_rows_with_extras_are_left_out() {
    let (_d, v) = vault();
    let acc = account(&v);
    let bank = row(
        &v,
        acc,
        "fints-1",
        "2026-03-23",
        1200,
        "Hannah Müller",
        "Fahrrad",
    );
    let mm = row(
        &v,
        acc,
        "mm-1",
        "2026-03-23",
        1200,
        "Hannah Muller",
        "Fahrrad",
    );
    v.dismiss_possible_duplicate(bank, mm).unwrap();
    assert!(v.possible_duplicates().unwrap().is_empty());
    // a bank row with a split would lose it on merge: not offered
    let b2 = row(&v, acc, "fints-2", "2026-04-01", 500, "A", "");
    row(&v, acc, "mm-2", "2026-04-01", 500, "A", "");
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transaction_splits(transaction_id, amount_cents, uuid, position) VALUES (?1, 500, 'part-1', 0)",
            [b2],
        )
        .unwrap();
    assert!(v.possible_duplicates().unwrap().is_empty());
}

#[test]
fn dismissing_is_per_account_and_old_keys_still_count() {
    let (_d, v) = vault();
    let a = account(&v);
    let b = account(&v);
    // the same pair of ids in two accounts
    let ba = row(&v, a, "fints-1", "2026-04-01", -500, "A", "");
    let ma = row(&v, a, "mm-1", "2026-04-01", -500, "A", "");
    row(&v, b, "fints-1", "2026-04-01", -500, "A", "");
    row(&v, b, "mm-1", "2026-04-01", -500, "A", "");
    v.dismiss_possible_duplicate(ba, ma).unwrap();
    let left = v.possible_duplicates().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].account_id, b);
    // a key stored by the first version (without the account) hides both
    let db = v.db().unwrap();
    Vault::set_setting_inner(&db, super::DISMISSED_KEY, "fints-1\tmm-1").unwrap();
    drop(db);
    assert!(v.possible_duplicates().unwrap().is_empty());
}

#[test]
fn texts_fill_gaps_from_the_other_entry_and_the_salary_override_stays() {
    let (_d, v) = vault();
    let acc = account(&v);
    // the bank sends no counterparty, MoneyMoney has one
    let bank = row(
        &v,
        acc,
        "fints-1",
        "2026-09-30",
        4567,
        "",
        "Abschluss Zinsen",
    );
    let mm = row(
        &v,
        acc,
        "mm-1",
        "2026-09-30",
        4567,
        "Abschluss Zinsen Kto",
        "",
    );
    v.set_booking_salary_flag(bank, Some(false)).unwrap();
    v.merge_possible_duplicate(bank, mm, true).unwrap();
    let (name, purpose, salary): (String, String, Option<i64>) = v
        .db()
        .unwrap()
        .query_row(
            "SELECT counterparty, purpose, salary_flag FROM transactions WHERE id = ?1",
            [mm],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        name, "Abschluss Zinsen Kto",
        "empty bank name must not erase MoneyMoney's"
    );
    assert_eq!(
        purpose, "Abschluss Zinsen",
        "empty imported purpose gets the bank's"
    );
    assert_eq!(salary, Some(0));
}

#[test]
fn every_merged_field_gets_the_merge_stamp() {
    let edited = 2_000_000_000;
    let (_d, v) = vault();
    let acc = account(&v);
    let bank = row(&v, acc, "fints-1", "2026-04-01", -500, "A", "x");
    let mm = row(&v, acc, "mm-1", "2026-04-01", -500, "A", "x");
    v.db()
        .unwrap()
        .execute(
            // set and cleared again by the user: no value, but a time
            "UPDATE transactions SET category_ms = ?2, note_ms = ?2, checked_ms = ?2, tags_ms = ?2, text_ms = ?2
              WHERE id = ?1",
            [mm, edited],
        )
        .unwrap();
    v.merge_possible_duplicate(bank, mm, false).unwrap();
    let stamps: Vec<i64> = v
        .db()
        .unwrap()
        .query_row(
            "SELECT category_ms, note_ms, checked_ms, tags_ms, text_ms FROM transactions WHERE id = ?1",
            [mm],
            |r| Ok(vec![r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?]),
        )
        .unwrap();
    assert!(stamps.iter().all(|&s| s > edited), "{stamps:?}");
}

#[test]
fn pairs_carry_the_account_currency() {
    let (_d, v) = vault();
    let acc = account(&v);
    v.db()
        .unwrap()
        .execute("UPDATE accounts SET currency = 'CHF' WHERE id = ?1", [acc])
        .unwrap();
    row(&v, acc, "fints-1", "2026-04-01", -500, "A", "");
    row(&v, acc, "mm-1", "2026-04-01", -500, "A", "");
    assert_eq!(v.possible_duplicates().unwrap()[0].currency, "CHF");
}

#[test]
fn an_untagged_import_gets_the_rule_tags_after_the_merge() {
    let (_d, v) = vault();
    let acc = account(&v);
    let tag = v.create_tag("Fahrt".into(), String::new()).unwrap().id;
    {
        let db = v.db().unwrap();
        let uuids = crate::tags::rule_tag_uuids(&db, &[tag]).unwrap();
        db.execute(
            "INSERT INTO rules(name, pattern, tag_uuids) VALUES ('Uber', 'UBER', ?1)",
            [uuids],
        )
        .unwrap();
    }
    // both rows untouched (tags_ms = 0), as a fetch and the MoneyMoney import store them
    let bank = row(
        &v,
        acc,
        "fints-1",
        "2026-03-02",
        -1500,
        "UBER *TRIP",
        "UBER *TRIP 07:10:00",
    );
    let mm = row(
        &v,
        acc,
        "mm-1",
        "2026-03-01",
        -1500,
        "Uber Trip",
        "UBER TRIP EREF: X",
    );
    v.merge_possible_duplicate(bank, mm, false).unwrap();
    let db = v.db().unwrap();
    let tagged: i64 = db
        .query_row(
            "SELECT count(*) FROM transaction_tags WHERE transaction_id = ?1 AND tag_id = ?2",
            params![mm, tag],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tagged, 1, "the rule tag is set on the merged booking");
    let tags_ms: i64 = db
        .query_row(
            "SELECT tags_ms FROM transactions WHERE id = ?1",
            [mm],
            |r| r.get(0),
        )
        .unwrap();
    assert!(tags_ms > 0, "the tags carry a stamp after the merge");
}

#[test]
fn tags_edited_by_hand_stay_closed_to_rule_tags_after_the_merge() {
    let (_d, v) = vault();
    let acc = account(&v);
    let tag = v.create_tag("Fahrt".into(), String::new()).unwrap().id;
    {
        let db = v.db().unwrap();
        let uuids = crate::tags::rule_tag_uuids(&db, &[tag]).unwrap();
        db.execute(
            "INSERT INTO rules(name, pattern, tag_uuids) VALUES ('Uber', 'UBER', ?1)",
            [uuids],
        )
        .unwrap();
    }
    let bank = row(
        &v,
        acc,
        "fints-1",
        "2026-03-02",
        -1500,
        "UBER *TRIP",
        "UBER *TRIP 07:10:00",
    );
    let mm = row(
        &v,
        acc,
        "mm-1",
        "2026-03-01",
        -1500,
        "Uber Trip",
        "UBER TRIP EREF: X",
    );
    // the rule tag was removed by hand from the imported row: no tags, but stamped
    v.db()
        .unwrap()
        .execute("UPDATE transactions SET tags_ms = 10 WHERE id = ?1", [mm])
        .unwrap();
    v.merge_possible_duplicate(bank, mm, false).unwrap();
    let tagged: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM transaction_tags WHERE transaction_id = ?1",
            [mm],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tagged, 0, "a tag removed by hand stays removed");
}

#[test]
fn a_rule_does_not_restore_a_tag_removed_on_a_folded_duplicate() {
    let (_d, v) = vault();
    let acc = account(&v);
    let bank = row(&v, acc, "fints-1", "2026-01-12", -200, "UBER", "");
    let mm = row(&v, acc, "mm-1", "2026-01-12", -200, "UBER", "");
    let tag = v.create_tag("Fahrt".into(), String::new()).unwrap().id;
    {
        let db = v.db().unwrap();
        let uuids = crate::tags::rule_tag_uuids(&db, &[tag]).unwrap();
        db.execute(
            "INSERT INTO rules(name, pattern, tag_uuids) VALUES ('Uber', 'UBER', ?1)",
            [uuids],
        )
        .unwrap();
        // The bank row shows an empty union after a manual removal and split undo.
        db.execute(
            "INSERT INTO hidden_part_tags VALUES (?1, 'old', 100, '[]')",
            [bank],
        )
        .unwrap();
    }
    v.merge_possible_duplicate(bank, mm, true).unwrap();
    let n: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM transaction_tags WHERE transaction_id = ?1",
            [mm],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 0);
}

#[test]
fn a_folded_split_stamp_alone_does_not_block_rule_tags() {
    let (_d, v) = vault();
    let acc = account(&v);
    let bank = row(&v, acc, "fints-1", "2026-01-12", -200, "UBER", "");
    let mm = row(&v, acc, "mm-1", "2026-01-12", -200, "UBER", "");
    let tag = v.create_tag("Fahrt".into(), String::new()).unwrap().id;
    {
        let db = v.db().unwrap();
        let uuids = crate::tags::rule_tag_uuids(&db, &[tag]).unwrap();
        db.execute(
            "INSERT INTO rules(name, pattern, tag_uuids) VALUES ('Uber', 'UBER', ?1)",
            [uuids],
        )
        .unwrap();
        // Only the split has a stamp. Both the duplicate check and the rule
        // applied to the surviving row must still treat its tags as untouched.
        db.execute(
            "INSERT INTO hidden_part_tags VALUES (?1, 'old', 0, '[]'), (?1, '@folded-split', 200, '[]'),
                (?1, '@folded-base', 50, '[]'), (?1, '@folded-part:old', 100, '[]')",
            [mm],
        ).unwrap();
    }
    v.merge_possible_duplicate(bank, mm, true).unwrap();
    let n: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM transaction_tags WHERE transaction_id = ?1 AND tag_id = ?2",
            params![mm, tag],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
}

// ---- the same booking fetched twice under two bank ids (#2576) ----

#[test]
fn lists_the_same_booking_fetched_twice_under_two_ids() {
    let (_d, v) = vault();
    let acc = account(&v);
    // a card payment once over the REST API, once over FinTS: same text and reference
    let rest = row(
        &v,
        acc,
        "R-185274474303",
        "2026-10-22",
        -3224,
        "EDEKA",
        "EREF: 185274474303",
    );
    let fints = row(
        &v,
        acc,
        "fints-77",
        "2026-10-22",
        -3224,
        "EDEKA",
        "EREF: 185274474303",
    );
    // not twins: other purpose, other day, empty purpose, a reservation
    row(
        &v,
        acc,
        "fints-78",
        "2026-10-22",
        -3224,
        "EDEKA",
        "EREF: 185274474304",
    );
    row(
        &v,
        acc,
        "fints-79",
        "2026-10-23",
        -3224,
        "EDEKA",
        "EREF: 185274474303",
    );
    row(&v, acc, "fints-80", "2026-10-15", -415, "Bäckerei", "");
    row(&v, acc, "fints-81", "2026-10-15", -415, "Bäckerei", "");
    row(
        &v,
        acc,
        "pending-hold-x",
        "2026-10-22",
        -3224,
        "EDEKA",
        "EREF: 185274474303",
    );
    let pairs = v.possible_duplicates().unwrap();
    assert_eq!(pairs.len(), 1, "{pairs:?}");
    let p = &pairs[0];
    assert_eq!(p.kind, super::DuplicateKind::Bank);
    // the older row is the one removed, the newer lives on
    assert_eq!(p.bank.booking_id, rest);
    assert_eq!(p.imported.booking_id, fints);
}

#[test]
fn imported_pairs_are_marked_as_moneymoney() {
    let (_d, v) = vault();
    let acc = account(&v);
    row(&v, acc, "fints-1", "2026-05-29", -990, "Kontoführung", "x");
    row(&v, acc, "mm-1", "2026-05-29", -990, "Kontoführung", "x");
    let pairs = v.possible_duplicates().unwrap();
    assert_eq!(
        pairs.len(),
        1,
        "two rows of another source are no bank twins"
    );
    assert_eq!(pairs[0].kind, super::DuplicateKind::MoneyMoney);
}

#[test]
fn merging_bank_twins_keeps_one_booking_and_both_ids() {
    let (_d, v) = vault();
    let acc = account(&v);
    let old = row(
        &v,
        acc,
        "R-1",
        "2026-10-15",
        -675,
        "EDEKA",
        "EREF: 183254169403",
    );
    let new = row(
        &v,
        acc,
        "fints-1",
        "2026-10-15",
        -675,
        "EDEKA",
        "EREF: 183254169403",
    );
    v.update_transaction_note(old, "Wocheneinkauf".into())
        .unwrap();
    let tag = v.create_tag("Haushalt".into(), String::new()).unwrap().id;
    v.set_booking_tags(new, vec![tag]).unwrap();
    v.merge_possible_duplicate(old, new, true).unwrap();
    assert_eq!(live(&v, acc), vec![("R-1".into(), "Wocheneinkauf".into())]);
    let db = v.db().unwrap();
    // the removed row keeps the second id: a fetch under either id finds the booking
    let (tomb, deleted): (String, Option<i64>) = db
        .query_row(
            "SELECT external_id, deleted_ms FROM transactions WHERE id = ?1",
            [old],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(tomb, "fints-1");
    assert!(deleted.is_some());
    let tagged: i64 = db
        .query_row(
            "SELECT count(*) FROM transaction_tags WHERE transaction_id = ?1 AND tag_id = ?2",
            params![new, tag],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tagged, 1);
    drop(db);
    assert!(v.possible_duplicates().unwrap().is_empty());
}

#[test]
fn a_bank_twin_with_a_split_is_the_one_that_stays() {
    let (_d, v) = vault();
    let acc = account(&v);
    let split = row(
        &v,
        acc,
        "R-1",
        "2026-10-15",
        -2389,
        "EDEKA",
        "EREF: 183311191403",
    );
    let plain = row(
        &v,
        acc,
        "fints-1",
        "2026-10-15",
        -2389,
        "EDEKA",
        "EREF: 183311191403",
    );
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transaction_splits(transaction_id, amount_cents, uuid, position) VALUES (?1, -2389, 'part-1', 0)",
            [split],
        )
        .unwrap();
    let pairs = v.possible_duplicates().unwrap();
    assert_eq!(pairs.len(), 1, "{pairs:?}");
    assert_eq!(
        pairs[0].bank.booking_id, plain,
        "the row without the split is removed"
    );
    assert_eq!(pairs[0].imported.booking_id, split);
    // both with a split: nothing is offered, a merge would lose one
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transaction_splits(transaction_id, amount_cents, uuid, position) VALUES (?1, -2389, 'part-2', 0)",
            [plain],
        )
        .unwrap();
    assert!(v.possible_duplicates().unwrap().is_empty());
}

#[test]
fn dismissed_bank_twins_stay_hidden() {
    let (_d, v) = vault();
    let acc = account(&v);
    let a = row(
        &v,
        acc,
        "R-1",
        "2026-10-15",
        -415,
        "Kalchreuther",
        "EREF: 183235739603",
    );
    let b = row(
        &v,
        acc,
        "fints-1",
        "2026-10-15",
        -415,
        "Kalchreuther",
        "EREF: 183235739603",
    );
    v.dismiss_possible_duplicate(a, b).unwrap();
    assert!(v.possible_duplicates().unwrap().is_empty());
}

fn add_split(v: &Vault, booking: i64, uuid: &str) {
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transaction_splits(transaction_id, amount_cents, uuid, position) VALUES (?1, -100, ?2, 0)",
            params![booking, uuid],
        )
        .unwrap();
}

/// External id of the live row and of the tombstone after merging the offered
/// bank twins, on a device where `split_on_rest` decides the pair's orientation.
fn merge_twins_on_device(split_on_rest: bool) -> (String, String) {
    let (_d, v) = vault();
    let acc = account(&v);
    let rest = row(&v, acc, "R-1", "2026-10-15", -100, "EDEKA", "EREF: 1");
    row(&v, acc, "fints-1", "2026-10-15", -100, "EDEKA", "EREF: 1");
    if split_on_rest {
        add_split(&v, rest, "part-r");
    }
    let p = v.possible_duplicates().unwrap().remove(0);
    v.merge_possible_duplicate(p.bank.booking_id, p.imported.booking_id, true)
        .unwrap();
    let db = v.db().unwrap();
    let ext = |deleted: bool| -> String {
        db.query_row(
            &format!(
                "SELECT external_id FROM transactions WHERE account_id = ?1 AND deleted_ms IS {}NULL",
                if deleted { "NOT " } else { "" }
            ),
            [acc],
            |r| r.get(0),
        )
        .unwrap()
    };
    (ext(false), ext(true))
}

#[test]
fn bank_twins_keep_the_same_id_on_every_device() {
    // one device has a split on one row (that row must stay), the other has none:
    // both keep the booking under the same id, or a sync would delete it twice
    let plain = merge_twins_on_device(false);
    let with_split = merge_twins_on_device(true);
    assert_eq!(plain, ("R-1".to_string(), "fints-1".to_string()));
    assert_eq!(with_split, plain);
}

#[test]
fn dismissed_bank_twins_stay_hidden_when_their_orientation_changes() {
    let (_d, v) = vault();
    let acc = account(&v);
    let a = row(
        &v,
        acc,
        "R-1",
        "2026-10-15",
        -415,
        "Kalchreuther",
        "EREF: 1",
    );
    let b = row(
        &v,
        acc,
        "fints-1",
        "2026-10-15",
        -415,
        "Kalchreuther",
        "EREF: 1",
    );
    v.dismiss_possible_duplicate(a, b).unwrap();
    // a split on the older row turns the pair around: it is still dismissed
    add_split(&v, a, "part-a");
    assert!(v.possible_duplicates().unwrap().is_empty());
}

#[test]
fn reservations_are_no_bank_twins() {
    let (_d, v) = vault();
    let acc = account(&v);
    row(
        &v,
        acc,
        "advanzia-hold-1",
        "2026-10-15",
        -500,
        "Shop",
        "EREF: 9",
    );
    row(
        &v,
        acc,
        "advanzia-hold-2",
        "2026-10-15",
        -500,
        "Shop",
        "EREF: 9",
    );
    row(&v, acc, "fints-9", "2026-10-15", -500, "Shop", "EREF: 9");
    assert!(v.possible_duplicates().unwrap().is_empty());
}

/// Merging stamps what it decided. What nobody ever set must not look as if the user had cleared
/// it, or the merged booking refuses the entries of a card hold.
#[test]
fn a_merged_booking_nobody_edited_still_takes_the_entries_of_its_hold() {
    let (_d, v) = vault();
    let acc = account(&v);
    let bank = row(&v, acc, "fints-1", "2026-01-12", -200, "UBER", "");
    let mm = row(&v, acc, "mm-1", "2026-01-12", -200, "UBER", "");
    let hold = row(&v, acc, "pending-hold-1", "2026-01-12", -200, "UBER", "");
    let category = v
        .create_category("Fahrten".into(), None, String::new(), String::new())
        .unwrap();
    v.set_transaction_category(hold, Some(category)).unwrap();
    v.update_transaction_note(hold, "Notiz".into()).unwrap();
    v.set_transaction_checked(hold, true).unwrap();
    v.merge_possible_duplicate(bank, mm, true).unwrap();
    let db = v.db().unwrap();
    crate::importers::portal_import::hand_over(&db, hold, mm).unwrap();
    let taken: (Option<i64>, String, bool) = db
        .query_row(
            "SELECT category_id, note, checked FROM transactions WHERE id = ?1",
            [mm],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(taken, (Some(category), "Notiz".into(), true));
}

/// #3974: the tags of the merged booking are newer than those either row only remembers, also
/// when a device whose clock is ahead set them.
#[test]
fn merged_tags_are_newer_than_the_hidden_ones_of_both_rows() {
    let ahead = 1i64 << 50;
    // `tagged`: false = nobody has touched the tags of either row, they stay open to the rules
    for (hidden_on_bank, tagged) in [(true, true), (false, true), (true, false), (false, false)] {
        let (_d, v) = vault();
        let acc = account(&v);
        let bank = row(&v, acc, "fints-1", "2026-01-12", -200, "UBER", "");
        let mm = row(&v, acc, "mm-1", "2026-01-12", -200, "UBER", "");
        if tagged {
            let tag = v.create_tag("Fahrt".into(), String::new()).unwrap().id;
            v.set_booking_tags(bank, vec![tag]).unwrap();
        }
        let hidden_on = if hidden_on_bank { bank } else { mm };
        v.db()
            .unwrap()
            .execute(
                "INSERT INTO hidden_part_tags VALUES (?1, 'old', ?2, '[]')",
                [hidden_on, ahead],
            )
            .unwrap();
        v.merge_possible_duplicate(bank, mm, true).unwrap();
        let stamp: i64 = v
            .db()
            .unwrap()
            .query_row(
                "SELECT tags_ms FROM transactions WHERE id = ?1",
                [mm],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            stamp,
            ahead + 1,
            "on the bank row: {hidden_on_bank}, {tagged}"
        );
    }
}
