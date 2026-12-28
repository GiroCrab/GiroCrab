//! Stored documents (statements, post box files, receipts) travel between the devices of
//! a vault (#2124). Invented data only.
use std::sync::Arc;

use rusqlite::params;

use crate::test_support::TempDir;
use crate::vault::{MergeStats, Vault};

const KEY: [u8; 32] = [9u8; 32];

const SETUP: &str = "INSERT INTO account_groups(name) VALUES ('G');
     INSERT INTO accounts(group_id, external_ref, name)
         VALUES ((SELECT id FROM account_groups WHERE name = 'G'), 'A1', 'Konto');
     INSERT INTO transactions(account_id, external_id, booking_date, amount_cents)
         SELECT a.id, b.column1, '2026-01-02', -500 FROM accounts a,
                (VALUES ('T1'), ('T2'), ('T3')) b WHERE a.external_ref = 'A1';";

/// A vault with the account `A1` and the bookings `T1` to `T3`, as every device has them.
fn device(dir: &TempDir, file: &str) -> Arc<Vault> {
    let v = Vault::open(dir.join(file).to_string_lossy().into(), KEY.to_vec()).unwrap();
    v.db().unwrap().execute_batch(SETUP).unwrap();
    v
}

/// The same, after an account `A0` and two bookings only this device has: every id of
/// `A1`, `T1` to `T3` differs from the one on a `device`.
fn device_with_other_ids(dir: &TempDir, file: &str) -> Arc<Vault> {
    let v = Vault::open(dir.join(file).to_string_lossy().into(), KEY.to_vec()).unwrap();
    let db = v.db().unwrap();
    db.execute_batch(
        "INSERT INTO account_groups(name) VALUES ('G');
         INSERT INTO accounts(group_id, external_ref, name)
             VALUES ((SELECT id FROM account_groups WHERE name = 'G'), 'A0', 'Anderes');
         INSERT INTO transactions(account_id, external_id, booking_date, amount_cents)
             SELECT a.id, b.column1, '2026-01-01', -100 FROM accounts a,
                    (VALUES ('X1'), ('X2')) b WHERE a.external_ref = 'A0';",
    )
    .unwrap();
    // the group exists already: the setup must not add it a second time
    db.execute_batch(&SETUP.replace("INSERT INTO account_groups(name) VALUES ('G');", ""))
        .unwrap();
    drop(db);
    v
}

fn pair() -> (Arc<Vault>, Arc<Vault>, TempDir) {
    let dir = TempDir::new("girocrab-document-merge");
    (device(&dir, "a.db"), device(&dir, "b.db"), dir)
}

