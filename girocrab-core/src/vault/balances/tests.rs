use std::collections::HashMap;
use std::sync::Arc;

use rusqlite::params;

use crate::models::{BookingFilter, BookingPage};
use crate::vault::Vault;

fn vault(tag: &str) -> Arc<Vault> {
    Vault::open(
        crate::test_support::thread_temp_path(tag)
            .to_string_lossy()
            .into(),
        vec![7u8; 32],
    )
    .unwrap()
}

/// A checking account; `bank` = with a connection, so its balance is the
/// bank's (`balance_cents` as of `balance_date`), else computed.
fn account(v: &Vault, name: &str, bank: Option<(i64, &str)>) -> i64 {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO account_groups(name, sf_symbol, sort_order) VALUES ('G', 'tray', 1)
         ON CONFLICT DO NOTHING",
        [],
    )
    .unwrap();
    let connection = bank.map(|_| {
        db.execute(
            "INSERT INTO bank_connections(connector, display_name) VALUES ('fints', 'Bank')",
            [],
        )
        .unwrap();
        db.last_insert_rowid()
    });
    let (cents, date) = bank.unwrap_or((0, ""));
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, kind, balance_cents, balance_date)
         VALUES (?1, (SELECT min(id) FROM account_groups), ?2, ?2, 'checking', ?3, ?4)",
        params![connection, name, cents, date],
    )
    .unwrap();
    db.last_insert_rowid()
}

/// Adds a booking; returns its id.
fn add(v: &Vault, account: i64, ext: &str, date: &str, cents: i64) -> i64 {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, currency, counterparty)
         VALUES (?1, ?2, ?3, ?4, 'EUR', ?2)",
        params![account, ext, date, cents],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn page(v: &Vault, filter: BookingFilter) -> BookingPage {
    v.list_transactions(BookingFilter {
        with_balances: true,
        ..filter
    })
    .unwrap()
}

fn after(p: &BookingPage) -> HashMap<i64, i64> {
    p.running_balances
        .iter()
        .map(|b| (b.booking_id, b.balance_cents))
        .collect()
}

fn days(p: &BookingPage) -> Vec<(String, i64)> {
    p.day_balances
        .iter()
        .map(|d| (d.date.clone(), d.balance_cents))
        .collect()
}

#[test]
fn bank_balance_walks_back_and_adds_bookings_after_its_date() {
    let v = vault("rb-bank");
    // the bank reported 1000.00 at the end of 2026-03-02
    let a = account(&v, "Giro", Some((100_000, "2026-03-02")));
    let b1 = add(&v, a, "b1", "2026-03-01", -2_000);
    let b2 = add(&v, a, "b2", "2026-03-01", 5_000);
    let b3 = add(&v, a, "b3", "2026-03-02", -1_000);
    let b4 = add(&v, a, "b4", "2026-03-04", -500);
    let p4 = add(&v, a, "pending-1", "2026-03-05", -9_999);

    let p = page(
        &v,
        BookingFilter {
            account_ids: vec![a],
            ..Default::default()
        },
    );
    let m = after(&p);
    assert_eq!(m[&b4], 99_500);
    assert_eq!(m[&b3], 100_000);
    assert_eq!(m[&b2], 101_000);
    assert_eq!(m[&b1], 96_000);
    assert!(!m.contains_key(&p4), "pending bookings have no balance");
    assert_eq!(
        days(&p),
        vec![
            ("2026-03-05".into(), 99_500),
            ("2026-03-04".into(), 99_500),
            ("2026-03-02".into(), 100_000),
            ("2026-03-01".into(), 101_000),
        ]
    );
    // without the flag nothing is computed
    let plain = v
        .list_transactions(BookingFilter {
            account_ids: vec![a],
            ..Default::default()
        })
        .unwrap();
    assert!(plain.running_balances.is_empty() && plain.day_balances.is_empty());
}

