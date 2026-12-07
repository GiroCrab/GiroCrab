use super::*;
use crate::depot_values::observations::{
    KIND_POSITION, KIND_TOTAL, ObservedValue, SOURCE_FETCH, SOURCE_IMPORT, day_key, record_as,
};
use rusqlite::params;

fn keys(days: &[&str]) -> Vec<u32> {
    days.iter().map(|d| day_key(d)).collect()
}

// 2026-11-02 is a Monday.

#[test]
fn a_weekend_does_not_break_a_series() {
    // Fri -> Tue: only Monday is missing
    let (spans, gaps) = spans_and_gaps(&keys(&["2026-11-06", "2026-11-10"]), false);
    assert!(gaps.is_empty());
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].days, 2);
}

#[test]
fn two_missing_working_days_in_a_row_are_a_gap() {
    let (spans, gaps) = spans_and_gaps(&keys(&["2026-11-06", "2026-11-11"]), false);
    assert_eq!(
        gaps,
        vec![CoverageGap {
            from: "2026-11-07".into(),
            to: "2026-11-10".into(),
            missing_days: 2
        }]
    );
    assert_eq!(spans.len(), 2);
    assert_eq!(
        (spans[0].to.as_str(), spans[1].from.as_str()),
        ("2026-11-06", "2026-11-11")
    );
}

#[test]
fn one_missing_working_day_is_no_gap() {
    let (_, gaps) = spans_and_gaps(&keys(&["2026-11-02", "2026-11-04"]), false);
    assert!(gaps.is_empty());
}

#[test]
fn a_crypto_depot_counts_calendar_days() {
    let (_, gaps) = spans_and_gaps(&keys(&["2026-11-02", "2026-11-04"]), true);
    assert_eq!(gaps.len(), 1, "every missing day is a gap");
    assert_eq!(gaps[0].missing_days, 1);
    // a weekend of two missing days is one gap there
    let (_, gaps) = spans_and_gaps(&keys(&["2026-11-06", "2026-11-09"]), true);
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0].missing_days, 2);
    // but not for a securities depot
    let (_, gaps) = spans_and_gaps(&keys(&["2026-11-06", "2026-11-09"]), false);
    assert!(gaps.is_empty());
}

#[test]
fn no_gap_before_the_first_or_after_the_last_day() {
    let (spans, gaps) = spans_and_gaps(&keys(&["2026-11-10"]), false);
    assert!(gaps.is_empty());
    assert_eq!(spans.len(), 1);
    assert!(spans_and_gaps(&[], false).0.is_empty());
}

#[test]
fn a_last_day_older_than_three_working_days_is_stale() {
    let today = Date::new(2026, 11, 11).unwrap(); // Wednesday
    assert!(!is_stale(day_key("2026-11-11"), today, false));
    assert!(
        !is_stale(day_key("2026-11-06"), today, false),
        "Mon, Tue, Wed = 3"
    );
    assert!(
        is_stale(day_key("2026-11-05"), today, false),
        "Fri, Mon, Tue, Wed = 4"
    );
    assert!(
        is_stale(day_key("2026-11-07"), today, true),
        "crypto: 4 days"
    );
}

fn open(name: &str) -> (crate::test_support::TempDir, std::sync::Arc<Vault>) {
    let dir = crate::test_support::TempDir::new(name);
    let v = Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap();
    (dir, v)
}

