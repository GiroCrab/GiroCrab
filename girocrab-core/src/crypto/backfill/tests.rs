use super::*;
use crate::depot_values::observations::{SOURCE_FETCH, day_key};

fn open() -> (crate::test_support::TempDir, std::sync::Arc<Vault>) {
    let dir = crate::test_support::TempDir::new("crypto-backfill");
    let v = Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap();
    (dir, v)
}

fn crypto_depot(v: &Vault) -> i64 {
    let id = v.create_crypto_account("Krypto".into()).unwrap();
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO crypto_positions(account_id, symbol, quantity, uuid, changed_ms)
             VALUES (?1, 'BTC', 0.5, 'u1', 1)",
            [id],
        )
        .unwrap();
    id
}

fn observe(v: &Vault, id: i64, days: &[&str]) {
    let rows: Vec<_> = days
        .iter()
        .map(|d| ObservedValue {
            kind: KIND_TOTAL,
            position: String::new(),
            source_ref: String::new(),
            name: String::new(),
            currency: "EUR".into(),
            observed_ms: noon_ms(d),
            value_date: (*d).into(),
            value_cents: 100_000,
        })
        .collect();
    let db = v.db().unwrap();
    record_as(&db, id, SOURCE_FETCH, &rows).unwrap();
    crate::depot_values::rebuild(&db, id, None).unwrap();
}

fn prices(days: &[&str]) -> HashMap<(String, String), f64> {
    days.iter()
        .map(|d| (("BTC".to_string(), (*d).to_string()), 50_000.0))
        .collect()
}

#[test]
fn the_plan_lists_the_days_of_the_gaps_newest_first() {
    let (_d, v) = open();
    let id = crypto_depot(&v);
    observe(&v, id, &["2026-11-02", "2026-11-05", "2026-11-08"]);
    let p = plan(&v.db().unwrap(), id).unwrap();
    assert_eq!(
        p.days,
        ["2026-11-07", "2026-11-06", "2026-11-04", "2026-11-03"]
    );
    assert_eq!(p.gap_days, 4);
    assert_eq!(p.holdings, vec![("BTC".to_string(), 0.5)]);
}

#[test]
fn estimated_days_close_the_gap_and_never_replace_a_fetched_value() {
    let (_d, v) = open();
    let id = crypto_depot(&v);
    observe(&v, id, &["2026-11-02", "2026-11-05"]);
    let db = v.db().unwrap();
    let p = plan(&db, id).unwrap();
    // quantity 0.5 × 50.000 € = 25.000 €; a price for Nov 3 only
    let n = apply(&db, id, &p, &prices(&["2026-11-03"])).unwrap();
    assert_eq!(n, 1);
    let (quality, source, cents): (String, String, i64) = db
        .query_row(
            "SELECT quality, source, value_cents FROM depot_values WHERE account_id = ?1 AND value_date = '2026-11-03'",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (quality.as_str(), source.as_str(), cents),
        ("estimated", "prices", 2_500_000)
    );
    // the fetched days are untouched
    let fetched: i64 = db
        .query_row(
            "SELECT count(*) FROM depot_values WHERE account_id = ?1 AND source = 'fetch'",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(fetched, 2);
    // Nov 4 is still a gap, Nov 3 is not
    drop(db);
    let cov = v.depot_history_coverage(vec![id]).unwrap().remove(0);
    assert_eq!(cov.gaps.len(), 1);
    assert_eq!(cov.gaps[0].from, "2026-11-04");
    assert!(
        cov.sources
            .iter()
            .any(|s| s.source == "prices" && s.days == 1)
    );
}

#[test]
fn a_day_without_a_price_for_every_ticker_stays_open_and_a_second_run_adds_nothing() {
    let (_d, v) = open();
    let id = crypto_depot(&v);
    observe(&v, id, &["2026-11-02", "2026-11-05"]);
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO crypto_positions(account_id, symbol, quantity, uuid, changed_ms) VALUES (?1, 'ETH', 2, 'u2', 1)",
        [id],
    )
    .unwrap();
    let p = plan(&db, id).unwrap();
    // ETH has no price for Nov 4
    let mut all = prices(&["2026-11-03", "2026-11-04"]);
    all.insert(("ETH".into(), "2026-11-03".into()), 2_000.0);
    assert_eq!(apply(&db, id, &p, &all).unwrap(), 1);
    assert_eq!(
        apply(&db, id, &p, &all).unwrap(),
        0,
        "the same estimate twice is one row"
    );
    assert_eq!(day_key("2026-11-03"), 20261103);
}

