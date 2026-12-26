use super::*;
use crate::connectors::{FetchResult, RemoteAccount, RemoteHolding, store_fetch};
use crate::models::{AccountKind, ConnectorKind};
use crate::vault::Vault;

fn open(dir: &crate::test_support::TempDir) -> std::sync::Arc<Vault> {
    Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![5u8; 32],
    )
    .unwrap()
}

fn holding(isin: &str, name: &str, qty: f64, price: i64) -> Holding {
    Holding {
        isin: isin.into(),
        name: name.into(),
        quantity: qty,
        current_price_cents: price,
        value_cents: (qty * price as f64).round() as i64,
        ..Default::default()
    }
}

fn depot(v: &Vault) -> i64 {
    v.list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.kind == AccountKind::Brokerage)
        .unwrap()
        .id
}

fn count(v: &Vault) -> i64 {
    v.db()
        .unwrap()
        .query_row("SELECT count(*) FROM depot_observations", [], |r| r.get(0))
        .unwrap()
}

/// The derived values of the depot, oldest first.
fn derived(v: &Vault, id: i64) -> Vec<(String, String, i64)> {
    v.db()
        .unwrap()
        .prepare(
            "SELECT value_date, source, value_cents FROM depot_values WHERE account_id = ?1
             ORDER BY value_date, source",
        )
        .unwrap()
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn fetch(holdings: Vec<Holding>, balance: i64) -> FetchResult {
    FetchResult {
        accounts: vec![RemoteAccount {
            external_ref: "depot".into(),
            name: "depot".into(),
            owner: String::new(),
            iban: String::new(),
            account_number: "depot".into(),
            currency: "EUR".into(),
            kind: AccountKind::Brokerage,
            balance_cents: balance,
            balance_date: "2026-11-10".into(),
        }],
        holdings: holdings
            .into_iter()
            .map(|h| RemoteHolding {
                account_ref: "depot".into(),
                holding: h,
                ..Default::default()
            })
            .collect(),
        holdings_fetched: vec!["depot".into()],
        ..Default::default()
    }
}

fn connected(v: &Vault) -> i64 {
    v.add_bank_connection(ConnectorKind::Comdirect, String::new(), "l".into())
        .unwrap()
}

fn imported(position: &str, name: &str, currency: &str, day: &str, cents: i64) -> ObservedValue {
    ObservedValue {
        kind: if position.is_empty() {
            KIND_TOTAL
        } else {
            KIND_POSITION
        },
        position: position.into(),
        source_ref: String::new(),
        name: name.into(),
        currency: currency.into(),
        observed_ms: jiff::tz::TimeZone::UTC
            .to_timestamp(
                jiff::civil::Date::strptime("%Y-%m-%d", day)
                    .unwrap()
                    .at(12, 0, 0, 0),
            )
            .unwrap()
            .as_millisecond(),
        value_date: day.into(),
        value_cents: cents,
    }
}

fn obs(date: &str, source: &str, ms: i64, cents: i64, confirmed: bool) -> Observed {
    Observed {
        day: day_key(date),
        source: source_of(source),
        observed_ms: ms,
        value_cents: cents,
        confirmed,
    }
}

#[test]
fn day_keys_order_like_the_text_and_round_trip() {
    assert_eq!(day_key("2026-11-07"), 20_261_107);
    assert_eq!(day_text(20_261_107), "2026-11-07");
    assert!(day_key("2026-11-07") < day_key("2026-12-01"));
    assert_eq!(day_key("07.11.2026"), 0);
    assert_eq!(day_key("2026-1x-07"), 0);
}

#[test]
fn position_keys() {
    assert_eq!(position_key(" ie00b4l5y983 ", "x").unwrap(), "IE00B4L5Y983");
    assert_eq!(position_key("", "Liquidität").unwrap(), "cash");
    assert_eq!(position_key("", "  Foo   Bar ").unwrap(), "name:foo bar");
    assert!(position_key(" ", " ").is_none());
}

#[test]
fn the_valuation_day_is_the_banks_unless_it_is_missing_or_ahead() {
    let today = jiff::civil::date(2026, 11, 15);
    assert_eq!(
        valuation_day("2026-11-13", today),
        ("2026-11-13".into(), false)
    );
    assert_eq!(valuation_day("", today), ("2026-11-15".into(), true));
    assert_eq!(
        valuation_day("13.11.2026", today),
        ("2026-11-15".into(), true)
    );
    assert_eq!(
        valuation_day("2026-11-16", today),
        ("2026-11-15".into(), true)
    );
}

#[test]
fn a_fetch_stores_the_total_and_positions_and_skips_an_unchanged_retrieval() {
    let dir = crate::test_support::TempDir::new("dobs-fetch");
    let v = open(&dir);
    let c = connected(&v);
    let data = || fetch(vec![holding("IE00B4L5Y983", "ETF", 2.0, 5_000)], 10_000);
    store_fetch(&v, ConnectorKind::Comdirect, c, data()).unwrap();
    assert_eq!(count(&v), 2, "total + one position");
    store_fetch(&v, ConnectorKind::Comdirect, c, data()).unwrap();
    assert_eq!(
        count(&v),
        2,
        "an unchanged fetch of the same day writes nothing"
    );
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        c,
        fetch(vec![holding("IE00B4L5Y983", "ETF", 2.0, 5_100)], 10_200),
    )
    .unwrap();
    assert_eq!(count(&v), 4, "a changed price is a new observation");
    let id = depot(&v);
    assert_eq!(
        derived(&v, id),
        vec![("2026-11-10".into(), "fetch".into(), 10_200)],
        "one value per valuation day, the latest observation"
    );
    let (assumed, confirmed, quantity, price): (bool, bool, f64, i64) = v
        .db()
        .unwrap()
        .query_row(
            "SELECT date_assumed, confirmed, quantity, price_cents FROM depot_observations
             WHERE kind = 'position' ORDER BY observed_ms DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert!(!assumed && confirmed);
    assert_eq!((quantity, price), (2.0, 5_100));
    let p = v.position_value_history(id, "IE00B4L5Y983".into()).unwrap();
    assert_eq!(p[0].date, "2026-11-10");
    assert_eq!(p[0].value_cents, 10_200);
}

#[test]
fn a_new_valuation_day_is_stored_even_if_nothing_changed() {
    let dir = crate::test_support::TempDir::new("dobs-day");
    let v = open(&dir);
    let c = connected(&v);
    let data = || fetch(vec![holding("IE00B4L5Y983", "ETF", 1.0, 100)], 100);
    store_fetch(&v, ConnectorKind::Comdirect, c, data()).unwrap();
    let id = depot(&v);
    v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET balance_date = '2026-11-11' WHERE id = ?1",
            [id],
        )
        .unwrap();
    let h = holding("IE00B4L5Y983", "ETF", 1.0, 100);
    let db = v.db().unwrap();
    let day = record_fetch(&db, id, Some(&[&h]), &[], true, 4_000_000_000_000).unwrap();
    assert_eq!(day.as_deref(), Some("2026-11-11"));
    drop(db);
    assert_eq!(count(&v), 4, "new day: total and position again");
    let db = v.db().unwrap();
    assert!(
        record_fetch(&db, id, Some(&[&h]), &[], true, 4_000_000_001_000)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_position_gone_from_a_delivered_inventory_is_closed_with_zero() {
    let dir = crate::test_support::TempDir::new("dobs-sold");
    let v = open(&dir);
    let c = connected(&v);
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        c,
        fetch(
            vec![
                holding("IE00B4L5Y983", "ETF", 1.0, 100),
                holding("DE0007164600", "Alt AG", 1.0, 50),
            ],
            150,
        ),
    )
    .unwrap();
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        c,
        fetch(vec![holding("IE00B4L5Y983", "ETF", 1.0, 100)], 100),
    )
    .unwrap();
    let id = depot(&v);
    let sold = v.position_value_history(id, "DE0007164600".into()).unwrap();
    assert_eq!(
        sold.iter().map(|p| p.value_cents).collect::<Vec<_>>(),
        vec![0],
        "the sale on the same valuation day replaces the value; the series ends there"
    );
    let list = v.depot_value_positions(id).unwrap();
    assert_eq!(list.len(), 2);
    let alt = list.iter().find(|p| p.position == "DE0007164600").unwrap();
    assert_eq!((alt.last_value_cents, alt.held), (0, false));
    assert!(
        list.iter()
            .find(|p| p.position == "IE00B4L5Y983")
            .unwrap()
            .held
    );
}

