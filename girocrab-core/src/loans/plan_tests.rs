use super::plan::compute_schedule;
use super::tests::{seed, setup, temp_vault};
use super::*;

fn input(start: &str, balance: i64, ppm: Option<i64>, payment: i64) -> LoanScheduleInput {
    LoanScheduleInput {
        start_date: start.into(),
        balance_cents: balance,
        interest_rate_ppm: ppm,
        payment_cents: payment,
    }
}

fn plan(start: &str, balance: i64, ppm: Option<i64>, payment: i64) -> LoanSchedule {
    compute_schedule(&input(start, balance, ppm, payment)).unwrap()
}

#[test]
fn without_interest_twelve_payments_clear_the_balance() {
    let p = plan("2027-01-15", 12_000_00, None, 1_000_00);
    assert_eq!(p.months.len(), 12);
    assert_eq!(p.months[0].period, "2027-02");
    assert_eq!(p.payoff_date.as_deref(), Some("2028-01-15"));
    assert_eq!(p.total_interest_cents, 0);
    assert_eq!(p.months[11].balance_cents, 0);
    assert_eq!(p.years.len(), 2);
}

#[test]
fn interest_is_charged_by_the_day() {
    // 100,000.00 at 3.65 % = 10.00 a day
    let int = |start: &str| plan(start, 100_000_00, Some(36_500), 1_00).months[0].interest_cents;
    assert_eq!(int("2027-01-01"), 310_00);
    assert_eq!(int("2027-02-01"), 280_00);
    assert_eq!(int("2028-02-01"), 290_00);
}

#[test]
fn payments_fall_on_the_start_day_or_the_last_day_of_the_month() {
    for (start, balance, payoff) in [
        ("2028-01-31", 300_00, "2028-04-30"),
        ("2027-01-31", 100_00, "2027-02-28"),
        ("2028-01-31", 100_00, "2028-02-29"),
        ("2027-01-31", 200_00, "2027-03-31"),
    ] {
        let p = plan(start, balance, None, 100_00);
        assert_eq!(p.payoff_date.as_deref(), Some(payoff), "{start}");
    }
}

#[test]
fn a_payment_below_the_interest_never_pays_off() {
    let p = plan("2027-01-01", 100_000_00, Some(36_500), 100_00);
    assert_eq!(p.months.len(), 1200);
    assert_eq!(p.payoff_date, None);
    assert!(p.months[1199].balance_cents > 100_000_00);
    let huge = plan("2027-01-01", i64::MAX / 2, Some(MAX_RATE_PPM), 1);
    assert_eq!(huge.payoff_date, None);
}

#[test]
fn principal_adds_up_to_the_start_balance_and_years_to_months() {
    let p = plan("2027-03-10", 5_000_00, Some(49_900), 300_00);
    assert!(p.payoff_date.is_some());
    let sum = |f: fn(&LoanSchedulePeriod) -> i64| p.months.iter().map(f).sum::<i64>();
    assert_eq!(sum(|m| m.principal_cents), 5_000_00);
    assert_eq!(sum(|m| m.interest_cents), p.total_interest_cents);
    let year_sum = |f: fn(&LoanSchedulePeriod) -> i64| p.years.iter().map(f).sum::<i64>();
    assert_eq!(year_sum(|y| y.payment_cents), sum(|m| m.payment_cents));
    assert_eq!(year_sum(|y| y.interest_cents), p.total_interest_cents);
    assert_eq!(p, plan("2027-03-10", 5_000_00, Some(49_900), 300_00));
}

#[test]
fn bad_input_is_rejected() {
    for d in [
        "2027-02-30",
        "2027-1-01",
        "2027-01-01T00:00",
        " 2027-01-01",
        "",
    ] {
        assert!(compute_schedule(&input(d, 100, None, 10)).is_err(), "{d}");
    }
    for ppm in [-1, MAX_RATE_PPM + 1] {
        assert!(compute_schedule(&input("2027-01-01", 100, Some(ppm), 10)).is_err());
    }
}

#[test]
fn manual_loan_plan_starts_at_the_stand_and_matches_the_next_booking() {
    for ppm in [None, Some(49_900)] {
        let (v, _dir) = temp_vault();
        let (giro, _, _) = seed(&v);
        let loan = v
            .create_manual_loan(setup("2026-08-01", 8_400_00, ppm, "Autobank"))
            .unwrap();
        let p = v.loan_schedule(loan).unwrap();
        assert_eq!(p.start_date, "2026-10-01");
        if ppm.is_none() {
            assert_eq!(p.start_balance_cents, 7_800_00);
            assert_eq!(p.months.len(), 26);
            assert_eq!(p.payoff_date.as_deref(), Some("2028-12-01"));
        }
        v.db()
            .unwrap()
            .execute(
                "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
                 VALUES (?1, 'r3', '2026-11-01', -30000, 'Autobank AG', 'Rate Kreditvertrag 4711')",
                [giro],
            )
            .unwrap();
        v.apply_rules(false).unwrap();
        let stand = v.list_manual_loans().unwrap()[0].status.remaining_cents;
        assert_eq!(stand, p.months[0].balance_cents, "{ppm:?}");
    }
}

#[test]
fn manual_loan_without_payment_or_other_accounts_have_no_plan() {
    let (v, _dir) = temp_vault();
    let (giro, _, _) = seed(&v);
    let loan = v
        .create_manual_loan(setup("2026-08-01", 8_400_00, Some(49_900), ""))
        .unwrap();
    assert!(v.loan_schedule(loan).unwrap().months.is_empty());
    assert!(matches!(
        v.loan_schedule(giro),
        Err(CoreError::NotFound { .. })
    ));
}
