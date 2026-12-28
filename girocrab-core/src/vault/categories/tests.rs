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

/// GitHub #4102 review: `list_categories_filtered_amount` never emits the NULL-category total,
/// so the separate aggregate must expose it with split parts and the independent tag filter.
#[test]
fn uncategorized_filtered_amount_covers_unsplit_and_split_parts() {
    use crate::models::{BookingDirection, TransactionSplitInput};
    use crate::test_support::TempDir;
    use crate::vault::Vault;
    use rusqlite::params;

    let dir = TempDir::new("uncategorized-amount");
    let v = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
    // Das MutexGuard von `v.db()` muss vor allen Vault-Methoden enden, sonst deadlockt
    // `set_transaction_splits` beim erneuten `self.db()` (# CodeRabbit #4102 review).
    let (category_id, split, tagged) = {
        let db = v.db().unwrap();
        db.execute("INSERT INTO account_groups(name) VALUES ('G')", [])
            .unwrap();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name) VALUES (1, 'A1', 'Konto')",
            [],
        )
        .unwrap();
        db.execute("INSERT INTO categories(name) VALUES ('Wohnen')", [])
            .unwrap();
        let category_id = db.last_insert_rowid();
        let booking = |external: &str, date: &str, cents: i64, checked: i64| {
            db.execute(
                "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, checked, counterparty) \
                 VALUES (1, ?1, ?2, ?3, ?4, 'Laden')",
                params![external, date, cents, checked],
            )
            .unwrap();
            db.last_insert_rowid()
        };
        booking("T1", "2026-01-10", -1_000, 0);
        // Parent-Betrag muss exakt der Summe der Split-Teile (-700 + -300) entsprechen.
        let split = booking("T2", "2026-01-12", -1_000, 0);
        let tagged = booking("T3", "2026-01-15", -500, 0);
        booking("T4", "2026-01-16", -400, 1);
        booking("T5", "2026-01-17", 200, 0); // Einnahme, nicht im Expense-Scope
        (category_id, split, tagged)
    };
    v.set_transaction_splits(
        split,
        vec![
            TransactionSplitInput {
                uuid: None,
                category_id: Some(category_id),
                amount_cents: -700,
                note: String::new(),
            },
            TransactionSplitInput {
                uuid: None,
                category_id: None,
                amount_cents: -300,
                note: String::new(),
            },
        ],
    )
    .unwrap();
    let tag = v.create_tag("Reise".into(), String::new()).unwrap().id;
    v.set_booking_tags(tagged, vec![tag]).unwrap();

    let amount =
        |from: Option<&str>, checked: Option<bool>, tag_ids: Vec<i64>, untagged_only: bool| {
            v.uncategorized_filtered_amount(
                from.map(str::to_string),
                None,
                vec![],
                checked,
                BookingDirection::Expense,
                None,
                None,
                tag_ids,
                untagged_only,
            )
            .unwrap()
        };
    // T1 (-1000) + der unkategorisierte Split-Teil von T2 (-300) + T3 (-500) + T4 (-400).
    assert_eq!(amount(None, None, vec![], false), -2_200);
    // Der Tag-Filter bleibt unabhängig vom Kategorie-Filter.
    assert_eq!(amount(None, None, vec![tag], false), -500);
    assert_eq!(amount(None, None, vec![], true), -1_700);
    assert_eq!(amount(None, Some(true), vec![], false), -400);
    assert_eq!(amount(Some("2026-01-14"), None, vec![], false), -900);

    // Die Kategorie-Abfrage liefert trotz des NULL-Gruppenbetrags keine ID-0-Zeile.
    let rows = v
        .list_categories_filtered_amount(
            None,
            None,
            vec![],
            None,
            BookingDirection::Expense,
            None,
            None,
            vec![],
            false,
        )
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, category_id);
    assert_eq!(rows[0].own_total_cents, -700);
}
