use super::plan::compute_schedule;
use super::*;

fn base(
    ppm: i64,
    payment: i64,
    fixed: Option<&str>,
    follow_ups: Vec<LoanFollowUp>,
) -> LoanScheduleInput {
    LoanScheduleInput {
        start_date: "2027-01-15".into(),
        balance_cents: 10_000_00,
        interest_rate_ppm: Some(ppm),
        payment_cents: Some(payment),
        fixed_until: fixed.map(Into::into),
        follow_ups,
        ..Default::default()
    }
}

fn follow(start: Option<&str>, ppm: Option<i64>, payment: i64) -> LoanFollowUp {
    LoanFollowUp {
        start_date: start.map(Into::into),
        interest_rate_ppm: ppm,
        payment_cents: Some(payment),
        ..Default::default()
    }
}

fn row<'a>(p: &'a LoanSchedule, period: &str) -> &'a LoanSchedulePeriod {
    p.months.iter().find(|m| m.period == period).unwrap()
}

/// Start balance + adjustments = principal, months and years alike.
fn check_sums(p: &LoanSchedule) {
    assert!(p.payoff_date.is_some());
    for rows in [&p.months, &p.years] {
        let adj: i64 = rows.iter().map(|r| r.adjustment_cents).sum();
        let principal: i64 = rows.iter().map(|r| r.principal_cents).sum();
        assert_eq!(p.start_balance_cents + adj, principal);
    }
}

#[test]
fn without_follow_ups_nothing_changes() {
    let p = compute_schedule(&base(36_500, 500_00, Some("2027-06-15"), vec![])).unwrap();
    assert!(p.months.iter().all(|m| m.adjustment_cents == 0));
    assert!(p.follow_up_balances_at_fixed_end_cents.is_empty());
    check_sums(&p);
}

#[test]
fn the_follow_up_interest_and_payment_apply_from_the_first_payment_after_the_end() {
    let f = follow(None, Some(73_000), 400_00);
    let p = compute_schedule(&base(36_500, 500_00, Some("2027-06-15"), vec![f])).unwrap();
    assert_eq!(row(&p, "2027-06").payment_cents, 500_00);
    assert_eq!(row(&p, "2027-07").payment_cents, 400_00);
    // 30 days at 7.3 % = 20 cents a day per 100.00
    let before = row(&p, "2027-06").balance_cents;
    assert_eq!(
        row(&p, "2027-07").interest_cents,
        before * 73_000 * 30 / 365_000_000
    );
    assert!(row(&p, "2027-07").after_fixed);
    assert_eq!(
        row(&p, "2027-06").balance_cents,
        p.balance_at_fixed_end_cents.unwrap()
    );
    check_sums(&p);
}

#[test]
fn a_rate_is_taken_from_the_balance_at_the_start() {
    let f = LoanFollowUp {
        repayment_rate_ppm: Some(120_000),
        ..Default::default()
    };
    let p = compute_schedule(&base(0, 500_00, Some("2027-04-15"), vec![f])).unwrap();
    let bal = row(&p, "2027-04").balance_cents;
    assert_eq!(row(&p, "2027-05").payment_cents, bal / 100);
    check_sums(&p);
}

#[test]
fn a_given_balance_is_adjusted_down_or_up_and_the_sums_hold() {
    for given in [3_000_00, 9_000_00] {
        let f = LoanFollowUp {
            balance_cents: Some(given),
            ..follow(None, None, 500_00)
        };
        let p = compute_schedule(&base(0, 500_00, Some("2027-04-15"), vec![f])).unwrap();
        let calc = row(&p, "2027-04").balance_cents;
        assert_eq!(row(&p, "2027-05").adjustment_cents, given - calc);
        assert_eq!(row(&p, "2027-05").balance_cents, given - 500_00);
        check_sums(&p);
        assert_eq!(
            p.years.iter().map(|y| y.adjustment_cents).sum::<i64>(),
            given - calc
        );
    }
}

#[test]
fn a_later_start_keeps_the_old_terms_in_the_gap() {
    let f = follow(Some("2027-05-20"), Some(73_000), 400_00);
    let p = compute_schedule(&base(0, 500_00, Some("2027-04-15"), vec![f])).unwrap();
    assert_eq!(row(&p, "2027-05").payment_cents, 500_00);
    assert_eq!(row(&p, "2027-05").interest_cents, 0);
    assert_eq!(row(&p, "2027-06").payment_cents, 400_00);
    assert!(row(&p, "2027-06").interest_cents > 0);
}

