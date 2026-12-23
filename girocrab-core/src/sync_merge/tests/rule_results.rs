//! The category of a booking merges as one field: set by hand, set by a rule or empty
//! (#2957). A merge runs no rules itself. Invented data only.
use super::*;

/// A pair that knows the rule "Shop" -> Food on both sides; no rule has run yet.
fn pair_with_rule(tag: &str) -> (Arc<Vault>, Arc<Vault>, i64) {
    let (a, b) = booking_pair(tag);
    let rule = a.save_rule(plain_rule(cat(&a, "Food"), "Shop")).unwrap();
    merge(&b, &a);
    (a, b, rule)
}

/// Runs `setup` on a fresh pair, merges both ways (in both orders) and hands both vaults
/// to `check`.
fn each_order(tag: &str, setup: impl Fn(&Vault, &Vault, i64), check: impl Fn(&Vault)) {
    for a_first in [true, false] {
        let (a, b, rule) = pair_with_rule(tag);
        setup(&a, &b, rule);
        if a_first {
            both_ways(&a, &b);
        } else {
            both_ways(&b, &a);
        }
        check(&a);
        check(&b);
        assert_converged(&a, &b);
    }
}

#[test]
fn an_applied_rule_reaches_the_other_device() {
    each_order(
        "rr-apply",
        |a, _, rule| assert_eq!(a.apply_rule(rule, true).unwrap(), 1),
        |v| assert_eq!(bk_cat(v, 1), "Food/rule"),
    );
    each_order(
        "rr-apply-all",
        |a, _, _| assert_eq!(a.apply_rules(false).unwrap(), 1),
        |v| assert_eq!(bk_cat(v, 1), "Food/rule"),
    );
}

#[test]
fn a_rule_category_cleared_by_hand_is_cleared_on_the_other_device() {
    each_order(
        "rr-clear-rule",
        |a, b, _| {
            // as after a fetch on each device
            for v in [a, b] {
                v.apply_rules(true).unwrap();
            }
            a.set_transaction_category(1, None).unwrap();
        },
        |v| assert_eq!(bk_cat(v, 1), "-/none"),
    );
}

#[test]
fn a_hand_category_cleared_by_hand_is_not_refilled_by_the_merge() {
    each_order(
        "rr-clear-manual",
        |a, b, _| {
            a.set_transaction_category(1, Some(cat(a, "Fun"))).unwrap();
            merge(b, a);
            a.set_transaction_category(1, None).unwrap();
        },
        |v| assert_eq!(bk_cat(v, 1), "-/none"),
    );
}

/// "Alle Regeln anwenden" replaces and removes earlier rule results on both devices, but not
/// a category the user set by hand on the other device in the meantime.
#[test]
fn a_new_rule_run_replaces_rule_results_but_no_unsynced_hand_category() {
    let run_and_sync = |a: &Vault, b: &Vault| {
        a.apply_rules(true).unwrap();
        merge(b, a);
    };
    let rerun = |a: &Vault, rule: i64, pattern: &str| {
        a.save_rule(crate::models::Rule {
            id: rule,
            ..plain_rule(cat(a, "Fun"), pattern)
        })
        .unwrap();
        assert_eq!(a.apply_rules(false).unwrap(), 1);
    };
    each_order(
        "rr-replace",
        |a, b, rule| {
            run_and_sync(a, b);
            rerun(a, rule, "Shop");
        },
        |v| assert_eq!(bk_cat(v, 1), "Fun/rule"),
    );
    each_order(
        "rr-remove",
        |a, b, rule| {
            run_and_sync(a, b);
            rerun(a, rule, "Nirgends");
        },
        |v| assert_eq!(bk_cat(v, 1), "-/none"),
    );
    each_order(
        "rr-hand",
        |a, b, rule| {
            run_and_sync(a, b);
            b.set_transaction_category(1, Some(cat(b, "Food"))).unwrap();
            rerun(a, rule, "Shop");
        },
        |v| assert_eq!(bk_cat(v, 1), "Food/manual"),
    );
}

