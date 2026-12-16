use super::plan::compute_schedule;
use super::*;

fn input(start: &str, balance: i64, ppm: Option<i64>, payment: i64) -> LoanScheduleInput {
    LoanScheduleInput {
        start_date: start.into(),
        balance_cents: balance,
        interest_rate_ppm: ppm,
        payment_cents: Some(payment),
        ..Default::default()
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

fn with(f: impl FnOnce(&mut LoanScheduleInput)) -> LoanSchedule {
    let mut i = input("2027-01-15", 12_000_00, Some(30_000), 1_000_00);
    f(&mut i);
    compute_schedule(&i).unwrap()
}

fn by_rate(balance: i64, original: Option<i64>, rep: i64, pay: Option<i64>) -> i64 {
    with(|i| {
        (i.balance_cents, i.original_cents) = (balance, original);
        (i.repayment_rate_ppm, i.payment_cents) = (Some(rep), pay);
    })
    .payment_cents
}

#[test]
fn repayment_rate_gives_the_payment() {
    // 300,000.00 × (3 % + 2 %) / 12 = 1,250.00, from the amount, not the balance
    assert_eq!(
        by_rate(250_000_00, Some(300_000_00), 20_000, None),
        1_250_00
    );
    assert_eq!(by_rate(300_000_00, None, 20_000, None), 1_250_00);
    assert_eq!(
        by_rate(300_000_00, Some(400_000_00), 20_000, Some(2_000_00)),
        2_000_00
    );
    assert_eq!(by_rate(300_000_00, None, 0, None), 0);
    // a payment of 0 or an original amount of 0 counts as not given
    assert_eq!(by_rate(300_000_00, None, 20_000, Some(0)), 1_250_00);
    assert_eq!(by_rate(300_000_00, Some(0), 20_000, None), 1_250_00);
}

#[test]
fn fixed_rate_end_marks_later_rows_and_reports_the_balance() {
    let fixed = |until: &str, balance| {
        with(|i| (i.fixed_until, i.balance_cents) = (Some(until.into()), balance))
    };
    let p = fixed("2027-06-15", 12_000_00);
    assert_eq!(
        p.balance_at_fixed_end_cents,
        Some(p.months[4].balance_cents)
    );
    assert!(!p.months[4].after_fixed && p.months[5].after_fixed);
    let y = fixed("2027-12-15", 24_000_00);
    assert!(!y.years[0].after_fixed && y.years[1].after_fixed);
    assert_eq!(fixed("2027-01-15", 5).balance_at_fixed_end_cents, Some(5));
}

#[test]
fn fixed_rate_end_and_repayment_rate_are_checked() {
    for f in ["2027-01-14", "2027-02-30", "2027-06-15T00:00"] {
        let i = LoanScheduleInput {
            fixed_until: Some(f.into()),
            ..input("2027-01-15", 100, None, 10)
        };
        assert!(compute_schedule(&i).is_err(), "{f}");
    }
    let message = |start: &str, fixed: &str| {
        let i = LoanScheduleInput {
            fixed_until: Some(fixed.into()),
            ..input(start, 100, None, 10)
        };
        compute_schedule(&i).unwrap_err().to_string()
    };
    assert!(message("2027-01-15", "2027-02-30").contains("Ende der Zinsbindung"));
    assert!(message("2027-01-15", "2027-01-14").contains("nicht vor dem Start"));
    let bad_start = LoanScheduleInput {
        fixed_until: Some("2027-06-15".into()),
        ..input("2027-13-01", 100, None, 10)
    };
    assert!(
        compute_schedule(&bad_start)
            .unwrap_err()
            .to_string()
            .contains("Stichtag")
    );
    for rep in [-1, MAX_RATE_PPM + 1] {
        let i = LoanScheduleInput {
            repayment_rate_ppm: Some(rep),
            ..input("2027-01-15", 100, None, 10)
        };
        assert!(compute_schedule(&i).is_err(), "{rep}");
    }
}

fn with_extras(mut i: LoanScheduleInput, extras: &[(&str, i64)]) -> LoanScheduleInput {
    i.extra_payments = extras
        .iter()
        .map(|(d, a)| LoanExtraPayment {
            date: (*d).into(),
            amount_cents: *a,
        })
        .collect();
    i
}

#[test]
fn an_empty_extra_list_changes_nothing() {
    let i = input("2027-01-01", 100_000_00, Some(36_500), 5_000_00);
    let p = compute_schedule(&i).unwrap();
    assert_eq!(p, compute_schedule(&with_extras(i, &[])).unwrap());
    assert!(p.months.iter().all(|m| m.extra_cents == 0));
}

#[test]
fn an_extra_repayment_shortens_the_plan() {
    let i = input("2027-01-15", 12_000_00, None, 1_000_00);
    let p = compute_schedule(&with_extras(i, &[("2027-04-15", 2_000_00)])).unwrap();
    assert_eq!(p.months.len(), 10);
    let m = &p.months[2];
    assert_eq!((m.payment_cents, m.extra_cents), (1_000_00, 2_000_00));
    assert_eq!(m.principal_cents, 3_000_00);
    assert_eq!(m.balance_cents, 7_000_00);
    assert_eq!(p.years[0].extra_cents, 2_000_00);
    assert_eq!(p.payoff_date.as_deref(), Some("2027-11-15"));
}

#[test]
fn an_extra_repayment_counts_with_the_next_payment_not_by_the_day() {
    // 3.65 % on 100,000.00 = 10.00 a day; due 2027-02-01 after 31 days
    let i = input("2027-01-01", 100_000_00, Some(36_500), 1_000_00);
    let p = compute_schedule(&with_extras(i, &[("2027-01-10", 10_000_00)])).unwrap();
    let m = &p.months[0];
    assert_eq!(m.interest_cents, 310_00);
    assert_eq!(m.extra_cents, 10_000_00);
    assert_eq!(m.balance_cents, 100_000_00 + 310_00 - 1_000_00 - 10_000_00);
    assert_eq!(
        p.total_interest_cents,
        p.months.iter().map(|m| m.interest_cents).sum::<i64>()
    );
}

#[test]
fn an_extra_repayment_is_capped_and_later_ones_are_ignored() {
    let i = input("2027-01-15", 5_000_00, None, 1_000_00);
    let extras = [("2027-03-01", 9_000_00), ("2027-06-01", 500_00)];
    let p = compute_schedule(&with_extras(i, &extras)).unwrap();
    assert_eq!(p.months.len(), 2);
    assert_eq!(p.months[1].extra_cents, 3_000_00);
    assert_eq!(p.months[1].balance_cents, 0);
    assert_eq!(p.payoff_date.as_deref(), Some("2027-03-15"));
}

#[test]
fn the_order_and_the_split_of_extra_repayments_do_not_matter() {
    let i = input("2027-01-15", 12_000_00, Some(20_000), 700_00);
    let a = with_extras(
        i.clone(),
        &[
            ("2027-06-20", 100_00),
            ("2027-03-02", 300_00),
            ("2027-06-20", 50_00),
        ],
    );
    let b = with_extras(i, &[("2027-03-02", 300_00), ("2027-06-20", 150_00)]);
    assert_eq!(compute_schedule(&a).unwrap(), compute_schedule(&b).unwrap());
}

#[test]
fn invalid_extra_repayments_are_rejected() {
    let i = input("2028-01-01", 10_000_00, None, 100_00);
    for (date, amount) in [
        ("2027-02-29", 1_00),
        ("2028-02-30", 1_00),
        ("2028-03-01T00:00", 1_00),
        ("2028-01-01", 1_00),
        ("2028-03-01", 0),
        ("2028-03-01", -1_00),
    ] {
        let r = compute_schedule(&with_extras(i.clone(), &[(date, amount)]));
        assert!(
            matches!(r, Err(CoreError::InvalidInput { .. })),
            "{date} {amount}"
        );
    }
    assert!(compute_schedule(&with_extras(i, &[("2028-02-29", 1_00)])).is_ok());
}

#[test]
fn an_extra_repayment_lowers_the_balance_at_the_end_of_the_fixed_rate() {
    let mut i = input("2027-01-01", 100_000_00, Some(36_500), 1_000_00);
    i.fixed_until = Some("2027-06-15".into());
    let without = compute_schedule(&i).unwrap();
    let with = compute_schedule(&with_extras(i, &[("2027-03-10", 5_000_00)])).unwrap();
    let (a, b) = (
        without.balance_at_fixed_end_cents.unwrap(),
        with.balance_at_fixed_end_cents.unwrap(),
    );
    let interest = |p: &LoanSchedule| p.months[..5].iter().map(|m| m.interest_cents).sum::<i64>();
    assert!(interest(&without) > interest(&with));
    assert_eq!(a - b, 5_000_00 + interest(&without) - interest(&with));
}

#[test]
fn an_extra_repayment_just_before_the_end_of_the_fixed_rate_counts_after_it() {
    let mut i = input("2027-01-01", 30_000_00, None, 1_000_00);
    i.fixed_until = Some("2027-12-31".into());
    let without = compute_schedule(&i).unwrap();
    let with = compute_schedule(&with_extras(i, &[("2027-12-15", 2_000_00)])).unwrap();
    assert_eq!(
        with.balance_at_fixed_end_cents,
        without.balance_at_fixed_end_cents
    );
    let row = with.months.iter().find(|m| m.extra_cents > 0).unwrap();
    assert_eq!(row.period, "2028-01");
    assert!(row.after_fixed);
    assert_eq!(row.extra_cents, 2_000_00);
}

#[test]
fn without_a_payment_the_plan_stays_empty_but_extra_repayments_are_checked() {
    let i = input("2028-01-01", 10_000_00, None, 0);
    let ok = compute_schedule(&with_extras(i.clone(), &[("2028-03-01", 1_00)])).unwrap();
    assert!(ok.months.is_empty() && ok.years.is_empty() && ok.payment_cents == 0);
    for extra in [
        ("2028-01-01", 1_00),
        ("2028-03-01", 0),
        ("2028-02-30", 1_00),
    ] {
        let r = compute_schedule(&with_extras(i.clone(), &[extra]));
        assert!(
            matches!(r, Err(CoreError::InvalidInput { .. })),
            "{extra:?}"
        );
    }
}

fn with_changes(
    mut i: LoanScheduleInput,
    changes: &[(&str, Option<i64>, Option<i64>)],
) -> LoanScheduleInput {
    i.repayment_changes = changes
        .iter()
        .map(|(d, p, r)| LoanRepaymentChange {
            date: (*d).into(),
            payment_cents: *p,
            repayment_rate_ppm: *r,
        })
        .collect();
    i
}

fn check_sums(p: &LoanSchedule, balance: i64) {
    let sum = |f: fn(&LoanSchedulePeriod) -> i64| p.months.iter().map(f).sum::<i64>();
    assert_eq!(sum(|m| m.principal_cents), balance);
    let year_sum: i64 = p.years.iter().map(|y| y.principal_cents).sum();
    assert_eq!(year_sum, balance);
}

#[test]
fn an_empty_change_list_changes_nothing() {
    let i = input("2027-01-01", 100_000_00, Some(36_500), 5_000_00);
    let p = compute_schedule(&i).unwrap();
    assert_eq!(p, compute_schedule(&with_changes(i, &[])).unwrap());
}

#[test]
fn a_higher_payment_applies_from_the_first_due_day_on_or_after_the_change() {
    let i = input("2027-01-15", 12_000_00, None, 500_00);
    let base = compute_schedule(&i).unwrap();
    let p = compute_schedule(&with_changes(i, &[("2027-04-10", Some(1_000_00), None)])).unwrap();
    // due 02-15 and 03-15 stay, 04-15 is the first on or after 04-10
    assert_eq!(p.months[..2], base.months[..2]);
    assert_eq!(p.months[2].payment_cents, 1_000_00);
    assert_eq!(p.payment_cents, 500_00);
    assert!(p.months.len() < base.months.len());
    check_sums(&p, 12_000_00);
    // a change exactly on a due day counts with that payment
    let i = input("2027-01-15", 12_000_00, None, 500_00);
    let p = compute_schedule(&with_changes(i, &[("2027-03-15", Some(1_000_00), None)])).unwrap();
    assert_eq!(p.months[1].payment_cents, 1_000_00);
    assert_eq!(p.months[0].payment_cents, 500_00);
}

#[test]
fn a_new_repayment_rate_uses_the_loan_amount_as_basis() {
    let mut i = input("2027-01-15", 200_000_00, Some(30_000), 500_00);
    i.original_cents = Some(300_000_00);
    // 300,000.00 × (3 % + 2 %) / 12 = 1,250.00, not from the balance
    let p = compute_schedule(&with_changes(
        i.clone(),
        &[("2027-03-01", None, Some(20_000))],
    ))
    .unwrap();
    assert_eq!(p.months[0].payment_cents, 500_00);
    assert_eq!(p.months[1].payment_cents, 1_250_00);
    // without a loan amount the start balance is the basis: 200,000.00 → 833.33
    i.original_cents = None;
    let p = compute_schedule(&with_changes(i, &[("2027-03-01", None, Some(20_000))])).unwrap();
    assert_eq!(p.months[1].payment_cents, 833_33);
}

#[test]
fn a_payment_wins_over_a_repayment_rate_in_a_change() {
    let i = input("2027-01-15", 200_000_00, Some(30_000), 500_00);
    let p = compute_schedule(&with_changes(
        i,
        &[("2027-03-01", Some(900_00), Some(20_000))],
    ))
    .unwrap();
    assert_eq!(p.months[0].payment_cents, 500_00);
    assert_eq!(p.months[1].payment_cents, 900_00);
    assert_eq!(p.months[2].payment_cents, 900_00);
}

#[test]
fn a_change_rate_out_of_range_is_rejected_even_with_a_payment() {
    let i = input("2027-01-15", 12_000_00, None, 500_00);
    for rate in [-1, MAX_RATE_PPM + 1] {
        let r = compute_schedule(&with_changes(
            i.clone(),
            &[("2027-03-01", Some(900_00), Some(rate))],
        ));
        assert!(r.is_err(), "rate {rate}");
    }
}

#[test]
fn a_change_rate_that_rounds_to_no_payment_keeps_the_payment() {
    let i = input("2027-01-15", 12_000_00, None, 1_000_00);
    let p = compute_schedule(&with_changes(i, &[("2027-03-01", None, Some(1))])).unwrap();
    assert!(p.months.iter().all(|m| m.payment_cents == 1_000_00));
    assert_eq!(p.months.len(), 12);
    assert!(p.payoff_date.is_some());
}

#[test]
fn a_change_on_a_leap_day_applies_to_the_clamped_due_day() {
    let i = input("2027-12-31", 12_000_00, None, 500_00);
    let p = compute_schedule(&with_changes(i, &[("2028-02-29", Some(900_00), None)])).unwrap();
    assert_eq!(p.months[1].period, "2028-02");
    assert_eq!(p.months[0].payment_cents, 500_00);
    assert_eq!(p.months[1].payment_cents, 900_00);
}

#[test]
fn the_order_of_the_changes_does_not_matter() {
    let i = input("2027-01-15", 12_000_00, Some(20_000), 300_00);
    let a = [
        ("2027-03-01", Some(600_00), None),
        ("2027-06-01", Some(1_000_00), None),
    ];
    let b = [a[1], a[0]];
    let (pa, pb) = (
        compute_schedule(&with_changes(i.clone(), &a)).unwrap(),
        compute_schedule(&with_changes(i, &b)).unwrap(),
    );
    assert_eq!(pa, pb);
    assert_eq!(pa.months[5].payment_cents, 1_000_00);
}

#[test]
fn invalid_repayment_changes_are_rejected() {
    let i = input("2027-01-15", 12_000_00, None, 500_00);
    let bad: [&[(&str, Option<i64>, Option<i64>)]; 8] = [
        &[("2027-02-30", Some(1_00), None)],
        &[("2027-01-15", Some(1_00), None)],
        &[("2027-01-01", Some(1_00), None)],
        &[("2027-03-01", None, None)],
        &[("2027-03-01", Some(0), Some(0))],
        &[("2027-03-01", None, Some(MAX_RATE_PPM + 1))],
        &[
            ("2027-03-01", Some(1_00), None),
            ("2027-03-01", Some(2_00), None),
        ],
        &[("2027-3-01", Some(1_00), None)],
    ];
    for changes in bad {
        let r = compute_schedule(&with_changes(i.clone(), changes));
        assert!(
            matches!(r, Err(CoreError::InvalidInput { .. })),
            "{changes:?}"
        );
    }
    // checked although the plan stays empty
    let empty = input("2027-01-15", 12_000_00, None, 0);
    let r = compute_schedule(&with_changes(empty, &[("2027-03-01", None, None)]));
    assert!(matches!(r, Err(CoreError::InvalidInput { .. })));
}

#[test]
fn without_a_start_payment_a_change_does_not_start_the_plan() {
    let i = input("2027-01-15", 12_000_00, None, 0);
    let p = compute_schedule(&with_changes(i, &[("2027-03-01", Some(1_000_00), None)])).unwrap();
    assert!(p.months.is_empty() && p.payment_cents == 0);
}

#[test]
fn a_change_and_an_extra_repayment_in_the_same_month_both_count() {
    let i = input("2027-01-15", 12_000_00, None, 500_00);
    let i = with_extras(i, &[("2027-04-15", 1_000_00)]);
    let p = compute_schedule(&with_changes(i, &[("2027-04-01", Some(1_000_00), None)])).unwrap();
    let m = &p.months[2];
    assert_eq!((m.payment_cents, m.extra_cents), (1_000_00, 1_000_00));
    check_sums(&p, 12_000_00);
}

#[test]
fn a_change_after_the_end_of_the_fixed_rate_still_applies() {
    let mut i = input("2027-01-15", 12_000_00, Some(20_000), 500_00);
    i.fixed_until = Some("2027-06-15".into());
    let p = compute_schedule(&with_changes(i, &[("2027-08-01", Some(900_00), None)])).unwrap();
    assert_eq!(p.months[5].payment_cents, 500_00);
    assert_eq!(p.months[6].payment_cents, 900_00);
    assert!(p.months[6].after_fixed);
    check_sums(&p, 12_000_00);
}
