//! Equal payments on consecutive days that the bank posts three days later, against imported
//! rows of the same payments (#2884). Invented data only.
use std::sync::Arc;

use super::super::persist::store_fetch;
use crate::connectors::*;
use crate::models::{AccountKind, ConnectorKind};
use crate::vault::Vault;

fn setup() -> (Arc<Vault>, i64, crate::test_support::TempDir) {
    let dir = crate::test_support::TempDir::new("girocrab-import-twins");
    let path = dir.join("v.db").to_string_lossy().to_string();
    let v = Vault::open(path, vec![6u8; 32]).unwrap();
    let conn = v
        .add_bank_connection(ConnectorKind::EnableBanking, String::new(), "login".into())
        .unwrap();
    (v, conn, dir)
}

fn day(d: u32) -> String {
    format!("2026-05-{d:02}")
}

/// The payment of day `paid`, posted three days later.
fn payment(paid: u32) -> RemoteTransaction {
    RemoteTransaction {
        account_ref: "karte".into(),
        external_id: format!("bank-{paid}"),
        booking_date: day(paid + 3),
        value_date: day(paid),
        amount_cents: -350,
        currency: "EUR".into(),
        counterparty: "Beispielladen".into(),
        ..Default::default()
    }
}

fn fetch(v: &Vault, conn: i64, transactions: Vec<RemoteTransaction>) {
    let data = FetchResult {
        accounts: vec![RemoteAccount {
            external_ref: "karte".into(),
            name: "Karte".into(),
            owner: String::new(),
            iban: String::new(),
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

/// Imported rows of the payments of `days`, dated by the payment day and noted with it.
fn import(v: &Vault, days: std::ops::RangeInclusive<u32>, with_value_date: bool) {
    for paid in days {
        let value = if with_value_date {
            day(paid + 3)
        } else {
            String::new()
        };
        v.db()
            .unwrap()
            .execute(
                "INSERT INTO transactions(account_id, external_id, import_fp, booking_date,
                        value_date, amount_cents, currency, counterparty, note, checked)
                 VALUES ((SELECT min(id) FROM accounts), ?1, ?1, ?2, ?3, -350, 'EUR',
                         'Beispielladen', ?4, 1)",
                rusqlite::params![format!("mm-{paid}"), day(paid), value, paid.to_string()],
            )
            .unwrap();
    }
}

/// (bank id, note) of the live bookings.
fn rows(v: &Vault) -> Vec<(String, String)> {
    let db = v.db().unwrap();
    let mut q = db
        .prepare(
            "SELECT external_id, note FROM transactions WHERE deleted_ms IS NULL
              ORDER BY length(external_id), external_id",
        )
        .unwrap();
    q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Every payment of `days` once, with the note of its own row where the import (9–13) has one.
fn own_rows(days: std::ops::RangeInclusive<u32>) -> Vec<(String, String)> {
    days.map(|d| {
        let note = if (9..=13).contains(&d) {
            d.to_string()
        } else {
            String::new()
        };
        (format!("bank-{d}"), note)
    })
    .collect()
}

#[test]
fn every_payment_takes_its_own_imported_row() {
    // the fetch may reach further than the import; without the second date in the import
    // only later payments can be told apart
    for (days, with_value_date) in [
        (9..=13, false),
        (9..=16, false),
        (9..=13, true),
        (5..=16, true),
    ] {
        for newest_first in [false, true] {
            let (v, conn, _dir) = setup();
            fetch(&v, conn, vec![]);
            import(&v, 9..=13, with_value_date);
            let mut payments: Vec<_> = days.clone().map(payment).collect();
            if newest_first {
                payments.reverse();
            }
            for _ in 0..2 {
                fetch(&v, conn, payments.clone());
                assert_eq!(
                    rows(&v),
                    own_rows(days.clone()),
                    "{days:?}, value date {with_value_date}, newest first {newest_first}"
                );
            }
        }
    }
}

#[test]
fn payments_stored_before_the_import_are_merged_into_their_own_rows() {
    let (v, conn, _dir) = setup();
    let payments: Vec<_> = (9..=13).map(payment).collect();
    fetch(&v, conn, payments.clone());
    import(&v, 9..=13, true);
    fetch(&v, conn, payments);
    assert_eq!(rows(&v), own_rows(9..=13));
}

#[test]
fn rows_of_one_day_that_differ_are_not_guessed() {
    let (v, conn, _dir) = setup();
    fetch(&v, conn, vec![]);
    import(&v, 9..=9, true);
    // a second purchase of that day and amount, with another note
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transactions(account_id, external_id, import_fp, booking_date, value_date,
                    amount_cents, currency, counterparty, note, checked)
             SELECT account_id, 'mm-9b', 'mm-9b', booking_date, value_date, amount_cents, currency,
                    counterparty, 'Kuchen', 1 FROM transactions",
            [],
        )
        .unwrap();
    let mut second = payment(9);
    second.external_id = "bank-9b".into();
    fetch(&v, conn, vec![payment(9), second]);
    let ids: Vec<String> = rows(&v).into_iter().map(|r| r.0).collect();
    assert_eq!(ids, ["mm-9", "mm-9b", "bank-9", "bank-9b"]);
}