#[test]
fn filters_and_pages_keep_the_balance_of_the_whole_account() {
    let v = vault("rb-filter");
    let a = account(&v, "Giro", Some((10_000, "2026-04-30")));
    let mut ids = Vec::new();
    for n in 0..12 {
        let date = format!("2026-04-{:02}", n + 1);
        ids.push(add(&v, a, &format!("x{n}"), &date, 100 * (n + 1)));
    }
    let all = after(&page(
        &v,
        BookingFilter {
            account_ids: vec![a],
            ..Default::default()
        },
    ));
    // a search that hides most rows: same balances as the full list
    let found = page(
        &v,
        BookingFilter {
            account_ids: vec![a],
            search: Some("x1".into()),
            ..Default::default()
        },
    );
    assert!(!found.running_balances.is_empty());
    for b in &found.running_balances {
        assert_eq!(all[&b.booking_id], b.balance_cents);
    }
    // a later page starts where the first one ended
    let second = page(
        &v,
        BookingFilter {
            account_ids: vec![a],
            limit: 5,
            offset: 5,
            ..Default::default()
        },
    );
    assert_eq!(second.running_balances.len(), 5);
    for b in &second.running_balances {
        assert_eq!(all[&b.booking_id], b.balance_cents);
    }
}

#[test]
fn several_accounts_sum_and_skip_other_accounts_rows() {
    let v = vault("rb-sum");
    let a = account(&v, "Giro", Some((10_000, "2026-05-31")));
    let b = account(&v, "Tagesgeld", Some((50_000, "2026-05-31")));
    let c = account(&v, "Andere", Some((7_000, "2026-05-31")));
    let a1 = add(&v, a, "a1", "2026-05-01", -1_000);
    let b1 = add(&v, b, "b1", "2026-05-02", 2_000);
    let c1 = add(&v, c, "c1", "2026-05-03", 300);
    let p = page(
        &v,
        BookingFilter {
            account_ids: vec![a, b],
            ..Default::default()
        },
    );
    let m = after(&p);
    assert_eq!(m[&b1], 60_000);
    assert_eq!(m[&a1], 58_000);
    assert!(!m.contains_key(&c1));

    // all accounts: every counted account
    let m = after(&page(&v, BookingFilter::default()));
    assert_eq!(m[&c1], 67_000);
    assert_eq!(m[&b1], 66_700);
    assert_eq!(m[&a1], 64_700);
}

#[test]
fn computed_balance_counts_pending_and_stops_at_the_opening_date() {
    let v = vault("rb-opening");
    let a = account(&v, "Import", None);
    let old = add(&v, a, "o1", "2026-01-10", -4_000);
    let b1 = add(&v, a, "b1", "2026-02-01", -1_000);
    let b2 = add(&v, a, "b2", "2026-02-03", 300);
    let pend = add(&v, a, "pending-1", "2026-02-04", -50);
    v.set_account_opening_balance(a, Some(20_000), "2026-02-01".into())
        .unwrap();
    let p = page(
        &v,
        BookingFilter {
            account_ids: vec![a],
            ..Default::default()
        },
    );
    let m = after(&p);
    // balance = 20_000 - 1_000 + 300 - 50 (pending counts in a computed balance)
    assert!(!m.contains_key(&pend));
    assert_eq!(m[&b2], 19_300);
    assert_eq!(m[&b1], 19_000);
    assert!(!m.contains_key(&old), "before the opening date: unknown");
    assert_eq!(
        days(&p),
        vec![
            ("2026-02-04".into(), 19_250),
            ("2026-02-03".into(), 19_300),
            ("2026-02-01".into(), 19_000),
        ]
    );
}

#[test]
fn header_chart_agrees_with_the_list_on_a_computed_balance() {
    let v = vault("rb-chart");
    let a = account(&v, "Import", None);
    let today = crate::dates::today();
    let day = |back: i64| crate::dates::iso(today - crate::dates::days(back));
    add(&v, a, "b1", &day(3), -1_000);
    add(&v, a, "b2", &day(2), 400);
    add(&v, a, "pending-1", &day(0), -50);
    v.set_account_opening_balance(a, Some(10_000), String::new())
        .unwrap();
    let list: HashMap<String, i64> = days(&page(
        &v,
        BookingFilter {
            account_ids: vec![a],
            ..Default::default()
        },
    ))
    .into_iter()
    .collect();
    let chart: HashMap<String, i64> = v
        .balance_history(vec![a], 5)
        .unwrap()
        .into_iter()
        .map(|p| (p.date, p.balance_cents))
        .collect();
    assert_eq!(list.len(), 3);
    for (date, cents) in &list {
        assert_eq!(chart[date], *cents, "{date}");
    }
    assert_eq!(chart[&day(4)], 10_000);
}

