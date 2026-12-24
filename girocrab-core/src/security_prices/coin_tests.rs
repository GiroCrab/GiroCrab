//! The price series of coins: one key per ticker, import, loading, corrections. Synthetic data.

use std::sync::Arc;

use crate::connectors::{FetchResult, RemoteAccount, RemoteHolding, store_fetch};
use crate::crypto::prices::PriceSource;
use crate::models::{AccountKind, ConnectorKind, Holding};
use crate::test_support::TempDir;
use crate::vault::Vault;

const BTC: &str = "crypto:BTC";
const BTC_ISIN: &str = "XF000BTC0017";

fn vault(label: &str) -> (TempDir, Arc<Vault>) {
    let dir = TempDir::new(label);
    let v = Vault::open(dir.join("a.db").to_string_lossy().into(), vec![9; 32]).unwrap();
    (dir, v)
}

fn sql(v: &Vault, sql: &str) {
    v.db().unwrap().execute_batch(sql).unwrap();
}

fn ago(days: i64) -> String {
    crate::dates::iso(crate::dates::today() - crate::dates::days(days))
}

/// A holding kept by hand with `ticker`.
fn own(v: &Vault, ticker: &str) -> i64 {
    let id = v.create_crypto_account(format!("Eigene {ticker}")).unwrap();
    sql(
        v,
        &format!("INSERT OR REPLACE INTO crypto_prices VALUES ('{ticker}', 50000.0, 1)"),
    );
    v.save_crypto_position(id, None, ticker.into(), 0.5, None)
        .unwrap();
    id
}

/// A depot as a connector reports it: (isin, wkn, name, confirmed coin) at 500 € for 0.01 pieces.
fn fetched(
    v: &Vault,
    kind: ConnectorKind,
    reference: &str,
    held: &[(&str, &str, &str, bool)],
) -> i64 {
    let conn = v
        .add_bank_connection(kind, String::new(), reference.into())
        .unwrap();
    fetch_again(v, kind, conn, reference, held);
    let accounts = v.list_accounts().unwrap();
    accounts.iter().map(|a| a.id).max().unwrap()
}

fn fetch_again(
    v: &Vault,
    kind: ConnectorKind,
    conn: i64,
    reference: &str,
    held: &[(&str, &str, &str, bool)],
) {
    let result = FetchResult {
        accounts: vec![RemoteAccount {
            external_ref: reference.into(),
            name: reference.into(),
            owner: String::new(),
            iban: String::new(),
            account_number: String::new(),
            currency: "EUR".into(),
            kind: AccountKind::Brokerage,
            balance_cents: 50_000 * held.len() as i64,
            balance_date: crate::dates::today_iso(),
        }],
        holdings: held
            .iter()
            .map(|(isin, wkn, name, coin)| RemoteHolding {
                classification: Default::default(),
                direct_crypto: *coin,
                account_ref: reference.into(),
                holding: Holding {
                    isin: (*isin).into(),
                    wkn: (*wkn).into(),
                    name: (*name).into(),
                    quantity: 0.01,
                    current_price_cents: 5_000_000,
                    value_cents: 50_000,
                    ..Default::default()
                },
            })
            .collect(),
        holdings_fetched: vec![reference.into()],
        balances_reported: vec![reference.into()],
        ..Default::default()
    };
    store_fetch(v, kind, conn, result).unwrap();
}

fn key(v: &Vault, account: i64, position: &str) -> Option<String> {
    v.security_price_key(vec![account], position.into())
        .unwrap()
}

/// (day, micros, source) of the series.
fn series(v: &Vault, key: &str) -> Vec<(String, i64, String)> {
    v.security_price_series(key.into())
        .unwrap()
        .into_iter()
        .map(|p| (p.date, p.price_micros, p.source))
        .collect()
}