#[test]
fn the_total_is_the_balance_or_else_the_sum_of_the_positions() {
    let dir = crate::test_support::TempDir::new("dobs-total");
    let v = open(&dir);
    let c = connected(&v);
    // no reported value: the depot is worth its positions
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        c,
        fetch(vec![holding("IE00B4L5Y983", "ETF", 2.0, 5_000)], 0),
    )
    .unwrap();
    let id = depot(&v);
    assert_eq!(derived(&v, id)[0].2, 10_000);
}

#[test]
fn custody_rows_of_one_isin_keep_quantity_times_price_equal_to_the_value() {
    let dir = crate::test_support::TempDir::new("dobs-custody");
    let v = open(&dir);
    let c = connected(&v);
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        c,
        fetch(
            vec![
                holding("IE00B4L5Y983", "ETF", 1.0, 100),
                holding("IE00B4L5Y983", "ETF", 3.0, 200),
            ],
            700,
        ),
    )
    .unwrap();
    let (qty, price, value): (f64, i64, i64) = v
        .db()
        .unwrap()
        .query_row(
            "SELECT quantity, price_cents, value_cents FROM depot_observations WHERE kind = 'position'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((qty, value), (4.0, 700));
    assert_eq!(price, 175);
}

#[test]
fn a_fetch_closes_only_positions_a_fetch_reported_last() {
    let dir = crate::test_support::TempDir::new("dobs-import-keys");
    let v = open(&dir);
    let c = connected(&v);
    let data = || fetch(vec![holding("IE00B4L5Y983", "ETF", 1.0, 100)], 100);
    store_fetch(&v, ConnectorKind::Comdirect, c, data()).unwrap();
    let id = depot(&v);
    {
        let db = v.db().unwrap();
        // imported: the cash balance (never in a fetch's list) and an ISIN no longer held
        record_import(
            &db,
            id,
            &[
                imported("cash", "Liquidität", "EUR", "2020-01-02", 500),
                imported("DE0007164600", "Alt AG", "EUR", "2020-01-02", 500),
            ],
        )
        .unwrap();
    }
    store_fetch(&v, ConnectorKind::Comdirect, c, data()).unwrap();
    let list = v.depot_value_positions(id).unwrap();
    let last = |key: &str| {
        list.iter()
            .find(|p| p.position == key)
            .unwrap()
            .last_value_cents
    };
    assert_eq!(last("cash"), 500, "an import-only name key is not closed");
    assert_eq!(
        last("DE0007164600"),
        500,
        "a position only an import knows is not closed on its behalf"
    );
    // it is no longer held: its history ends with the last value the import gave
    let alt = list.iter().find(|p| p.position == "DE0007164600").unwrap();
    assert!(!alt.held);
    let series = v.position_value_history(id, "DE0007164600".into()).unwrap();
    assert_eq!(series.len(), 1);
    assert_eq!(series[0].date, "2020-01-02");
}

