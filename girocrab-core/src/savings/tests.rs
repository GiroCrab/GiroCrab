use super::*;
use std::sync::Arc;

fn day(text: &str) -> Date {
    parse_iso(text).unwrap()
}

fn temp_vault(tag: &str) -> (Arc<Vault>, crate::test_support::TempDir) {
    let dir = crate::test_support::TempDir::new(tag);
    let path = dir.path().join("savings.db");
    let vault = Vault::open(path.to_string_lossy().to_string(), vec![7u8; 32]).unwrap();
    (vault, dir)
}

fn ledger(opening_cents: i64) -> Ledger {
    Ledger {
        opening_cents,
        opening_date: None,
        bookings: HashMap::new(),
        credits: HashMap::new(),
        known: HashMap::new(),
        last_known: None,
        credited_cents: 0,
        credited_count: 0,
        last_credit_date: None,
    }
}

fn setup(rate_ppm: i64, interval: SavingsInterval, start: &str) -> SavingsSetup {
    SavingsSetup {
        rate_ppm,
        interval,
        start_date: start.into(),
    }
}

#[test]
fn period_ends_follow_the_calendar() {
    assert!(is_period_end(SavingsInterval::Monthly, day("2024-02-29")));
    assert!(!is_period_end(SavingsInterval::Monthly, day("2024-02-28")));
    assert!(is_period_end(SavingsInterval::Quarterly, day("2024-06-30")));
    assert!(!is_period_end(
        SavingsInterval::Quarterly,
        day("2024-05-31")
    ));
    assert!(is_period_end(SavingsInterval::Yearly, day("2024-12-31")));
    assert!(!is_period_end(SavingsInterval::Yearly, day("2024-12-30")));

    assert_eq!(
        next_period_end(SavingsInterval::Monthly, day("2024-01-01")),
        Some(day("2024-01-31"))
    );
    // a start on a period end books the next period, not the same day
    assert_eq!(
        next_period_end(SavingsInterval::Monthly, day("2024-01-31")),
        Some(day("2024-02-29"))
    );
    assert_eq!(
        next_period_end(SavingsInterval::Quarterly, day("2024-03-31")),
        Some(day("2024-06-30"))
    );
    assert_eq!(
        next_period_end(SavingsInterval::Yearly, day("2024-12-31")),
        Some(day("2025-12-31"))
    );
}

#[test]
fn changed_terms_do_not_rewrite_booked_periods() {
    let mut l = ledger(1_000_000);
    // a yearly credit 2024-12-31 is already booked
    l.credits.insert(day("2024-12-31"), 30_000);
    l.known
        .insert(credit_id("|offline-x", day("2024-12-31")), false);
    l.last_known = Some(day("2024-12-31"));
    l.credited_cents = 30_000;
    l.credited_count = 1;
    l.last_credit_date = Some(day("2024-12-31"));

    // switching to monthly books only the periods after the booked credit
    let sim = simulate(
        &l,
        &setup(30_000, SavingsInterval::Monthly, "2024-01-01"),
        "|offline-x",
        day("2025-03-31"),
    );
    let days: Vec<Date> = sim.due.iter().map(|(d, _)| *d).collect();
    assert_eq!(
        days,
        vec![day("2025-01-31"), day("2025-02-28"), day("2025-03-31")]
    );
    // ... and compounds on the balance that includes the booked credit
    let sum: i64 = sim.due.iter().map(|(_, c)| *c).sum();
    assert!((7_000..8_000).contains(&sum), "sum {sum}");
    assert_eq!(sim.balance_cents, 1_030_000);
}

#[test]
fn yearly_interest_is_rate_on_the_balance() {
    let mut l = ledger(1_000_000); // 10,000.00
    let sim = simulate(
        &l,
        &setup(30_000, SavingsInterval::Yearly, "2024-01-01"),
        "|offline-x",
        day("2024-12-31"),
    );
    assert_eq!(sim.due, vec![(day("2024-12-31"), 30_082)]); // 366 days of 2024 (actual/365)
    assert_eq!(sim.accrued_cents, 30_082);
    // the due credit is not part of the booked balance yet
    assert_eq!(sim.balance_cents, 1_000_000);
    // the next year starts with the compounded balance
    assert_eq!(sim.next_credit_date, Some(day("2025-12-31")));
    assert_eq!(sim.next_credit_cents, 30_902);

    // a booking during the year counts from its day on
    l.bookings.insert(day("2024-07-01"), 1_000_000);
    let sim = simulate(
        &l,
        &setup(30_000, SavingsInterval::Yearly, "2024-01-01"),
        "|offline-x",
        day("2024-12-31"),
    );
    // 10,000 for 182 days + 20,000 for 184 days at 3 %
    assert_eq!(sim.due, vec![(day("2024-12-31"), 45_205)]);
}