#[test]
fn own_holding_wallet_and_mixed_depot_share_the_key_of_the_coin() {
    let (_d, v) = vault("coin-key");
    let own = own(&v, "BTC");
    let wallet = fetched(
        &v,
        ConnectorKind::Bitcoin,
        "wallet",
        &[("", "BTC", "Bitcoin", true)],
    );
    let mixed = fetched(
        &v,
        ConnectorKind::TradeRepublic,
        "depot",
        &[
            (BTC_ISIN, "", "Bitcoin", true),
            ("DE0007164600", "716460", "SAP SE", false),
        ],
    );
    assert_eq!(key(&v, own, "name:btc").as_deref(), Some(BTC));
    assert_eq!(key(&v, wallet, "name:bitcoin").as_deref(), Some(BTC));
    assert_eq!(key(&v, mixed, BTC_ISIN).as_deref(), Some(BTC));
    assert_eq!(
        key(&v, mixed, "DE0007164600").as_deref(),
        Some("DE0007164600")
    );
    // the bank's prices of all three are one series: on another day each
    sql(
        &v,
        &format!(
            "UPDATE depot_observations SET value_date = '{}' WHERE position = 'name:btc';
             UPDATE depot_observations SET value_date = '{}' WHERE position = 'name:bitcoin';",
            ago(9),
            ago(5)
        ),
    );
    let days: Vec<String> = series(&v, BTC).into_iter().map(|p| p.0).collect();
    assert_eq!(days, [ago(9), ago(5), ago(0)]);
    assert_eq!(series(&v, BTC_ISIN), series(&v, BTC));
    assert_eq!(
        v.security_history_start(BTC.into()).unwrap(),
        Some(ago(9)),
        "the earliest of all depots"
    );
    assert_eq!(
        v.security_holding_currency(BTC.into()).unwrap().as_deref(),
        Some("EUR")
    );
}

#[test]
fn a_share_with_the_same_short_name_keeps_out_of_the_series_of_the_coin() {
    let (_d, v) = vault("coin-share");
    let own = own(&v, "SAP");
    // no ISIN from the bank: only the name, and the ticker where a WKN belongs
    let depot = fetched(
        &v,
        ConnectorKind::Comdirect,
        "depot",
        &[("", "SAP", "SAP", false)],
    );
    sql(
        &v,
        &format!(
            "INSERT INTO security_transactions(account_id, external_id, booking_date, isin, wkn, name,
                 direction, quantity, value_cents, currency)
             VALUES ({depot}, 't1', '2026-01-05', '', 'SAP', 'SAP', 'buy', 1, 20000, 'EUR')"
        ),
    );
    assert_eq!(key(&v, own, "name:sap").as_deref(), Some("crypto:SAP"));
    assert_eq!(key(&v, depot, "name:sap"), None);
    assert!(
        v.security_trade_marks("crypto:SAP".into())
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        v.security_history_start("crypto:SAP".into()).unwrap(),
        Some(ago(0)),
        "not the purchase of the share"
    );
}

#[test]
fn a_sold_coin_keeps_its_series() {
    let (_d, v) = vault("coin-sold");
    let conn = v
        .add_bank_connection(ConnectorKind::Bitpanda, String::new(), "depot".into())
        .unwrap();
    let held = [("", "BTC", "Bitcoin", true)];
    fetch_again(&v, ConnectorKind::Bitpanda, conn, "depot", &held);
    let account = v.list_accounts().unwrap()[0].id;
    fetch_again(&v, ConnectorKind::Bitpanda, conn, "depot", &[]);
    assert!(v.list_holdings(account).unwrap().is_empty());
    assert_eq!(key(&v, account, "name:bitcoin").as_deref(), Some(BTC));

    let own = own(&v, "ETH");
    v.delete_crypto_position(own, "ETH".into()).unwrap();
    assert_eq!(key(&v, own, "name:eth").as_deref(), Some("crypto:ETH"));
}