#[test]
fn only_euro_depots_and_no_holdings_means_nothing_to_do() {
    let (_d, v) = open();
    let id = v.create_crypto_account("Leer".into()).unwrap();
    assert!(plan(&v.db().unwrap(), id).unwrap().days.is_empty());
    v.db()
        .unwrap()
        .execute("UPDATE accounts SET currency = 'USD' WHERE id = ?1", [id])
        .unwrap();
    assert!(plan(&v.db().unwrap(), id).is_err());
}

#[test]
fn a_holding_without_a_ticker_keeps_the_days_open() {
    let (_d, v) = open();
    let id = v.create_crypto_account("Depot".into()).unwrap();
    let db = v.db().unwrap();
    for (isin, wkn) in [("", "BTC"), ("XF000ETH0019", "")] {
        db.execute(
            "INSERT INTO holdings(account_id, isin, wkn, name, quantity, value_cents) VALUES (?1, ?2, ?3, 'Krypto', 1, 100000)",
            rusqlite::params![id, isin, wkn],
        )
        .unwrap();
        db.execute(
            "INSERT INTO holding_classifications(holding_id, direct_crypto) VALUES (?1, 1)",
            [db.last_insert_rowid()],
        )
        .unwrap();
    }
    // a total of the BTC holding alone would be too low
    assert!(plan(&db, id).is_err());
}

#[tokio::test]
async fn a_depot_that_cannot_be_priced_is_an_error_in_the_sync_log() {
    let (_d, v) = open();
    let id = crypto_depot(&v);
    v.db()
        .unwrap()
        .execute("UPDATE accounts SET currency = 'USD' WHERE id = ?1", [id])
        .unwrap();
    assert!(v.backfill_crypto_history(id).await.is_err());
    let log = v
        .list_sync_log(crate::sync_log::SyncLogFilter {
            connection_id: None,
            only_errors: true,
            search: None,
            limit: 0,
        })
        .unwrap();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].outcome, SyncLogOutcome::Error);
}

#[test]
fn an_oversized_historical_value_is_an_error_not_a_clamp() {
    let (_d, v) = open();
    let id = crypto_depot(&v);
    observe(&v, id, &["2026-11-02", "2026-11-04"]);
    let db = v.db().unwrap();
    db.execute(
        "UPDATE crypto_positions SET quantity = 1e12 WHERE account_id = ?1",
        [id],
    )
    .unwrap();
    let p = plan(&db, id).unwrap();
    let mut huge = prices(&["2026-11-03"]);
    huge.insert(("BTC".into(), "2026-11-03".into()), 100_000.0);
    assert!(apply(&db, id, &p, &huge).is_err());
    let stored: i64 = db
        .query_row(
            "SELECT count(*) FROM depot_observations WHERE account_id = ?1 AND source = 'prices'",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, 0);
}

/// Against the real price API: `cargo test -p girocrab-core --lib backfill_live -- --ignored`.
#[tokio::test]
#[ignore = "network"]
async fn backfill_live_fills_a_gap_of_a_demo_like_depot() {
    let (_d, v) = open();
    let id = crypto_depot(&v);
    let today = crate::dates::today();
    let day = |ago: i64| crate::dates::iso(today - crate::dates::days(ago));
    let (a, b, c) = (day(10), day(7), day(6));
    observe(&v, id, &[&a, &b, &c, &day(2)]);
    let r = v.backfill_crypto_history(id).await.unwrap();
    assert_eq!(r.error, None);
    assert_eq!(r.filled_days, 5, "{r:?}");
    assert_eq!(r.remaining_days, 0);
}