#[test]
fn whole_history_reaches_back_to_the_oldest_booking() {
    // #2685: an account closed long ago keeps all its bookings before the old 15-year window
    let v = vault("rb-whole-history");
    let today = crate::dates::today();
    let day = |back: i64| crate::dates::iso(today - crate::dates::days(back));
    let a = account(&v, "Closed", Some((3_000, &day(0))));
    add(&v, a, "old-in", &day(7300), 5_000);
    add(&v, a, "old-out", &day(7000), -2_000);
    let h = v.balance_history(vec![a], 0).unwrap();
    assert_eq!(
        h.first().map(|p| (p.date.clone(), p.balance_cents)),
        Some((day(7301), 0))
    );
    let at = |d: String| h.iter().find(|p| p.date == d).map(|p| p.balance_cents);
    assert_eq!(at(day(7300)), Some(5_000));
    assert_eq!(at(day(6999)), Some(3_000));
    assert_eq!(h.last().map(|p| p.balance_cents), Some(3_000));
}

#[test]
fn legacy_advanzia_hold_never_changes_a_reported_balance_or_running_history() {
    let v = vault("rb-advanzia-legacy-hold");
    let a = account(&v, "Fictional card", Some((-10_000, "2026-03-02")));
    let posted = add(&v, a, "advanzia-post-fictional", "2026-03-02", -1_000);
    let held = add(&v, a, "advanzia-hold-fictional", "2026-03-03", -9_999);
    let p = page(
        &v,
        BookingFilter {
            account_ids: vec![a],
            ..Default::default()
        },
    );
    assert_eq!(after(&p)[&posted], -10_000);
    assert!(
        !after(&p).contains_key(&held),
        "pending bookings have no running balance"
    );
    assert!(
        p.transactions
            .iter()
            .find(|b| b.id == held)
            .unwrap()
            .is_pending
    );
    let db = v.db().unwrap();
    assert_eq!(super::booked_after(&db, a, "2026-03-02").unwrap(), 0);
    assert!(
        super::booked_per_day(&db, &[a], "2026-03-02", None)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn foreign_currency_booking_on_bank_account_never_moves_its_balance() {
    let v = vault("rb-fx-bank-balance");
    let a = account(&v, "Giro", Some((100_000, "2026-03-02")));
    let earlier = add(&v, a, "eur-0", "2026-03-01", -1_000);
    let eur = add(&v, a, "eur-1", "2026-03-02", -5_000);
    let fx_same_day = add(&v, a, "usd-1", "2026-03-02", -9_999);
    let fx_later = add(&v, a, "usd-2", "2026-03-03", -8_888);
    {
        let db = v.db().unwrap();
        db.execute(
            "UPDATE transactions SET currency = 'USD' WHERE id IN (?1, ?2)",
            rusqlite::params![fx_same_day, fx_later],
        )
        .unwrap();
        assert_eq!(super::booked_after(&db, a, "2026-03-02").unwrap(), 0);
        assert_eq!(
            super::booked_per_day(&db, &[a], "2026-03-01", None).unwrap(),
            HashMap::from([("2026-03-02".to_string(), -5_000)])
        );
        // card_open_balance also ignores foreign-currency rows on a EUR card
        assert_eq!(
            crate::connectors::card_open_balance(&db, a).unwrap(),
            Some(-5_000 - 1_000)
        );
    }
    let p = page(
        &v,
        BookingFilter {
            account_ids: vec![a],
            ..Default::default()
        },
    );
    let bal = after(&p);
    assert_eq!(bal[&fx_later], 100_000);
    assert_eq!(bal[&fx_same_day], 100_000);
    assert_eq!(bal[&eur], 100_000);
    assert_eq!(bal[&earlier], 105_000);
    assert_eq!(
        days(&p),
        vec![
            ("2026-03-03".into(), 100_000),
            ("2026-03-02".into(), 100_000),
            ("2026-03-01".into(), 105_000),
        ]
    );
}

#[test]
fn balance_history_excludes_future_dated_bookings_on_bank_and_derived_accounts() {
    let v = vault("bh-future");
    let today = crate::dates::today();
    let today_iso = crate::dates::iso(today);
    let yesterday_iso = crate::dates::iso(today.yesterday().unwrap());
    let tomorrow_iso = crate::dates::iso(today.tomorrow().unwrap());

    // 1. Bank account: balance 1000 € as of yesterday + booking dated tomorrow (-200 €).
    let bank = account(&v, "Giro", Some((100_000, &yesterday_iso)));
    add(&v, bank, "future-bank", &tomorrow_iso, -20_000);
    let bh = v.balance_history(vec![bank], 5).unwrap();
    let last = bh.last().expect("today point");
    assert_eq!(last.date, today_iso);
    assert_eq!(
        last.balance_cents, 100_000,
        "tomorrow's booking must not move today's bank balance_history"
    );

    // 2. Derived account (offline): 1000 € opening balance + booking dated tomorrow (-200 €).
    let derived = account(&v, "Bargeld", None);
    let five_ago = crate::dates::iso(today.checked_sub(jiff::Span::new().days(5)).unwrap());
    v.set_account_opening_balance(derived, Some(100_000), five_ago)
        .unwrap();
    add(&v, derived, "future-derived", &tomorrow_iso, -20_000);
    {
        let db = v.db().unwrap();
        db.execute(
            "UPDATE accounts SET balance_cents = balance_cents - 20000 WHERE id = ?1",
            [derived],
        )
        .unwrap();
    }
    let bh_d = v.balance_history(vec![derived], 5).unwrap();
    let last_d = bh_d.last().expect("today point");
    assert_eq!(last_d.date, today_iso);
    assert_eq!(
        last_d.balance_cents, 100_000,
        "tomorrow's booking already in derived balance must be reversed for today"
    );
}

#[test]
fn balance_history_starts_at_opening_balance_date_for_derived_account() {
    let v = vault("bh-opening-cutoff");
    let today = crate::dates::today();
    let three_ago = crate::dates::iso(today.checked_sub(jiff::Span::new().days(3)).unwrap());
    let ten_ago = crate::dates::iso(today.checked_sub(jiff::Span::new().days(10)).unwrap());

    let derived = account(&v, "Bargeld", None);
    v.set_account_opening_balance(derived, Some(50_000), three_ago.clone())
        .unwrap();

    // Solo derived account: history must not fabricate points before opening_balance_date.
    let solo = v.balance_history(vec![derived], 10).unwrap();
    assert_eq!(
        solo.first().map(|p| p.date.as_str()),
        Some(three_ago.as_str())
    );
    assert!(solo.iter().all(|p| p.balance_cents == 50_000));

    // Combined with an older bank account: before opening_balance_date the derived account contributes 0.
    let bank = account(&v, "Giro", Some((100_000, &ten_ago)));
    add(&v, bank, "seed", &ten_ago, 0);
    let combined = v.balance_history(vec![bank, derived], 10).unwrap();
    let before = combined
        .iter()
        .find(|p| p.date < three_ago)
        .expect("point before opening date");
    assert_eq!(before.balance_cents, 100_000);
    let at_open = combined
        .iter()
        .find(|p| p.date == three_ago)
        .expect("point at opening date");
    assert_eq!(at_open.balance_cents, 150_000);
}

#[test]
fn balance_history_zero_balance_card_does_not_double_count_or_include_future() {
    let v = vault("bh-zero-card");
    let today = crate::dates::today();
    let today_iso = crate::dates::iso(today);
    let yesterday_iso = crate::dates::iso(today.yesterday().unwrap());
    let tomorrow_iso = crate::dates::iso(today.tomorrow().unwrap());
    let ten_ago = crate::dates::iso(today.checked_sub(jiff::Span::new().days(10)).unwrap());

    let card = account(&v, "Visa", Some((0, &ten_ago)));
    {
        let db = v.db().unwrap();
        db.execute(
            "UPDATE accounts SET kind = 'credit_card' WHERE id = ?1",
            [card],
        )
        .unwrap();
    }
    add(&v, card, "c-yest", &yesterday_iso, -5_000);
    add(&v, card, "c-tom", &tomorrow_iso, -1_000);

    let bh = v.balance_history(vec![card], 5).unwrap();
    let last = bh.last().expect("today point");
    assert_eq!(last.date, today_iso);
    assert_eq!(
        last.balance_cents, -5_000,
        "zero-balance credit card must not double-count bookings or include tomorrow's charge"
    );
}

#[test]
fn balance_history_derived_credit_card_uses_additive_balance_before_future_reversal() {
    let v = vault("bh-derived-card-additive");
    let today = crate::dates::today();
    let today_iso = crate::dates::iso(today);
    let yesterday_iso = crate::dates::iso(today.yesterday().unwrap());
    let tomorrow_iso = crate::dates::iso(today.tomorrow().unwrap());

    let card = account(&v, "Offline-Karte", None);
    {
        let db = v.db().unwrap();
        db.execute(
            "UPDATE accounts SET kind = 'credit_card' WHERE id = ?1",
            [card],
        )
        .unwrap();
    }
    add(&v, card, "c1", &yesterday_iso, -5_000);
    let settle_id = add(&v, card, "c2", &tomorrow_iso, 10_000);
    add(&v, card, "c3", &tomorrow_iso, -5_000);
    {
        let db = v.db().unwrap();
        db.execute(
            "UPDATE transactions SET purpose = 'AUSGLEICH' WHERE id = ?1",
            [settle_id],
        )
        .unwrap();
    }
    // Clearing the opening balance sets stored additive balance to sum = 0, while
    // `list_accounts_locked` displays the post-settlement open amount (-5000).
    v.set_account_opening_balance(card, None, yesterday_iso)
        .unwrap();

    let bh = v.balance_history(vec![card], 5).unwrap();
    let last = bh.last().expect("today point");
    assert_eq!(last.date, today_iso);
    assert_eq!(
        last.balance_cents, -5_000,
        "derived credit card must start from stored additive 0 before subtracting tomorrow's net +5000"
    );
}

/// The end-of-day balances of one account, by the list and by the chart, for the days up to today.
fn list_and_chart(v: &Vault, account: i64) -> (Vec<(String, i64)>, HashMap<String, i64>) {
    let list = days(&page(
        v,
        BookingFilter {
            account_ids: vec![account],
            ..Default::default()
        },
    ));
    let chart = v.balance_history(vec![account], 30).unwrap();
    (
        list,
        chart
            .into_iter()
            .map(|p| (p.date, p.balance_cents))
            .collect(),
    )
}

fn as_card(v: &Vault, account: i64) {
    v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET kind = 'credit_card' WHERE id = ?1",
            [account],
        )
        .unwrap();
}

/// What a fetch notes when the balance it stored has the stored holds in it.
fn holds_in_balance(v: &Vault, account: i64) {
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO settings(key, value)
             SELECT 'balance.holds_in.' || id, balance_date || '|' || balance_cents || '|' || currency
               FROM accounts WHERE id = ?1",
            [account],
        )
        .unwrap();
}