#[test]
fn a_chain_runs_one_contract_after_another() {
    let a = LoanFollowUp {
        fixed_until: Some("2027-09-15".into()),
        ..follow(None, Some(36_500), 600_00)
    };
    let b = follow(None, Some(18_250), 300_00);
    let p = compute_schedule(&base(0, 500_00, Some("2027-04-15"), vec![a, b])).unwrap();
    assert_eq!(row(&p, "2027-05").payment_cents, 600_00);
    assert_eq!(row(&p, "2027-09").payment_cents, 600_00);
    assert_eq!(row(&p, "2027-10").payment_cents, 300_00);
    assert_eq!(
        p.follow_up_balances_at_fixed_end_cents,
        vec![Some(row(&p, "2027-09").balance_cents), None]
    );
    check_sums(&p);
}

#[test]
fn after_a_variable_rate_the_next_contract_needs_a_start() {
    let a = follow(Some("2027-05-02"), None, 600_00);
    let b = follow(None, None, 300_00);
    let e = compute_schedule(&base(0, 500_00, None, vec![a.clone(), b])).unwrap_err();
    assert!(e.to_string().contains("braucht einen Beginn"));
    let b = follow(Some("2027-08-01"), None, 300_00);
    let p = compute_schedule(&base(0, 500_00, None, vec![a, b])).unwrap();
    assert_eq!(row(&p, "2027-06").payment_cents, 600_00);
    assert_eq!(row(&p, "2027-09").payment_cents, 300_00);
    assert!(!row(&p, "2027-09").after_fixed);
}

#[test]
fn a_repayment_change_on_or_after_the_start_wins_and_an_earlier_one_is_replaced() {
    let f = follow(None, None, 400_00);
    let change = |date: &str, pay: i64| LoanRepaymentChange {
        date: date.into(),
        payment_cents: Some(pay),
        ..Default::default()
    };
    let mut i = base(0, 500_00, Some("2027-04-15"), vec![f]);
    i.repayment_changes = vec![change("2027-03-01", 450_00), change("2027-05-10", 250_00)];
    let p = compute_schedule(&i).unwrap();
    assert_eq!(row(&p, "2027-04").payment_cents, 450_00);
    assert_eq!(row(&p, "2027-05").payment_cents, 250_00);
    let mut i = base(
        0,
        500_00,
        Some("2027-04-15"),
        vec![follow(None, None, 400_00)],
    );
    i.repayment_changes = vec![change("2027-03-01", 450_00)];
    assert_eq!(
        row(&compute_schedule(&i).unwrap(), "2027-05").payment_cents,
        400_00
    );
}

#[test]
fn an_extra_repayment_after_the_end_still_counts() {
    let mut i = base(
        0,
        500_00,
        Some("2027-04-15"),
        vec![follow(None, None, 400_00)],
    );
    i.extra_payments = vec![LoanExtraPayment {
        date: "2027-06-15".into(),
        amount_cents: 1_000_00,
    }];
    let p = compute_schedule(&i).unwrap();
    assert_eq!(row(&p, "2027-06").extra_cents, 1_000_00);
    check_sums(&p);
}

#[test]
fn invalid_follow_ups_are_rejected() {
    let ok = || follow(None, Some(30_000), 400_00);
    let with = |f: LoanFollowUp| compute_schedule(&base(0, 500_00, Some("2027-04-15"), vec![f]));
    let bad = |f: LoanFollowUp| assert!(with(f).is_err());
    assert!(with(ok()).is_ok());
    bad(follow(None, Some(300_001), 400_00));
    bad(follow(None, Some(-1), 400_00));
    bad(LoanFollowUp {
        repayment_rate_ppm: Some(300_001),
        ..ok()
    });
    bad(LoanFollowUp {
        payment_cents: None,
        ..ok()
    });
    bad(LoanFollowUp {
        payment_cents: Some(0),
        ..ok()
    });
    bad(LoanFollowUp {
        balance_cents: Some(-1),
        ..ok()
    });
    bad(follow(Some("2027-04-14"), None, 400_00));
    bad(follow(Some("2027-05-1"), None, 400_00));
    for end in [
        "2027-09-14",
        "2027-02-30",
        "2027-09-15 10:00",
        "2027-04-15",
        "2027-03-15",
    ] {
        bad(LoanFollowUp {
            fixed_until: Some(end.into()),
            ..ok()
        });
    }
    // the first fixed rate must end on a payment day too
    let e = compute_schedule(&base(0, 500_00, Some("2027-04-16"), vec![ok()])).unwrap_err();
    assert!(e.to_string().contains("Ratentag"));
    // without follow-ups the end is not checked
    assert!(compute_schedule(&base(0, 500_00, Some("2027-04-16"), vec![])).is_ok());
}

