use super::*;

fn sum(period: &str, cents: i64) -> CategoryPeriodSum {
    CategoryPeriodSum {
        period: period.into(),
        cents,
    }
}

const TODAY: &str = "2026-12-05";

fn periods(v: &[CategoryPeriodSum]) -> Vec<(&str, i64)> {
    v.iter().map(|s| (s.period.as_str(), s.cents)).collect()
}

#[test]
fn empty_years_up_to_the_range_end_count_as_zero() {
    let rows = vec![sum("2022", -500), sum("2024", 900)];
    let out = fill_empty_periods(rows, 4, Some("2021-03-01"), Some("2026-12-31"), TODAY);
    assert_eq!(
        periods(&out),
        [
            ("2021", 0),
            ("2022", -500),
            ("2023", 0),
            ("2024", 900),
            ("2025", 0),
            ("2026", 0)
        ]
    );
}

#[test]
fn empty_months_between_bookings_count_as_zero_across_a_year_end() {
    let rows = vec![sum("2025-11", -100), sum("2026-02", 40)];
    let out = fill_empty_periods(rows, 7, None, Some("2026-02-28"), TODAY);
    assert_eq!(
        periods(&out),
        [
            ("2025-11", -100),
            ("2025-12", 0),
            ("2026-01", 0),
            ("2026-02", 40)
        ]
    );
}

#[test]
fn invalid_month_bounds_leave_rows_unchanged() {
    for (from, to) in [(Some("2025-00-01"), None), (None, Some("2025-13-31"))] {
        let rows = vec![sum("2025-02", -100), sum("2025-04", 40)];
        let out = fill_empty_periods(rows, 7, from, to, TODAY);
        assert_eq!(periods(&out), [("2025-02", -100), ("2025-04", 40)]);
    }
}

#[test]
fn days_and_empty_results_stay_sparse() {
    let days = vec![sum("2025-01-01", 1), sum("2025-01-09", 2)];
    assert_eq!(
        fill_empty_periods(days.clone(), 10, None, None, TODAY).len(),
        2
    );
    assert!(
        fill_empty_periods(vec![], 4, Some("2020-01-01"), Some("2026-01-01"), TODAY).is_empty()
    );
}

#[test]
fn month_bounds_outside_the_calendar_keep_the_rows() {
    let rows = vec![sum("2025-11", -100), sum("2026-02", 40)];
    for (from, to) in [
        (Some("2025-13-01"), None),
        (Some("2025-00-01"), None),
        (None, Some("2026-13-31")),
        (None, Some("2026-00-31")),
    ] {
        assert_eq!(
            periods(&fill_empty_periods(rows.clone(), 7, from, to, TODAY)),
            [("2025-11", -100), ("2026-02", 40)]
        );
    }
}

#[test]
fn an_open_end_runs_to_the_current_period() {
    let months = fill_empty_periods(vec![sum("2026-09", -100)], 7, None, None, TODAY);
    assert_eq!(
        periods(&months),
        [
            ("2026-09", -100),
            ("2026-10", 0),
            ("2026-11", 0),
            ("2026-12", 0)
        ]
    );
    let years = fill_empty_periods(vec![sum("2023", 5)], 4, None, None, TODAY);
    assert_eq!(
        periods(&years),
        [("2023", 5), ("2024", 0), ("2025", 0), ("2026", 0)]
    );
    // a booking after today ends the range
    let rows = vec![sum("2026-11", 1), sum("2027-02", 2)];
    let future = fill_empty_periods(rows, 7, None, None, TODAY);
    assert_eq!(
        periods(&future),
        [
            ("2026-11", 1),
            ("2026-12", 0),
            ("2027-01", 0),
            ("2027-02", 2)
        ]
    );
}

#[test]
fn a_range_over_the_period_cap_stays_unfilled_and_in_order() {
    let rows = vec![sum("2025-03", -100), sum("2026-01", 40)];
    let out = fill_empty_periods(rows, 7, Some("1000-01-01"), Some("2026-12-31"), TODAY);
    assert_eq!(periods(&out), [("2025-03", -100), ("2026-01", 40)]);
}