#[test]
fn a_position_in_another_currency_is_shown_in_its_own_and_left_out_of_the_total() {
    let dir = crate::test_support::TempDir::new("dobs-currency");
    let v = open(&dir);
    let c = connected(&v);
    let data = || fetch(vec![holding("IE00B4L5Y983", "ETF", 1.0, 100)], 100);
    store_fetch(&v, ConnectorKind::Comdirect, c, data()).unwrap();
    let id = depot(&v);
    {
        let db = v.db().unwrap();
        record_import(
            &db,
            id,
            &[
                imported("US0378331005", "Apple", "USD", "2020-01-02", 100),
                imported("US0378331005", "Apple", "USD", "2020-01-03", 110),
                imported("", "", "USD", "2020-01-03", 110),
            ],
        )
        .unwrap();
        crate::depot_values::rebuild(&db, id, None).unwrap();
    }
    let list = v.depot_value_positions(id).unwrap();
    let apple = list.iter().find(|p| p.position == "US0378331005").unwrap();
    assert_eq!(apple.currency, "USD");
    assert_eq!(
        list.iter()
            .find(|p| p.position == "IE00B4L5Y983")
            .unwrap()
            .currency,
        "EUR"
    );
    let series = v.position_value_history(id, "US0378331005".into()).unwrap();
    assert_eq!(
        series[..2]
            .iter()
            .map(|p| p.value_cents)
            .collect::<Vec<_>>(),
        [100, 110]
    );
    assert!(
        derived(&v, id).iter().all(|d| d.1 == "fetch"),
        "a total in USD stays out of an EUR depot"
    );
}