#[test]
fn trades_of_a_coin_are_marks_by_ticker_and_by_its_isin() {
    let (_d, v) = vault("coin-trades");
    let wallet = fetched(
        &v,
        ConnectorKind::Bitcoin,
        "wallet",
        &[("", "BTC", "Bitcoin", true)],
    );
    let row = |id: &str, day: &str, isin: &str, wkn: &str, direction: &str| {
        format!(
            "INSERT INTO security_transactions(account_id, external_id, booking_date, isin, wkn, name,
                 direction, quantity, value_cents, currency)
             VALUES ({wallet}, '{id}', '{day}', '{isin}', '{wkn}', 'Bitcoin', '{direction}', 0.01, 40000, 'EUR');"
        )
    };
    sql(&v, &row("a", "2026-01-05", "", "btc", "buy"));
    sql(&v, &row("b", "2026-02-05", BTC_ISIN, "", "sell"));
    sql(&v, &row("c", "2026-03-05", "", "ETH", "buy"));
    // an incoming payment is no purchase
    sql(&v, &row("d", "2026-04-05", "", "BTC", "other"));
    let marks: Vec<_> = v
        .security_trade_marks(BTC.into())
        .unwrap()
        .into_iter()
        .map(|m| (m.date, m.price_micros, m.buy))
        .collect();
    assert_eq!(
        marks,
        [
            ("2026-01-05".into(), 40_000_000_000, true),
            ("2026-02-05".into(), 40_000_000_000, false)
        ]
    );
}

#[test]
fn prices_of_a_coin_are_imported_changed_and_deleted() {
    let (_d, v) = vault("coin-edit");
    let file = "Datum;Kurs;Währung\n2026-01-02;75000,50;EUR\n2026-01-03;76000,00;EUR\n";
    let r = v
        .import_price_data(BTC.into(), file.into(), None, None)
        .unwrap();
    assert_eq!(r.imported, 2);
    v.set_security_price(
        " crypto:btc ".into(),
        "2026-01-02".into(),
        75_100_000_000,
        "EUR".into(),
    )
    .unwrap();
    let manual = ("2026-01-02".to_string(), 75_100_000_000, "manual".into());
    assert_eq!(series(&v, BTC)[0], manual);
    v.delete_security_price(BTC.into(), "2026-01-02".into())
        .unwrap();
    assert_eq!(v.imported_price_days(BTC.into()).unwrap(), ["2026-01-03"]);
    assert_eq!(
        v.delete_imported_prices(BTC.into(), vec!["2026-01-03".into()])
            .unwrap(),
        1
    );
    assert!(series(&v, BTC).is_empty());
    for bad in ["crypto:", "crypto:CASH", "crypto:B-T", "BTC", "name:btc"] {
        assert!(
            v.import_price_data(bad.into(), file.into(), None, None)
                .is_err(),
            "{bad}"
        );
    }
}

