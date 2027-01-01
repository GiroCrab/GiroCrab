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
        bank_dated: true,
        amount_cents: cents,
        currency: "EUR".into(),
        counterparty: "Beispielladen".into(),
        ..Default::default()
    }
}

fn fetch(v: &Vault, conn: i64, transactions: Vec<RemoteTransaction>) {
    fetch_since(v, conn, "", transactions);
}

/// `since`: first day the bank was asked for ("" = not known).
fn fetch_since(v: &Vault, conn: i64, since: &str, transactions: Vec<RemoteTransaction>) {
    let start = Some(("giro".to_string(), since.to_string()));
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
        bookings_since: start.into_iter().filter(|_| !since.is_empty()).collect(),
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

fn delete_amount(v: &Vault, cents: i64) {
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET deleted_ms = 1 WHERE amount_cents = ?1",
            [cents],
        )
        .unwrap();
}

fn edit_purpose(v: &Vault, cents: i64, purpose: &str) {
    let id: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT id FROM transactions WHERE amount_cents = ?1",
            [cents],
            |r| r.get(0),
        )
        .unwrap();
    v.update_transaction_text(id, "Beispielladen".into(), purpose.into())
        .unwrap();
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

fn on(day: &str, reference: &str, cents: i64) -> RemoteTransaction {
    RemoteTransaction {
        booking_date: format!("2026-05-{day}"),
        value_date: format!("2026-05-{day}"),
        ..booking(reference, cents)
    }
}

/// The amounts on both devices after each has fetched one booking of `reference` and they have synced
/// twice, in either order. A later fetch of both bookings must not change them.
fn after_a_sync(reference: &str, on_a: (&str, i64), on_b: (&str, i64)) -> Vec<i64> {
    let mut results = Vec::new();
    for a_merges_first in [true, false] {
        let (a, conn_a, _da) = setup();
        let (b, conn_b, _db) = setup();
        fetch(&a, conn_a, vec![on(on_a.0, reference, on_a.1)]);
        fetch(&b, conn_b, vec![on(on_b.0, reference, on_b.1)]);
        let (first, second) = if a_merges_first { (&a, &b) } else { (&b, &a) };
        for (into, from) in [(first, second), (second, first), (first, second)] {
            into.merge_other_vault(from.file_path(), vec![6u8; 32])
                .unwrap();
        }
        assert_eq!(amounts(&a).len(), amounts(&b).len());
        if amounts(&a).len() == 2 {
            let before = rows(&a);
            assert_eq!(before, rows(&b));
            for v in [(&a, conn_a), (&b, conn_b)] {
                fetch(v.0, v.1, vec![on(on_b.0, reference, on_b.1)]);
                fetch(
                    v.0,
                    v.1,
                    vec![on(on_a.0, reference, on_a.1), on(on_b.0, reference, on_b.1)],
                );
                assert_eq!(rows(v.0), before);
            }
        }
        results.push(amounts(&a));
    }
    assert_eq!(results[0].len(), results[1].len());
    results.remove(0)
}

#[test]
fn devices_that_each_know_another_partial_refund_converge_on_both() {
    assert_eq!(
        after_a_sync("ref-p", ("11", 4_000), ("14", 2_500)),
        [2_500, 4_000]
    );
}

/// The bank corrected the booking between the fetches of the two devices.
#[test]
fn devices_that_know_one_booking_in_two_versions_keep_one() {
    for (reference, a, b) in [
        ("ref-q", ("11", 4_000), ("11", 2_500)),
        ("ref-q", ("11", 4_000), ("14", 4_000)),
        ("ref-q", ("11", -4_000), ("14", -4_100)),
        ("pending-hold-eb-ref-q", ("11", 4_000), ("14", 2_500)),
    ] {
        let got = after_a_sync(reference, a, b);
        assert_eq!(got.len(), 1, "{reference} {a:?} {b:?}: {got:?}");
    }
}

/// The value day stays, the booking day moves with the amount: one booking.
#[test]
fn a_correction_that_keeps_the_value_day_stays_one_booking() {
    let (a, conn_a, _da) = setup();
    let (b, conn_b, _db) = setup();
    fetch(&a, conn_a, vec![on("11", "ref-v", 4_000)]);
    let mut corrected = on("14", "ref-v", 2_500);
    corrected.value_date = "2026-05-11".into();
    fetch(&b, conn_b, vec![corrected]);
    a.merge_other_vault(b.file_path(), vec![6u8; 32]).unwrap();
    b.merge_other_vault(a.file_path(), vec![6u8; 32]).unwrap();
    assert_eq!([amounts(&a).len(), amounts(&b).len()], [1, 1]);
}

/// The merge of a third device, which knows a refund with another value day, leaves a gap in the
/// numbering. A fetch must see what lies behind it.
#[test]
fn a_fetch_after_a_merge_of_three_devices_stores_no_refund_twice() {
    let devices: Vec<_> = (0..3).map(|_| setup()).collect();
    let mut other_day = on("11", "ref-g", 4_000);
    other_day.value_date = "2026-05-12".into();
    let known = [
        on("11", "ref-g", 4_000),
        on("14", "ref-g", 2_500),
        other_day,
    ];
    for ((v, conn, _), t) in devices.iter().zip(known) {
        fetch(v, *conn, vec![t]);
    }
    for round in 0..8 {
        for (i, (into, conn, _)) in devices.iter().enumerate() {
            for (j, (from, ..)) in devices.iter().enumerate() {
                if i != j {
                    into.merge_other_vault(from.file_path(), vec![6u8; 32])
                        .unwrap();
                }
            }
            if round > 3 {
                let both = vec![on("11", "ref-g", 4_000), on("14", "ref-g", 2_500)];
                fetch(into, *conn, both);
            }
        }
        for (v, ..) in &devices {
            assert_eq!(amounts(v), [2_500, 4_000], "round {round}: {:?}", rows(v));
        }
    }
}

