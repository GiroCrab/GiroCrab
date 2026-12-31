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