#[test]
fn imported_duplicates_give_the_largest_value_and_zeros_count_only_after_a_value() {
    let rows = [
        // before the first purchase: no point
        obs("2020-01-01", "import", 1, 0, true),
        // one ISIN in two source rows: the largest non-zero value
        obs("2020-01-02", "import", 2, 600, true),
        obs("2020-01-02", "import", 2, 0, true),
        obs("2020-01-02", "import", 2, 605, true),
        // sold: the first zero is a point, the ones after it are not
        obs("2020-01-03", "import", 3, 0, true),
        obs("2020-01-04", "import", 4, 0, true),
        // bought again
        obs("2020-01-05", "import", 5, 300, true),
    ];
    let got: Vec<(String, i64)> = day_values(&rows)
        .into_iter()
        .map(|d| (day_text(d.day), d.value_cents))
        .collect();
    assert_eq!(
        got,
        vec![
            ("2020-01-02".into(), 605),
            ("2020-01-03".into(), 0),
            ("2020-01-05".into(), 300)
        ]
    );
}

#[test]
fn a_fetch_takes_the_latest_observation_of_a_day_and_an_unconfirmed_zero_is_none() {
    let rows = [
        obs("2026-11-13", "fetch", 1, 100, false),
        obs("2026-11-13", "fetch", 2, 0, false),
        obs("2026-11-14", "fetch", 3, 0, false),
        obs("2026-11-15", "fetch", 4, 0, true),
    ];
    let got: Vec<(String, i64, i64)> = day_values(&rows)
        .into_iter()
        .map(|d| (day_text(d.day), d.value_cents, d.observed_ms))
        .collect();
    assert_eq!(
        got,
        vec![("2026-11-13".into(), 100, 1), ("2026-11-15".into(), 0, 4)]
    );
}

#[test]
fn a_fetch_beats_an_import_of_the_same_day_for_a_position() {
    let dir = crate::test_support::TempDir::new("dobs-rank");
    let v = open(&dir);
    let c = connected(&v);
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        c,
        fetch(vec![holding("IE00B4L5Y983", "ETF", 1.0, 100)], 100),
    )
    .unwrap();
    let id = depot(&v);
    {
        let db = v.db().unwrap();
        record_import(
            &db,
            id,
            &[
                imported("IE00B4L5Y983", "ETF", "EUR", "2026-11-09", 90),
                imported("IE00B4L5Y983", "ETF", "EUR", "2026-11-10", 95),
            ],
        )
        .unwrap();
        // importing the same rows again adds nothing
        assert_eq!(
            record_import(
                &db,
                id,
                &[imported("IE00B4L5Y983", "ETF", "EUR", "2026-11-10", 95)]
            )
            .unwrap(),
            0
        );
    }
    let p = v.position_value_history(id, "IE00B4L5Y983".into()).unwrap();
    assert_eq!(
        p[..2].iter().map(|p| p.value_cents).collect::<Vec<_>>(),
        [90, 100]
    );
}

