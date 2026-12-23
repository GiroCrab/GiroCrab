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
    fetch(&v, conn, vec![booking("ref-b", 32_500)]);
    fetch(&v, conn, vec![booking("ref-b", 32_500)]);
    assert_eq!(amounts(&v), [-32_500, 32_500]);
}