/// Enable Banking stores a card balance with the open holds in it (#4439): walking back takes
/// them out again, also when the bank dated the balance before the hold.
#[test]
fn holds_inside_a_card_balance_leave_it_on_their_day() {
    let day = |back: i64| crate::dates::iso(crate::dates::today() - crate::dates::days(back));
    for (balance_date, balance, today) in [(day(0), -10_000, -10_000), (day(2), -2_000, -10_000)] {
        let v = vault("rb-card-holds");
        let a = account(&v, "Karte", Some((balance, &balance_date)));
        as_card(&v, a);
        holds_in_balance(&v, a);
        add(&v, a, "old", &day(3), -500);
        add(&v, a, "b1", &day(1), -3_000);
        add(&v, a, "b2", &day(0), -5_000);
        add(&v, a, "pending-hold-eb-h1", &day(0), -1_500);
        add(&v, a, "pending-hold-eb-h2", &day(1), -500);

        let (list, chart) = list_and_chart(&v, a);
        let expected = [
            (day(0), today),
            (day(1), today + 6_500),
            (day(3), today + 10_000),
        ];
        assert_eq!(list, expected, "balance of {balance_date}");
        for (date, cents) in expected {
            assert_eq!(chart[&date], cents, "chart on {date}");
        }
        assert_eq!(chart[&day(2)], today + 10_000);
    }
}

