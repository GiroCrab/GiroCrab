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