#[test]
fn prices_imported_under_the_isin_of_a_coin_move_to_its_ticker() {
    let (dir, v) = vault("coin-adopt");
    sql(
        &v,
        &format!(
            "INSERT INTO security_prices VALUES
             ('{BTC_ISIN}', '2026-01-02', 1000000, 'EUR', 'import', '', 5),
             ('{BTC_ISIN}', '2026-01-03', 2000000, 'EUR', 'import', '', 5),
             ('{BTC}', '2026-01-03', 3000000, 'EUR', 'import', '', 9)"
        ),
    );
    let path = dir.join("a.db").to_string_lossy().to_string();
    drop(v);
    let v = Vault::open(path.clone(), vec![9; 32]).unwrap();
    let expected = [
        ("2026-01-02".to_string(), 1_000_000, "import".to_string()),
        ("2026-01-03".to_string(), 3_000_000, "import".to_string()),
    ];
    assert_eq!(series(&v, BTC), expected);

    // another device that still has the old key
    let (other_dir, other) = vault("coin-adopt-other");
    sql(
        &other,
        &format!(
            "INSERT INTO security_prices VALUES ('{BTC_ISIN}', '2026-01-04', 4000000, 'EUR', 'manual', '', 5)"
        ),
    );
    v.merge_other_vault(
        other_dir.join("a.db").to_string_lossy().to_string(),
        vec![9; 32],
    )
    .unwrap();
    assert_eq!(series(&v, BTC).len(), 3);
    let left: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM security_prices WHERE key LIKE 'XF%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}

/// Loading in the demo vault: its prices come from the demo's own path, without a network.
fn demo(label: &str) -> (TempDir, Arc<Vault>) {
    let (dir, v) = vault(label);
    v.seed_demo_data().unwrap();
    (dir, v)
}

async fn load(v: &Vault) -> super::load::MissingPricesLoad {
    let source = PriceSource::new(v).unwrap();
    v.load_from(&source, BTC, "BTC").await.unwrap()
}

#[tokio::test]
async fn loading_fills_only_days_without_a_stored_price_up_to_yesterday() {
    let (_d, v) = demo("coin-load");
    let start = v.security_history_start(BTC.into()).unwrap().unwrap();
    v.set_security_price(BTC.into(), ago(10), 1_000_000, "EUR".into())
        .unwrap();
    let file = format!("Datum;Kurs;Währung\n{};2,00;EUR\n", ago(20));
    v.import_price_data(BTC.into(), file.into_bytes(), None, None)
        .unwrap();
    let first = load(&v).await;
    assert!(first.loaded > 800, "{first:?}");
    assert_eq!(
        (first.remaining, first.without_price, first.error.clone()),
        (0, 0, None)
    );
    let all = series(&v, BTC);
    let of = |day: &str| all.iter().find(|p| p.0 == day).unwrap().clone();
    assert_eq!(of(&ago(10)).2, "manual");
    assert_eq!(of(&ago(20)).2, "import");
    assert_eq!(of(&ago(11)).2, "service");
    assert_eq!(of(&ago(0)).2, "bank", "today has no final price yet");
    assert_eq!(all[0].0, start, "back to the first purchase");
    // the purchases stand on the line
    for m in v.security_trade_marks(BTC.into()).unwrap() {
        let p = of(&m.date).1;
        assert!((m.price_micros - p).abs() * 50 < p, "{}", m.date);
    }

    assert_eq!(load(&v).await.loaded, 0, "nothing is missing any more");
    // a loaded price can be changed and deleted; loading brings back what was deleted only
    v.set_security_price(BTC.into(), ago(11), 5_000_000, "EUR".into())
        .unwrap();
    v.delete_security_price(BTC.into(), ago(12)).unwrap();
    assert!(!series(&v, BTC).iter().any(|p| p.0 == ago(12)));
    assert_eq!(load(&v).await.loaded, 1);
    let all = series(&v, BTC);
    let of = |day: &str| all.iter().find(|p| p.0 == day).unwrap().2.clone();
    assert_eq!(
        (of(&ago(11)).as_str(), of(&ago(12)).as_str()),
        ("manual", "service")
    );
}

#[tokio::test]
async fn loading_prices_changes_no_depot_value() {
    let (_d, v) = demo("coin-values");
    let id = v
        .list_accounts()
        .unwrap()
        .iter()
        .find(|a| a.name == "Krypto-Depot")
        .unwrap()
        .id;
    // a day „Datenlage“ has calculated earlier
    let day = ago(42);
    sql(
        &v,
        &format!(
            "INSERT INTO depot_observations(account_id, kind, currency, source, value_date, observed_ms, value_cents)
             VALUES ({id}, 'total', 'EUR', 'prices', '{day}', 1, 123400)"
        ),
    );
    crate::depot_values::rebuild(&v.db().unwrap(), id, None).unwrap();
    let values = || -> Vec<(String, String, String, i64)> {
        let db = v.db().unwrap();
        let mut q = db
            .prepare(
                "SELECT value_date, source, quality, value_cents FROM depot_values
                 WHERE account_id = ?1 ORDER BY 1, 2",
            )
            .unwrap();
        let rows = q.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)));
        rows.unwrap().map(Result::unwrap).collect()
    };
    let before = values();
    assert!(before.contains(&(day, "prices".into(), "estimated".into(), 123_400)));
    assert!(load(&v).await.loaded > 0);
    assert_eq!(values(), before);
}