/// A hold dated after today is no part of today's balance, as with bookings.
#[test]
fn a_later_hold_inside_a_card_balance_counts_from_its_day() {
    let day = |ahead: i64| crate::dates::iso(crate::dates::today() + crate::dates::days(ahead));
    let v = vault("rb-card-later-hold");
    let a = account(&v, "Karte", Some((-10_000, &day(0))));
    as_card(&v, a);
    holds_in_balance(&v, a);
    add(&v, a, "b1", &day(0), -8_000);
    add(&v, a, "pending-hold-eb-h1", &day(2), -2_000);

    let (list, chart) = list_and_chart(&v, a);
    assert_eq!(list, [(day(2), -10_000), (day(0), -8_000)]);
    assert_eq!(chart[&day(0)], -8_000);
    assert_eq!(chart[&day(-1)], 0);
}

/// Without the note the balance leaves the holds out: another bank, holds that could not be
/// fetched this time, or an account the user made a card.
#[test]
fn holds_outside_a_balance_never_move_it() {
    let day = |back: i64| crate::dates::iso(crate::dates::today() - crate::dates::days(back));
    for (hold, card) in [
        ("pending-hold-eb-h1", false),
        ("pending-hold-eb-h1", true),
        ("pending-hold-fints-h1", true),
        ("pending-hold-portal-h1", true),
    ] {
        let v = vault("rb-other-holds");
        let a = account(&v, "Konto", Some((-8_000, &day(0))));
        if card {
            as_card(&v, a);
        }
        add(&v, a, "old", &day(1), -500);
        add(&v, a, "b1", &day(0), -7_000);
        add(&v, a, hold, &day(0), -2_000);

        let (list, chart) = list_and_chart(&v, a);
        assert_eq!(list, [(day(0), -8_000), (day(1), -1_000)], "{hold}");
        assert_eq!(chart[&day(1)], -1_000, "{hold}");
    }
}