/// `in01` is no number the app gives out: a refund of the same amount gets its own row.
#[test]
fn an_id_that_only_looks_numbered_takes_no_refund() {
    for odd in ["ref-o\u{1f}in01", "ref-o\u{1f}in0", "ref-o\u{1f}in+5"] {
        let (v, conn, _dir) = setup();
        fetch(&v, conn, vec![booking("ref-x", 2_500)]);
        let sql = "UPDATE transactions SET external_id = ?1 WHERE external_id = 'ref-x'";
        v.db().unwrap().execute(sql, [odd]).unwrap();
        let both = || vec![booking("ref-o", -4_000), booking("ref-o", 2_500)];
        fetch(&v, conn, both());
        fetch(&v, conn, both());
        assert_eq!(amounts(&v), [-4_000, 2_500, 2_500], "{odd:?}");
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

/// Several refunds sharing one purchase reference must not overwrite each other.
#[test]
fn several_credits_sharing_one_reference_each_get_their_own_id() {
    let (v, conn, _dir) = setup();
    let all = vec![
        booking("ref-f", -9_000),
        booking("ref-f", 3_000),
        booking("ref-f", 4_000),
        booking("ref-f", 2_000),
    ];
    fetch(&v, conn, all.clone());
    fetch(&v, conn, all);
    assert_eq!(amounts(&v), [-9_000, 2_000, 3_000, 4_000]);
    let ids: std::collections::HashSet<_> = rows(&v).into_iter().map(|r| r.1).collect();
    assert_eq!(
        ids,
        std::collections::HashSet::from([
            "ref-f".to_string(),
            format!("ref-f{REVERSAL_IN}"),
            format!("ref-f{REVERSAL_IN}1"),
            format!("ref-f{REVERSAL_IN}2"),
        ])
    );
    // a later fetch of only one of them does not add a row
    fetch(&v, conn, vec![booking("ref-f", 4_000)]);
    assert_eq!(rows(&v).len(), 4);
}

/// Several purchases under one credit reference also get distinct suffixed ids.
#[test]
fn several_debits_sharing_one_reference_each_get_their_own_id() {
    let (v, conn, _dir) = setup();
    let all = vec![
        booking("ref-g", 9_000),
        booking("ref-g", -3_000),
        booking("ref-g", -4_000),
    ];
    fetch(&v, conn, all.clone());
    fetch(&v, conn, all);
    assert_eq!(amounts(&v), [-4_000, -3_000, 9_000]);
    let ids: std::collections::HashSet<_> = rows(&v).into_iter().map(|r| r.1).collect();
    assert_eq!(
        ids,
        std::collections::HashSet::from([
            "ref-g".to_string(),
            format!("ref-g{REVERSAL_OUT}"),
            format!("ref-g{REVERSAL_OUT}1"),
        ])
    );
}

/// Same-direction bookings under one reference, with no opposite direction in the window.
#[test]
fn several_credits_without_a_purchase_do_not_collide() {
    let (v, conn, _dir) = setup();
    let all = vec![
        booking("ref-h", 100),
        booking("ref-h", 200),
        booking("ref-h", 300),
    ];
    fetch(&v, conn, all.clone());
    fetch(&v, conn, all);
    assert_eq!(amounts(&v), [100, 200, 300]);
    assert_eq!(rows(&v).len(), 3);
}

/// A stored suffix belongs to its direction: further bookings of either direction
/// keep their own suffix series instead of taking the one already in use.
#[test]
fn suffixes_stored_for_one_direction_are_not_reused_by_the_other() {
    let (v, conn, _dir) = setup();
    fetch(
        &v,
        conn,
        vec![booking("ref-i", -500), booking("ref-i", 500)],
    );
    let all = vec![
        booking("ref-i", -500),
        booking("ref-i", 500),
        booking("ref-i", 600),
        booking("ref-i", -700),
    ];
    fetch(&v, conn, all.clone());
    fetch(&v, conn, all);
    assert_eq!(amounts(&v), [-700, -500, 500, 600]);
    let ids: std::collections::HashSet<_> = rows(&v).into_iter().map(|r| r.1).collect();
    assert_eq!(
        ids,
        std::collections::HashSet::from([
            "ref-i".to_string(),
            format!("ref-i{REVERSAL_IN}"),
            format!("ref-i{REVERSAL_IN}1"),
            format!("ref-i{REVERSAL_OUT}"),
        ])
    );
}

/// A later fetch that lists the same-direction bookings in another order (plus a
/// new one) must match each booking by content, not by direction alone: the two
/// stored bookings keep their ids and notes, while the new one gets a fresh id.
#[test]
fn a_reordered_fetch_keeps_each_booking_at_its_stored_id() {
    let (v, conn, _dir) = setup();
    fetch(&v, conn, vec![booking("ref-j", 100), booking("ref-j", 200)]);
    set_note(&v, 100, "hundert");
    set_note(&v, 200, "zweihundert");
    let stored = rows(&v);
    assert_eq!(stored.len(), 2);

    let reordered = vec![
        booking("ref-j", 300),
        booking("ref-j", 200),
        booking("ref-j", 100),
    ];
    fetch(&v, conn, reordered.clone());
    let got = rows(&v);
    assert_eq!(got.len(), 3);
    assert_eq!(
        got.iter()
            .filter(|r| r.0 == 100 || r.0 == 200)
            .cloned()
            .collect::<Vec<_>>(),
        stored,
        "100 and 200 keep their own ids and notes"
    );
    let new_id = &got.iter().find(|r| r.0 == 300).unwrap().1;
    assert!(
        !stored.iter().any(|r| &r.1 == new_id),
        "300 gets a fresh id"
    );

    fetch(&v, conn, reordered);
    assert_eq!(rows(&v), got, "the reordered fetch is stable");
}

/// A partial window names only some of the stored bookings, so matching by
/// direction alone would hand the listed one the id of an unlisted booking.
#[test]
fn a_partial_window_keeps_the_matching_id_of_each_listed_booking() {
    let (v, conn, _dir) = setup();
    fetch(
        &v,
        conn,
        vec![
            booking("ref-k", 100),
            booking("ref-k", 200),
            booking("ref-k", -300),
        ],
    );
    set_note(&v, 100, "hundert");
    set_note(&v, 200, "zweihundert");
    let stored = rows(&v);
    assert_eq!(stored.len(), 3);

    for window in [
        vec![booking("ref-k", 200)],
        vec![booking("ref-k", -300), booking("ref-k", 200)],
        vec![booking("ref-k", 100)],
    ] {
        fetch(&v, conn, window);
        assert_eq!(rows(&v), stored, "no row changes, splits or disappears");
    }
}

/// Three bookings under one reference, seen in different orders on two devices:
/// A's plain id is a credit while B's plain id is the debit, and B's second
/// credit takes `R+in1` because `R+in` is taken. Both merges must align all
/// three by content, keeping each device's notes on the right booking.
#[test]
fn three_booking_references_merge_across_devices_without_misattribution() {
    for a_merges_first in [true, false] {
        let (a, conn_a, _da) = setup();
        let (b, conn_b, _db) = setup();
        fetch(
            &a,
            conn_a,
            vec![
                booking("ref-m", 100),
                booking("ref-m", 200),
                booking("ref-m", -300),
            ],
        );
        fetch(
            &b,
            conn_b,
            vec![
                booking("ref-m", -300),
                booking("ref-m", 100),
                booking("ref-m", 200),
            ],
        );
        set_note(&a, 100, "hundert");
        set_note(&b, 200, "zweihundert");
        set_note(&b, -300, "minus dreihundert");

        let (first, second) = if a_merges_first { (&a, &b) } else { (&b, &a) };
        for (into, from) in [(first, second), (second, first)] {
            into.merge_other_vault(from.file_path(), vec![6u8; 32])
                .unwrap();
        }

        for v in [&a, &b] {
            let got = rows(v);
            let notes: Vec<_> = got.iter().map(|r| (r.0, r.2.as_str())).collect();
            assert_eq!(
                notes,
                [
                    (-300, "minus dreihundert"),
                    (100, "hundert"),
                    (200, "zweihundert")
                ],
                "{a_merges_first}"
            );
        }
        assert_eq!(rows(&a), rows(&b));
        // a later fetch finds all three again without changing their ids
        let before = rows(&a);
        fetch(
            &a,
            conn_a,
            vec![
                booking("ref-m", 100),
                booking("ref-m", 200),
                booking("ref-m", -300),
            ],
        );
        assert_eq!(rows(&a), before);
        assert_eq!(rows(&a), rows(&b));
    }
}

/// A deletion of the debit on one device must not delete the credit that held
/// the plain reference on the other device.
#[test]
fn three_booking_references_merge_a_deletion_onto_its_own_booking() {
    let (a, conn_a, _da) = setup();
    let (b, conn_b, _db) = setup();
    fetch(
        &a,
        conn_a,
        vec![
            booking("ref-n", 100),
            booking("ref-n", 200),
            booking("ref-n", -300),
        ],
    );
    fetch(
        &b,
        conn_b,
        vec![
            booking("ref-n", -300),
            booking("ref-n", 100),
            booking("ref-n", 200),
        ],
    );
    set_note(&a, 100, "hundert");
    delete_amount(&b, -300);
    b.merge_other_vault(a.file_path(), vec![6u8; 32]).unwrap();
    a.merge_other_vault(b.file_path(), vec![6u8; 32]).unwrap();

    for v in [&a, &b] {
        let live: Vec<(i64, String)> = v
            .db()
            .unwrap()
            .prepare("SELECT amount_cents, external_id FROM transactions WHERE deleted_ms IS NULL ORDER BY amount_cents")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(live.len(), 2);
        assert_eq!(live.iter().map(|r| r.0).collect::<Vec<_>>(), [100, 200]);
        assert_eq!(rows(v).iter().find(|r| r.0 == 100).unwrap().2, "hundert");
    }
    assert_eq!(rows(&a), rows(&b));
}

/// Both devices edited their copy of the same 100-cent refund, so neither holds
/// the bank's text: alignment must still give both one id and let the text edit
/// merge instead of inserting a duplicate credit.
#[test]
fn text_edits_on_both_devices_do_not_duplicate_a_reversal_booking() {
    for a_merges_first in [true, false] {
        let (a, conn_a, _da) = setup();
        let (b, conn_b, _db) = setup();
        let both = vec![booking("ref-o", -100), booking("ref-o", 100)];
        fetch(&a, conn_a, both.clone());
        fetch(&b, conn_b, both);
        edit_purpose(&a, 100, "Erstattung A");
        edit_purpose(&b, 100, "Erstattung B");
        a.db()
            .unwrap()
            .execute(
                "UPDATE transactions SET text_ms = 200 WHERE amount_cents = 100",
                [],
            )
            .unwrap();
        b.db()
            .unwrap()
            .execute(
                "UPDATE transactions SET text_ms = 100 WHERE amount_cents = 100",
                [],
            )
            .unwrap();

        let (first, second) = if a_merges_first { (&a, &b) } else { (&b, &a) };
        for (into, from) in [(first, second), (second, first)] {
            into.merge_other_vault(from.file_path(), vec![6u8; 32])
                .unwrap();
        }
        for v in [&a, &b] {
            assert_eq!(amounts(v), [-100, 100], "{a_merges_first}");
            let purpose: String = v
                .db()
                .unwrap()
                .query_row(
                    "SELECT purpose FROM transactions WHERE amount_cents = 100",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(purpose, "Erstattung A", "the newer text edit wins");
        }
        assert_eq!(rows(&a), rows(&b));
    }
}

/// A raw reference ending in the separator escapes to a base with two
/// separators, so its generated ids end in three. They must still be recognised
/// as generated for both devices to align the reversal pair by content.
#[test]
fn a_reference_ending_in_the_separator_aligns_its_reversal_across_devices() {
    for a_merges_first in [true, false] {
        let (a, conn_a, _da) = setup();
        let (b, conn_b, _db) = setup();
        let raw = "R\u{1f}";
        fetch(&a, conn_a, vec![booking(raw, 100), booking(raw, -100)]);
        fetch(&b, conn_b, vec![booking(raw, -100), booking(raw, 100)]);
        set_note(&a, 100, "Erstattung");
        set_note(&b, -100, "Kauf");

        let (first, second) = if a_merges_first { (&a, &b) } else { (&b, &a) };
        for (into, from) in [(first, second), (second, first)] {
            into.merge_other_vault(from.file_path(), vec![6u8; 32])
                .unwrap();
        }
        for v in [&a, &b] {
            let got = rows(v);
            let notes: Vec<_> = got.iter().map(|r| (r.0, r.2.as_str())).collect();
            assert_eq!(
                notes,
                [(-100, "Kauf"), (100, "Erstattung")],
                "{a_merges_first}"
            );
        }
        assert_eq!(rows(&a), rows(&b));
        let before = rows(&a);
        fetch(&a, conn_a, vec![booking(raw, -100), booking(raw, 100)]);
        assert_eq!(rows(&a), before);
        assert_eq!(rows(&a), rows(&b));
    }
}

/// An upgraded vault can retain a raw `\u{1f}align-tmp:0` row of another family
/// (keep_raw): staging renames must check the whole account, not just one family.
#[test]
fn staging_renames_avoid_temporary_ids_of_other_families() {
    let (a, conn_a, _da) = setup();
    let (b, conn_b, _db) = setup();
    let tmp = "\u{1f}align-tmp:0";
    fetch(&a, conn_a, vec![booking("ref-other", 999)]);
    a.db()
        .unwrap()
        .execute("UPDATE transactions SET external_id = ?1", [tmp])
        .unwrap();
    assert!(rows(&a).iter().any(|(_, id, _)| id == tmp));

    fetch(
        &a,
        conn_a,
        vec![
            booking("ref-p", 100),
            booking("ref-p", 200),
            booking("ref-p", -300),
        ],
    );
    fetch(
        &b,
        conn_b,
        vec![
            booking("ref-p", -300),
            booking("ref-p", 100),
            booking("ref-p", 200),
        ],
    );
    set_note(&a, 100, "hundert");
    set_note(&b, -300, "minus dreihundert");
    b.merge_other_vault(a.file_path(), vec![6u8; 32]).unwrap();
    a.merge_other_vault(b.file_path(), vec![6u8; 32]).unwrap();

    for v in [&a, &b] {
        let got = rows(v);
        let notes: Vec<_> = got.iter().map(|r| (r.0, r.2.as_str())).collect();
        assert_eq!(
            notes,
            [
                (-300, "minus dreihundert"),
                (100, "hundert"),
                (200, ""),
                (999, "")
            ]
        );
    }
    assert_eq!(rows(&a), rows(&b));
}

/// Partial refunds of one purchase that arrive in separate fetches, each listing only its own.
#[test]
fn a_later_partial_refund_is_kept_when_the_earlier_one_is_no_longer_listed() {
    let (v, conn, _dir) = setup();
    fetch(&v, conn, vec![booking("R", -60_000)]);
    fetch(&v, conn, vec![booking("R", 10_000)]);
    fetch(&v, conn, vec![booking("R", 20_000)]);
    assert_eq!(amounts(&v), [-60_000, 10_000, 20_000]);

    // the same booking with a changed text is still the same one
    let mut renamed = booking("R", 20_000);
    renamed.counterparty = "Beispielladen GmbH".into();
    fetch(&v, conn, vec![renamed]);
    fetch(
        &v,
        conn,
        vec![
            booking("R", 20_000),
            booking("R", 10_000),
            booking("R", -60_000),
        ],
    );
    assert_eq!(amounts(&v), [-60_000, 10_000, 20_000]);
}

/// One Amazon Visa booking as the portal lists it; its id stays when the amount changes.
fn visa_capture(v: &Arc<Vault>, conn: i64, amount: &str, status: &str) {
    let page = format!(
        r#"{{"elements":[{{"id":"A","date":"2026-04-03","description":"Beispielladen","amounts":[{{"currency":"EUR","totalAmount":{amount}}}]{status}}}]}}"#
    );
    v.clone()
        .import_portal_capture(conn, vec![page], "[]".into())
        .unwrap();
}

/// A card portal changes the amount of a booking on posting: still one booking.
#[test]
fn a_changed_amount_of_one_card_booking_does_not_add_a_second() {
    const HOLD: &str = r#","transactionStatusCode":"AUTHORIZED""#;
    const POSTED: &str = r#","transactionStatusCode":"LIQUIDATED""#;
    for first in [HOLD, ""] {
        for second in [HOLD, POSTED] {
            let (v, _, _dir) = setup();
            let conn = v
                .add_bank_connection(ConnectorKind::AmazonVisa, String::new(), "Karte".into())
                .unwrap();
            visa_capture(&v, conn, "-20", first);
            visa_capture(&v, conn, "-25", second);
            visa_capture(&v, conn, "-25", POSTED);
            let (live, cents): (i64, i64) = v
                .db()
                .unwrap()
                .query_row(
                    "SELECT COUNT(*), SUM(amount_cents) FROM transactions WHERE deleted_ms IS NULL",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert_eq!(live, 1, "{first} then {second}");
            // one first stored as posted keeps its amount, which is not this test's subject
            if first == HOLD {
                assert_eq!(cents, -2_500, "{first} then {second}");
            }
        }
    }
}

/// An open hold whose amount changes stays the same row, with the user's note.
#[test]
fn a_hold_keeps_its_note_when_its_amount_changes() {
    let (v, conn, _dir) = setup();
    fetch(&v, conn, vec![booking("pending-hold-eb-R", -10_000)]);
    set_note(&v, -10_000, "Hotel");
    fetch(&v, conn, vec![booking("pending-hold-eb-R", -12_000)]);
    let notes: Vec<_> = rows(&v).into_iter().map(|r| r.2).collect();
    assert_eq!(notes, ["Hotel"]);
}

/// A bank that leaves the currency empty in one fetch still means the same booking.
#[test]
fn an_empty_or_differently_written_currency_adds_no_second_booking() {
    for currencies in [
        ["EUR", ""],
        ["EUR", " "],
        ["EUR", "eur"],
        [" EUR", "EUR "],
        ["", "EUR"],
    ] {
        let (v, conn, _dir) = setup();
        for (currency, purpose) in currencies.into_iter().zip(["alt", "neu"]) {
            let mut b = booking("R", 10_000);
            b.currency = currency.into();
            b.purpose = purpose.into();
            fetch(&v, conn, vec![b]);
        }
        assert_eq!(amounts(&v), [10_000], "{currencies:?}");
    }
}

/// Two bookings of one amount, one of them without a currency, the second only in the next fetch:
/// whatever the order, the stored one keeps its row (and with it note and tags) and the new one is
/// added with its own currency.
#[test]
fn a_booking_without_a_currency_does_not_take_the_row_of_another_currency() {
    let refund = |currency: &str, purpose: &str| {
        let mut b = booking("R", 10_000);
        b.currency = currency.into();
        b.purpose = purpose.into();
        b
    };
    for stored in ["", "USD"] {
        for fetched in [["", "USD"], ["USD", ""]] {
            let (v, conn, _dir) = setup();
            fetch(&v, conn, vec![refund(stored, "alt")]);
            set_note(&v, 10_000, "Notiz");
            fetch(&v, conn, fetched.map(|c| refund(c, "neu")).to_vec());
            let db = v.db().unwrap();
            let mut q = db
                .prepare(
                    "SELECT currency, note FROM transactions WHERE deleted_ms IS NULL ORDER BY 1",
                )
                .unwrap();
            let kept: Vec<(String, String)> = q
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            let expected = ["", "USD"].map(|c| {
                let note = if c == stored { "Notiz" } else { "" };
                (c.to_string(), note.to_string())
            });
            assert_eq!(kept, expected, "{stored:?} then {fetched:?}");
        }
    }
}

/// A booking of reference `R` on this day of the year 2026 (`MM-DD`).
fn on_day(day: &str, cents: i64) -> RemoteTransaction {
    let mut b = booking("R", cents);
    b.booking_date = format!("2026-{day}");
    b.value_date = b.booking_date.clone();
    b
}

/// `MM-DD amount note` of every booking not deleted, by date.
fn dated(v: &Vault) -> Vec<String> {
    let db = v.db().unwrap();
    let mut q = db
        .prepare(
            "SELECT trim(substr(booking_date, 6) || ' ' || amount_cents || ' ' || note)
               FROM transactions WHERE deleted_ms IS NULL ORDER BY booking_date, id",
        )
        .unwrap();
    let rows = q.query_map([], |r| r.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

/// The purchase of [`on`]'s refunds: with it the reference is known to name several bookings.
fn purchase(v: &Vault, conn: i64) {
    fetch_since(v, conn, "2026-03-01", vec![on_day("03-10", -60_000)]);
}

fn note_on(v: &Vault, day: &str, note: &str) {
    let sql = "SELECT id FROM transactions WHERE booking_date = '2026-' || ?1";
    let id = v.db().unwrap().query_row(sql, [day], |r| r.get(0)).unwrap();
    v.update_transaction_note(id, note.into()).unwrap();
}

/// #4051: equal refunds, each fetch listing only what lies after its start.
#[test]
fn an_equal_refund_of_a_later_window_is_another_booking() {
    let (v, conn, _dir) = setup();
    purchase(&v, conn);
    fetch_since(&v, conn, "2026-03-01", vec![on_day("03-20", 10_000)]);
    note_on(&v, "03-10", "Kauf");
    note_on(&v, "03-20", "erste");
    for _ in 0..5 {
        fetch_since(&v, conn, "2026-04-01", vec![on_day("04-05", 10_000)]);
    }
    assert_eq!(
        dated(&v),
        ["03-10 -60000 Kauf", "03-20 10000 erste", "04-05 10000"]
    );
    note_on(&v, "04-05", "zweite");
    for _ in 0..5 {
        fetch_since(&v, conn, "2026-05-01", vec![on_day("05-05", 10_000)]);
    }
    note_on(&v, "05-05", "dritte");

    // everything at once, in any order, with and without a known start
    let mut all = vec![
        on_day("05-05", 10_000),
        on_day("04-05", 10_000),
        on_day("03-20", 10_000),
        on_day("03-10", -60_000),
    ];
    for since in ["2026-01-01", ""] {
        fetch_since(&v, conn, since, all.clone());
        all.reverse();
    }
    assert_eq!(
        dated(&v),
        [
            "03-10 -60000 Kauf",
            "03-20 10000 erste",
            "04-05 10000 zweite",
            "05-05 10000 dritte"
        ]
    );
}

/// A changed text and a new refund in one fetch: the new one gets the new row.
#[test]
fn a_corrected_text_does_not_hand_its_row_to_a_new_refund() {
    let (v, conn, _dir) = setup();
    fetch_since(&v, conn, "2026-04-01", vec![on_day("04-05", 10_000)]);
    let mut corrected = on_day("04-05", 10_000);
    corrected.purpose = "berichtigt".into();
    let listing = vec![on_day("04-08", 10_000), corrected];
    fetch_since(&v, conn, "2026-04-01", listing);
    assert_eq!(dated(&v), ["04-05 10000", "04-08 10000"]);
}

/// A refund whose text the bank changed is listed with an equal one that is new or was moved: the
/// one of the stored day keeps its row, whichever is older and whichever comes first.
#[test]
fn a_corrected_text_keeps_the_note_beside_an_equal_refund_of_another_day() {
    for other in ["03-10", "03-25"] {
        for newest_first in [false, true] {
            let (v, conn, _dir) = setup();
            fetch_since(&v, conn, "2026-01-01", vec![on_day("03-20", 10_000)]);
            note_on(&v, "03-20", "erste");
            let mut corrected = on_day("03-20", 10_000);
            corrected.purpose = "berichtigt".into();
            let mut listing = vec![on_day(other, 10_000), corrected];
            listing.sort_by_key(|b| b.booking_date.clone());
            if newest_first {
                listing.reverse();
            }
            for _ in 0..2 {
                fetch_since(&v, conn, "2026-01-01", listing.clone());
                let mut expected = [format!("{other} 10000"), "03-20 10000 erste".into()];
                expected.sort();
                assert_eq!(dated(&v), expected, "{other}, {newest_first}");
            }
        }
    }
}

/// The limit: a refund whose date moves by a week or more from before the start into the period
/// cannot be told from another one. One more row, however often it is fetched.
#[test]
fn a_refund_moved_across_the_start_adds_one_booking_at_most() {
    let (v, conn, _dir) = setup();
    purchase(&v, conn);
    fetch_since(&v, conn, "2026-03-01", vec![on_day("03-30", 10_000)]);
    let both = ["03-10 -60000", "03-30 10000", "04-06 10000"];
    for start in ["2026-04-01", "2026-04-06", "2026-01-01", ""] {
        for _ in 0..3 {
            fetch_since(&v, conn, start, vec![on_day("04-06", 10_000)]);
            assert_eq!(dated(&v), both, "{start}");
        }
    }
    // the outdated one deleted: it stays away
    let old = "SELECT id FROM transactions WHERE booking_date = '2026-03-30'";
    let old = v.db().unwrap().query_row(old, [], |r| r.get(0)).unwrap();
    v.delete_bookings(vec![old]).unwrap();
    fetch_since(&v, conn, "2026-01-01", vec![on_day("04-06", 10_000)]);
    assert_eq!(dated(&v), ["03-10 -60000", "04-06 10000"]);
}

/// A reference with one stored booking: a moved date is no second one. Two listed ones are: the
/// moved one and a new one, or two new ones when the stored one was last dated before the start.
#[test]
fn an_ordinary_booking_moved_across_the_start_stays_one() {
    for cents in [-10_000, 10_000] {
        let (v, conn, _dir) = setup();
        fetch_since(&v, conn, "2026-03-01", vec![on_day("03-30", cents)]);
        note_on(&v, "03-30", "Notiz");
        for day in ["04-02", "04-02", "04-20"] {
            fetch_since(&v, conn, "2026-04-01", vec![on_day(day, cents)]);
            assert_eq!(dated(&v), [format!("03-30 {cents} Notiz")], "{day}");
        }
        let two = vec![on_day("04-20", cents), on_day("04-21", cents)];
        fetch_since(&v, conn, "2026-04-01", two.clone());
        assert_eq!(dated(&v).len(), 2);

        let (v, conn, _dir) = setup();
        fetch_since(&v, conn, "2026-03-01", vec![on_day("03-30", cents)]);
        fetch_since(&v, conn, "2026-04-01", two);
        assert_eq!(dated(&v).len(), 3);
    }
}

/// A bank that lists more than it was asked for corrects the text of an earlier refund.
#[test]
fn a_refund_listed_from_before_the_start_keeps_its_row() {
    let (v, conn, _dir) = setup();
    purchase(&v, conn);
    fetch_since(&v, conn, "2026-03-01", vec![on_day("03-30", 10_000)]);
    let mut corrected = on_day("03-30", 10_000);
    corrected.purpose = "berichtigt".into();
    fetch_since(&v, conn, "2026-04-01", vec![corrected]);
    assert_eq!(dated(&v), ["03-10 -60000", "03-30 10000"]);
}

/// A deleted refund keeps its row: another one is stored, the deleted one stays away.
#[test]
fn a_deleted_refund_stays_deleted_beside_a_later_equal_one() {
    let (v, conn, _dir) = setup();
    purchase(&v, conn);
    fetch_since(&v, conn, "2026-03-01", vec![on_day("03-20", 10_000)]);
    delete_amount(&v, 10_000);
    fetch_since(&v, conn, "2026-04-01", vec![on_day("04-05", 10_000)]);
    assert_eq!(dated(&v), ["03-10 -60000", "04-05 10000"]);
    let mut first = on_day("03-20", 10_000);
    first.purpose = "berichtigt".into();
    fetch_since(&v, conn, "2026-01-01", vec![on_day("04-05", 10_000), first]);
    assert_eq!(dated(&v), ["03-10 -60000", "04-05 10000"]);
}

fn listed(bank: &[RemoteTransaction], start: &str) -> Vec<RemoteTransaction> {
    let from = |b: &&RemoteTransaction| b.booking_date.as_str() >= start;
    bank.iter().filter(from).cloned().collect()
}

/// Day `n` of the year 2026, from 0.
fn day(n: i64) -> String {
    crate::dates::iso(jiff::civil::date(2026, 1, 1) + crate::dates::days(n))
}

/// Dates booking `b` anew, as the bank does when it corrects it.
fn redate(b: &mut RemoteTransaction, n: i64) {
    b.booking_date = day(n);
    b.value_date = day(n);
}

/// 60 daily fetches, each from ten days back. `bank` changes what the bank lists on a day.
/// After each one there is one row per booking.
fn fetch_daily(v: &Vault, conn: i64, mut bank: impl FnMut(i64, &mut Vec<RemoteTransaction>)) {
    let mut all = Vec::new();
    for today in 0..60 {
        bank(today, &mut all);
        let start = day(today - 10);
        fetch_since(v, conn, &start, listed(&all, &start));
        let mut expected: Vec<i64> = all.iter().map(|b| b.amount_cents).collect();
        expected.sort();
        assert_eq!(amounts(v), expected, "day {today}");
    }
}

/// The start moves past the date a booking was first stored under while the bank still lists it
/// under the corrected one.
#[test]
fn a_corrected_date_adds_no_booking_when_the_start_moves_past_the_old_one() {
    for days in [1, 3, 7] {
        let (v, conn, _dir) = setup();
        fetch_daily(&v, conn, |today, bank| match today {
            0 => bank.push(on_day("01-01", -60_000)),
            5 => bank.push(on_day("01-06", 10_000)),
            12 => redate(&mut bank[1], 5 + days),
            _ => {}
        });
        // corrected before the refund makes the reference one of several bookings
        let (v, conn, _dir) = setup();
        fetch_daily(&v, conn, |today, bank| match today {
            0 => bank.push(on_day("01-01", -60_000)),
            7 => redate(&mut bank[0], days),
            8 => bank.push(on_day("01-09", 10_000)),
            _ => {}
        });
    }
    // dated the day of each fetch, as a booking without any date is
    let (v, conn, _dir) = setup();
    fetch_daily(&v, conn, |today, bank| match today {
        0 => bank.push(on_day("01-01", -60_000)),
        5 => bank.push(on_day("01-06", 10_000)),
        _ if today > 5 => redate(&mut bank[1], today),
        _ => {}
    });
}

/// Corrected by a few days when the old date is just before the start: no fetch saw the new date
/// before. Fetched daily or every few days, and with the start moved on by an import.
#[test]
fn a_late_correction_across_the_start_adds_no_booking() {
    for (i, by, age, every, ahead) in (0..2usize)
        .flat_map(|i| [1, 3, 6].map(move |by| (i, by)))
        .flat_map(|(i, by)| (10..15).map(move |age| (i, by, age)))
        .flat_map(|(i, by, age)| {
            [(1, 0), (3, 0), (1, 2)].map(move |(every, ahead)| (i, by, age, every, ahead))
        })
    {
        let (v, conn, _dir) = setup();
        let mut bank = vec![on_day("01-01", -60_000), on_day("01-03", 10_000)];
        let born = [0, 2][i];
        for today in (0..24).step_by(every) {
            if today >= born + age {
                redate(&mut bank[i], born + by);
            }
            // an import brought bookings that are newer than the last fetch
            let start = day(today - 10 + if today >= born + age { ahead } else { 0 });
            let until: Vec<_> = listed(&bank, &start)
                .into_iter()
                .filter(|b| b.booking_date <= day(today))
                .collect();
            fetch_since(&v, conn, &start, until);
        }
        let label = format!("{i} by {by} after {age}, every {every}, {ahead} ahead");
        assert_eq!(amounts(&v), [-60_000, 10_000], "{label}");
    }
}

/// The stored date is not the bank's (a file import, or a correction an older version did not
/// keep) and the start lies between the two: still one purchase. The next equal refund is kept.
#[test]
fn a_purchase_stored_under_another_date_is_not_booked_again() {
    for (imported, days) in [(true, 1), (true, 2), (false, 1), (false, 3), (false, 7)] {
        let (v, conn, _dir) = setup();
        if imported {
            fetch_since(&v, conn, &day(0), vec![]);
            let row = "INSERT INTO transactions(account_id, external_id, import_fp, booking_date,
                           value_date, amount_cents, currency, counterparty)
                       SELECT id, 'mm-1', 'mm-1', '2026-01-21', '2026-01-21', -60000, 'EUR',
                              'Beispielladen' FROM accounts WHERE external_ref = 'giro'";
            v.db().unwrap().execute(row, []).unwrap();
        } else {
            let first = vec![on_day("01-21", -60_000), on_day("01-29", 10_000)];
            fetch_since(&v, conn, &day(0), first);
            v.db()
                .unwrap()
                .execute("UPDATE transactions SET date_ms = 0", [])
                .unwrap();
        }
        let mut bank = vec![on_day("01-21", -60_000), on_day("01-29", 10_000)];
        redate(&mut bank[0], 20 + days);
        for start in [20 + days, 20 + days, 27, 28] {
            fetch_since(&v, conn, &day(start), listed(&bank, &day(start)));
            assert_eq!(
                amounts(&v),
                [-60_000, 10_000],
                "{imported}, {days}, {start}"
            );
        }
        bank.push(on_day("02-09", 10_000));
        fetch_since(&v, conn, &day(30), listed(&bank, &day(30)));
        assert_eq!(amounts(&v), [-60_000, 10_000, 10_000], "{imported}, {days}");
    }
}

/// A refund deleted for good stays away when the bank corrects its date.
#[test]
fn a_deleted_refund_stays_deleted_when_its_date_is_corrected() {
    let (v, conn, _dir) = setup();
    let mut bank = vec![on_day("01-01", -60_000), on_day("01-06", 10_000)];
    fetch_since(&v, conn, &day(0), bank.clone());
    delete_amount(&v, 10_000);
    redate(&mut bank[1], 8);
    for today in 9..30 {
        let start = day(today - 10);
        fetch_since(&v, conn, &start, listed(&bank, &start));
        assert_eq!(dated(&v), ["01-01 -60000"], "day {today}");
    }
}

/// Merges as the app does, from a copy: a merge renames rows in the other file.
fn merge_copy(into: &Vault, from: &Vault) {
    let dir = crate::test_support::TempDir::new("girocrab-reversal-copy");
    let copy = dir.join("copy.db").to_string_lossy().to_string();
    from.write_snapshot(copy.clone()).unwrap();
    into.merge_peer_snapshot(copy).unwrap();
}

/// One device fetches daily, the other sees the corrected date later or never: neither gets a
/// second row, whatever the order of fetches and merges.
#[test]
fn a_corrected_date_adds_no_booking_on_another_device() {
    for late in [8, 9, 13, 17, 100] {
        let (a, conn_a, _da) = setup();
        let (b, conn_b, _db) = setup();
        let mut bank = vec![on_day("01-01", -60_000), on_day("01-06", 10_000)];
        fetch_since(&a, conn_a, &day(0), bank.clone());
        fetch_since(&b, conn_b, &day(0), bank.clone());
        redate(&mut bank[1], 8);
        for today in 8..30 {
            let start = day(today - 10);
            fetch_since(&a, conn_a, &start, listed(&bank, &start));
            if today % 4 == 0 {
                merge_copy(&a, &b);
                merge_copy(&b, &a);
            }
            if today >= late {
                fetch_since(&b, conn_b, &start, listed(&bank, &start));
            }
            for v in [&a, &b] {
                assert_eq!(amounts(v), [-60_000, 10_000], "from {late}, day {today}");
            }
        }
    }
}

/// Two equal refunds less than a week apart: a fetch that lists only the later one takes it for the
/// first. As soon as one lists both, each has its row, and the note is with its refund.
#[test]
fn a_fetch_that_lists_both_refunds_sorts_out_a_mix_up() {
    let (v, conn, _dir) = setup();
    purchase(&v, conn);
    let refund = |date| on_day(date, 10_000);
    fetch_since(&v, conn, "2026-03-01", vec![refund("03-13")]);
    set_note(&v, 10_000, "Jacke");
    fetch_since(&v, conn, "2026-03-14", vec![refund("03-16")]);
    assert_eq!(amounts(&v), [-60_000, 10_000]);
    let both = vec![refund("03-16"), refund("03-13"), on_day("03-10", -60_000)];
    fetch_since(&v, conn, "2026-03-01", both);
    assert_eq!(
        dated(&v),
        ["03-10 -60000", "03-13 10000 Jacke", "03-16 10000"]
    );
}

/// Random daily fetches, the bank also correcting dates by one to three days: never more or
/// fewer rows than bookings. Which of two equal refunds keeps which row is not checked: it can
/// be the wrong one when a correction and a new refund arrive in one fetch.
#[test]
fn random_corrections_store_every_refund_once() {
    for seed in 1..=12u64 {
        let (v, conn, _dir) = setup();
        let mut state = seed;
        let mut below = move |n: i64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            ((state >> 33) % n as u64) as i64
        };
        let equal = seed % 3 != 0;
        let mut bank = vec![on_day("01-01", -60_000)];
        for today in 0..70 {
            if below(8) == 0 {
                let mut refund = on_day("01-01", 10_000 + if equal { 0 } else { today });
                redate(&mut refund, today);
                bank.push(refund);
            }
            let i = below(bank.len() as i64) as usize;
            let days = crate::dates::days(1 + below(3));
            let new = crate::dates::parse_iso(&bank[i].booking_date).unwrap() + days;
            let new = crate::dates::iso(new);
            match below(4) {
                0 if bank[i].booking_date >= day(today - 8) && new <= day(today) => {
                    bank[i].booking_date = new.clone();
                    bank[i].value_date = new;
                }
                1 => bank[i].purpose.push('x'),
                _ => {}
            }
            let start = day(if below(8) == 0 { -5 } else { today - 10 });
            let mut listing = listed(&bank, &start);
            if below(2) == 0 {
                listing.reverse();
            }
            fetch_since(&v, conn, &start, listing);
            let mut expected: Vec<i64> = bank.iter().map(|b| b.amount_cents).collect();
            expected.sort();
            assert_eq!(amounts(&v), expected, "seed {seed}, day {today}");
        }
    }
}

/// The bank moves a refund by a week, only one device fetches that, and the other one takes the
/// new date over from it: its next fetch, from after the old date, adds no second row.
#[test]
fn a_date_corrected_by_a_week_on_one_device_adds_no_booking_on_the_other() {
    for a_first in [false, true] {
        let (a, conn_a, _da) = setup();
        let (b, conn_b, _db) = setup();
        let mut bank = vec![on_day("01-01", -60_000), on_day("01-06", 10_000)];
        fetch_since(&a, conn_a, &day(0), bank.clone());
        fetch_since(&b, conn_b, &day(0), bank.clone());
        redate(&mut bank[1], 12);
        fetch_since(&a, conn_a, &day(4), listed(&bank, &day(4)));
        if a_first {
            merge_copy(&a, &b);
        }
        merge_copy(&b, &a);
        fetch_since(&b, conn_b, &day(8), listed(&bank, &day(8)));
        merge_copy(&a, &b);
        for v in [&a, &b] {
            assert_eq!(amounts(v), [-60_000, 10_000], "{a_first}");
        }
    }
}

/// Both devices imported the account; one of them changed the refund's date there before it knew
/// the login. The stamp of that edit is no day of the bank, in whichever order they merge: the
/// next equal refund is another one on both.
#[test]
fn a_date_edited_before_the_login_is_no_day_of_the_bank_after_a_merge() {
    for a_first in [false, true] {
        let (a, conn_a, _da) = setup();
        let (b, conn_b, _db) = setup();
        let mut bank = vec![on_day("01-01", -60_000), on_day("01-06", 10_000)];
        for v in [&a, &b] {
            let db = v.db().unwrap();
            db.execute_batch(
                "INSERT OR IGNORE INTO account_groups(name) VALUES ('Test');
                 INSERT INTO accounts(group_id, external_ref, name, iban, currency, kind)
                 VALUES ((SELECT id FROM account_groups LIMIT 1), 'moneymoney-db:1', 'Import',
                         'DE00000000001000000001', 'EUR', 'checking')",
            )
            .unwrap();
            for (n, t) in (1i64..).zip(&bank) {
                let fp = crate::importers::moneymoney_import::fingerprint(
                    &t.booking_date,
                    t.amount_cents,
                    "",
                    &t.counterparty,
                    "",
                );
                db.execute(
                    "INSERT INTO transactions(account_id, external_id, import_fp, booking_date,
                         value_date, amount_cents, currency, counterparty)
                     SELECT id, 'mm-' || ?1, ?2, ?3, ?3, ?4, 'EUR', ?5 FROM accounts",
                    rusqlite::params![n, fp, t.booking_date, t.amount_cents, t.counterparty],
                )
                .unwrap();
            }
        }
        let (account, refund): (i64, i64) = b
            .db()
            .unwrap()
            .query_row(
                "SELECT account_id, id FROM transactions WHERE amount_cents = 10000",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        let edited = crate::offline::ManualBookingSetup {
            booking_date: day(6),
            amount_cents: 10_000,
            counterparty: "Beispielladen".into(),
            purpose: String::new(),
            category_id: None,
            note: String::new(),
        };
        b.save_manual_booking(account, Some(refund), edited)
            .unwrap();
        fetch_since(&a, conn_a, &day(0), bank.clone());
        if a_first {
            merge_copy(&a, &b);
        }
        merge_copy(&b, &a);
        merge_copy(&a, &b);
        // `dated` leaves out the import's account, which the merge folded into the bank's
        for v in [&a, &b] {
            assert_eq!(dated(v).len(), 2, "{a_first}: {:?}", dated(v));
        }
        bank.push(on_day("02-10", 10_000));
        for (name, v, conn) in [("a", &a, conn_a), ("b", &b, conn_b)] {
            fetch_since(v, conn, &day(30), listed(&bank, &day(30)));
            assert_eq!(dated(v).len(), 3, "{name}, {a_first}: {:?}", dated(v));
        }
    }
}

/// A refund without a day of the bank keeps its row and note beside a new one that has one.
#[test]
fn an_undated_refund_keeps_its_note_beside_a_dated_one() {
    for undated_first in [false, true] {
        let (v, conn, _dir) = setup();
        let undated = |fetched: &str| {
            let mut b = on_day(fetched, 10_000);
            b.bank_dated = false;
            b
        };
        fetch_since(&v, conn, "2026-03-01", vec![undated("03-20")]);
        note_on(&v, "03-20", "ohne Tag");
        let mut listing = vec![on_day("03-28", 10_000), undated("04-02")];
        if undated_first {
            listing.reverse();
        }
        fetch_since(&v, conn, "2026-03-01", listing);
        assert_eq!(dated(&v), ["03-20 10000 ohne Tag", "03-28 10000"]);
    }
}

/// `date_ms` holds the bank's day only at midnight.
#[test]
fn a_date_stamp_is_no_day_of_the_bank() {
    let midnight = 1_767_657_600_000;
    assert_eq!(crate::dates::bank_day_ms(midnight), Some(midnight));
    for other in [0, midnight + 1, midnight - 1, -midnight] {
        assert_eq!(crate::dates::bank_day_ms(other), None);
    }
}

/// What the bank sends instead of a day is none, whatever the connector says.
#[test]
fn an_unreadable_date_is_no_day_of_the_bank() {
    let mut b = on_day("03-20", 10_000);
    assert_eq!(b.bank_day(), Some(b.booking_date.as_str()));
    for unreadable in ["offen", "0000-00-00", "2026-02-30", ""] {
        b.booking_date = unreadable.into();
        assert_eq!(b.bank_day(), None, "{unreadable}");
    }
}
