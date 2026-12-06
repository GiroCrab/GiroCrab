use super::*;
use crate::loans::tests::{balance, setup, temp_vault};
use crate::models::AccountKind;

fn manual(v: &Vault, ppm: Option<i64>) -> i64 {
    v.create_manual_loan(setup("2026-08-01", 8_400_00, ppm, ""))
        .unwrap()
}

/// A loan account delivered by a bank connection (no `loan_terms` row).
fn bank_loan(v: &Vault) -> i64 {
    let db = v.db().unwrap();
    db.execute("INSERT INTO account_groups(name) VALUES ('G')", [])
        .unwrap();
    let g = db.last_insert_rowid();
    db.execute(
        "INSERT INTO accounts(group_id, external_ref, name, kind, iban, balance_cents, balance_date)
         VALUES (?1, 'bank-loan', 'Bankdarlehen', 'loan', 'DE02120300000000202051', -5000000, '2026-09-01')",
        [g],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn terms() -> LoanConditions {
    LoanConditions {
        interest_rate_ppm: Some(34_500),
        repayment_rate_ppm: None,
        payment_cents: Some(1_250_00),
        fixed_until: Some("2031-06-30".into()),
    }
}

fn stamp(v: &Vault, id: i64) -> i64 {
    v.db()
        .unwrap()
        .query_row(
            "SELECT updated_ms FROM loan_conditions WHERE account_id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
}

fn not_found<T: std::fmt::Debug>(r: Result<T, CoreError>) -> bool {
    matches!(r, Err(CoreError::NotFound { .. }))
}

#[test]
fn invalid_conditions_are_rejected() {
    let (v, _d) = temp_vault();
    let id = bank_loan(&v);
    let with = |f: fn(&mut LoanConditions)| {
        let mut c = LoanConditions::default();
        f(&mut c);
        c
    };
    let bad: [LoanConditions; 8] = [
        with(|c| c.interest_rate_ppm = Some(-1)),
        with(|c| c.interest_rate_ppm = Some(MAX_RATE_PPM + 1)),
        with(|c| c.repayment_rate_ppm = Some(-1)),
        with(|c| c.repayment_rate_ppm = Some(MAX_RATE_PPM + 1)),
        with(|c| c.payment_cents = Some(0)),
        with(|c| c.payment_cents = Some(-5)),
        // payment and repayment rate together
        with(|c| (c.payment_cents, c.repayment_rate_ppm) = (Some(1_000), Some(20_000))),
        with(|c| c.fixed_until = Some("2025-02-29".into())),
    ];
    for c in bad {
        assert!(v.set_loan_conditions(id, c.clone()).is_err(), "{c:?}");
    }
    for d in [
        "2100-02-29",
        "2025-13-01",
        "2031-06-30x",
        "30.06.2031",
        "",
        " 2031-6-30",
        "+031-06-30",
        "-031-06-30",
    ] {
        let c = LoanConditions {
            fixed_until: Some(d.into()),
            ..Default::default()
        };
        assert!(v.set_loan_conditions(id, c).is_err(), "{d}");
    }
    for d in ["2024-02-29", "2000-02-29", "2019-01-01"] {
        let c = LoanConditions {
            fixed_until: Some(d.into()),
            ..Default::default()
        };
        v.set_loan_conditions(id, c.clone()).unwrap();
        assert_eq!(v.loan_conditions(id).unwrap(), c);
    }
}

#[test]
fn zero_rates_mean_none() {
    let (v, _d) = temp_vault();
    let id = bank_loan(&v);
    let c = LoanConditions {
        interest_rate_ppm: Some(0),
        repayment_rate_ppm: Some(0),
        payment_cents: Some(900_00),
        fixed_until: None,
    };
    v.set_loan_conditions(id, c).unwrap();
    let c = v.loan_conditions(id).unwrap();
    assert_eq!((c.interest_rate_ppm, c.repayment_rate_ppm), (None, None));
    assert_eq!(c.payment_cents, Some(900_00));
}

#[test]
fn bank_and_offline_loans_store_conditions_without_becoming_manual() {
    let (v, _d) = temp_vault();
    let id = bank_loan(&v);
    assert_eq!(v.loan_conditions(id).unwrap(), LoanConditions::default());
    v.set_loan_conditions(id, terms()).unwrap();
    assert_eq!(v.loan_conditions(id).unwrap(), terms());
    assert_eq!(balance(&v, id), (-5_000_000, "2026-09-01".into(), None));
    assert!(v.list_manual_loans().unwrap().is_empty());
    let offline = v
        .create_offline_loan("Modernisierung".into(), "EUR".into(), 100_000, 50_000)
        .unwrap();
    v.set_loan_conditions(offline, terms()).unwrap();
    assert_eq!(v.loan_conditions(offline).unwrap(), terms());
}

#[test]
fn manual_loan_rate_comes_from_its_setup() {
    let (v, _d) = temp_vault();
    let id = manual(&v, Some(29_900));
    let before = format!("{:?}", (balance(&v, id), v.list_manual_loans().unwrap()));
    assert_eq!(
        v.loan_conditions(id).unwrap().interest_rate_ppm,
        Some(29_900)
    );
    let other = LoanConditions {
        interest_rate_ppm: Some(30_000),
        ..terms()
    };
    assert!(v.set_loan_conditions(id, other).is_err());
    let same = LoanConditions {
        interest_rate_ppm: Some(29_900),
        ..terms()
    };
    v.set_loan_conditions(id, same.clone()).unwrap();
    assert_eq!(v.loan_conditions(id).unwrap(), same);
    assert_eq!(
        format!("{:?}", (balance(&v, id), v.list_manual_loans().unwrap())),
        before
    );
    // The rate is not stored twice.
    let stored: Option<i64> = v
        .db()
        .unwrap()
        .query_row(
            "SELECT interest_rate_ppm FROM loan_conditions WHERE account_id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, None);
    // Without a rate in the setup only `None` is accepted.
    let free = manual(&v, None);
    assert!(v.set_loan_conditions(free, terms()).is_err());
    let none = LoanConditions {
        interest_rate_ppm: None,
        ..terms()
    };
    v.set_loan_conditions(free, none.clone()).unwrap();
    assert_eq!(v.loan_conditions(free).unwrap(), none);
}

#[test]
fn only_live_loan_accounts_have_conditions() {
    let (v, _d) = temp_vault();
    assert!(not_found(v.loan_conditions(4711)));
    let cash = v
        .create_offline_account("Kasse".into(), AccountKind::Cash, "EUR".into(), 0)
        .unwrap();
    assert!(not_found(v.set_loan_conditions(cash, terms())));
    let id = manual(&v, Some(34_500));
    v.set_loan_conditions(id, terms()).unwrap();
    v.set_account_kind(id, AccountKind::Cash).unwrap();
    assert!(not_found(v.loan_conditions(id)));
    assert!(not_found(v.set_loan_conditions(id, terms())));
    v.set_account_kind(id, AccountKind::Loan).unwrap();
    v.set_account_archived(id, true).unwrap();
    v.delete_account(id).unwrap();
    assert!(not_found(v.loan_conditions(id)));
}

#[test]
fn clearing_keeps_a_newer_stamp_and_equal_values_write_nothing() {
    let (v, _d) = temp_vault();
    let id = bank_loan(&v);
    let empty = LoanConditions::default();
    v.set_loan_conditions(id, empty.clone()).unwrap();
    let rows: i64 = v
        .db()
        .unwrap()
        .query_row("SELECT COUNT(*) FROM loan_conditions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
    v.set_loan_conditions(id, terms()).unwrap();
    let s1 = stamp(&v, id);
    v.set_loan_conditions(id, terms()).unwrap();
    assert_eq!(stamp(&v, id), s1);
    v.set_loan_conditions(id, empty.clone()).unwrap();
    let s2 = stamp(&v, id);
    assert!(s2 > s1);
    assert_eq!(v.loan_conditions(id).unwrap(), empty);
    v.set_loan_conditions(id, empty).unwrap();
    assert_eq!(stamp(&v, id), s2);
}

fn set_stamp(v: &Vault, id: i64, ms: i64) {
    v.db()
        .unwrap()
        .execute(
            "UPDATE loan_conditions SET updated_ms = ?2 WHERE account_id = ?1",
            params![id, ms],
        )
        .unwrap();
}

fn merge(into: &Vault, from: &crate::test_support::TempDir) {
    let p = from.join("loans.db").to_string_lossy().to_string();
    into.merge_other_vault(p, vec![7u8; 32]).unwrap();
}

fn id_of(v: &Vault, name: &str) -> i64 {
    v.db()
        .unwrap()
        .query_row(
            "SELECT id FROM accounts WHERE name = ?1 AND deleted_ms IS NULL",
            [name],
            |r| r.get(0),
        )
        .unwrap()
}

fn other_terms() -> LoanConditions {
    LoanConditions {
        interest_rate_ppm: Some(20_000),
        repayment_rate_ppm: Some(30_000),
        payment_cents: None,
        fixed_until: None,
    }
}

#[test]
fn merge_takes_over_terms_for_new_and_existing_accounts() {
    let (a, pa) = temp_vault();
    let bank_a = bank_loan(&a);
    a.set_loan_conditions(bank_a, terms()).unwrap();
    let offline = a
        .create_offline_loan("Hausdarlehen".into(), "EUR".into(), 200_000_00, 150_000_00)
        .unwrap();
    a.set_loan_conditions(offline, other_terms()).unwrap();
    let (stamp_bank, stamp_off) = (stamp(&a, bank_a), stamp(&a, offline));
    let (b, _pb) = temp_vault();
    let bank_b = bank_loan(&b);

    merge(&b, &pa);
    let offline_b = id_of(&b, "Hausdarlehen");
    assert_eq!(b.loan_conditions(bank_b).unwrap(), terms());
    assert_eq!(b.loan_conditions(offline_b).unwrap(), other_terms());
    assert_eq!(stamp(&b, bank_b), stamp_bank);
    assert_eq!(stamp(&b, offline_b), stamp_off);

    merge(&b, &pa);
    assert_eq!(b.loan_conditions(bank_b).unwrap(), terms());
    assert_eq!(stamp(&b, bank_b), stamp_bank);
}

#[test]
fn newer_terms_win_in_both_directions() {
    let (a, pa) = temp_vault();
    let (b, pb) = temp_vault();
    let (ida, idb) = (bank_loan(&a), bank_loan(&b));
    a.set_loan_conditions(ida, terms()).unwrap();
    b.set_loan_conditions(idb, other_terms()).unwrap();
    set_stamp(&a, ida, 100);
    set_stamp(&b, idb, 200);

    merge(&a, &pb);
    assert_eq!(a.loan_conditions(ida).unwrap(), other_terms());
    assert_eq!(stamp(&a, ida), 200);

    // B <- A: B keeps its newer row, so both sides are equal afterwards
    merge(&b, &pa);
    assert_eq!(
        b.loan_conditions(idb).unwrap(),
        a.loan_conditions(ida).unwrap()
    );
    assert_eq!(stamp(&b, idb), stamp(&a, ida));

    // B keeps its newer row when it merges a third vault's older one
    let (c, pc) = temp_vault();
    let idc = bank_loan(&c);
    c.set_loan_conditions(idc, terms()).unwrap();
    set_stamp(&c, idc, 100);
    merge(&b, &pc);
    assert_eq!(b.loan_conditions(idb).unwrap(), other_terms());
    assert_eq!(stamp(&b, idb), 200);
}

#[test]
fn same_stamp_with_different_values_keeps_each_sides_own_row() {
    let (a, pa) = temp_vault();
    let (b, pb) = temp_vault();
    let (ida, idb) = (bank_loan(&a), bank_loan(&b));
    a.set_loan_conditions(ida, terms()).unwrap();
    b.set_loan_conditions(idb, other_terms()).unwrap();
    set_stamp(&a, ida, 100);
    set_stamp(&b, idb, 100);

    merge(&a, &pb);
    merge(&b, &pa);
    assert_eq!(a.loan_conditions(ida).unwrap(), terms());
    assert_eq!(b.loan_conditions(idb).unwrap(), other_terms());
    assert_eq!((stamp(&a, ida), stamp(&b, idb)), (100, 100));
}

#[test]
fn clearing_travels_and_an_older_row_does_not_bring_values_back() {
    let (a, pa) = temp_vault();
    let ida = bank_loan(&a);
    a.set_loan_conditions(ida, terms()).unwrap();
    set_stamp(&a, ida, 100);
    let (b, _pb) = temp_vault();
    let idb = bank_loan(&b);
    merge(&b, &pa);
    assert_eq!(b.loan_conditions(idb).unwrap(), terms());

    a.set_loan_conditions(ida, LoanConditions::default())
        .unwrap();
    assert!(stamp(&a, ida) > 100);
    merge(&b, &pa);
    assert_eq!(b.loan_conditions(idb).unwrap(), LoanConditions::default());

    // an older filled row (A before clearing) does not win over the cleared one
    let (c, pc) = temp_vault();
    let idc = bank_loan(&c);
    c.set_loan_conditions(idc, terms()).unwrap();
    set_stamp(&c, idc, 100);
    merge(&b, &pc);
    assert_eq!(b.loan_conditions(idb).unwrap(), LoanConditions::default());
}

#[test]
fn manual_loan_keeps_its_rate_from_the_setup_after_merge() {
    let (a, pa) = temp_vault();
    let ida = manual(&a, Some(49_900));
    a.set_loan_conditions(
        ida,
        LoanConditions {
            interest_rate_ppm: Some(49_900),
            repayment_rate_ppm: None,
            payment_cents: Some(400_00),
            fixed_until: Some("2030-01-31".into()),
        },
    )
    .unwrap();
    let status = a.list_manual_loans().unwrap()[0].status.clone();
    let (b, _pb) = temp_vault();
    merge(&b, &pa);
    let idb = b.list_manual_loans().unwrap()[0].account_id;
    let c = b.loan_conditions(idb).unwrap();
    assert_eq!(c.interest_rate_ppm, Some(49_900));
    assert_eq!(c.payment_cents, Some(400_00));
    assert_eq!(c.fixed_until.as_deref(), Some("2030-01-31"));
    let stored_rate: Option<i64> = b
        .db()
        .unwrap()
        .query_row(
            "SELECT interest_rate_ppm FROM loan_conditions WHERE account_id = ?1",
            [idb],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored_rate, None);
    assert_eq!(b.list_manual_loans().unwrap()[0].status, status);
}