#[test]
fn a_merge_unions_observations_and_derives_the_depot_again() {
    let dir = crate::test_support::TempDir::new("dobs-merge");
    let a = open(&dir);
    let c = connected(&a);
    store_fetch(
        &a,
        ConnectorKind::Comdirect,
        c,
        fetch(vec![holding("IE00B4L5Y983", "ETF", 1.0, 100)], 100),
    )
    .unwrap();
    let id = depot(&a);
    let db = a.db().unwrap();
    db.execute_batch("ATTACH DATABASE ':memory:' AS other;")
        .unwrap();
    // the same rows seen from "other", plus an older day only it saw
    db.execute_batch(
        "CREATE TABLE other.depot_observations AS SELECT * FROM main.depot_observations;
         INSERT INTO other.depot_observations(account_id, kind, position, currency, source,
                 value_date, observed_ms, source_ref, date_assumed, value_cents, confirmed, name)
             SELECT account_id, kind, position, currency, source, '2026-11-01', 1, source_ref,
                    date_assumed, 80, confirmed, name
             FROM main.depot_observations WHERE kind = 'total';",
    )
    .unwrap();
    let map: HashMap<i64, i64> = [(id, id)].into();
    crate::depot_values::merge_attached(&db, &map).unwrap();
    let n: i64 = db
        .query_row("SELECT count(*) FROM main.depot_observations", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(n, 3, "identical observations do not double");
    drop(db);
    assert_eq!(
        derived(&a, id),
        vec![
            ("2026-11-01".into(), "fetch".into(), 80),
            ("2026-11-10".into(), "fetch".into(), 100)
        ]
    );
    let db = a.db().unwrap();
    assert!(merge_attached(&db, &HashMap::new()).unwrap().is_empty());
}

fn stored_values(db: &Connection) -> Vec<i64> {
    db.prepare("SELECT value_cents FROM main.depot_observations ORDER BY kind")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn a_clash_of_two_devices_resolves_the_same_way_on_both() {
    let dir = crate::test_support::TempDir::new("dobs-clash");
    let a = open(&dir);
    let c = connected(&a);
    store_fetch(
        &a,
        ConnectorKind::Comdirect,
        c,
        fetch(vec![holding("IE00B4L5Y983", "ETF", 1.0, 100)], 100),
    )
    .unwrap();
    let id = depot(&a);
    let map: HashMap<i64, i64> = [(id, id)].into();
    let db = a.db().unwrap();
    // another device stamped the very same keys (same observed_ms) with a higher value
    db.execute_batch(
        "ATTACH DATABASE ':memory:' AS other;
         CREATE TABLE other.depot_observations AS SELECT * FROM main.depot_observations;
         UPDATE other.depot_observations SET value_cents = 150;",
    )
    .unwrap();
    crate::depot_values::merge_attached(&db, &map).unwrap();
    assert_eq!(
        stored_values(&db),
        [150, 150],
        "the greater row wins the clash"
    );
    drop(db);
    assert_eq!(derived(&a, id).last().unwrap().2, 150);
    // the lower row of the other device does not replace it: same result on both sides
    let db = a.db().unwrap();
    db.execute_batch("UPDATE other.depot_observations SET value_cents = 120;")
        .unwrap();
    assert!(merge_attached(&db, &map).unwrap().is_empty());
    assert_eq!(stored_values(&db), [150, 150]);
}

#[test]
#[ignore = "timing at the size of a real imported history: cargo test --release -p girocrab-core --lib perf_of -- --ignored --nocapture"]
fn perf_of_a_real_sized_imported_history() {
    let dir = crate::test_support::TempDir::new("dobs-perf");
    let v = open(&dir);
    let c = connected(&v);
    store_fetch(&v, ConnectorKind::Comdirect, c, fetch(vec![], 100)).unwrap();
    let id = depot(&v);
    // 7 years of days, 223 positions of ~500 days each and a total every day: ~114k rows
    let start = jiff::civil::date(2019, 1, 14);
    let mut rows = Vec::new();
    for d in 0..2_550_i64 {
        let day = crate::dates::iso(start + crate::dates::days(d));
        rows.push(imported("", "", "EUR", &day, 1_000_000 + d));
    }
    for p in 0..223_i64 {
        let from = (p * 9) % 2_000;
        for d in from..from + 500 {
            let day = crate::dates::iso(start + crate::dates::days(d));
            let mut r = imported(
                &format!("name:pos {p}"),
                &format!("Pos {p}"),
                "EUR",
                &day,
                1_000 + d,
            );
            r.source_ref = p.to_string();
            rows.push(r);
        }
    }
    let n = rows.len();
    let db = v.db().unwrap();
    let t = std::time::Instant::now();
    let tx = db.unchecked_transaction().unwrap();
    record_import(&tx, id, &rows).unwrap();
    tx.commit().unwrap();
    let t_import = t.elapsed();
    let t = std::time::Instant::now();
    let tx = db.unchecked_transaction().unwrap();
    crate::depot_values::rebuild(&tx, id, None).unwrap();
    tx.commit().unwrap();
    let t_rebuild = t.elapsed();
    drop(db);
    let held: Vec<Holding> = (0..50)
        .map(|p| holding("", &format!("Pos {p}"), 1.0, 100))
        .collect();
    let t = std::time::Instant::now();
    store_fetch(&v, ConnectorKind::Comdirect, c, fetch(held, 5_000)).unwrap();
    let t_fetch = t.elapsed();
    let t = std::time::Instant::now();
    let list = v.depot_value_positions(id).unwrap();
    let t_list = t.elapsed();
    let t = std::time::Instant::now();
    let h = v.position_value_history(id, "name:pos 100".into()).unwrap();
    let t_one = t.elapsed();
    let t = std::time::Instant::now();
    let all = v.depot_value_history(vec![id], 3650).unwrap();
    let t_depot = t.elapsed();
    println!(
        "rows {n}: import {t_import:?}, rebuild {t_rebuild:?}, fetch {t_fetch:?}, positions ({}) {t_list:?}, one position ({}) {t_one:?}, depot history ({}) {t_depot:?}",
        list.len(),
        h.len(),
        all.len()
    );
}

#[test]
fn a_folded_or_merged_account_hands_its_history_on() {
    let dir = crate::test_support::TempDir::new("dobs-move");
    let v = open(&dir);
    let c = connected(&v);
    let data = || fetch(vec![holding("IE00B4L5Y983", "ETF", 1.0, 100)], 100);
    store_fetch(&v, ConnectorKind::Comdirect, c, data()).unwrap();
    let bank = depot(&v);
    let db = v.db().unwrap();
    // the imported twin: another depot with an older history of the same position
    db.execute(
        "INSERT INTO accounts(group_id, name, kind, balance_cents, balance_date, currency)
         SELECT group_id, 'Import', kind, 90, '', currency FROM accounts WHERE id = ?1",
        [bank],
    )
    .unwrap();
    let twin = db.last_insert_rowid();
    record_import(
        &db,
        twin,
        &[
            imported("", "", "EUR", "2020-01-02", 90),
            imported("IE00B4L5Y983", "ETF", "EUR", "2020-01-02", 90),
        ],
    )
    .unwrap();
    crate::depot_values::move_account(&db, twin, bank).unwrap();
    let left: i64 = db
        .query_row(
            "SELECT count(*) FROM depot_observations WHERE account_id = ?1",
            [twin],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
    drop(db);
    assert_eq!(
        derived(&v, bank),
        vec![
            ("2020-01-02".into(), "import".into(), 90),
            ("2026-11-10".into(), "fetch".into(), 100)
        ]
    );
    let etf = v
        .position_value_history(bank, "IE00B4L5Y983".into())
        .unwrap();
    assert_eq!(etf[0].date, "2020-01-02");
}

#[test]
fn an_unread_balance_records_the_positions_but_no_total() {
    let dir = crate::test_support::TempDir::new("dobs-unknown");
    let v = open(&dir);
    let c = connected(&v);
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        c,
        fetch(vec![holding("IE00B4L5Y983", "ETF", 1.0, 100)], 100),
    )
    .unwrap();
    let totals = || -> Vec<(String, i64)> {
        v.db()
            .unwrap()
            .prepare("SELECT value_date, value_cents FROM depot_observations WHERE kind = 'total'")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let first = totals();
    assert_eq!(first.len(), 1, "the first fetch records its total");
    let mut data = fetch(vec![holding("IE00B4L5Y983", "ETF", 1.0, 120)], 0);
    data.balances_unknown = vec!["depot".into()];
    store_fetch(&v, ConnectorKind::Comdirect, c, data).unwrap();
    let rows: Vec<(String, String, bool, i64)> = v
        .db()
        .unwrap()
        .prepare(
            "SELECT kind, value_date, date_assumed, value_cents FROM depot_observations
             ORDER BY kind, value_cents",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let today = crate::dates::today_iso();
    assert_eq!(rows.len(), 3, "no second total: {rows:?}");
    assert_eq!(totals(), first, "still the total of the first fetch");
    // not by time: both fetches can fall into the same millisecond
    assert_eq!(rows[1], ("position".into(), today, true, 120));
}

#[test]
fn price_zero_stored_as_null_works_with_position_history_list_import_and_merge() {
    let dir = crate::test_support::TempDir::new("dobs-price-null");
    let v = open(&dir);
    let c = connected(&v);

    // Fetch a security position with current_price_cents = 0 (price not delivered, e.g. MT535).
    let mut unpriced = holding("IE00B4L5Y983", "MSCI World", 2.0, 0);
    unpriced.value_cents = 15_000;
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        c,
        fetch(vec![unpriced], 15_000),
    )
    .unwrap();
    let id = depot(&v);

    // Must be stored as NULL rather than Some(0).
    let stored_price: Option<i64> = v
        .db()
        .unwrap()
        .query_row(
            "SELECT price_cents FROM depot_observations
             WHERE account_id = ?1 AND kind = 'position' AND position = 'IE00B4L5Y983'",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        stored_price, None,
        "price 0 on a securities holding means unknown and must be stored as NULL"
    );

    // Import matching on an earlier day and on the same day must work cleanly alongside NULL price.
    {
        let db = v.db().unwrap();
        record_import(
            &db,
            id,
            &[
                imported("", "", "EUR", "2026-11-05", 14_000),
                imported("IE00B4L5Y983", "MSCI World", "EUR", "2026-11-05", 14_000),
                imported("", "", "EUR", "2026-11-10", 14_500),
                imported("IE00B4L5Y983", "MSCI World", "EUR", "2026-11-10", 14_500),
            ],
        )
        .unwrap();
        crate::depot_values::rebuild(&db, id, None).unwrap();
    }

    // depot_value_positions handles NULL price rows cleanly.
    let positions = v.depot_value_positions(id).unwrap();
    assert_eq!(positions.len(), 1);
    assert_eq!(positions[0].position, "IE00B4L5Y983");
    assert_eq!(positions[0].first_date, "2026-11-05");
    assert_eq!(positions[0].last_date, "2026-11-10");
    assert_eq!(positions[0].last_value_cents, 15_000);
    assert!(positions[0].held);

    // position_value_history handles NULL price rows and prioritizes fetch over same-day import.
    let hist = v.position_value_history(id, "IE00B4L5Y983".into()).unwrap();
    assert_eq!(
        hist.first().map(|p| (p.date.as_str(), p.value_cents)),
        Some(("2026-11-05", 14_000))
    );
    assert!(
        hist.iter()
            .any(|p| p.date == "2026-11-10" && p.value_cents == 15_000)
    );

    // Derived depot totals keep both sources per day cleanly; `position_value_history` above
    // resolved the same-day tie to `fetch` (15_000).
    assert_eq!(
        derived(&v, id),
        vec![
            ("2026-11-05".into(), "import".into(), 14_000),
            ("2026-11-10".into(), "fetch".into(), 15_000),
            ("2026-11-10".into(), "import".into(), 14_500),
        ]
    );

    // Vault merge (`merge_attached`) handles NULL price_cents cleanly.
    let dir2 = crate::test_support::TempDir::new("dobs-price-null-peer");
    let peer = open(&dir2);
    let peer_c = connected(&peer);
    let mut peer_pos = holding("IE00B4L5Y983", "MSCI World", 2.0, 0);
    peer_pos.value_cents = 15_000;
    let mut peer_fetch = fetch(vec![peer_pos], 15_000);
    peer_fetch.accounts[0].balance_date = "2026-11-08".into();
    store_fetch(&peer, ConnectorKind::Comdirect, peer_c, peer_fetch).unwrap();
    let peer_id = depot(&peer);
    {
        let db = peer.db().unwrap();
        let src_path = dir.join("v.db");
        db.execute(
            "ATTACH DATABASE ?1 AS other KEY ?2",
            rusqlite::params![
                src_path.to_string_lossy().to_string(),
                "x'0505050505050505050505050505050505050505050505050505050505050505'"
            ],
        )
        .unwrap();
        let map = HashMap::from([(id, peer_id)]);
        let touched = merge_attached(&db, &map).unwrap();
        assert!(touched.contains(&peer_id));
        let merged_price: Option<i64> = db
            .query_row(
                "SELECT price_cents FROM depot_observations
                 WHERE account_id = ?1 AND kind = 'position' AND value_date = '2026-11-10' AND source = 'fetch'",
                [peer_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(merged_price, None);
    }
}

#[test]
fn backdated_empty_fetch_closes_prior_fetched_positions_and_zero_value_rights() {
    let dir = crate::test_support::TempDir::new("dobs-backdated-close");
    let v = open(&dir);
    let c = connected(&v);

    // Day 1: depot holds an ETF (worth 100) and subscription rights (qty 5, worth 0).
    let rights = holding("DE0007164600", "Bezugsrecht", 5.0, 0);
    let mut f1 = fetch(vec![holding("IE00B4L5Y983", "ETF", 1.0, 100), rights], 100);
    f1.accounts[0].balance_date = "2026-11-01".into();
    store_fetch(&v, ConnectorKind::Comdirect, c, f1).unwrap();
    let id = depot(&v);

    // Day 3: empty inventory closes both positions on day 3.
    let mut f3 = fetch(vec![], 0);
    f3.accounts[0].balance_date = "2026-11-03".into();
    store_fetch(&v, ConnectorKind::Comdirect, c, f3).unwrap();

    // Day 2 (backdated correction): empty inventory must also close both on day 2, even though
    // `previous` is already empty after day 3!
    let mut f2 = fetch(vec![], 0);
    f2.accounts[0].balance_date = "2026-11-02".into();
    store_fetch(&v, ConnectorKind::Comdirect, c, f2).unwrap();

    let closed_on_day2: Vec<(String, i64, Option<f64>)> = v
        .db()
        .unwrap()
        .prepare(
            "SELECT position, value_cents, quantity FROM depot_observations
             WHERE account_id = ?1 AND kind = 'position' AND value_date = '2026-11-02'
             ORDER BY position",
        )
        .unwrap()
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        closed_on_day2,
        vec![
            ("DE0007164600".into(), 0, Some(0.0)),
            ("IE00B4L5Y983".into(), 0, Some(0.0)),
        ]
    );
}

#[test]
fn netting_lots_and_missing_quantity_rows_drop_synthetic_quantity_and_price() {
    let dir = crate::test_support::TempDir::new("dobs-netting-lots");
    let v = open(&dir);
    let c = connected(&v);

    // Lot pair 1: same ISIN, one row lacks quantity (qty 0, value 500), other has qty 2, value 500.
    let mut missing_qty = holding("IE00B4L5Y983", "ETF", 0.0, 0);
    missing_qty.value_cents = 500;
    let known_qty = holding("IE00B4L5Y983", "ETF", 2.0, 250);

    // Lot pair 2: long +1 and short -1 net to qty 0 with residual value 100.
    let mut long_lot = holding("US0378331005", "Apple", 1.0, 300);
    long_lot.value_cents = 300;
    let mut short_lot = holding("US0378331005", "Apple", -1.0, 200);
    short_lot.value_cents = -200;

    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        c,
        fetch(vec![missing_qty, known_qty, long_lot, short_lot], 1_100),
    )
    .unwrap();
    let id = depot(&v);

    let rows: Vec<(String, i64, Option<f64>, Option<i64>)> = v
        .db()
        .unwrap()
        .prepare(
            "SELECT position, value_cents, quantity, price_cents FROM depot_observations
             WHERE account_id = ?1 AND kind = 'position'
             ORDER BY position",
        )
        .unwrap()
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        vec![
            ("IE00B4L5Y983".into(), 1_000, None, None),
            ("US0378331005".into(), 100, None, None),
        ]
    );
}
