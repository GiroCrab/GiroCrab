use super::*;
use crate::loans::tests::{balance, seed, setup, temp_vault};

fn bank_loan(v: &Vault, balance: i64, date: &str, initial: Option<i64>) -> i64 {
    let id = v
        .create_offline_loan("Bankdarlehen".into(), "EUR".into(), 1, 1)
        .unwrap();
    v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET balance_cents = ?1, balance_date = ?2, initial_balance_cents = ?3 WHERE id = ?4",
            params![balance, date, initial, id],
        )
        .unwrap();
    id
}

fn set(
    v: &Vault,
    id: i64,
    ppm: Option<i64>,
    payment: Option<i64>,
    rep: Option<i64>,
    fixed: Option<&str>,
) {
    let c = LoanConditions {
        interest_rate_ppm: ppm,
        payment_cents: payment,
        repayment_rate_ppm: rep,
        fixed_until: fixed.map(Into::into),
    };
    v.set_loan_conditions(id, c).unwrap();
}

fn expected(start: &str, balance: i64, ppm: Option<i64>, payment: i64) -> LoanSchedule {
    loan_schedule_for(LoanScheduleInput {
        start_date: start.into(),
        balance_cents: balance,
        interest_rate_ppm: ppm,
        payment_cents: Some(payment),
        ..Default::default()
    })
    .unwrap()
}

fn is_empty(p: &LoanSchedule) -> bool {
    p.payment_cents == 0 && p.months.is_empty() && p.years.is_empty()
}

#[test]
fn bank_loan_plan_starts_at_the_balance_date() {
    let (v, _d) = temp_vault();
    let id = bank_loan(&v, -50_000_00, "2026-09-01", None);
    set(&v, id, Some(34_500), Some(1_250_00), None, None);
    let p = v.loan_schedule(id).unwrap();
    assert_eq!(p, expected("2026-09-01", 50_000_00, Some(34_500), 1_250_00));
    assert_eq!(p.fixed_until, None);
}

#[test]
fn repayment_rate_uses_the_loan_amount_else_the_debt() {
    let (v, _d) = temp_vault();
    let with = bank_loan(&v, -50_000_00, "2026-09-01", Some(80_000_00));
    let without = bank_loan(&v, -50_000_00, "2026-09-01", None);
    for id in [with, without] {
        set(&v, id, Some(30_000), None, Some(20_000), None);
    }
    // (3 % + 2 %) of the base / 12
    assert_eq!(v.loan_schedule(with).unwrap().payment_cents, 333_33);
    assert_eq!(v.loan_schedule(without).unwrap().payment_cents, 208_33);
}

#[test]
fn offline_loan_gets_a_plan() {
    let (v, _d) = temp_vault();
    let id = v
        .create_offline_loan("Kredit".into(), "EUR".into(), 20_000_00, 12_000_00)
        .unwrap();
    set(&v, id, Some(50_000), Some(1_000_00), None, None);
    let p = v.loan_schedule(id).unwrap();
    assert_eq!(p.start_balance_cents, 12_000_00);
    assert_eq!(p.payment_cents, 1_000_00);
    assert!(!p.months.is_empty());
}

#[test]
fn manual_loan_plan_starts_at_its_status() {
    let (v, _d) = temp_vault();
    let (_giro, rates, _) = seed(&v);
    let id = v
        .create_manual_loan(setup("2026-07-31", 8_400_00, Some(36_500), ""))
        .unwrap();
    for r in &rates[..2] {
        v.set_booking_loan(*r, Some(id)).unwrap();
    }
    let status = v.list_manual_loans().unwrap().remove(0).status;
    set(&v, id, None, Some(300_00), None, None);
    let before = balance(&v, id);
    let p = v.loan_schedule(id).unwrap();
    assert_eq!(balance(&v, id), before);
    assert_eq!(p.start_date, status.as_of_date);
    assert_eq!(p.start_balance_cents, status.remaining_cents);
    assert_eq!(
        p,
        expected(
            &status.as_of_date,
            status.remaining_cents,
            Some(36_500),
            300_00
        )
    );
}