fn depot(v: &Vault, name: &str) -> i64 {
    let db = v.db().unwrap();
    db.execute(
        "INSERT OR IGNORE INTO account_groups(id, name, sf_symbol, sort_order) VALUES (1, 'G', 'x', 0)",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO accounts(group_id, name, kind, balance_cents, balance_date, currency)
         VALUES (1, ?1, 'brokerage', 100000, '2026-11-10', 'EUR')",
        [name],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn row(
    kind: &'static str,
    position: &str,
    name: &str,
    currency: &str,
    date: &str,
    cents: i64,
) -> ObservedValue {
    ObservedValue {
        kind,
        position: position.into(),
        source_ref: String::new(),
        name: name.into(),
        currency: currency.into(),
        observed_ms: 1_000 + i64::from(day_key(date)),
        value_date: date.into(),
        value_cents: cents,
    }
}

fn total(date: &str) -> ObservedValue {
    row(KIND_TOTAL, "", "", "EUR", date, 100_000)
}

fn coverage(v: &Vault, id: i64) -> DepotCoverage {
    let mut all = v.depot_history_coverage(vec![id]).unwrap();
    assert_eq!(all.len(), 1);
    all.remove(0)
}

#[test]
fn fetch_and_import_show_their_spans_the_overlap_and_assumed_days() {
    let (_d, v) = open("coverage-sources");
    let id = depot(&v, "D");
    let db = v.db().unwrap();
    let fetched: Vec<_> = ["2026-11-02", "2026-11-03", "2026-11-04", "2026-11-05"]
        .iter()
        .map(|d| total(d))
        .collect();
    record_as(&db, id, SOURCE_FETCH, &fetched).unwrap();
    let imported: Vec<_> = ["2026-10-29", "2026-10-30", "2026-11-02", "2026-11-03"]
        .iter()
        .map(|d| total(d))
        .collect();
    record_as(&db, id, SOURCE_IMPORT, &imported).unwrap();
    db.execute(
        "UPDATE depot_observations SET date_assumed = 1 WHERE source = 'fetch' AND value_date = '2026-11-05'",
        [],
    )
    .unwrap();
    crate::depot_values::rebuild(&db, id, None).unwrap();
    drop(db);
    let c = coverage(&v, id);
    assert_eq!(c.sources.len(), 2);
    let (f, i) = (&c.sources[0], &c.sources[1]);
    assert_eq!(
        (f.source.as_str(), f.days, f.assumed_days, f.overlap_days),
        ("fetch", 4, 1, 2)
    );
    assert_eq!(
        (i.source.as_str(), i.days, i.assumed_days, i.overlap_days),
        ("import", 4, 0, 2)
    );
    assert_eq!(
        (c.first_date.as_str(), c.last_date.as_str()),
        ("2026-10-29", "2026-11-05")
    );
    // the union has no gap: Fri 30 -> Mon 2 only misses a weekend
    assert!(c.gaps.is_empty());
    assert!(!c.balance_only);
}

#[test]
fn a_gap_of_the_union_is_one_that_neither_source_fills() {
    let (_d, v) = open("coverage-union");
    let id = depot(&v, "D");
    let db = v.db().unwrap();
    record_as(
        &db,
        id,
        SOURCE_FETCH,
        &[total("2026-11-02"), total("2026-11-09")],
    )
    .unwrap();
    record_as(
        &db,
        id,
        SOURCE_IMPORT,
        &[
            total("2026-11-03"),
            total("2026-11-04"),
            total("2026-11-05"),
            total("2026-11-06"),
        ],
    )
    .unwrap();
    crate::depot_values::rebuild(&db, id, None).unwrap();
    drop(db);
    let c = coverage(&v, id);
    assert_eq!(c.sources[0].gaps.len(), 1, "fetch alone has a gap");
    assert!(c.gaps.is_empty(), "the import fills it");
}

#[test]
fn positions_sold_foreign_and_held_without_history() {
    let (_d, v) = open("coverage-positions");
    let id = depot(&v, "D");
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO holdings(account_id, isin, wkn, name, quantity, current_price_cents, value_cents)
         VALUES (?1, 'IE00B4L5Y983', '', 'World ETF', 1, 100, 100),
                (?1, 'IE00BK5BQT80', '', 'No history ETF', 1, 100, 100)",
        [id],
    )
    .unwrap();
    let mut fetched = vec![];
    for d in ["2026-11-02", "2026-11-03", "2026-11-04", "2026-11-09"] {
        fetched.push(total(d));
        fetched.push(row(
            KIND_POSITION,
            "IE00B4L5Y983",
            "World ETF",
            "EUR",
            d,
            500,
        ));
    }
    // sold: ends with a confirmed 0
    fetched.push(row(
        KIND_POSITION,
        "US0378331005",
        "Apple",
        "EUR",
        "2026-11-02",
        300,
    ));
    fetched.push(row(
        KIND_POSITION,
        "US0378331005",
        "Apple",
        "EUR",
        "2026-11-03",
        0,
    ));
    record_as(&db, id, SOURCE_FETCH, &fetched).unwrap();
    // a series in another currency, and a total in another currency
    record_as(
        &db,
        id,
        SOURCE_IMPORT,
        &[
            row(
                KIND_POSITION,
                "US5949181045",
                "Microsoft",
                "USD",
                "2026-11-02",
                700,
            ),
            row(KIND_TOTAL, "", "", "USD", "2026-11-02", 900),
        ],
    )
    .unwrap();
    crate::depot_values::rebuild(&db, id, None).unwrap();
    drop(db);
    let c = coverage(&v, id);
    let by = |n: &str| c.positions.iter().find(|p| p.name == n).unwrap();
    let world = by("World ETF");
    assert!(world.held && !world.sold);
    assert_eq!(world.days, 4);
    assert_eq!(world.gaps.len(), 1, "Wed 4 -> Mon 9 misses Thu and Fri");
    assert_eq!(world.spans.len(), 2);
    let apple = by("Apple");
    assert!(apple.sold && !apple.held);
    assert!(apple.gaps.is_empty());
    let ms = by("Microsoft");
    assert!(ms.foreign_currency);
    assert_eq!(ms.currency, "USD");
    assert_eq!(c.foreign_currencies, vec!["USD".to_string()]);
    // the USD total is not part of the depot's days
    assert!(c.sources.iter().all(|s| s.source != "import"));
    assert_eq!(
        c.held_without_history,
        vec![HeldPosition {
            isin: "IE00BK5BQT80".into(),
            name: "No history ETF".into()
        }]
    );
}

#[test]
fn an_unconfirmed_zero_leaves_no_day_and_a_depot_without_history_is_balance_only() {
    let (_d, v) = open("coverage-zero");
    let id = depot(&v, "Nur Saldo");
    let c = coverage(&v, id);
    assert!(c.balance_only);
    assert!(c.sources.is_empty() && c.positions.is_empty() && c.gaps.is_empty());
    assert_eq!(c.first_date, "");
    // an unconfirmed fetch 0 is no value
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO depot_observations(account_id, kind, position, currency, source, value_date,
                observed_ms, value_cents, confirmed)
         VALUES (?1, 'total', '', 'EUR', 'fetch', '2026-11-02', 1, 0, 0)",
        params![id],
    )
    .unwrap();
    crate::depot_values::rebuild(&db, id, None).unwrap();
    drop(db);
    let c = coverage(&v, id);
    assert!(c.sources.is_empty());
}