#[test]
fn a_deleted_rule_does_not_bring_its_category_back() {
    each_order(
        "rr-deleted-rule",
        |a, b, rule| {
            a.apply_rule(rule, true).unwrap();
            merge(b, a);
            a.delete_rule(rule).unwrap();
        },
        |v| assert_eq!(bk_cat(v, 1), "-/none"),
    );
}

/// Two devices fetched the same booking under different rules: both end with the same result.
#[test]
fn different_rule_results_converge() {
    each_order(
        "rr-differ",
        |a, b, _| {
            a.apply_rules(true).unwrap();
            let other = crate::models::Rule {
                priority: -1,
                ..plain_rule(cat(b, "Fun"), "Sho")
            };
            b.save_rule(other).unwrap();
            b.apply_rules(true).unwrap();
            assert_eq!(bk_cat(b, 1), "Fun/rule");
        },
        |v| assert!(bk_cat(v, 1).ends_with("/rule")),
    );
}

/// The parts of a split booking carry the categories: a rule result of the other device does
/// not land next to them, and it does not come back when the parts go.
#[test]
fn a_rule_result_does_not_land_on_a_split_booking() {
    each_order(
        "rr-split",
        |a, b, _| {
            a.apply_rules(true).unwrap();
            let parts = vec![split(None, -200), split(Some(cat(b, "Fun")), -300)];
            b.set_transaction_splits(1, parts).unwrap();
        },
        |v| {
            assert_eq!(bk_cat(v, 1), "-/none");
            assert_eq!(n(v, "SELECT count(*) FROM transaction_splits"), 2);
        },
    );
}

/// An amount edit evaluates the rule category again on the device it is made on (rules can
/// match amounts). The result for the old amount does not outlive it, however it is stamped.
#[test]
fn an_amount_edit_takes_its_rule_result_along() {
    use crate::models::{AccountKind, Rule};
    // B's result carries the stamp both devices know, or a later one (applied there again)
    for (later_ms, a_first) in [(0, true), (0, false), (60_000, true), (60_000, false)] {
        let dir = temp_dir("rr-amount");
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        let food = a
            .create_category("Food".into(), None, String::new(), String::new())
            .unwrap();
        a.save_rule(Rule {
            min_amount_cents: Some(-1000),
            ..plain_rule(food, "Shop")
        })
        .unwrap();
        let kasse = a
            .create_offline_account("Kasse".into(), AccountKind::Cash, "EUR".into(), 0)
            .unwrap();
        let booking = |amount_cents, category_id| ManualBookingSetup {
            booking_date: "2026-01-10".into(),
            amount_cents,
            counterparty: "Shop".into(),
            purpose: String::new(),
            category_id,
            note: String::new(),
        };
        let id = a
            .save_manual_booking(kasse, None, booking(-500, None))
            .unwrap();
        merge(&b, &a);
        let on_b = n(&b, "SELECT id FROM transactions");
        assert_eq!(bk_cat(&b, on_b), "Food/rule");
        exec(
            &b,
            &format!("UPDATE transactions SET category_ms = category_ms + {later_ms}"),
        );
        // the new amount is outside the rule's range
        a.save_manual_booking(kasse, Some(id), booking(-5000, Some(food)))
            .unwrap();
        if a_first {
            both_ways(&a, &b);
        } else {
            both_ways(&b, &a);
        }
        assert_eq!(bk_cat(&a, id), "-/none");
        assert_converged(&a, &b);
    }
}