#[test]
fn monthly_credits_compound() {
    let l = ledger(1_000_000);
    let sim = simulate(
        &l,
        &setup(30_000, SavingsInterval::Monthly, "2024-01-01"),
        "|offline-x",
        day("2024-12-31"),
    );
    assert_eq!(sim.due.len(), 12);
    assert_eq!(sim.due[0].0, day("2024-01-31"));
    assert_eq!(sim.due[11].0, day("2024-12-31"));
    let sum: i64 = sim.due.iter().map(|(_, c)| *c).sum();
    assert!((30_000..31_000).contains(&sum), "sum {sum}");
    // at the last day of the year every credit of the year is due
    assert_eq!(sim.accrued_cents, sum);
    assert_eq!(sim.balance_cents, 1_000_000);
}

#[test]
fn a_deleted_credit_is_not_booked_again() {
    let (v, _dir) = temp_vault("savings-deleted");
    let start = iso(add_days(today(), -400).unwrap());
    let id = v
        .create_savings_account(
            "Tagesgeld".into(),
            "EUR".into(),
            1_000_000,
            setup(30_000, SavingsInterval::Yearly, &start),
        )
        .unwrap();
    let booked = v.savings_status(id).unwrap().credited_count;
    assert!(booked >= 1);

    let credit: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT id FROM transactions WHERE account_id = ?1 AND external_id LIKE 'savings-interest-%' LIMIT 1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    v.delete_manual_booking(credit).unwrap();
    assert_eq!(v.savings_status(id).unwrap().credited_count, booked - 1);

    // the deleted credit stays deleted; only the still due ones may book
    assert_eq!(v.book_savings_interest(Some(id)).unwrap(), 0);
    assert_eq!(v.savings_status(id).unwrap().credited_count, booked - 1);
}

#[test]
fn creating_and_booking_keeps_the_balance_in_step() {
    let (v, _dir) = temp_vault("savings-create");
    let start = iso(add_days(today(), -400).unwrap());
    let id = v
        .create_savings_account(
            "Tagesgeld".into(),
            "EUR".into(),
            1_000_000,
            setup(30_000, SavingsInterval::Yearly, &start),
        )
        .unwrap();

    let infos = v.list_savings_accounts().unwrap();
    assert_eq!(infos.len(), 1);
    assert_eq!(infos[0].account_id, id);
    assert!(infos[0].status.credited_count >= 1);
    assert!(infos[0].status.credited_cents > 0);
    assert_eq!(infos[0].status.next_credit_date.len(), 10);

    let account = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == id)
        .unwrap();
    assert_eq!(account.kind, AccountKind::Savings);
    assert_eq!(
        account.balance_cents,
        1_000_000 + infos[0].status.credited_cents
    );

    // idempotent
    assert_eq!(v.book_savings_interest(Some(id)).unwrap(), 0);
    assert_eq!(
        v.savings_status(id).unwrap().credited_cents,
        infos[0].status.credited_cents
    );

    // a booked credit is history: a new rate keeps it exactly as it is
    v.update_savings_setup(id, setup(50_000, SavingsInterval::Yearly, &start))
        .unwrap();
    assert_eq!(
        v.savings_status(id).unwrap().credited_cents,
        infos[0].status.credited_cents
    );
    assert_eq!(
        v.savings_status(id).unwrap().credited_count,
        infos[0].status.credited_count
    );

    // switching off stops the automatic credits but keeps the account
    v.clear_savings_setup(id).unwrap();
    assert!(v.list_savings_accounts().unwrap().is_empty());
    assert_eq!(v.book_savings_interest(None).unwrap(), 0);
}

#[test]
fn only_offline_savings_accounts_take_interest_terms() {
    let (v, _dir) = temp_vault("savings-kind");
    let cash = v
        .create_offline_account("Bargeld".into(), AccountKind::Cash, "EUR".into(), 0)
        .unwrap();
    assert!(
        v.update_savings_setup(
            cash,
            setup(30_000, SavingsInterval::Monthly, &crate::dates::today_iso()),
        )
        .is_err()
    );
    assert!(v.savings_status(cash).is_err());
}

