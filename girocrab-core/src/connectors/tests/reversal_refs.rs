//! Purchase and refund under one Enable Banking reference (#3705). Invented data only.
use std::sync::Arc;

use super::super::persist::store_fetch;
use crate::connectors::*;
use crate::models::{AccountKind, ConnectorKind};
use crate::vault::Vault;

fn setup() -> (Arc<Vault>, i64, crate::test_support::TempDir) {
    let dir = crate::test_support::TempDir::new("girocrab-reversal-refs");
    let path = dir.join("v.db").to_string_lossy().to_string();
    let v = Vault::open(path, vec![6u8; 32]).unwrap();
    let conn = v
        .add_bank_connection(ConnectorKind::EnableBanking, String::new(), "login".into())
        .unwrap();
    (v, conn, dir)
}

fn booking(reference: &str, cents: i64) -> RemoteTransaction {
    RemoteTransaction {
        account_ref: "giro".into(),
        external_id: reference.into(),
        booking_date: "2026-05-11".into(),
        value_date: "2026-05-11".into(),
        amount_cents: cents,
        currency: "EUR".into(),
        counterparty: "Beispielladen".into(),
        ..Default::default()
    }
}

fn fetch(v: &Vault, conn: i64, transactions: Vec<RemoteTransaction>) {
    let data = FetchResult {
        accounts: vec![RemoteAccount {
            external_ref: "giro".into(),
            name: "Girokonto".into(),
            owner: String::new(),
            iban: "DE00000000001000000001".into(),
            account_number: String::new(),
            currency: "EUR".into(),
            kind: AccountKind::Checking,
            balance_cents: 0,
            balance_date: "2026-05-20".into(),
        }],
        transactions,
        ..Default::default()
    };
    store_fetch(v, ConnectorKind::EnableBanking, conn, data).unwrap();
}

/// (amount, id, note) of every booking.
fn rows(v: &Vault) -> Vec<(i64, String, String)> {
    let db = v.db().unwrap();
    let mut stmt = db
        .prepare("SELECT amount_cents, external_id, note FROM transactions ORDER BY amount_cents, external_id")
        .unwrap();
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    rows.map(Result::unwrap).collect()
}

fn set_note(v: &Vault, cents: i64, note: &str) {
    let id: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT id FROM transactions WHERE amount_cents = ?1",
            [cents],
            |r| r.get(0),
        )
        .unwrap();
    v.update_transaction_note(id, note.into()).unwrap();
}

fn amounts(v: &Vault) -> Vec<i64> {
    let db = v.db().unwrap();
    let mut stmt = db
        .prepare("SELECT amount_cents FROM transactions ORDER BY amount_cents")
        .unwrap();
    let rows = stmt.query_map([], |r| r.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

#[test]
fn a_refund_and_its_purchase_stay_two_bookings_in_any_order() {
    let (v, conn, _dir) = setup();
    let pair = [booking("ref-a", 897), booking("ref-a", -897)];
    fetch(&v, conn, pair.to_vec());
    assert_eq!(amounts(&v), [-897, 897]);
    fetch(&v, conn, vec![pair[1].clone(), pair[0].clone()]);
    fetch(&v, conn, vec![pair[1].clone()]);
    fetch(&v, conn, vec![pair[0].clone()]);
    assert_eq!(amounts(&v), [-897, 897]);
}

#[test]
fn a_reversal_from_a_later_fetch_is_stored_beside_the_stored_booking() {
    let (v, conn, _dir) = setup();
    fetch(&v, conn, vec![booking("ref-b", -32_500)]);
    set_note(&v, -32_500, "Kauf");
    fetch(&v, conn, vec![booking("ref-b", 32_500)]);
    fetch(&v, conn, vec![booking("ref-b", 32_500)]);
    assert_eq!(amounts(&v), [-32_500, 32_500]);
    // the stored booking keeps its id and note
    assert_eq!(rows(&v)[0], (-32_500, "ref-b".into(), "Kauf".into()));
}

/// Two devices saw the two directions in opposite order before they synced.
#[test]
fn devices_that_first_saw_opposite_directions_converge_on_two_bookings() {
    for a_merges_first in [true, false] {
        let (a, conn_a, _da) = setup();
        let (b, conn_b, _db) = setup();
        fetch(&a, conn_a, vec![booking("ref-c", -500)]);
        fetch(&b, conn_b, vec![booking("ref-c", 500)]);
        set_note(&a, -500, "Kauf");
        set_note(&b, 500, "Erstattung");
        fetch(&a, conn_a, vec![booking("ref-c", 500)]);
        fetch(&b, conn_b, vec![booking("ref-c", -500)]);

        let (first, second) = if a_merges_first { (&a, &b) } else { (&b, &a) };
        for (into, from) in [(first, second), (second, first)] {
            into.merge_other_vault(from.file_path(), vec![6u8; 32])
                .unwrap();
        }

        for v in [&a, &b] {
            let got = rows(v);
            let notes: Vec<_> = got.iter().map(|r| (r.0, r.2.as_str())).collect();
            assert_eq!(notes, [(-500, "Kauf"), (500, "Erstattung")]);
        }
        assert_eq!(rows(&a), rows(&b));
        // a later fetch finds both again
        fetch(
            &a,
            conn_a,
            vec![booking("ref-c", 500), booking("ref-c", -500)],
        );
        assert_eq!(rows(&a), rows(&b));
    }
}

/// Example 2 of #3705, then a full resync over a history that lacked the debit.
#[test]
fn a_full_resync_recovers_the_missing_purchase_beside_another_one() {
    let (v, conn, _dir) = setup();
    fetch(
        &v,
        conn,
        vec![booking("ref-d", -32_500), booking("ref-e", 32_500)],
    );
    let full = vec![
        booking("ref-d", -32_500),
        booking("ref-e", 32_500),
        booking("ref-e", -32_500),
    ];
    fetch(&v, conn, full.clone());
    fetch(&v, conn, full);
    let ids: Vec<_> = rows(&v).into_iter().map(|r| (r.0, r.1)).collect();
    assert_eq!(
        ids,
        [
            (-32_500, "ref-d".to_string()),
            (-32_500, "ref-e\u{1f}out".to_string()),
            (32_500, "ref-e".to_string()),
        ]
    );
}

/// A bank reference that holds the separator must not become a generated id.
#[test]
fn a_reference_with_the_separator_never_equals_a_generated_id() {
    let (v, conn, _dir) = setup();
    let all = vec![
        booking("r", 100),
        booking("r", -100),
        booking("r\u{1f}out", -200),
    ];
    fetch(&v, conn, all.clone());
    fetch(&v, conn, all);
    assert_eq!(amounts(&v), [-200, -100, 100]);
    let ids: std::collections::HashSet<_> = rows(&v).into_iter().map(|r| r.1).collect();
    assert_eq!(ids.len(), 3);
}

/// A booking stored under a raw reference with the separator (before the escaping) is found again.
#[test]
fn a_stored_reference_with_the_separator_keeps_its_row() {
    let (v, conn, _dir) = setup();
    let raw = "r\u{1f}x";
    fetch(&v, conn, vec![booking(raw, -100)]);
    v.db()
        .unwrap()
        .execute("UPDATE transactions SET external_id = ?1", [raw])
        .unwrap();
    fetch(&v, conn, vec![booking(raw, -100)]);
    let got = rows(&v);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].1, raw);
}
