use super::*;
use crate::loans::tests::{setup, temp_vault};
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