#[test]
fn terms_travel_with_the_account_and_the_newest_edit_wins() {
    let dir = crate::test_support::TempDir::new("savings-merge");
    let key = vec![7u8; 32];
    let a = Vault::open(
        dir.path().join("a.db").to_string_lossy().to_string(),
        key.clone(),
    )
    .unwrap();
    let b = Vault::open(
        dir.path().join("b.db").to_string_lossy().to_string(),
        key.clone(),
    )
    .unwrap();
    let id = a
        .create_savings_account(
            "Rücklage".into(),
            "EUR".into(),
            500_000,
            setup(20_000, SavingsInterval::Quarterly, "2024-01-01"),
        )
        .unwrap();

    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    let after = b.list_savings_accounts().unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].setup.rate_ppm, 20_000);
    assert_eq!(after[0].setup.interval, SavingsInterval::Quarterly);

    a.update_savings_setup(id, setup(35_000, SavingsInterval::Monthly, "2024-02-01"))
        .unwrap();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    let after = b.list_savings_accounts().unwrap();
    assert_eq!(after[0].setup.rate_ppm, 35_000);
    assert_eq!(after[0].setup.start_date, "2024-02-01");

    a.clear_savings_setup(id).unwrap();
    b.merge_other_vault(a.file_path(), key).unwrap();
    assert!(b.list_savings_accounts().unwrap().is_empty());
}

#[test]
fn start_on_period_end_keeps_its_first_day_and_preview_matches_posting() {
    let l = ledger(1_000_000);
    // 2025-01-31 is a month end: its accrual belongs to the Feb 28 credit
    // (Jan 31 + Feb 1..28 = 29 days at 3 %).
    let sim = simulate(
        &l,
        &setup(30_000, SavingsInterval::Monthly, "2025-01-31"),
        "|offline-x",
        day("2025-02-28"),
    );
    assert_eq!(sim.due, vec![(day("2025-02-28"), 2_384)]);
    assert_eq!(sim.accrued_cents, 2_384);

    // On the start day the preview still points at the next period end and
    // includes the accrual of the start day itself.
    let preview = simulate(
        &l,
        &setup(30_000, SavingsInterval::Monthly, "2025-01-31"),
        "|offline-x",
        day("2025-01-31"),
    );
    assert_eq!(preview.next_credit_date, Some(day("2025-02-28")));
    assert_eq!(preview.next_credit_cents, 2_384);
    assert_eq!(preview.accrued_cents, 82);

    // A Jan 30 start posts at the Jan 31 boundary like the preview says.
    let preview = simulate(
        &l,
        &setup(30_000, SavingsInterval::Monthly, "2025-01-30"),
        "|offline-x",
        day("2025-01-30"),
    );
    assert_eq!(preview.next_credit_date, Some(day("2025-01-31")));
    assert_eq!(preview.next_credit_cents, 164);
    let posted = simulate(
        &l,
        &setup(30_000, SavingsInterval::Monthly, "2025-01-30"),
        "|offline-x",
        day("2025-01-31"),
    );
    assert_eq!(posted.due, vec![(day("2025-01-31"), 164)]);
}

#[test]
fn future_dated_bookings_are_excluded_from_the_balance_but_projected_in_the_forecast() {
    let mut l = ledger(1_000_000);
    l.bookings.insert(day("2024-01-20"), 1_000_000);
    // start Feb 1, as-of Jan 10: the Jan 20 booking is after the as-of date
    let sim = simulate(
        &l,
        &setup(30_000, SavingsInterval::Monthly, "2024-02-01"),
        "|offline-x",
        day("2024-01-10"),
    );
    assert_eq!(sim.balance_cents, 1_000_000);
    assert_eq!(sim.accrued_cents, 0);
    assert_eq!(sim.next_credit_date, Some(day("2024-02-29")));
    // deposited before the start, so it earns for all 29 days of Feb
    assert_eq!(sim.next_credit_cents, 4_767);
}

#[test]
fn next_credit_forecast_counts_already_recorded_future_bookings() {
    let mut l = ledger(1_000_000);
    l.bookings.insert(day("2025-01-20"), 1_000_000);
    let sim = simulate(
        &l,
        &setup(30_000, SavingsInterval::Monthly, "2025-01-01"),
        "|offline-x",
        day("2025-01-10"),
    );
    assert_eq!(sim.balance_cents, 1_000_000);
    assert_eq!(sim.accrued_cents, 822); // 10 days of 10,000.00 at 3 %
    assert_eq!(sim.next_credit_date, Some(day("2025-01-31")));
    // 10 days before + 9 days at 10,000 + 12 days at 20,000 = 43 day-units
    assert_eq!(sim.next_credit_cents, 3_534);
}

