use super::*;
use crate::loans::tests::{balance, seed, setup, temp_vault};
use crate::models::AccountKind;

fn offline(v: &Vault) -> i64 {
    v.create_offline_loan("Hausdarlehen".into(), "EUR".into(), 200_000_00, 150_000_00)
        .unwrap()
}

fn row(v: &Vault, id: i64) -> Option<(String, i64)> {
    stored(&v.db().unwrap(), id).unwrap()
}

fn set_stamp(v: &Vault, id: i64, ms: i64) {
    v.db()
        .unwrap()
        .execute(
            "UPDATE loan_match_rules SET updated_ms = ?2 WHERE account_id = ?1",
            params![id, ms],
        )
        .unwrap();
}

#[test]
fn an_offline_loan_stores_reads_and_clears_its_expression() {
    let (v, _d) = temp_vault();
    let id = offline(&v);
    assert_eq!(v.loan_match_expr(id).unwrap(), "");
    v.set_loan_match_expr(id, String::new()).unwrap();
    assert_eq!(row(&v, id), None);
    assert!(v.set_loan_match_expr(id, "(Autobank".into()).is_err());
    v.set_loan_match_expr(id, " Autobank ".into()).unwrap();
    assert_eq!(v.loan_match_expr(id).unwrap(), "Autobank");
    assert!(!is_manual_loan(&v.db().unwrap(), id).unwrap());
    let s1 = row(&v, id).unwrap().1;
    v.set_loan_match_expr(id, "Autobank".into()).unwrap();
    assert_eq!(row(&v, id).unwrap().1, s1);
    // clearing keeps a row with a newer stamp, so it travels
    v.set_loan_match_expr(id, String::new()).unwrap();
    let (expr, s2) = row(&v, id).unwrap();
    assert_eq!((expr.as_str(), s2 > s1), ("", true));
}

#[test]
fn a_manual_loan_keeps_its_expression_in_the_setup() {
    let (v, _d) = temp_vault();
    let id = v
        .create_manual_loan(setup("2026-08-01", 8_400_00, None, "Autobank"))
        .unwrap();
    assert_eq!(v.loan_match_expr(id).unwrap(), "Autobank");
    assert!(matches!(
        v.set_loan_match_expr(id, "Hausbank".into()),
        Err(CoreError::InvalidInput { .. })
    ));
    assert_eq!(row(&v, id), None);
    let cash = v
        .create_offline_account("Kasse".into(), AccountKind::Cash, "EUR".into(), 0)
        .unwrap();
    for r in [
        v.set_loan_match_expr(cash, "Autobank".into()),
        v.loan_match_expr(cash).map(|_| ()),
    ] {
        assert!(matches!(r, Err(CoreError::NotFound { .. })));
    }
}

fn merge(into: &Vault, from: &crate::test_support::TempDir) {
    let p = from.join("loans.db").to_string_lossy().to_string();
    into.merge_other_vault(p, vec![7u8; 32]).unwrap();
}