#[tokio::test]
async fn only_coins_can_be_loaded_and_the_log_names_no_ticker() {
    let (_d, v) = demo("coin-log");
    let refused = v.load_missing_prices("DE0007164600".into()).await;
    assert!(refused.is_err());
    v.load_missing_prices(BTC.into()).await.unwrap();
    let log = v
        .list_sync_log(crate::sync_log::SyncLogFilter::default())
        .unwrap();
    let entry = log.iter().find(|l| l.message.contains("Verlauf")).unwrap();
    assert!(!entry.message.contains("BTC"), "{}", entry.message);
}

/// A price source that knows the coin since `listed` and fails for `broken` (HTTP 429). It checks that a
/// request names nothing but ticker and day.
async fn server(listed: String, broken: Option<String>) -> PriceSource {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = vec![0; 4096];
            let n = socket.read(&mut buffer).await.unwrap_or(0);
            let head = String::from_utf8_lossy(&buffer[..n]).to_string();
            let path = head.split(' ').nth(1).unwrap_or_default().to_string();
            let day = path.strip_prefix("/BTC-EUR/spot?date=").unwrap_or_default();
            let (status, body) = match day {
                d if d.len() != 10 => ("500 Unexpected", String::new()),
                d if Some(d) == broken.as_deref() => ("429 Too Many Requests", String::new()),
                d if d < listed.as_str() => ("404 Not Found", String::new()),
                _ => (
                    "200 OK",
                    r#"{"data":{"amount":"40000.1234567","base":"BTC","currency":"EUR"}}"#.into(),
                ),
            };
            let answer = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(answer.as_bytes()).await;
        }
    });
    PriceSource::at(base)
}

#[tokio::test]
async fn a_new_position_gets_a_year_and_stops_where_the_source_knows_no_price() {
    let (_d, v) = vault("coin-listed");
    own(&v, "BTC");
    let source = server(ago(100), None).await;
    let r = v.load_from(&source, BTC, "BTC").await.unwrap();
    assert_eq!((r.loaded, r.without_price, r.remaining), (100, 265, 0));
    assert_eq!(r.error, None);
    let all = series(&v, BTC);
    assert_eq!(all[0], (ago(100), 40_000_123_457, "service".into()));
}

#[tokio::test]
async fn a_network_problem_keeps_what_was_loaded_and_a_second_run_goes_on() {
    let (_d, v) = vault("coin-broken");
    own(&v, "BTC");
    let source = server(ago(400), Some(ago(50))).await;
    let r = v.load_from(&source, BTC, "BTC").await.unwrap();
    // two batches of 40 days, without the one that failed
    assert_eq!((r.loaded, r.without_price, r.remaining), (79, 0, 286));
    assert!(r.error.unwrap().contains("429"));
    let source = server(ago(400), None).await;
    let r = v.load_from(&source, BTC, "BTC").await.unwrap();
    assert_eq!((r.loaded, r.remaining), (286, 0));
}

/// Stores a price as another device or an older version would have.
fn row(v: &Vault, key: &str, day: &str, micros: i64, source: &str, ms: i64) {
    sql(
        v,
        &format!(
            "INSERT INTO security_prices VALUES ('{key}', '{day}', {micros}, 'EUR', '{source}', '', {ms})"
        ),
    );
}