#[test]
fn a_leap_day_is_a_payment_day_only_in_a_leap_year() {
    let mut i = base(
        0,
        500_00,
        Some("2027-02-28"),
        vec![follow(None, None, 400_00)],
    );
    i.start_date = "2027-01-31".into();
    assert!(compute_schedule(&i).is_ok());
    let mut i = base(
        0,
        500_00,
        Some("2028-02-29"),
        vec![follow(None, None, 400_00)],
    );
    i.start_date = "2027-01-31".into();
    assert!(compute_schedule(&i).is_ok());
    i.fixed_until = Some("2028-02-28".into());
    assert!(compute_schedule(&i).is_err());
}

#[test]
fn an_increase_after_the_payoff_is_rejected_but_a_plain_follow_up_is_skipped() {
    let mut i = base(
        0,
        500_00,
        Some("2028-01-15"),
        vec![follow(None, None, 400_00)],
    );
    i.balance_cents = 1_000_00;
    let p = compute_schedule(&i).unwrap();
    assert_eq!(p.payoff_date.as_deref(), Some("2027-03-15"));
    i.follow_ups[0].balance_cents = Some(5_000_00);
    let e = compute_schedule(&i).unwrap_err();
    assert!(e.to_string().contains("Aufstockung"));
    i.follow_ups[0].balance_cents = Some(0);
    assert!(compute_schedule(&i).is_ok());
}

#[test]
fn an_increase_after_a_follow_up_paid_off_in_the_same_month_is_rejected() {
    let second = |start: &str| LoanFollowUp {
        balance_cents: Some(5_000_00),
        ..follow(Some(start), None, 400_00)
    };
    let first = LoanFollowUp {
        balance_cents: Some(0),
        ..follow(Some("2027-04-16"), None, 400_00)
    };
    // Before the same payment day as the first one, and a month later.
    for start in ["2027-04-17", "2027-05-16"] {
        let i = base(
            0,
            500_00,
            Some("2027-04-15"),
            vec![first.clone(), second(start)],
        );
        let e = compute_schedule(&i).unwrap_err();
        assert!(e.to_string().contains("Aufstockung"), "{start}");
    }
}

#[test]
fn without_a_start_payment_a_follow_up_does_not_start_the_plan() {
    let mut i = base(0, 0, Some("2027-04-15"), vec![follow(None, None, 400_00)]);
    i.payment_cents = None;
    let p = compute_schedule(&i).unwrap();
    assert!(p.months.is_empty());
}

#[test]
fn a_repayment_change_on_the_day_a_follow_up_starts_wins() {
    let change = |date: &str| LoanRepaymentChange {
        date: date.into(),
        payment_cents: Some(250_00),
        ..Default::default()
    };
    // own start on a due day
    let mut i = base(
        0,
        500_00,
        Some("2027-04-15"),
        vec![follow(Some("2027-05-15"), None, 400_00)],
    );
    i.repayment_changes = vec![change("2027-05-15")];
    let p = compute_schedule(&i).unwrap();
    assert_eq!(row(&p, "2027-05").payment_cents, 500_00);
    assert_eq!(row(&p, "2027-06").payment_cents, 250_00);
    // no own start: it begins at the end of the fixed rate
    let mut i = base(
        0,
        500_00,
        Some("2027-04-15"),
        vec![follow(None, None, 400_00)],
    );
    i.repayment_changes = vec![change("2027-04-15")];
    let p = compute_schedule(&i).unwrap();
    assert_eq!(row(&p, "2027-04").payment_cents, 500_00);
    assert_eq!(row(&p, "2027-05").payment_cents, 250_00);
    check_sums(&p);
}

#[test]
fn a_given_balance_is_the_base_of_the_repayment_rate() {
    let f = LoanFollowUp {
        balance_cents: Some(6_000_00),
        repayment_rate_ppm: Some(120_000),
        ..Default::default()
    };
    let p = compute_schedule(&base(0, 500_00, Some("2027-04-15"), vec![f])).unwrap();
    assert_eq!(row(&p, "2027-05").payment_cents, 60_00);
    assert_eq!(
        row(&p, "2027-05").adjustment_cents,
        6_000_00 - row(&p, "2027-04").balance_cents
    );
    check_sums(&p);
}