/// The dropped result for the old amount leaves no stamp behind either: a category a third
/// device set by hand arrives, whichever device is merged first.
#[test]
fn a_dropped_rule_result_leaves_no_stamp_behind() {
    use crate::models::{AccountKind, Rule};
    for rule_first in [true, false] {
        let dir = temp_dir("rr-amount-stamp");
        let (a, b, c) = (open(&dir, "a.db"), open(&dir, "b.db"), open(&dir, "c.db"));
        let food = a
            .create_category("Food".into(), None, String::new(), String::new())
            .unwrap();
        a.create_category("Fun".into(), None, String::new(), String::new())
            .unwrap();
        a.save_rule(Rule {
            min_amount_cents: Some(-1000),
            ..plain_rule(food, "Shop")
        })
        .unwrap();
        let kasse = a
            .create_offline_account("Kasse".into(), AccountKind::Cash, "EUR".into(), 0)
            .unwrap();
        let booking = |amount_cents, category_id| ManualBookingSetup {
            booking_date: "2026-01-10".into(),
            amount_cents,
            counterparty: "Shop".into(),
            purpose: String::new(),
            category_id,
            note: String::new(),
        };
        let id = a
            .save_manual_booking(kasse, None, booking(-500, None))
            .unwrap();
        merge(&b, &a);
        merge(&c, &a);
        // A: a new amount outside the rule's range. B: a later result for the old amount.
        // C: a category by hand, stamped between the two.
        a.save_manual_booking(kasse, Some(id), booking(-5000, Some(food)))
            .unwrap();
        assert_eq!(bk_cat(&a, id), "-/none");
        exec(
            &b,
            "UPDATE transactions SET category_ms = category_ms + 60000",
        );
        let on_c = n(&c, "SELECT id FROM transactions");
        c.set_transaction_category(on_c, Some(cat(&c, "Fun")))
            .unwrap();
        for other in if rule_first { [&b, &c] } else { [&c, &b] } {
            merge(&a, other);
        }
        assert_eq!(bk_cat(&a, id), "Fun/manual", "rule first: {rule_first}");
    }
}

/// Folding two copies of a booking inside one vault keeps a newer rule result, too.
#[test]
fn folding_copies_keeps_a_newer_rule_result() {
    let (a, _, rule) = pair_with_rule("rr-fold");
    a.set_transaction_category(1, Some(cat(&a, "Fun"))).unwrap();
    let food = cat(&a, "Food");
    exec(
        &a,
        &format!(
            "UPDATE transactions SET category_ms = 100 WHERE id = 1;
             UPDATE transactions SET category_id = {food}, category_source = 'rule',
                    rule_id = {rule}, category_ms = 200 WHERE id = 2"
        ),
    );
    fold_booking_edits(&a.db().unwrap(), 1, 2).unwrap();
    assert_eq!(bk_cat(&a, 1), "Food/rule");
}

/// Rule results of a fetch carry no stamp. Folding fills an empty category with one, but does
/// not swap the kept booking's own result for the copy's.
#[test]
fn folding_unstamped_copies_only_fills_an_empty_category() {
    for (kept, copy, want) in [
        ("", "Food", "Food/rule"),
        ("Food", "", "Food/rule"),
        ("Food", "Fun", "Food/rule"),
        ("Fun", "Food", "Fun/rule"),
    ] {
        let (a, _, _) = pair_with_rule("rr-fold-unstamped");
        a.save_rule(plain_rule(cat(&a, "Fun"), "Kiosk")).unwrap();
        for (id, name) in [(1, kept), (2, copy)] {
            exec(
                &a,
                &format!(
                    "UPDATE transactions SET category_id = NULL, category_source = 'none',
                            rule_id = NULL, category_ms = 0 WHERE id = {id};
                     UPDATE transactions SET category_source = 'rule', category_id = c.id,
                            rule_id = (SELECT id FROM rules WHERE category_id = c.id)
                       FROM categories c WHERE c.name = '{name}' AND transactions.id = {id}"
                ),
            );
        }
        fold_booking_edits(&a.db().unwrap(), 1, 2).unwrap();
        assert_eq!(bk_cat(&a, 1), want, "kept {kept:?}, copy {copy:?}");
        let rule_fits = "SELECT count(*) FROM transactions t JOIN rules r
                          ON r.id = t.rule_id AND r.category_id = t.category_id WHERE t.id = 1";
        assert_eq!(n(&a, rule_fits), 1);
    }
}