#[test]
fn editing_a_savings_credit_date_is_rejected() {
    let (v, _dir) = temp_vault("savings-credit-date");
    let start = iso(add_days(today(), -400).unwrap());
    let id = v
        .create_savings_account(
            "Tagesgeld".into(),
            "EUR".into(),
            1_000_000,
            setup(30_000, SavingsInterval::Yearly, &start),
        )
        .unwrap();
    let credit: (i64, String, i64, String, String, String) = v
        .db()
        .unwrap()
        .query_row(
            "SELECT id, booking_date, amount_cents, counterparty, purpose, note
               FROM transactions WHERE account_id = ?1
                AND external_id LIKE 'savings-interest-%' LIMIT 1",
            [id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .unwrap();
    let moved = iso(add_days(parse_iso(&credit.1).unwrap(), 1).unwrap());
    let result = v.save_manual_booking_with_splits(
        id,
        Some(credit.0),
        crate::offline::ManualBookingSetup {
            booking_date: moved,
            amount_cents: credit.2,
            counterparty: credit.3,
            purpose: credit.4,
            category_id: None,
            note: credit.5,
        },
        None,
    );
    assert!(result.is_err());
    let stored: String = v
        .db()
        .unwrap()
        .query_row(
            "SELECT booking_date FROM transactions WHERE id = ?1",
            [credit.0],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, credit.1);
}

#[test]
fn cleared_opening_balance_still_gets_credits_in_its_balance() {
    let (v, _dir) = temp_vault("savings-cleared-opening");
    let id = v
        .create_savings_account(
            "Tagesgeld".into(),
            "EUR".into(),
            1_000_000,
            setup(30_000, SavingsInterval::Monthly, &crate::dates::today_iso()),
        )
        .unwrap();
    v.set_account_opening_balance(id, None, String::new())
        .unwrap();
    let start = iso(add_days(today(), -400).unwrap());
    // a deposit recorded as an ordinary booking replaces the cleared opening balance
    v.save_manual_booking(
        id,
        None,
        crate::offline::ManualBookingSetup {
            booking_date: start.clone(),
            amount_cents: 1_000_000,
            counterparty: "Einlage".into(),
            purpose: String::new(),
            category_id: None,
            note: String::new(),
        },
    )
    .unwrap();
    // backdated setup posts due credits after the opening balance was cleared
    v.update_savings_setup(id, setup(30_000, SavingsInterval::Monthly, &start))
        .unwrap();
    let sum: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT IFNULL(SUM(amount_cents), 0) FROM transactions
              WHERE account_id = ?1 AND deleted_ms IS NULL",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    let status = v.savings_status(id).unwrap();
    assert!(status.credited_count > 0);
    assert!(sum > 0);
    let balance = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == id)
        .unwrap()
        .balance_cents;
    assert_eq!(balance, sum);
    assert_eq!(status.balance_cents, sum);
}

fn credit_rows(v: &Vault, account_id: i64, live_only: bool) -> Vec<(String, String, i64)> {
    let sql = if live_only {
        "SELECT external_id, booking_date, amount_cents FROM transactions
          WHERE account_id = ?1 AND deleted_ms IS NULL
            AND external_id LIKE 'savings-interest-%' ORDER BY booking_date, external_id"
    } else {
        "SELECT external_id, booking_date, amount_cents FROM transactions
          WHERE account_id = ?1 AND external_id LIKE 'savings-interest-%'
          ORDER BY booking_date, external_id"
    };
    v.db()
        .unwrap()
        .prepare(sql)
        .unwrap()
        .query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn credit_periods(
    rows: &[(String, String, i64)],
    start: Date,
) -> HashMap<String, ((Date, Date), i64)> {
    let mut out = HashMap::new();
    let mut previous: Option<Date> = None;
    for (key, date, amount) in rows {
        let date = parse_iso(date).unwrap();
        let from = previous
            .and_then(|p| add_days(p, 1))
            .unwrap_or(start.min(date));
        out.insert(key.clone(), ((from, date), *amount));
        previous = Some(date);
    }
    out
}

#[test]
fn merge_converges_overlapping_credits_of_different_intervals() {
    for quarterly_wins in [true, false] {
        let dir = crate::test_support::TempDir::new("savings-merge-intervals");
        let key = vec![7u8; 32];
        let a = Vault::open(
            dir.path().join("a.db").to_string_lossy().to_string(),
            key.clone(),
        )
        .unwrap();
        let b = Vault::open(
            dir.path().join("b.db").to_string_lossy().to_string(),
            key.clone(),
        )
        .unwrap();
        let a_id = a
            .create_offline_account(
                "Tagesgeld".into(),
                AccountKind::Savings,
                "EUR".into(),
                1_000_000,
            )
            .unwrap();
        b.merge_other_vault(a.file_path(), key.clone()).unwrap();
        let b_id = b
            .list_accounts()
            .unwrap()
            .into_iter()
            .find(|x| x.kind == AccountKind::Savings)
            .unwrap()
            .id;
        let start = iso(add_days(today(), -400).unwrap());
        let a_setup = setup(30_000, SavingsInterval::Monthly, &start);
        let b_setup = setup(30_000, SavingsInterval::Quarterly, &start);
        a.update_savings_setup(a_id, a_setup.clone()).unwrap();
        b.update_savings_setup(b_id, b_setup.clone()).unwrap();
        // Force which device's terms win; the other's schedule overlaps it.
        let (winner, loser, winner_id, loser_id, winner_setup, loser_setup) = if quarterly_wins {
            (&b, &a, b_id, a_id, b_setup.clone(), a_setup.clone())
        } else {
            (&a, &b, a_id, b_id, a_setup.clone(), b_setup.clone())
        };
        let term_revision = |v: &Vault, id: i64| -> i64 {
            v.db()
                .unwrap()
                .query_row(
                    "SELECT updated_ms FROM savings_terms WHERE account_id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .unwrap()
        };
        let forced = term_revision(&a, a_id).max(term_revision(&b, b_id)) + 10_000;
        winner
            .db()
            .unwrap()
            .execute(
                "UPDATE savings_terms SET updated_ms = ?2 WHERE account_id = ?1",
                params![winner_id, forced],
            )
            .unwrap();
        let winner_before = credit_rows(winner, winner_id, true);
        let loser_before = credit_rows(loser, loser_id, true);
        assert!(!winner_before.is_empty() && !loser_before.is_empty());
        assert_ne!(winner_before.len(), loser_before.len());
        {
            // a credit can be linked to a loan; the link goes with the credit
            let db = loser.db().unwrap();
            db.execute_batch(
                "INSERT INTO accounts(group_id, external_ref, name, kind, created_ms)
                 SELECT group_id, 'offline-loan-1', 'Kredit', 'loan', 1000 FROM accounts LIMIT 1;",
            )
            .unwrap();
            db.execute(
                "INSERT INTO loan_links(transaction_id, loan_account_id)
                 SELECT id, ?2 FROM transactions WHERE account_id = ?1 AND deleted_ms IS NULL",
                params![loser_id, db.last_insert_rowid()],
            )
            .unwrap();
        }
        let winner_periods =
            credit_periods(&winner_before, parse_iso(&winner_setup.start_date).unwrap());
        let loser_periods =
            credit_periods(&loser_before, parse_iso(&loser_setup.start_date).unwrap());

        a.merge_other_vault(b.file_path(), key.clone()).unwrap();
        b.merge_other_vault(a.file_path(), key.clone()).unwrap();
        // stable on repeated merges
        let live_a = credit_rows(&a, a_id, true);
        a.merge_other_vault(b.file_path(), key.clone()).unwrap();
        b.merge_other_vault(a.file_path(), key.clone()).unwrap();
        assert_eq!(live_a, credit_rows(&a, a_id, true));
        assert_eq!(live_a, credit_rows(&b, b_id, true));

        for vault in [&a, &b] {
            let left: i64 = vault
                .db()
                .unwrap()
                .query_row(
                    "SELECT count(*) FROM loan_links l JOIN transactions t ON t.id = l.transaction_id
                      WHERE t.deleted_ms IS NOT NULL",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(left, 0, "a removed credit keeps no loan link");
        }

        // the winning schedule's credits survive with their amounts
        let merged: HashMap<_, _> = live_a
            .iter()
            .map(|(k, d, amount)| (k.clone(), (parse_iso(d).unwrap(), *amount)))
            .collect();
        for (key, date, amount) in &winner_before {
            assert_eq!(
                merged.get(key),
                Some(&(parse_iso(date).unwrap(), *amount)),
                "winner credit {key}"
            );
        }
        // every surviving loser credit is outside the winner's periods and no
        // two credits cover the same accrual day
        let mut covered: Vec<(Date, Date)> = Vec::new();
        for (key, date, _) in &live_a {
            let period = winner_periods
                .get(key)
                .or_else(|| loser_periods.get(key))
                .unwrap_or_else(|| panic!("unknown credit {key}"))
                .0;
            assert_eq!(period.1, parse_iso(date).unwrap());
            covered.push(period);
        }
        covered.sort();
        for pair in covered.windows(2) {
            assert!(
                pair[0].1 < pair[1].0,
                "overlapping accrual periods: {:?} and {:?}",
                pair[0],
                pair[1]
            );
        }
        assert_eq!(
            a.savings_status(a_id).unwrap(),
            b.savings_status(b_id).unwrap()
        );
        let balance_a = a
            .list_accounts()
            .unwrap()
            .into_iter()
            .find(|x| x.id == a_id)
            .unwrap()
            .balance_cents;
        let balance_b = b
            .list_accounts()
            .unwrap()
            .into_iter()
            .find(|x| x.id == b_id)
            .unwrap()
            .balance_cents;
        assert_eq!(balance_a, balance_b);
        let status = a.savings_status(a_id).unwrap();
        assert_eq!(balance_a, 1_000_000 + status.credited_cents);
        if quarterly_wins {
            // monthly credits between quarter ends overlapped and were removed
            assert!(credit_rows(&a, a_id, false).len() > live_a.len());
        }
        // a booking run afterwards stays convergent (and does not rebook removed periods)
        let booked_a = a.book_savings_interest(Some(a_id)).unwrap();
        let booked_b = b.book_savings_interest(Some(b_id)).unwrap();
        assert_eq!(booked_a, booked_b);
        assert_eq!(credit_rows(&a, a_id, true), credit_rows(&b, b_id, true));
    }
}

#[test]
fn switch_off_survives_a_missing_terms_row_and_an_ahead_peer() {
    let dir = crate::test_support::TempDir::new("savings-merge-off");
    let key = vec![7u8; 32];
    let a = Vault::open(
        dir.path().join("a.db").to_string_lossy().to_string(),
        key.clone(),
    )
    .unwrap();
    let b = Vault::open(
        dir.path().join("b.db").to_string_lossy().to_string(),
        key.clone(),
    )
    .unwrap();
    let id = a
        .create_offline_account(
            "Tagesgeld".into(),
            AccountKind::Savings,
            "EUR".into(),
            500_000,
        )
        .unwrap();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    // B switches off before it has ever seen a terms row.
    b.clear_savings_setup(id).unwrap();
    let b_off_ms: i64 = b
        .db()
        .unwrap()
        .query_row(
            "SELECT updated_ms FROM savings_terms WHERE account_id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    // A enabled interest earlier; its older active row must not revive B.
    a.update_savings_setup(id, setup(30_000, SavingsInterval::Monthly, "2024-01-01"))
        .unwrap();
    a.db()
        .unwrap()
        .execute(
            "UPDATE savings_terms SET updated_ms = ?2 WHERE account_id = ?1",
            params![id, b_off_ms - 1_000],
        )
        .unwrap();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    assert!(b.list_savings_accounts().unwrap().is_empty());

    // A peer whose clock is ahead: B already holds its future stamp and a
    // local switch-off advances past it; merging the same snapshot again stays off.
    let ahead = crate::dates::now_ms() + 86_400_000;
    a.db()
        .unwrap()
        .execute(
            "UPDATE savings_terms SET active = 1, updated_ms = ?2 WHERE account_id = ?1",
            params![id, ahead],
        )
        .unwrap();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    assert_eq!(b.list_savings_accounts().unwrap().len(), 1);
    b.clear_savings_setup(id).unwrap();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    assert!(b.list_savings_accounts().unwrap().is_empty());

    // a strictly newer enable still replaces the switch-off
    b.db()
        .unwrap()
        .execute(
            "UPDATE savings_terms SET active = 1, updated_ms = updated_ms + 1 WHERE account_id = ?1",
            [id],
        )
        .unwrap();
    let newer: i64 = b
        .db()
        .unwrap()
        .query_row(
            "SELECT updated_ms FROM savings_terms WHERE account_id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    a.db()
        .unwrap()
        .execute(
            "UPDATE savings_terms SET active = 1, updated_ms = ?2 WHERE account_id = ?1",
            params![id, newer + 1],
        )
        .unwrap();
    b.merge_other_vault(a.file_path(), key).unwrap();
    assert_eq!(b.list_savings_accounts().unwrap().len(), 1);
}

#[test]
fn equal_stamp_terms_merge_deterministically_both_ways() {
    let dir = crate::test_support::TempDir::new("savings-merge-tie");
    let key = vec![7u8; 32];
    let a = Vault::open(
        dir.path().join("a.db").to_string_lossy().to_string(),
        key.clone(),
    )
    .unwrap();
    let b = Vault::open(
        dir.path().join("b.db").to_string_lossy().to_string(),
        key.clone(),
    )
    .unwrap();
    let id = a
        .create_offline_account(
            "Tagesgeld".into(),
            AccountKind::Savings,
            "EUR".into(),
            500_000,
        )
        .unwrap();
    a.update_savings_setup(id, setup(20_000, SavingsInterval::Monthly, "2024-01-01"))
        .unwrap();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    b.update_savings_setup(id, setup(30_000, SavingsInterval::Yearly, "2024-02-01"))
        .unwrap();
    let stamp = crate::dates::now_ms() + 5_000;
    for v in [&a, &b] {
        v.db()
            .unwrap()
            .execute(
                "UPDATE savings_terms SET updated_ms = ?2 WHERE account_id = ?1",
                params![id, stamp],
            )
            .unwrap();
    }
    a.merge_other_vault(b.file_path(), key.clone()).unwrap();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    let setup_a = a.list_savings_accounts().unwrap()[0].setup.clone();
    let setup_b = b.list_savings_accounts().unwrap()[0].setup.clone();
    assert_eq!(setup_a, setup_b);
    // the tuple (rate, interval, start, active) tie-break picks the larger row
    assert_eq!(setup_a.rate_ppm, 30_000);
    assert_eq!(setup_a.interval, SavingsInterval::Yearly);
}

/// Three devices with the same yearly credit, its key and its amount.
fn shared_credit() -> (Vec<Arc<Vault>>, crate::test_support::TempDir, String, i64) {
    let (a, dir) = temp_vault("savings-merge-corrected");
    let id = a
        .create_offline_account(
            "Tagesgeld".into(),
            AccountKind::Savings,
            "EUR".into(),
            1_000_000,
        )
        .unwrap();
    let start = iso(add_days(today(), -400).unwrap());
    a.update_savings_setup(id, setup(30_000, SavingsInterval::Yearly, &start))
        .unwrap();
    a.book_savings_interest(Some(id)).unwrap();
    let (ext, _, booked) = credit_rows(&a, id, true)[0].clone();
    assert!(booked > 1000);
    let mut vaults = vec![a];
    for name in ["b.db", "c.db"] {
        let path = dir.path().join(name).to_string_lossy().to_string();
        let v = Vault::open(path, vec![7u8; 32]).unwrap();
        pull(&v, &vaults[0]);
        vaults.push(v);
    }
    (vaults, dir, ext, booked)
}

fn pull(into: &Vault, from: &Vault) {
    into.merge_other_vault(from.file_path(), vec![7u8; 32])
        .unwrap();
}

fn parts_of(amounts: &[i64]) -> Vec<crate::models::TransactionSplitInput> {
    amounts
        .iter()
        .map(|&amount_cents| crate::models::TransactionSplitInput {
            uuid: None,
            category_id: None,
            amount_cents,
            note: String::new(),
        })
        .collect()
}

/// The user corrects the credit in the booking form, a moment after the last edit.
fn correct(
    v: &Vault,
    ext: &str,
    amount_cents: i64,
    parts: Option<Vec<crate::models::TransactionSplitInput>>,
) {
    std::thread::sleep(std::time::Duration::from_millis(5));
    let (id, account, booking_date): (i64, i64, String) = v
        .db()
        .unwrap()
        .query_row(
            "SELECT id, account_id, booking_date FROM transactions WHERE external_id = ?1",
            [ext],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    v.save_manual_booking_with_splits(
        account,
        Some(id),
        crate::offline::ManualBookingSetup {
            booking_date,
            amount_cents,
            counterparty: "Bank".into(),
            purpose: String::new(),
            category_id: None,
            note: String::new(),
        },
        parts,
    )
    .unwrap();
}

fn booking_id(v: &Vault, ext: &str) -> i64 {
    let sql = "SELECT id FROM transactions WHERE external_id = ?1";
    v.db().unwrap().query_row(sql, [ext], |r| r.get(0)).unwrap()
}

/// Amount and parts of the credit, each part with its number of tags.
fn credit_state(v: &Vault, ext: &str) -> (i64, Vec<(i64, i64)>) {
    let id = booking_id(v, ext);
    let db = v.db().unwrap();
    let sql = "SELECT amount_cents FROM transactions WHERE id = ?1";
    let amount = db.query_row(sql, [id], |r| r.get(0)).unwrap();
    let parts = db
        .prepare(
            "SELECT s.amount_cents, (SELECT COUNT(*) FROM transaction_tags x
                                      WHERE x.transaction_id = s.transaction_id AND x.part_uuid = s.uuid)
               FROM transaction_splits s WHERE s.transaction_id = ?1 ORDER BY s.position",
        )
        .unwrap()
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    (amount, parts)
}

/// Interest the user corrected on one device: the correction wins, not the larger amount.
#[test]
fn a_corrected_credit_keeps_its_amount_after_a_merge() {
    for (parts, other_has_parts) in [
        (None, false),
        (Some([700, 100]), false),
        (Some([700, 100]), true),
    ] {
        for corrected_first in [true, false] {
            let (v, _dir, ext, booked) = shared_credit();
            if other_has_parts {
                v[1].set_transaction_splits(booking_id(&v[1], &ext), parts_of(&[1, booked - 1]))
                    .unwrap();
            }
            correct(&v[0], &ext, 800, parts.map(|p| parts_of(&p)));
            let order = if corrected_first { [0, 1] } else { [1, 0] };
            for _ in 0..2 {
                pull(&v[order[0]], &v[order[1]]);
                pull(&v[order[1]], &v[order[0]]);
            }
            let expected = parts.map_or(Vec::new(), |p| p.map(|cents| (cents, 0)).to_vec());
            for v in &v[..2] {
                assert_eq!(credit_state(v, &ext), (800, expected.clone()));
            }
        }
    }
}

/// The newest correction also wins when a third device passes it on, and a tag stays on its part.
#[test]
fn a_corrected_credit_survives_a_relay() {
    let (v, _dir, ext, booked) = shared_credit();
    let tag = v[0].create_tag("Zins".into(), String::new()).unwrap().id;
    let id = booking_id(&v[0], &ext);
    v[0].set_transaction_splits(id, parts_of(&[booked - 100, 100]))
        .unwrap();
    let uuids: Vec<String> = v[0]
        .db()
        .unwrap()
        .prepare("SELECT uuid FROM transaction_splits WHERE transaction_id = ?1 ORDER BY position")
        .unwrap()
        .query_map([id], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    v[0].set_part_tags(id, uuids[0].clone(), vec![tag]).unwrap();
    pull(&v[1], &v[0]);
    correct(&v[2], &ext, 900, None);
    let mut parts = parts_of(&[700, 100]);
    for (part, uuid) in parts.iter_mut().zip(uuids) {
        part.uuid = Some(uuid);
    }
    correct(&v[0], &ext, 800, Some(parts));
    for (into, from) in [(1, 0), (2, 1), (1, 2), (0, 1), (2, 0)] {
        pull(&v[into], &v[from]);
    }
    for v in &v {
        assert_eq!(credit_state(v, &ext), (800, vec![(700, 1), (100, 0)]));
    }
}

/// Splitting a credit does not correct its amount: the larger one still wins, on every device,
/// and parts that no longer add up go.
#[test]
fn splitting_a_credit_does_not_correct_its_amount() {
    let (v, _dir, ext, booked) = shared_credit();
    // booked by this device under another rate
    v[0].db()
        .unwrap()
        .execute(
            "UPDATE transactions SET amount_cents = 800 WHERE external_id = ?1",
            [&ext],
        )
        .unwrap();
    v[0].set_transaction_splits(booking_id(&v[0], &ext), parts_of(&[700, 100]))
        .unwrap();
    for _ in 0..2 {
        pull(&v[1], &v[0]);
        pull(&v[0], &v[1]);
    }
    for v in &v[..2] {
        assert_eq!(credit_state(v, &ext), (booked, Vec::new()));
    }
}
