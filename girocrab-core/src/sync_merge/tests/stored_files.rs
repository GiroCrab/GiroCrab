//! Stored documents (statements, post box files, receipts) travel between the devices of
//! a vault (#2124). Invented data only.
use std::sync::Arc;

use crate::test_support::TempDir;
use crate::vault::{MergeStats, Vault};

const KEY: [u8; 32] = [9u8; 32];

/// A vault with the account `A1` and the bookings `T1` to `T3`, as every device has them.
fn device(dir: &TempDir, file: &str) -> Arc<Vault> {
    let v = Vault::open(dir.join(file).to_string_lossy().into(), KEY.to_vec()).unwrap();
    v.db()
        .unwrap()
        .execute_batch(
            "INSERT INTO account_groups(name) VALUES ('G');
             INSERT INTO accounts(group_id, external_ref, name)
                 VALUES ((SELECT id FROM account_groups WHERE name = 'G'), 'A1', 'Konto');
             INSERT INTO transactions(account_id, external_id, booking_date, amount_cents)
                 SELECT a.id, b.column1, '2026-01-02', -500 FROM accounts a,
                        (VALUES ('T1'), ('T2'), ('T3')) b WHERE a.external_ref = 'A1';",
        )
        .unwrap();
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