#[test]
fn without_a_payment_the_plan_is_empty_even_for_a_manual_loan() {
    let (v, _d) = temp_vault();
    let (_giro, rates, _) = seed(&v);
    let manual = v
        .create_manual_loan(setup("2026-07-31", 8_400_00, None, ""))
        .unwrap();
    v.set_booking_loan(rates[0], Some(manual)).unwrap();
    let bank = bank_loan(&v, -5_000_00, "2026-09-01", None);
    let paid_off = bank_loan(&v, 0, "2026-09-01", None);
    let credit = bank_loan(&v, 100_00, "2026-09-01", None);
    for id in [paid_off, credit] {
        set(&v, id, None, Some(100_00), None, None);
    }
    for id in [manual, bank, paid_off, credit] {
        assert!(is_empty(&v.loan_schedule(id).unwrap()), "{id}");
    }
    assert_eq!(v.loan_schedule(credit).unwrap().start_balance_cents, 0);
}

#[test]
fn fixed_end_none_valid_and_expired() {
    let (v, _d) = temp_vault();
    let id = bank_loan(&v, -10_000_00, "2026-09-01", None);
    let plan = |fixed| {
        set(&v, id, Some(40_000), Some(500_00), None, fixed);
        v.loan_schedule(id).unwrap()
    };
    let p = plan(None);
    assert_eq!((p.fixed_until, p.balance_at_fixed_end_cents), (None, None));
    assert!(p.months.iter().all(|m| !m.after_fixed) && p.total_interest_cents > 0);

    let p = plan(Some("2027-09-01"));
    assert_eq!(p.fixed_until.as_deref(), Some("2027-09-01"));
    assert!(p.balance_at_fixed_end_cents.is_some());
    assert!(!p.months[0].after_fixed && p.months.last().unwrap().after_fixed);

    let p = plan(Some("2026-01-31"));
    let plain = expected("2026-09-01", 10_000_00, Some(40_000), 500_00);
    assert_eq!(p.fixed_until.as_deref(), Some("2026-01-31"));
    assert_eq!(p.balance_at_fixed_end_cents, None);
    assert_eq!(p.months.len(), plain.months.len());
    assert_eq!(p.total_interest_cents, plain.total_interest_cents);
    assert!(p.months.iter().chain(&p.years).all(|m| m.after_fixed));
}

#[test]
fn balance_date_is_normalized() {
    let (v, _d) = temp_vault();
    let empty = bank_loan(&v, -1_000_00, "", None);
    let timed = bank_loan(&v, -1_000_00, "2026-09-01T10:15:00", None);
    for id in [empty, timed] {
        set(&v, id, None, Some(100_00), None, None);
    }
    assert_eq!(
        v.loan_schedule(empty).unwrap().start_date,
        crate::dates::today_iso()
    );
    assert_eq!(v.loan_schedule(timed).unwrap().start_date, "2026-09-01");
}

#[test]
fn not_a_loan_account_is_not_found() {
    let (v, _d) = temp_vault();
    let (giro, _, _) = seed(&v);
    let deleted = bank_loan(&v, -1_000_00, "2026-09-01", None);
    let manual = v
        .create_manual_loan(setup("2026-07-31", 8_400_00, None, ""))
        .unwrap();
    {
        let db = v.db().unwrap();
        db.execute(
            "UPDATE accounts SET deleted_ms = 1 WHERE id = ?1",
            [deleted],
        )
        .unwrap();
        db.execute("UPDATE accounts SET kind = 'cash' WHERE id = ?1", [manual])
            .unwrap();
    }
    for id in [9999, giro, deleted, manual] {
        assert!(
            matches!(v.loan_schedule(id), Err(CoreError::NotFound { .. })),
            "{id}"
        );
    }
}

#[test]
fn the_plan_writes_nothing() {
    let (v, _d) = temp_vault();
    let id = bank_loan(&v, -5_000_00, "", None);
    set(&v, id, None, Some(100_00), None, None);
    let before = balance(&v, id);
    v.loan_schedule(id).unwrap();
    assert_eq!(balance(&v, id), before);
}