#[test]
fn a_crypto_depot_counts_calendar_days_in_the_vault_answer() {
    let (_d, v) = open("coverage-crypto");
    let id = depot(&v, "Krypto");
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO holdings(account_id, isin, wkn, name, quantity, current_price_cents, value_cents)
         VALUES (?1, '', 'BTC', 'Bitcoin', 1, 100, 100)",
        [id],
    )
    .unwrap();
    db.execute(
        "INSERT INTO holding_classifications(holding_id, direct_crypto) SELECT id, 1 FROM holdings WHERE account_id = ?1",
        [id],
    )
    .unwrap();
    record_as(
        &db,
        id,
        SOURCE_FETCH,
        &[total("2026-11-02"), total("2026-11-05")],
    )
    .unwrap();
    crate::depot_values::rebuild(&db, id, None).unwrap();
    drop(db);
    let c = coverage(&v, id);
    assert!(c.crypto);
    assert_eq!(c.gaps.len(), 1);
    assert_eq!(c.gaps[0].missing_days, 2);
}

#[test]
fn a_single_missing_day_is_a_gap_for_crypto_only() {
    assert_eq!(
        spans_and_gaps(&keys(&["2026-11-03", "2026-11-05"]), true)
            .1
            .len(),
        1
    );
    assert!(
        spans_and_gaps(&keys(&["2026-11-03", "2026-11-05"]), false)
            .1
            .is_empty()
    );
}

#[test]
fn an_empty_bitcoin_wallet_stays_a_crypto_depot() {
    let (_d, v) = open("coverage-btc-empty");
    let id = depot(&v, "Wallet");
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO bank_connections(connector, login_name, display_name) VALUES ('bitcoin', 'x', 'W')",
        [],
    )
    .unwrap();
    let conn_id = db.last_insert_rowid();
    db.execute(
        "UPDATE accounts SET connection_id = ?1 WHERE id = ?2",
        params![conn_id, id],
    )
    .unwrap();
    record_as(
        &db,
        id,
        SOURCE_FETCH,
        &[total("2026-11-06"), total("2026-11-09")],
    )
    .unwrap();
    crate::depot_values::rebuild(&db, id, None).unwrap();
    drop(db);
    let c = coverage(&v, id);
    // no holdings left, still every missing day (Sat, Sun) is a gap
    assert!(c.crypto);
    assert_eq!(c.gaps.len(), 1);
    assert_eq!(c.gaps[0].missing_days, 2);
}

#[test]
fn an_assumed_day_counts_only_when_the_picked_observation_is_assumed() {
    let (_d, v) = open("coverage-assumed-picked");
    let id = depot(&v, "D");
    let db = v.db().unwrap();
    let mut earlier = total("2026-11-05");
    earlier.observed_ms = 1_000;
    let mut later = total("2026-11-05");
    later.observed_ms = 2_000;
    later.value_cents = 120_000;
    record_as(&db, id, SOURCE_FETCH, &[earlier, later]).unwrap();
    // the earlier fetch named no day; the later one did and wins the day
    db.execute(
        "UPDATE depot_observations SET date_assumed = 1 WHERE observed_ms = 1000",
        [],
    )
    .unwrap();
    crate::depot_values::rebuild(&db, id, None).unwrap();
    drop(db);
    assert_eq!(coverage(&v, id).sources[0].assumed_days, 0);
}
