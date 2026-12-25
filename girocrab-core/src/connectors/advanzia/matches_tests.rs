use super::tests::{
    TRANSFER_HOLD, TRANSFER_POST, rows, setup, sync_matching, transaction_edits, transfer_category,
};

#[test]
fn advanzia_delayed_posting_requires_confirmation_and_preserves_a_cleared_note() {
    let (v, id, _dir) = setup();
    sync_matching(&v, id, &[TRANSFER_HOLD]);
    let hold = rows(&v)[0].0;
    let category = transfer_category(&v, "Held choice");
    v.set_transaction_category(hold, Some(category)).unwrap();
    v.update_transaction_note(hold, "test note".into()).unwrap();

    sync_matching(&v, id, &[]);
    sync_matching(&v, id, &[TRANSFER_POST]);
    let posting = rows(&v)[1].0;
    assert_eq!(transaction_edits(&v, posting), (None, String::new()));

    v.update_transaction_note(posting, "removed".into())
        .unwrap();
    v.update_transaction_note(posting, String::new()).unwrap();
    assert_eq!(v.advanzia_delayed_hold_match(posting).unwrap(), Some(hold));
    v.confirm_advanzia_delayed_hold(posting, hold).unwrap();
    assert_eq!(
        transaction_edits(&v, posting),
        (Some(category), String::new())
    );
    assert_eq!(transaction_edits(&v, hold), (None, "test note".into()));
    assert_eq!(v.advanzia_delayed_hold_match(posting).unwrap(), None);
    assert!(v.confirm_advanzia_delayed_hold(posting, hold).is_err());
}

#[test]
fn advanzia_delayed_match_excludes_discarded_holds_and_respects_cleared_categories() {
    for discarded in [false, true] {
        let (v, id, _dir) = setup();
        sync_matching(&v, id, &[TRANSFER_HOLD]);
        let hold = rows(&v)[0].0;
        let category = transfer_category(&v, "Held choice");
        v.set_transaction_category(hold, Some(category)).unwrap();
        v.update_transaction_note(hold, "test note".into()).unwrap();
        if discarded {
            v.discard_advanzia_hold(id, hold).unwrap();
        } else {
            sync_matching(&v, id, &[]);
        }
        sync_matching(&v, id, &[TRANSFER_POST]);
        let posting = rows(&v)[1].0;
        v.set_transaction_category(posting, Some(category)).unwrap();
        v.set_transaction_category(posting, None).unwrap();

        if discarded {
            assert_eq!(v.advanzia_delayed_hold_match(posting).unwrap(), None);
            assert!(v.confirm_advanzia_delayed_hold(posting, hold).is_err());
        } else {
            v.confirm_advanzia_delayed_hold(posting, hold).unwrap();
            assert_eq!(transaction_edits(&v, posting), (None, "test note".into()));
        }
        assert_eq!(transaction_edits(&v, hold).0, Some(category));
    }
}

#[test]
fn advanzia_delayed_match_requires_a_unique_hold_even_if_only_one_has_edits() {
    let (v, id, _dir) = setup();
    let duplicate = ("PENDING", "second-hold", TRANSFER_HOLD.2);
    sync_matching(&v, id, &[TRANSFER_HOLD, duplicate]);
    let hold = rows(&v)[0].0;
    v.update_transaction_note(hold, "test note".into()).unwrap();

    sync_matching(&v, id, &[]);
    sync_matching(&v, id, &[TRANSFER_POST]);
    let posting = rows(&v)[2].0;
    assert_eq!(v.advanzia_delayed_hold_match(posting).unwrap(), None);
    assert!(v.confirm_advanzia_delayed_hold(posting, hold).is_err());
    assert_eq!(transaction_edits(&v, posting), (None, String::new()));
}
