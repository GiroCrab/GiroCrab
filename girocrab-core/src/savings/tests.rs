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