/// Every stored row, deleted prices too.
fn rows(v: &Vault) -> Vec<String> {
    let db = v.db().unwrap();
    let mut q = db
        .prepare(
            "SELECT concat_ws('|', key, date, price_micros, currency, source, units_date, imported_ms)
             FROM security_prices ORDER BY 1",
        )
        .unwrap();
    let all = q.query_map([], |r| r.get(0)).unwrap();
    all.map(Result::unwrap).collect()
}

#[test]
fn deleting_all_prices_of_one_source_leaves_the_others() {
    let days = |list: &[&str]| -> Vec<String> { list.iter().map(|d| d.to_string()).collect() };
    let sources = |v: &Vault| -> Vec<String> { series(v, BTC).into_iter().map(|p| p.2).collect() };

    // only loaded ones
    let (_a, v) = vault("coin-delete-loaded");
    row(&v, BTC, "2026-01-02", 1_000_000, "service", 1);
    row(&v, BTC, "2026-01-03", 1_000_000, "service", 1);
    assert!(v.imported_price_days(BTC.into()).unwrap().is_empty());
    let confirmed = v.loaded_price_days(BTC.into()).unwrap();
    assert_eq!(confirmed, ["2026-01-02", "2026-01-03"]);
    // another day than the user was asked about: nothing is deleted
    row(&v, BTC, "2026-01-04", 1_000_000, "service", 1);
    let before = rows(&v);
    assert!(v.delete_loaded_prices(BTC.into(), confirmed).is_err());
    assert_eq!(rows(&v), before);
    let confirmed = v.loaded_price_days(BTC.into()).unwrap();
    assert_eq!(v.delete_loaded_prices(BTC.into(), confirmed).unwrap(), 3);
    assert!(series(&v, BTC).is_empty());

    // only imported ones
    let (_b, v) = vault("coin-delete-imported");
    row(&v, BTC, "2026-01-02", 1_000_000, "import", 1);
    assert!(v.loaded_price_days(BTC.into()).unwrap().is_empty());
    assert!(
        v.delete_loaded_prices(BTC.into(), days(&["2026-01-02"]))
            .is_err()
    );
    assert_eq!(sources(&v), ["import"]);

    // both, on one day also a typed-in price over a loaded one; another coin has its own
    let (_c, v) = vault("coin-delete-both");
    row(&v, BTC, "2026-01-02", 1_000_000, "service", 1);
    row(&v, BTC, "2026-01-03", 1_000_000, "service", 1);
    row(&v, BTC, "2026-01-03", 2_000_000, "import", 1);
    row(&v, BTC, "2026-01-04", 1_000_000, "service", 1);
    row(&v, BTC, "2026-01-04", 3_000_000, "manual", 1);
    row(&v, "crypto:ETH", "2026-01-02", 1_000_000, "service", 1);
    let confirmed = v.loaded_price_days(BTC.into()).unwrap();
    assert_eq!(confirmed.len(), 3, "covered days count");
    assert_eq!(v.delete_loaded_prices(BTC.into(), confirmed).unwrap(), 3);
    assert_eq!(sources(&v), ["import", "manual"]);
    assert_eq!(series(&v, "crypto:ETH").len(), 1);
    // the other way round
    row(&v, BTC, "2026-01-05", 1_000_000, "service", 1);
    let imported = v.imported_price_days(BTC.into()).unwrap();
    assert_eq!(v.delete_imported_prices(BTC.into(), imported).unwrap(), 1);
    assert_eq!(sources(&v), ["manual", "service"]);
}

