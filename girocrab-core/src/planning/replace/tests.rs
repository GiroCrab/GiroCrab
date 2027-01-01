use std::sync::Arc;

use super::{CategoryReplacement, CategoryTarget};
use crate::error::CoreError;
use crate::models::TransactionSplitInput;
use crate::vault::Vault;

fn vault() -> (Arc<Vault>, crate::test_support::TempDir) {
    let dir = crate::test_support::TempDir::new("split-replace");
    let v = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7; 32]).unwrap();
    v.db()
        .unwrap()
        .execute_batch(
            "INSERT INTO account_groups(id, name) VALUES (900, 'G');
             INSERT INTO bank_connections(id, connector, display_name) VALUES (900, 'fints', 'Bank');
             INSERT INTO accounts(id, connection_id, group_id, external_ref, name)
             VALUES (1, 900, 900, 'x', 'Giro');
             INSERT INTO categories(id, name, uuid) VALUES (900, 'Haushalt', 'h');
             INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents) VALUES
                (1, 1, 'a', '2026-11-01', -3000), (2, 1, 'b', '2026-11-02', -500),
                (3, 1, 'c', '2026-11-03', 1000);",
        )
        .unwrap();
    (v, dir)
}

fn split(v: &Vault, id: i64, parts: &[(i64, &str)]) {
    let parts = parts
        .iter()
        .map(|(amount_cents, note)| TransactionSplitInput {
            uuid: None,
            category_id: None,
            amount_cents: *amount_cents,
            note: (*note).into(),
        })
        .collect();
    v.set_transaction_splits(id, parts).unwrap();
}

/// Parts and category of a booking.
fn stored(v: &Vault, id: i64) -> (usize, Option<i64>) {
    let category = v
        .db()
        .unwrap()
        .query_row(
            "SELECT category_id FROM transactions WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    (v.list_transaction_splits(id).unwrap().len(), category)
}

fn flags(r: &CategoryReplacement) -> (u32, bool, bool, bool) {
    (r.split_count, r.notes, r.refunds, r.loans)
}

#[test]
fn the_question_names_notes_and_refunds() {
    let (v, _dir) = vault();
    let of = |ids: &[i64]| flags(&v.category_replacement(ids.to_vec()).unwrap());
    assert_eq!(of(&[1, 2]), (0, false, false, false));
    split(&v, 1, &[(-1000, ""), (-2000, "")]);
    assert_eq!(of(&[1, 2]), (1, false, false, false));
    split(&v, 2, &[(-100, "Geschenk"), (-400, "")]);
    assert_eq!(of(&[1, 2]), (2, true, false, false));

    let part = v.list_transaction_splits(1).unwrap()[0].uuid.clone();
    v.link_refund(3, String::new(), 1, part).unwrap();
    assert_eq!(of(&[1]), (1, false, true, false));
    // it does go with the split
    let shown = v.category_replacement(vec![1]).unwrap().targets;
    v.replace_splits_with_category(shown, None).unwrap();
    assert!(v.refund_links(1).unwrap().iter().all(|l| l.inactive));

    let loan = v
        .create_manual_loan(crate::loans::LoanSetup {
            name: "Autokredit".into(),
            original_cents: None,
            anchor_date: "2026-10-01".into(),
            anchor_balance_cents: 100_000,
            interest_rate_ppm: None,
            match_expr: String::new(),
        })
        .unwrap();
    split(&v, 1, &[(-1000, ""), (-2000, "")]);
    let part = v.list_transaction_splits(1).unwrap()[1].uuid.clone();
    v.set_split_part_loan(1, part, Some(loan)).unwrap();
    assert_eq!(of(&[1]), (1, false, false, true));
}

#[test]
fn a_confirmed_replacement_categorises_all_bookings() {
    let (v, _dir) = vault();
    split(&v, 1, &[(-1000, ""), (-2000, "")]);
    let shown = v.category_replacement(vec![2, 1]).unwrap();
    v.replace_splits_with_category(shown.targets.clone(), Some(900))
        .unwrap();
    assert_eq!(stored(&v, 1), (0, Some(900)));
    assert_eq!(stored(&v, 2), (0, Some(900)));
    // the confirmation is used up
    assert!(v.replace_splits_with_category(shown.targets, None).is_err());
}

/// A drag may name a booking twice.
#[test]
fn a_booking_named_twice_counts_once() {
    let (v, _dir) = vault();
    split(&v, 1, &[(-1000, ""), (-2000, "")]);
    let shown = v.category_replacement(vec![1, 2, 1]).unwrap();
    assert_eq!((shown.split_count, shown.targets.len()), (1, 2));
    // also when a long selection is read in several steps
    let long: Vec<i64> = [1].into_iter().chain(1000..1600).chain([1]).collect();
    let again = v.category_replacement(long).unwrap();
    assert_eq!(again.targets[0], shown.targets[0]);
    // naming it again without a state does not get around the check
    let mut twice = shown.targets.clone();
    twice.push(CategoryTarget {
        transaction_id: 1,
        split_state: String::new(),
    });
    assert!(v.replace_splits_with_category(twice, Some(900)).is_err());
    assert_eq!(stored(&v, 1), (2, None));
    v.replace_splits_with_category(shown.targets, Some(900))
        .unwrap();
    assert_eq!(stored(&v, 1), (0, Some(900)));
}

/// The booking of 0 € fails after the others were written.
#[test]
fn an_error_half_way_keeps_every_split() {
    let (v, _dir) = vault();
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents)
             VALUES (4, 1, 'd', '2026-11-04', 0)",
            [],
        )
        .unwrap();
    split(&v, 1, &[(-1000, ""), (-2000, "")]);
    split(&v, 4, &[(-100, ""), (100, "")]);
    let shown = v.category_replacement(vec![1, 2, 4]).unwrap().targets;
    assert!(v.replace_splits_with_category(shown, Some(900)).is_err());
    assert_eq!(
        [1, 2, 4].map(|id| stored(&v, id)),
        [(2, None), (0, None), (2, None)]
    );
}

/// #4049: a sync changes one of several bookings while the question is open.
#[test]
fn a_changed_split_keeps_every_booking_as_it_is() {
    let (v, _dir) = vault();
    split(&v, 1, &[(-1000, ""), (-2000, "")]);
    let targets = || v.category_replacement(vec![2, 1]).unwrap().targets;
    let changed = |shown| {
        let before = (stored(&v, 1), stored(&v, 2));
        assert!(matches!(
            v.replace_splits_with_category(shown, Some(900)),
            Err(CoreError::InvalidInput { .. })
        ));
        assert_eq!((stored(&v, 1), stored(&v, 2)), before);
    };
    let shown = targets();
    split(&v, 1, &[(-1000, "vom iPhone"), (-2000, "")]);
    changed(shown);
    // also one that had no parts when the user was asked
    let shown = targets();
    split(&v, 2, &[(-100, ""), (-400, "")]);
    changed(shown);
}

#[test]
fn a_deleted_category_keeps_the_split() {
    let (v, _dir) = vault();
    split(&v, 1, &[(-1000, ""), (-2000, "")]);
    let shown = v.category_replacement(vec![1]).unwrap().targets;
    assert!(v.replace_splits_with_category(shown, Some(901)).is_err());
    assert_eq!(stored(&v, 1), (2, None));
}