#[test]
fn the_newer_expression_wins_a_merge_and_clearing_travels() {
    let (a, pa) = temp_vault();
    let ida = offline(&a);
    a.set_loan_match_expr(ida, "Autobank".into()).unwrap();
    set_stamp(&a, ida, 100);
    let (b, pb) = temp_vault();
    merge(&b, &pa);
    let idb: i64 = b
        .db()
        .unwrap()
        .query_row(
            "SELECT id FROM accounts WHERE name = 'Hausdarlehen' AND deleted_ms IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(row(&b, idb), Some(("Autobank".into(), 100)));

    b.set_loan_match_expr(idb, String::new()).unwrap();
    set_stamp(&b, idb, 200);
    merge(&a, &pb);
    assert_eq!(row(&a, ida), Some((String::new(), 200)));
    // an older row does not bring the expression back
    merge(&b, &pa);
    assert_eq!(row(&b, idb), Some((String::new(), 200)));

    // equal stamps keep each side's own row
    a.set_loan_match_expr(ida, "Hausbank".into()).unwrap();
    set_stamp(&a, ida, 200);
    merge(&b, &pa);
    assert_eq!(row(&b, idb), Some((String::new(), 200)));
}

fn links(v: &Vault) -> Vec<(i64, i64, bool)> {
    let mut l: Vec<_> = v
        .list_loan_links()
        .unwrap()
        .into_iter()
        .map(|l| (l.transaction_id, l.loan_account_id, l.by_rule))
        .collect();
    l.sort();
    l
}

#[test]
fn the_expression_links_payments_and_leaves_the_balance() {
    let (v, _d) = temp_vault();
    let (_, rates, _) = seed(&v);
    let id = offline(&v);
    let before = balance(&v, id);
    v.set_loan_match_expr(id, "Kreditvertrag".into()).unwrap();
    let want: Vec<_> = rates.iter().map(|r| (*r, id, true)).collect();
    assert_eq!(links(&v), want);
    assert_eq!(balance(&v, id), before);

    // unlinked by hand, a payment stays out
    v.set_booking_loan(rates[0], None).unwrap();
    v.set_loan_match_expr(id, "Autobank".into()).unwrap();
    assert_eq!(links(&v), want[1..]);
    // a cleared expression takes its links away
    v.set_loan_match_expr(id, String::new()).unwrap();
    assert!(links(&v).is_empty());
}

#[test]
fn a_payment_several_loans_match_stays_open() {
    let (v, _d) = temp_vault();
    let (_, rates, _) = seed(&v);
    let manual = v
        .create_manual_loan(setup("2026-07-01", 8_400_00, None, "Kreditvertrag"))
        .unwrap();
    let id = offline(&v);
    // the manual loan took them first: a new expression leaves its links
    v.set_loan_match_expr(id, "Autobank".into()).unwrap();
    let manual_links: Vec<_> = rates.iter().map(|r| (*r, manual, true)).collect();
    assert_eq!(links(&v), manual_links);

    // re-derived, they match both and stay open, also for the manual loan
    v.update_manual_loan(manual, setup("2026-07-01", 8_400_00, None, "Kreditvertrag"))
        .unwrap();
    assert!(links(&v).is_empty());
    assert_eq!(balance(&v, manual).0, -8_400_00);
    // the user decides by hand
    v.set_booking_loan(rates[0], Some(id)).unwrap();
    assert_eq!(links(&v), vec![(rates[0], id, false)]);
}

fn manual(v: &Vault, expr: &str) -> i64 {
    v.create_manual_loan(setup("2026-07-01", 8_400_00, None, expr))
        .unwrap()
}

fn save(v: &Vault, id: i64, expr: &str) {
    v.update_manual_loan(id, setup("2026-07-01", 8_400_00, None, expr))
        .unwrap();
}

fn loan_of(v: &Vault, booking: i64) -> Option<i64> {
    let l = links(v).into_iter().find(|l| l.0 == booking);
    l.map(|l| l.1)
}

#[test]
fn a_payment_two_manual_loans_match_stays_open() {
    let (v, _d) = temp_vault();
    let (_, rates, _) = seed(&v);
    let a = manual(&v, "Kreditvertrag");
    let b = manual(&v, "Autobank");
    // existing links stay until their loan is saved
    let of_a: Vec<_> = rates.iter().map(|r| (*r, a, true)).collect();
    assert_eq!(links(&v), of_a);
    save(&v, a, "Kreditvertrag");
    assert!(links(&v).is_empty());
    assert_eq!(balance(&v, a).0, -8_400_00);
    assert_eq!(balance(&v, b).0, -8_400_00);

    // a link by hand survives saving either loan
    v.set_booking_loan(rates[0], Some(b)).unwrap();
    save(&v, a, "Kreditvertrag");
    save(&v, b, "Autobank");
    assert_eq!(links(&v), vec![(rates[0], b, false)]);
    assert_eq!(balance(&v, a).0, -8_400_00);
    assert_eq!(balance(&v, b).0, -8_100_00);

    // once only one loan matches, it gets the open payments
    save(&v, b, "Hausbank");
    assert_eq!(links(&v), vec![(rates[0], b, false), of_a[1], of_a[2]]);
}

#[test]
fn a_payment_unlinked_from_one_of_several_matching_loans_stays_open() {
    let (v, _d) = temp_vault();
    let (_, rates, _) = seed(&v);
    let a = manual(&v, "Kreditvertrag");
    let b = manual(&v, "Autobank");
    v.set_booking_loan(rates[0], None).unwrap();
    assert_eq!(loan_of(&v, rates[0]), None);
    v.apply_rules(false).unwrap();
    save(&v, b, "Autobank");
    assert_eq!(loan_of(&v, rates[0]), None);
    assert_eq!(balance(&v, b).0, -8_400_00);
    let s = setup("2026-07-01", 8_400_00, None, "Autobank");
    let preview = v.preview_manual_loan(Some(b), s, 10).unwrap();
    assert_eq!(preview.match_count, 0);

    // the user can still link it by hand, and take that back
    v.set_booking_loan(rates[0], Some(b)).unwrap();
    v.apply_rules(false).unwrap();
    assert_eq!(loan_of(&v, rates[0]), Some(b));
    v.set_booking_loan(rates[0], None).unwrap();
    assert_eq!(loan_of(&v, rates[0]), None);

    // unlinked from a loan that does not match, it goes to the only one that does
    save(&v, b, "Hausbank");
    v.set_booking_loan(rates[0], Some(b)).unwrap();
    v.set_booking_loan(rates[0], None).unwrap();
    assert_eq!(loan_of(&v, rates[0]), Some(a));
}

#[test]
fn an_unlinked_payment_stays_open_between_a_manual_and_an_offline_loan() {
    let (v, _d) = temp_vault();
    let (_, rates, _) = seed(&v);
    let a = manual(&v, "Kreditvertrag");
    let id = offline(&v);
    v.set_loan_match_expr(id, "Autobank".into()).unwrap();
    for (rate, loan) in [(rates[0], a), (rates[1], id)] {
        v.set_booking_loan(rate, Some(loan)).unwrap();
        v.set_booking_loan(rate, None).unwrap();
        v.apply_rules(false).unwrap();
        assert_eq!(loan_of(&v, rate), None);
    }
}

#[test]
fn an_archived_loan_keeps_only_payments_unlinked_from_it_open() {
    for archive_first in [true, false] {
        let (v, _d) = temp_vault();
        let (_, rates, _) = seed(&v);
        let a = manual(&v, "Kreditvertrag");
        let b = manual(&v, "Autobank");
        if archive_first {
            v.set_account_archived(a, true).unwrap();
        }
        v.set_booking_loan(rates[0], None).unwrap();
        v.set_account_archived(a, true).unwrap();
        v.apply_rules(false).unwrap();
        assert_eq!(loan_of(&v, rates[0]), None);
        save(&v, a, "Hausbank");
        assert_eq!(loan_of(&v, rates[0]), Some(b));
    }

    // any other payment goes to the only active loan that matches
    let (v, _d) = temp_vault();
    let a = manual(&v, "Kreditvertrag");
    v.set_account_archived(a, true).unwrap();
    let (_, rates, _) = seed(&v);
    let s = setup("2026-07-01", 8_400_00, None, "Autobank");
    let preview = v.preview_manual_loan(None, s, 10).unwrap();
    assert_eq!(preview.match_count, 3);
    let b = manual(&v, "Autobank");
    let of_b: Vec<_> = rates.iter().map(|r| (*r, b, true)).collect();
    assert_eq!(links(&v), of_b);
}

fn named(v: &Vault, name: &str, balance: i64, expr: &str) -> i64 {
    let mut s = setup("2026-07-01", balance, None, expr);
    s.name = name.into();
    v.create_manual_loan(s).unwrap()
}

/// A vault with the three rates and an archived loan ("Alt", 8,400.00) that got them by rule.
fn with_archived_loan() -> (std::sync::Arc<Vault>, crate::test_support::TempDir) {
    let (v, p) = temp_vault();
    seed(&v);
    let alt = named(&v, "Alt", 8_400_00, "Autobank");
    v.set_account_archived(alt, true).unwrap();
    (v, p)
}

/// The links of all bookings, exclusions included: booking key, loan name, source.
fn stored_links(v: &Vault) -> Vec<(String, String, String)> {
    v.db()
        .unwrap()
        .prepare(
            "SELECT t.external_id, a.name, l.source FROM loan_links l
               JOIN transactions t ON t.id = l.transaction_id
               JOIN accounts a ON a.id = l.loan_account_id ORDER BY 1",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// The three rates' links from (loan, source).
fn rates_to(l: [(&str, &str); 3]) -> Vec<(String, String, String)> {
    (0..3)
        .map(|i| (format!("r{i}"), l[i].0.into(), l[i].1.into()))
        .collect()
}

/// The loans by name: archived, balance.
fn loans(v: &Vault) -> Vec<(String, bool, i64)> {
    v.db()
        .unwrap()
        .prepare(
            "SELECT name, archived_unix IS NOT NULL, balance_cents FROM accounts
              WHERE kind = 'loan' AND deleted_ms IS NULL ORDER BY name",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn loan_id(v: &Vault, name: &str) -> i64 {
    let sql = "SELECT id FROM accounts WHERE name = ?1 AND deleted_ms IS NULL";
    let db = v.db().unwrap();
    db.query_row(sql, [name], |r| r.get(0)).unwrap()
}

fn booking(v: &Vault, key: &str) -> i64 {
    let sql = "SELECT id FROM transactions WHERE external_id = ?1";
    let db = v.db().unwrap();
    db.query_row(sql, [key], |r| r.get(0)).unwrap()
}

const ALT: (&str, &str) = ("Alt", "rule");
const NEU: (&str, &str) = ("Neu", "rule");

#[test]
fn a_device_merged_before_and_after_archiving_shows_the_same_payments() {
    let (a, pa) = temp_vault();
    seed(&a);
    let alt = named(&a, "Alt", 8_400_00, "Autobank");
    let (b, _pb) = temp_vault();
    merge(&b, &pa);
    a.set_account_archived(alt, true).unwrap();
    merge(&b, &pa);
    for v in [&a, &b] {
        assert_eq!(stored_links(v), rates_to([ALT; 3]));
        assert_eq!(loans(v), [("Alt".into(), true, -7_500_00)]);
    }
}

#[test]
fn a_device_first_merged_after_archiving_gets_the_payments() {
    let (a, pa) = with_archived_loan();
    let (b, pb) = temp_vault();
    for (into, from) in [(&b, &pa), (&b, &pa), (&a, &pb)] {
        merge(into, from);
        assert_eq!(stored_links(into), rates_to([ALT; 3]));
        assert_eq!(loans(into), [("Alt".into(), true, -7_500_00)]);
    }
}

#[test]
fn an_archived_offline_loan_keeps_its_payments_on_another_device() {
    let (a, pa) = temp_vault();
    seed(&a);
    let id = offline(&a);
    a.set_loan_match_expr(id, "Autobank".into()).unwrap();
    a.set_account_archived(id, true).unwrap();
    let (b, _pb) = temp_vault();
    merge(&b, &pa);
    assert_eq!(stored_links(&b), rates_to([("Hausdarlehen", "rule"); 3]));
    assert_eq!(loans(&b), loans(&a));
}

#[test]
fn an_active_loan_does_not_get_the_payments_of_an_archived_one() {
    // the active loan comes from the other device, or is here already and has the payments
    for linked_before in [false, true] {
        let (a, pa) = temp_vault();
        seed(&a);
        let (b, pb) = temp_vault();
        if linked_before {
            merge(&b, &pa);
            named(&b, "Neu", 5_000_00, "Kreditvertrag");
            assert_eq!(stored_links(&b), rates_to([NEU; 3]));
        }
        let alt = named(&a, "Alt", 8_400_00, "Autobank");
        a.set_account_archived(alt, true).unwrap();
        if !linked_before {
            named(&a, "Neu", 5_000_00, "Kreditvertrag");
        }
        for (into, from) in [(&b, &pa), (&a, &pb), (&b, &pa)] {
            merge(into, from);
            assert_eq!(stored_links(into), rates_to([ALT; 3]));
            let want = [
                ("Alt".into(), true, -7_500_00),
                ("Neu".into(), false, -5_000_00),
            ];
            assert_eq!(loans(into), want);
        }
    }
}

#[test]
fn decisions_by_hand_and_splits_beat_the_links_of_an_archived_loan() {
    let (a, pa) = temp_vault();
    seed(&a);
    let (b, _pb) = temp_vault();
    merge(&b, &pa);
    let neu = named(&b, "Neu", 5_000_00, "Kreditvertrag");
    b.set_booking_loan(booking(&b, "r0"), Some(neu)).unwrap();
    b.set_booking_loan(booking(&b, "r1"), None).unwrap();
    let alt = named(&a, "Alt", 8_400_00, "Autobank");
    a.set_account_archived(alt, true).unwrap();
    merge(&b, &pa);
    let by_hand = [("Neu", "manual"), ("Neu", "excluded"), ALT];
    assert_eq!(stored_links(&b), rates_to(by_hand));

    let part = |amount_cents| crate::models::TransactionSplitInput {
        uuid: None,
        category_id: None,
        amount_cents,
        note: String::new(),
    };
    b.set_transaction_splits(booking(&b, "r2"), vec![part(-100_00), part(-200_00)])
        .unwrap();
    merge(&b, &pa);
    assert_eq!(stored_links(&b), rates_to(by_hand)[..2]);
}

#[test]
fn payments_of_an_active_loan_are_still_derived() {
    // two active loans match on this device: open, whatever the other one linked
    let (a, pa) = temp_vault();
    seed(&a);
    named(&a, "Alt", 8_400_00, "Autobank");
    let (b, _pb) = temp_vault();
    named(&b, "Neu", 5_000_00, "Kreditvertrag");
    merge(&b, &pa);
    assert_eq!(stored_links(&b), []);

    // archived on the other device, active again here
    let (a, pa) = with_archived_loan();
    let (b, _pb) = temp_vault();
    merge(&b, &pa);
    let alt = loan_id(&b, "Alt");
    b.set_account_archived(alt, false).unwrap();
    save(&b, alt, "Hausbank");
    merge(&b, &pa);
    assert_eq!(stored_links(&b), []);
    assert_eq!(stored_links(&a), rates_to([ALT; 3]));
}

#[test]
fn two_archived_loans_keep_their_payments_until_the_user_decides() {
    let (a, pa) = temp_vault();
    seed(&a);
    let (b, pb) = temp_vault();
    merge(&b, &pa);
    for (v, name, expr) in [(&a, "Alt", "Autobank"), (&b, "Neu", "Kreditvertrag")] {
        let id = named(v, name, 8_400_00, expr);
        v.set_account_archived(id, true).unwrap();
    }
    for (into, from) in [(&b, &pa), (&a, &pb), (&b, &pa), (&a, &pb)] {
        merge(into, from);
        assert_eq!(stored_links(&a), rates_to([ALT; 3]));
        assert_eq!(stored_links(&b), rates_to([NEU; 3]));
    }

    let neu = loan_id(&a, "Neu");
    a.set_booking_loan(booking(&a, "r0"), Some(neu)).unwrap();
    for (into, from) in [(&b, &pa), (&a, &pb)] {
        merge(into, from);
        assert_eq!(stored_links(&a), rates_to([("Neu", "manual"), ALT, ALT]));
        assert_eq!(stored_links(&b), rates_to([("Neu", "manual"), NEU, NEU]));
    }
}