/// A card without a balance from the bank (0) shows its open amount. The list adds no booking to
/// it twice, whatever date the zero has, and agrees with the chart (#4440).
#[test]
fn the_open_amount_of_a_zero_card_counts_every_booking_once() {
    let day = |back: i64| crate::dates::iso(crate::dates::today() - crate::dates::days(back));
    for zero_from in [day(10), day(0), String::new()] {
        let v = vault("rb-zero-card");
        let a = account(&v, "Karte", Some((0, &zero_from)));
        as_card(&v, a);
        add(&v, a, "old", &day(12), -2_000);
        add(&v, a, "b1", &day(1), -5_000);
        add(&v, a, "later", &day(-1), -1_000);

        let (list, chart) = list_and_chart(&v, a);
        assert_eq!(
            list,
            [(day(-1), -8_000), (day(1), -7_000), (day(12), -2_000)],
            "zero of {zero_from:?}"
        );
        for back in [0, 1] {
            assert_eq!(chart[&day(back)], -7_000);
        }
        assert_eq!(chart[&day(12)], -2_000);
    }
}

/// AirPlus and both Advanzia portals report a genuine 0, in the list as in the chart.
#[test]
fn a_genuine_zero_of_a_card_stays_zero() {
    let day = |back: i64| crate::dates::iso(crate::dates::today() - crate::dates::days(back));
    for connector in ["airplus", "advanzia", "advanzia:gebuhrenfrei"] {
        let v = vault("rb-genuine-zero");
        let a = account(&v, "Karte", Some((0, &day(0))));
        as_card(&v, a);
        v.db()
            .unwrap()
            .execute("UPDATE bank_connections SET connector = ?1", [connector])
            .unwrap();
        add(&v, a, "b1", &day(1), -5_000);
        let (list, chart) = list_and_chart(&v, a);
        assert_eq!(list, [(day(1), 0)], "{connector}");
        assert_eq!(chart[&day(1)], 0, "{connector}");
    }
}