#[test]
fn moving_prices_to_the_ticker_loses_nothing_and_happens_once() {
    let (dir, v) = vault("coin-adopt-all");
    let path = dir.join("a.db").to_string_lossy().to_string();
    let open = || Vault::open(path.clone(), vec![9; 32]).unwrap();
    let all = [
        (BTC_ISIN, "BTC"),
        ("XF000ETH0019", "ETH"),
        ("XF000SOL0012", "SOL"),
        ("XF000XRP0018", "XRP"),
    ];
    for (isin, _) in all {
        row(&v, isin, "2026-01-02", 1_000_000, "import", 5);
        row(&v, isin, "2026-01-02", 2_000_000, "manual", 6);
        row(&v, isin, "2026-01-03", 0, "import", 7);
    }
    // a price of the same day and source under the ticker: the newer one stays, also a deletion
    row(&v, BTC, "2026-01-03", 9_000_000, "import", 3);
    row(&v, "crypto:ETH", "2026-01-02", 0, "import", 8);
    // a security and a coin nobody has confirmed keep their key
    row(&v, "DE0007164600", "2026-01-02", 1_000_000, "import", 5);
    row(&v, "XF000ADA0018", "2026-01-02", 1_000_000, "import", 5);
    drop(v);

    let v = open();
    let mut expected = vec![
        "DE0007164600|2026-01-02|1000000|EUR|import||5".to_string(),
        "XF000ADA0018|2026-01-02|1000000|EUR|import||5".into(),
    ];
    for (_, t) in all {
        expected.push(match t {
            "ETH" => "crypto:ETH|2026-01-02|0|EUR|import||8".into(),
            _ => format!("crypto:{t}|2026-01-02|1000000|EUR|import||5"),
        });
        expected.push(format!("crypto:{t}|2026-01-02|2000000|EUR|manual||6"));
        expected.push(format!("crypto:{t}|2026-01-03|0|EUR|import||7"));
    }
    expected.sort();
    assert_eq!(rows(&v), expected);
    drop(v);
    for _ in 0..2 {
        assert_eq!(rows(&open()), expected, "opening again changes nothing");
    }
}

#[test]
fn a_failed_move_keeps_every_price_and_is_made_up_for_at_the_next_opening() {
    let (dir, v) = vault("coin-adopt-fails");
    let path = dir.join("a.db").to_string_lossy().to_string();
    row(&v, BTC_ISIN, "2026-01-02", 1_000_000, "import", 5);
    row(&v, "XF000SOL0012", "2026-01-02", 2_000_000, "import", 5);
    // the first coin moves, the third one fails
    sql(
        &v,
        "CREATE TRIGGER broken BEFORE INSERT ON security_prices WHEN NEW.key = 'crypto:SOL'
         BEGIN SELECT RAISE(ABORT, 'broken'); END",
    );
    let before = rows(&v);
    assert!(super::coins::adopt_isin_prices(&v.db().unwrap()).is_err());
    assert_eq!(rows(&v), before, "all or nothing");
    // nothing is left open: other changes are written
    v.set_security_price(BTC.into(), "2026-01-05".into(), 1, "EUR".into())
        .unwrap();
    // opening removes what broke it and moves the rest
    drop(v);
    let v = Vault::open(path, vec![9; 32]).unwrap();
    assert_eq!(series(&v, BTC).len(), 2);
    assert_eq!(series(&v, "crypto:SOL").len(), 1);
    assert_eq!(rows(&v).len(), 3);
}

/// Asks the real price source for a few days. Run by hand: `cargo test … -- --ignored real_source`.
#[tokio::test]
#[ignore = "needs the network"]
async fn real_source_answers_for_a_few_days() {
    let (_d, v) = vault("coin-real");
    // all but three of the last 365 days are known
    for days in 1..=365 {
        if ![3, 40, 200].contains(&days) {
            row(&v, BTC, &ago(days), 1_000_000, "import", 1);
        }
    }
    let r = v.load_missing_prices(BTC.into()).await.unwrap();
    assert_eq!((r.loaded, r.remaining, r.without_price), (3, 0, 0), "{r:?}");
    let loaded: Vec<_> = series(&v, BTC)
        .into_iter()
        .filter(|p| p.2 == "service")
        .collect();
    assert!(loaded.iter().all(|p| p.1 > 1_000_000_000), "{loaded:?}");
    println!("{loaded:?}");
}