fn number(v: &Vault, sql: &str) -> i64 {
    v.db().unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn exec(v: &Vault, sql: &str) {
    v.db().unwrap().execute_batch(sql).unwrap();
}

fn booking(v: &Vault, ext: &str) -> i64 {
    number(
        v,
        &format!("SELECT id FROM transactions WHERE external_id = '{ext}'"),
    )
}

fn add(v: &Vault, ext: Option<&str>, bytes: &str, source: &str) -> i64 {
    let booking = ext.map(|e| booking(v, e));
    let account = number(v, "SELECT id FROM accounts WHERE external_ref = 'A1'");
    let db = v.db().unwrap();
    crate::documents::insert_doc(
        &db,
        booking,
        Some(account),
        bytes,
        "beleg",
        "application/pdf",
        "b.pdf",
        bytes.as_bytes(),
        source,
        "",
    )
    .unwrap()
    .unwrap()
}

fn merge(into: &Vault, from: &Vault) -> MergeStats {
    into.merge_other_vault(from.file_path(), KEY.to_vec())
        .unwrap()
}

/// What the user sees of each document: file, booking, account, read; sorted.
fn documents(v: &Vault) -> Vec<(String, String, String, bool)> {
    let db = v.db().unwrap();
    let mut st = db
        .prepare(
            "SELECT CAST(d.pdf_bytes AS TEXT), IFNULL(t.external_id, '-'),
                    IFNULL(a.external_ref, '-'), d.seen_at IS NOT NULL
               FROM booking_documents d
               LEFT JOIN transactions t ON t.id = d.booking_id
               LEFT JOIN accounts a ON a.id = d.account_id
              ORDER BY 1, 2",
        )
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
}

/// Each document as `file/booking`, sorted.
fn files(v: &Vault) -> Vec<String> {
    let db = v.db().unwrap();
    let sql = "SELECT CAST(d.pdf_bytes AS TEXT) || '/' || IFNULL(t.external_id, '-')
                 FROM booking_documents d LEFT JOIN transactions t ON t.id = d.booking_id
                ORDER BY 1";
    let mut st = db.prepare(sql).unwrap();
    let rows = st.query_map([], |r| r.get(0)).unwrap();
    rows.map(|r| r.unwrap()).collect()
}

/// A document both vaults hold under one identity, as two copies of a vault do.
fn on_both(a: &Vault, b: &Vault, ext: &str, bytes: &str, source: &str) -> i64 {
    let ids = [a, b].map(|v| {
        let id = add(v, Some(ext), bytes, source);
        let sql = format!("UPDATE booking_documents SET uuid = '{ext}' WHERE id = {id}");
        exec(v, &sql);
        id
    });
    ids[0]
}

fn uuids(v: &Vault) -> Vec<String> {
    let db = v.db().unwrap();
    let mut st = db
        .prepare("SELECT uuid FROM booking_documents ORDER BY 1")
        .unwrap();
    st.query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
}

#[test]
fn a_deletion_travels_and_stays() {
    let (a, b, _dir) = pair();
    let id = on_both(&a, &b, "T1", "statement", "bank:1");
    let own = on_both(&a, &b, "T2", "receipt", "");
    on_both(&a, &b, "T3", "receipt", "");
    a.delete_document(id).unwrap();
    a.delete_document(own).unwrap();
    merge(&b, &a);
    // the same file on another booking is another document
    assert_eq!(files(&b), ["receipt/T3"]);
    merge(&a, &b);
    assert_eq!(files(&a), ["receipt/T3"]);
}

#[test]
fn a_merge_keeps_the_time_of_a_deletion() {
    let (a, b, _dir) = pair();
    let id = on_both(&a, &b, "T1", "statement", "bank:1");
    a.delete_document(id).unwrap();
    exec(
        &a,
        "UPDATE document_tombstones SET deleted_ms = 1700000000000",
    );
    // fetched again after the deletion, before the other device has merged it
    add(&a, Some("T1"), "statement", "bank:1");
    exec(&a, "UPDATE booking_documents SET created_at = 1750000000");
    merge(&b, &a);
    merge(&a, &b);
    assert_eq!(files(&a), ["statement/T1"]);
}

#[test]
fn a_deletion_reaches_a_copy_the_other_device_fetched_itself_but_not_a_new_one() {
    let (a, b, _dir) = pair();
    let id = add(&a, Some("T1"), "statement", "bank:1");
    add(&b, Some("T1"), "statement", "bank:1");
    exec(&b, "UPDATE booking_documents SET created_at = 1700000000");
    a.delete_document(id).unwrap();
    merge(&b, &a);
    assert!(files(&b).is_empty());
    // fetched again after the deletion
    exec(
        &a,
        "UPDATE document_tombstones SET deleted_ms = 1700000000000",
    );
    add(&b, Some("T1"), "statement", "bank:1");
    merge(&a, &b);
    merge(&b, &a);
    assert_eq!(files(&b), ["statement/T1"]);
}

#[test]
fn a_document_comes_over_with_booking_account_and_file() {
    let (a, b, _dir) = pair();
    add(&a, Some("T1"), "statement", "bank:1");
    add(&a, None, "letter", "");
    assert_eq!(merge(&b, &a).documents_updated, 2);
    assert_eq!(documents(&b), documents(&a));
    assert_eq!(uuids(&b), uuids(&a));
    // nothing left to do
    let again = merge(&b, &a);
    assert_eq!((again.documents_updated, again.changes), (0, 0));
}

#[test]
fn a_document_lands_on_its_own_booking_and_account_when_the_ids_differ() {
    // the ids of bookings and accounts are the ones of each device: only the identity
    // (account reference, booking id of the bank) says where a document belongs
    let dir = TempDir::new("girocrab-document-merge-ids");
    let a = device(&dir, "a.db");
    let b = device_with_other_ids(&dir, "b.db");
    assert_ne!(booking(&a, "T2"), booking(&b, "T2"));
    add(&a, Some("T2"), "statement", "bank:1");
    add(&b, Some("T3"), "letter", "");
    merge(&b, &a);
    merge(&a, &b);
    let expected = [
        (
            "letter".to_string(),
            "T3".to_string(),
            "A1".to_string(),
            false,
        ),
        (
            "statement".to_string(),
            "T2".to_string(),
            "A1".to_string(),
            false,
        ),
    ];
    assert_eq!(documents(&a), expected);
    assert_eq!(documents(&b), expected);
}

#[test]
fn a_deleted_receipt_without_source_does_not_remove_the_copy_the_other_device_attached_itself() {
    // the limit named in docs/SYNC_ABGLEICH.md: a deletion says "this uuid" and "this source",
    // not "this file on that booking" – two devices that attached the same file on their own
    // keep one copy each as long as nobody deleted both
    let (a, b, _dir) = pair();
    add(&a, Some("T2"), "receipt", "");
    let own = add(&b, Some("T2"), "receipt", "");
    b.delete_document(own).unwrap();
    merge(&b, &a);
    merge(&a, &b);
    assert_eq!(files(&a), ["receipt/T2"]);
    assert_eq!(files(&b), ["receipt/T2"]);
}

#[test]
fn copies_each_device_stored_itself_become_one() {
    let (a, b, _dir) = pair();
    for v in [&a, &b] {
        add(v, Some("T1"), "statement", "bank:1");
        // added by hand on both, no source
        add(v, Some("T2"), "receipt", "");
        add(v, Some("T3"), "receipt", "");
    }
    merge(&a, &b);
    merge(&b, &a);
    let expected = ["receipt/T2", "receipt/T3", "statement/T1"];
    assert_eq!(files(&a), expected);
    assert_eq!(files(&b), expected);
    assert_eq!(uuids(&a), uuids(&b));
}

#[test]
fn a_vault_from_before_the_schema_step_is_merged_too() {
    let (a, b, _dir) = pair();
    add(&a, Some("T1"), "statement", "bank:1");
    exec(
        &a,
        "UPDATE booking_documents SET uuid = NULL, content_sha256 = ''",
    );
    a.db()
        .unwrap()
        .execute("UPDATE booking_documents SET seen_at = ?1", params![1])
        .unwrap();
    exec(&a, "PRAGMA user_version = 69");
    merge(&b, &a);
    assert_eq!(files(&b), ["statement/T1"]);
}

#[test]
fn the_newest_assignment_of_the_user_wins_and_an_unlink_stays() {
    let (a, b, _dir) = pair();
    let id = add(&a, Some("T1"), "statement", "bank:1");
    merge(&b, &a);
    a.link_document(id, Some(booking(&a, "T2"))).unwrap();
    merge(&b, &a);
    assert_eq!(files(&b), ["statement/T2"]);
    a.link_document(id, None).unwrap();
    merge(&b, &a);
    assert_eq!(files(&b), ["statement/-"]);
    // as on the device it was unlinked on, matching must leave it alone
    assert_eq!(
        number(
            &b,
            "SELECT count(*) FROM settings WHERE key LIKE 'doc.unlinked.%'"
        ),
        1
    );
    // an older state of the other device does not bring the booking back
    merge(&a, &b);
    assert_eq!(files(&a), ["statement/-"]);
}

#[test]
fn an_automatic_assignment_fills_a_gap_but_replaces_nothing() {
    let (a, b, _dir) = pair();
    add(&a, Some("T1"), "statement", "bank:1");
    add(&a, None, "advice", "bank:2");
    add(&b, None, "statement", "bank:1");
    add(&b, Some("T2"), "advice", "bank:2");
    merge(&b, &a);
    assert_eq!(files(&b), ["advice/T2", "statement/T1"]);
}

/// Both devices fetched the same bank document and matched it to different bookings, none
/// of them by the user: whichever device merges, the result is the same.
#[test]
fn an_automatic_assignment_the_devices_made_differently_ends_the_same_on_both() {
    let result = |into_a: bool| {
        let (a, b, _dir) = pair();
        for (v, ext, uuid) in [(&a, "T1", "doc-a"), (&b, "T2", "doc-b")] {
            let id = add(v, Some(ext), "statement", "bank:1");
            exec(
                v,
                &format!("UPDATE booking_documents SET uuid = '{uuid}' WHERE id = {id}"),
            );
        }
        if into_a {
            merge(&a, &b);
            files(&a)
        } else {
            merge(&b, &a);
            files(&b)
        }
    };
    assert_eq!(result(true), result(false));
}

#[test]
fn read_status_follows_the_newest_change() {
    let (a, b, _dir) = pair();
    let id = add(&a, None, "statement", "bank:1");
    merge(&b, &a);
    a.mark_documents_seen(vec![id], false).unwrap();
    merge(&b, &a);
    assert!(!documents(&b)[0].3);
    let on_b = number(&b, "SELECT id FROM booking_documents");
    b.mark_documents_seen(vec![on_b], true).unwrap();
    merge(&a, &b);
    assert!(documents(&a)[0].3);
}

#[test]
fn moving_a_document_to_another_account_or_to_none_travels() {
    let (a, b, _dir) = pair();
    for v in [&a, &b] {
        exec(
            v,
            "INSERT INTO accounts(group_id, external_ref, name)
                 VALUES ((SELECT id FROM account_groups WHERE name = 'G'), 'A2', 'Zweites')",
        );
    }
    let id = add(&a, Some("T1"), "statement", "bank:1");
    merge(&b, &a);
    let second = number(&a, "SELECT id FROM accounts WHERE external_ref = 'A2'");
    a.set_document_account(id, Some(second)).unwrap();
    merge(&b, &a);
    assert_eq!(documents(&b), documents(&a));
    assert_eq!(documents(&b)[0].1, "-");
    assert_eq!(documents(&b)[0].2, "A2");
    a.set_document_account(id, None).unwrap();
    merge(&b, &a);
    assert_eq!(documents(&b)[0].2, "-");
}
