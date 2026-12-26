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
    fetch_as(v, conn, ConnectorKind::EnableBanking, "karte", transactions);
}

fn fetch_as(
    v: &Vault,
    conn: i64,
    kind: ConnectorKind,
    account_ref: &str,
    transactions: Vec<RemoteTransaction>,
) {
    let data = FetchResult {
        accounts: vec![RemoteAccount {
            external_ref: account_ref.into(),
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
    store_fetch(v, kind, conn, data).unwrap();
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

/// A stored row that only gets a new bank id takes part in the plan: it must not take an
/// imported row that is reserved for another booking (which was lost then).
#[test]
fn a_booking_that_changes_its_id_takes_no_reserved_row() {
    let content = |n: u8| format!("c{n:016x}");
    for reversed in [false, true] {
        let (v, conn, _dir) = setup();
        let mut old = payment(9);
        old.external_id = "h0000000000000001".into();
        fetch(&v, conn, vec![old]);
        import(&v, 9..=10, true);
        let mut payments: Vec<_> = [(1, 9), (2, 9), (3, 10)]
            .map(|(n, paid)| RemoteTransaction {
                external_id: content(n),
                ..payment(paid)
            })
            .into();
        if reversed {
            payments.reverse();
        }
        for _ in 0..2 {
            fetch(&v, conn, payments.clone());
            let rows = rows(&v);
            let ids: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
            assert_eq!(ids, [content(1), content(2), content(3)], "{reversed}");
            assert_eq!(rows[2].1, "10", "{reversed}");
            let notes = [rows[0].1.as_str(), rows[1].1.as_str()];
            assert!(notes.contains(&"9") && notes.contains(&""), "{notes:?}");
        }
    }
}

/// Two bookings of one day and one imported row with the dates of the stored one, which must
/// not give way: the row belongs to the other booking.
fn only_the_new_booking_can_take_the_row(kind: ConnectorKind, account_ref: &str, keep: &str) {
    let (v, conn, _dir) = setup();
    let booking = |id: &str, value: &str| RemoteTransaction {
        account_ref: account_ref.into(),
        external_id: id.into(),
        value_date: value.into(),
        purpose: "Beispiel".into(),
        booking_text: "Completed".into(),
        ..payment(9)
    };
    let (stored, new) = (booking("bank-a", &day(9)), booking("bank-b", &day(12)));
    fetch_as(&v, conn, kind, account_ref, vec![stored.clone()]);
    v.db().unwrap().execute_batch(keep).unwrap();
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transactions(account_id, external_id, import_fp, booking_date, value_date,
                    amount_cents, currency, counterparty, purpose, note, checked)
             VALUES ((SELECT account_id FROM transactions), 'mm-1', 'mm-1', ?1, ?2, -350, 'EUR',
                     'Beispielladen', 'Beispiel', 'Notiz', 1)",
            [day(12), day(9)],
        )
        .unwrap();
    for _ in 0..2 {
        fetch_as(
            &v,
            conn,
            kind,
            account_ref,
            vec![new.clone(), stored.clone()],
        );
        let expected = [("bank-a", ""), ("bank-b", "Notiz")];
        assert_eq!(
            rows(&v),
            expected.map(|(id, note)| (id.to_string(), note.to_string()))
        );
    }
}

#[test]
fn a_row_kept_by_its_loan_reserves_no_imported_row() {
    only_the_new_booking_can_take_the_row(
        ConnectorKind::EnableBanking,
        "karte",
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, kind)
              SELECT connection_id, group_id, 'darlehen', 'Darlehen', 'loan' FROM accounts LIMIT 1;
         INSERT INTO loan_links(transaction_id, loan_account_id, source)
              SELECT (SELECT id FROM transactions), max(id), 'rule' FROM accounts;",
    );
}

#[test]
fn a_transfer_with_an_edited_text_reserves_no_imported_row() {
    only_the_new_booking_can_take_the_row(
        ConnectorKind::TradeRepublic,
        "tr:cash",
        "UPDATE transactions SET text_ms = 5;",
    );
}

/// An imported row with its own text, dated `date`.
fn import_row(v: &Vault, id: &str, date: &str, name: &str, purpose: &str, note: &str) {
    let fp = crate::importers::moneymoney_import::fingerprint(date, -350, "", name, purpose);
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transactions(account_id, external_id, import_fp, booking_date, amount_cents,
                    currency, counterparty, purpose, note, checked)
             VALUES ((SELECT min(id) FROM accounts), ?1, ?2, ?3, -350, 'EUR', ?4, ?5, ?6, 1)",
            rusqlite::params![id, fp, date, name, purpose, note],
        )
        .unwrap();
}

fn both_orders(payments: &[RemoteTransaction]) -> [Vec<RemoteTransaction>; 2] {
    let reversed = payments.iter().rev().cloned().collect();
    [payments.to_vec(), reversed]
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = |(id, note): &(&str, &str)| (id.to_string(), note.to_string());
    expected.iter().map(owned).collect()
}

#[test]
fn exact_rows_are_found_although_their_names_are_too_short_to_compare() {
    let short = |paid: u32| RemoteTransaction {
        counterparty: "XY".into(),
        purpose: "Ticket".into(),
        ..payment(paid)
    };
    for payments in both_orders(&[short(9), short(10)]) {
        let (v, conn, _dir) = setup();
        fetch(&v, conn, vec![]);
        import_row(&v, "mm-1", &day(12), "XY", "Ticket", "erste");
        import_row(&v, "mm-2", &day(13), "XY", "Ticket", "zweite");
        for _ in 0..2 {
            fetch(&v, conn, payments.clone());
            let expected = pairs(&[("bank-9", "erste"), ("bank-10", "zweite")]);
            assert_eq!(rows(&v), expected);
        }
    }
}

#[test]
fn two_rows_equally_close_with_other_notes_are_not_guessed() {
    // the second booking only makes the two compete; its own row is there
    let mut far = payment(20);
    far.value_date = day(20);
    for payments in both_orders(&[payment(9), far]) {
        let (v, conn, _dir) = setup();
        fetch(&v, conn, vec![]);
        import_row(&v, "mm-1", &day(11), "Beispielladen", "", "davor");
        import_row(&v, "mm-2", &day(13), "Beispielladen", "", "danach");
        import_row(&v, "mm-3", &day(23), "Beispielladen", "", "eigene");
        fetch(&v, conn, payments);
        let expected = [
            ("mm-1", "davor"),
            ("mm-2", "danach"),
            ("bank-9", ""),
            ("bank-20", "eigene"),
        ];
        assert_eq!(rows(&v), pairs(&expected));
    }
}

#[test]
fn a_row_next_to_a_booking_of_another_payee_is_left_alone() {
    let mut other = payment(8);
    other.counterparty = "Anderer Laden".into();
    other.purpose = "Etwas anderes".into();
    for payments in both_orders(&[other, payment(10)]) {
        let (v, conn, _dir) = setup();
        fetch(&v, conn, vec![]);
        import_row(&v, "mm-1", &day(11), "Beispielladen", "", "Notiz");
        fetch(&v, conn, payments);
        let expected = [("mm-1", "Notiz"), ("bank-8", ""), ("bank-10", "")];
        assert_eq!(rows(&v), pairs(&expected));
    }
}

#[test]
fn a_row_that_is_not_guessed_counts_as_free_for_the_others() {
    // 9 and 11 are equally close to the 10th, 11 and 13 to the 12th
    let booked = |d: u32| RemoteTransaction {
        booking_date: day(d),
        value_date: day(1),
        ..payment(d)
    };
    for payments in both_orders(&[booked(10), booked(12)]) {
        let (v, conn, _dir) = setup();
        fetch(&v, conn, vec![]);
        for (id, d, note) in [("mm-1", 9, "a"), ("mm-2", 11, "b"), ("mm-3", 13, "c")] {
            import_row(&v, id, &day(d), "Beispielladen", "", note);
        }
        fetch(&v, conn, payments);
        let imported = [("mm-1", "a"), ("mm-2", "b"), ("mm-3", "c")];
        let expected = [&imported[..], &[("bank-10", ""), ("bank-12", "")]].concat();
        assert_eq!(rows(&v), pairs(&expected));
    }
}

/// Nothing tells the two apart, so it does not matter which one gets which note; left alone
/// they would count twice.
#[test]
fn two_payments_with_the_same_text_on_one_day_take_the_two_exact_rows() {
    let short = |id: &str| RemoteTransaction {
        external_id: id.into(),
        counterparty: "XY".into(),
        purpose: "Ticket".into(),
        ..payment(9)
    };
    let (v, conn, _dir) = setup();
    fetch(&v, conn, vec![]);
    import_row(&v, "mm-1", &day(12), "XY", "Ticket", "erste");
    import_row(&v, "mm-2", &day(12), "XY", "Ticket", "zweite");
    fetch(&v, conn, vec![short("bank-a"), short("bank-b")]);
    let (ids, mut notes): (Vec<_>, Vec<_>) = rows(&v).into_iter().unzip();
    notes.sort();
    assert_eq!(
        (ids, notes),
        pairs(&[("bank-a", "erste"), ("bank-b", "zweite")])
            .into_iter()
            .unzip()
    );
}

#[test]
fn an_exact_row_goes_before_a_similar_one_of_the_same_day() {
    let ticket = RemoteTransaction {
        counterparty: "XY".into(),
        purpose: "Ticket".into(),
        ..payment(9)
    };
    let own = [("mm-1", "genau"), ("mm-2", "ähnlich")];
    for (exact, similar) in [(own[0], own[1]), (own[1], own[0])] {
        for payments in both_orders(&[ticket.clone(), payment(20)]) {
            let (v, conn, _dir) = setup();
            fetch(&v, conn, vec![]);
            import_row(&v, exact.0, &day(12), "XY", "Ticket", "genau");
            import_row(&v, similar.0, &day(12), "Ticket", "Anderes", "ähnlich");
            fetch(&v, conn, payments);
            let expected = [(similar.0, "ähnlich"), ("bank-9", "genau"), ("bank-20", "")];
            assert_eq!(rows(&v), pairs(&expected));
        }
    }
}
