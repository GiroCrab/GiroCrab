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
fn a_sold_coin_keeps_its_series_where_only_coins_are_held() {
    let (_d, v) = vault("coin-sold");
    let held = [("", "BTC", "Bitcoin", true)];
    let sold = |kind: ConnectorKind, reference: &str| {
        let account = fetched(&v, kind, reference, &held);
        let conn = v.list_accounts().unwrap();
        let conn = conn.iter().find(|a| a.id == account).unwrap().connection_id;
        fetch_again(&v, kind, conn.unwrap(), reference, &[]);
        assert!(v.list_holdings(account).unwrap().is_empty());
        key(&v, account, "name:bitcoin")
    };
    assert_eq!(sold(ConnectorKind::Bitcoin, "wallet").as_deref(), Some(BTC));
    // a mixed depot: the name alone proves no coin
    assert_eq!(sold(ConnectorKind::Bitpanda, "depot"), None);

    let own = own(&v, "ETH");
    v.delete_crypto_position(own, "ETH".into()).unwrap();
    assert_eq!(key(&v, own, "name:eth").as_deref(), Some("crypto:ETH"));
}

/// An ISIN-less trade of `account`.
fn trade(v: &Vault, account: i64, id: &str, day: &str, wkn: &str, name: &str) {
    sql(
        v,
        &format!(
            "INSERT INTO security_transactions(account_id, external_id, booking_date, isin, wkn, name,
                 direction, quantity, value_cents, currency)
             VALUES ({account}, '{id}', '{day}', '', '{wkn}', '{name}', 'buy', 1, 20000, 'EUR')"
        ),
    );
}

#[test]
fn a_share_and_a_coin_with_one_ticker_in_the_same_depot_stay_apart() {
    let (_d, v) = vault("coin-mixed");
    let depot = fetched(
        &v,
        ConnectorKind::Bitpanda,
        "depot",
        &[("", "SAP", "SAP SE", false), ("", "SAP", "Sapcoin", true)],
    );
    trade(&v, depot, "share", "2026-01-05", "SAP", "SAP SE");
    trade(&v, depot, "coin", "2026-02-05", "SAP", "Sapcoin");
    assert_eq!(
        key(&v, depot, "name:sapcoin").as_deref(),
        Some("crypto:SAP")
    );
    assert_eq!(key(&v, depot, "name:sap se"), None);
    let marks = v.security_trade_marks("crypto:SAP".into()).unwrap();
    let days: Vec<_> = marks.iter().map(|m| m.date.as_str()).collect();
    assert_eq!(days, ["2026-02-05"], "only the purchase of the coin");
    let start = v.security_history_start("crypto:SAP".into()).unwrap();
    assert_eq!(start.as_deref(), Some("2026-02-05"));

    // the same name too: nothing tells them apart, so neither is a coin with loadable prices
    let depot = fetched(
        &v,
        ConnectorKind::Bitpanda,
        "same-name",
        &[("", "FOO", "Foo", false), ("", "FOO", "Foo", true)],
    );
    trade(&v, depot, "foo", "2026-01-05", "FOO", "Foo");
    assert_eq!(key(&v, depot, "name:foo"), None);
    assert!(
        v.security_trade_marks("crypto:FOO".into())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_row_for_several_depots_is_a_coin_only_if_all_of_them_say_so() {
    let (_d, v) = vault("coin-grouped");
    let coin = [("", "FOO", "Foo", true)];
    let one = fetched(&v, ConnectorKind::Bitpanda, "one", &coin);
    let two = fetched(&v, ConnectorKind::Bitpanda, "two", &coin);
    let share = fetched(
        &v,
        ConnectorKind::Comdirect,
        "share",
        &[("", "FOO", "Foo", false)],
    );
    let key = |accounts: Vec<i64>| v.security_price_key(accounts, "name:foo".into()).unwrap();
    assert_eq!(key(vec![one, two]).as_deref(), Some("crypto:FOO"));
    assert_eq!(key(vec![one, two, share]), None);
    assert_eq!(key(vec![share]), None);
}

#[test]
fn two_coins_with_one_ticker_share_no_series() {
    let (_d, v) = vault("coin-two");
    let one = fetched(
        &v,
        ConnectorKind::Bitpanda,
        "one",
        &[("", "XYZ", "Foo", true)],
    );
    assert_eq!(key(&v, one, "name:foo").as_deref(), Some("crypto:XYZ"));
    let two = fetched(
        &v,
        ConnectorKind::Bitpanda,
        "two",
        &[("", "XYZ", "Bar", true)],
    );
    assert_eq!(key(&v, one, "name:foo"), None);
    assert_eq!(key(&v, two, "name:bar"), None);
    // in one depot
    let both = [("", "ABC", "Foo", true), ("", "ABC", "Bar", true)];
    let both = fetched(&v, ConnectorKind::Bitpanda, "both", &both);
    assert_eq!(key(&v, both, "name:foo"), None);
    // the usual name of a common coin is not in doubt, another one is
    let depot = [
        ("", "BTC", "Bitcoin", true),
        ("", "BTC", "Bitcoin Foo", true),
    ];
    let depot = fetched(&v, ConnectorKind::Bitpanda, "btc", &depot);
    assert_eq!(key(&v, depot, "name:bitcoin").as_deref(), Some(BTC));
    assert_eq!(key(&v, depot, "name:bitcoin foo"), None);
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

/// Loading in the demo vault: its prices come from the demo's own path, without a network.
fn demo(label: &str) -> (TempDir, Arc<Vault>) {
    let (dir, v) = vault(label);
    v.seed_demo_data().unwrap();
    (dir, v)
}

async fn load_with(
    v: &Vault,
    source: &PriceSource,
    before: Option<&str>,
) -> super::load::MissingPricesLoad {
    let before = before.and_then(crate::dates::parse_iso);
    v.load_from(source, (BTC, "BTC"), before, v.price_load_ticket())
        .await
        .unwrap()
}

async fn load(v: &Vault) -> super::load::MissingPricesLoad {
    let source = PriceSource::new(v).unwrap();
    load_with(v, &source, None).await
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
    let shown = series(&v, BTC);
    let shown = shown.iter().find(|p| p.0 == ago(12)).unwrap();
    assert_eq!(shown.2, "bank", "what the depot fetch stated shows again");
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
    // only a valid ticker reaches a request
    for bad in [
        "DE0007164600",
        "crypto:",
        "crypto:B/T",
        "crypto:BTC-USD/spot?x=",
        "crypto:CASH",
        "name:btc",
    ] {
        let refused = v.load_missing_prices(bad.into(), None, v.price_load_ticket());
        assert!(refused.await.is_err(), "{bad}");
    }
    v.load_missing_prices(BTC.into(), None, v.price_load_ticket())
        .await
        .unwrap();
    let log = v
        .list_sync_log(crate::sync_log::SyncLogFilter::default())
        .unwrap();
    let entry = log.iter().find(|l| l.message.contains("Verlauf")).unwrap();
    assert!(!entry.message.contains("BTC"), "{}", entry.message);
}

/// A price source that knows the coin since `listed` and fails for `broken` (HTTP 429). It checks that a
/// request names nothing but ticker and day.
async fn server(listed: String, broken: Option<String>) -> PriceSource {
    let known = move |day: &str| day >= listed.as_str();
    serve(known, move |day: &str| Some(day) == broken.as_deref()).await
}

/// A price source that has a price for the days `known` and refuses the days `broken`.
async fn serve(
    known: impl Fn(&str) -> bool + Send + 'static,
    broken: impl Fn(&str) -> bool + Send + 'static,
) -> PriceSource {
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
                d if broken(d) => ("429 Too Many Requests", String::new()),
                d if !known(d) => ("404 Not Found", String::new()),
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
async fn days_nobody_asked_for_stay_open_and_the_next_run_asks_for_them() {
    let (_d, v) = vault("coin-listed");
    own(&v, "BTC");
    let source = server(ago(100), None).await;
    let r = load_with(&v, &source, None).await;
    // 20 days of the third batch and all of the fourth have no price; 205 were not asked for
    assert_eq!((r.loaded, r.without_price, r.remaining), (100, 60, 205));
    assert_eq!((r.error, r.continue_before.clone()), (None, Some(ago(160))));
    let all = series(&v, BTC);
    assert_eq!(all[0], (ago(100), 40_000_123_457, "service".into()));
    let r = load_with(&v, &source, r.continue_before.as_deref()).await;
    assert_eq!((r.loaded, r.without_price, r.remaining), (0, 205, 0));
    assert_eq!(r.continue_before, None);
}

#[tokio::test]
async fn days_without_a_price_do_not_keep_older_ones_from_being_loaded() {
    let (_d, v) = vault("coin-gap");
    own(&v, "BTC");
    sql(
        &v,
        &format!(
            "UPDATE depot_observations SET value_date = '{}'",
            ago(1_200)
        ),
    );
    // no price for the newest 100 days, and none for every other day of the next 900
    let (gap, dense) = (ago(100), ago(1_000));
    let odd: std::collections::HashSet<String> = (0..500).map(|n| ago(2 * n + 1)).collect();
    let known = move |day: &str| day < dense.as_str() || (day < gap.as_str() && !odd.contains(day));
    let source = serve(known, |_| false).await;
    let first = load_with(&v, &source, None).await;
    assert_eq!((first.loaded, first.without_price), (0, 40));
    let second = load_with(&v, &source, first.continue_before.as_deref()).await;
    assert_eq!(second.loaded + second.without_price, 1_000);
    let third = load_with(&v, &source, second.continue_before.as_deref()).await;
    assert_eq!(
        (third.loaded, third.without_price, third.remaining),
        (160, 0, 0)
    );
    assert!(series(&v, BTC).iter().any(|p| p.0 == ago(1_199)));
}

#[tokio::test]
async fn a_network_problem_keeps_what_was_loaded_and_a_second_run_goes_on() {
    let (_d, v) = vault("coin-broken");
    own(&v, "BTC");
    let source = server(ago(400), Some(ago(50))).await;
    let r = load_with(&v, &source, None).await;
    // two batches of 40 days, without the one that failed
    assert_eq!((r.loaded, r.without_price, r.remaining), (79, 0, 286));
    assert!(r.error.unwrap().contains("429"));
    assert_eq!(r.continue_before, Some(ago(40)), "before the failed day");
    let source = server(ago(400), None).await;
    let r = load_with(&v, &source, r.continue_before.as_deref()).await;
    assert_eq!((r.loaded, r.remaining), (286, 0));
}

#[tokio::test]
async fn a_cancelled_load_asks_and_writes_no_further_and_keeps_finished_batches() {
    let (_d, v) = vault("coin-cancel");
    own(&v, "BTC");
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (counter, vault, stop) = (asked.clone(), v.clone(), ago(50));
    let known = move |day: &str| {
        counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if day == stop && vault.price_load_ticket() == 0 {
            vault.cancel_price_load(); // lock, swap or closed window in the middle of the second batch
        }
        true
    };
    let source = serve(known, |_| false).await;
    let r = load_with(&v, &source, None).await;
    assert_eq!((r.loaded, r.remaining), (40, 325));
    assert_eq!(v.loaded_price_days(BTC.into()).unwrap().len(), 40);
    let asked = || asked.load(std::sync::atomic::Ordering::SeqCst);
    assert!(asked() < 70, "{} requests", asked());

    // cancelled before the call got to start: no request, no log entry
    let (ticket, before) = (v.price_load_ticket(), asked());
    v.cancel_price_load();
    let r = v.load_from(&source, (BTC, "BTC"), None, ticket).await;
    assert_eq!((r.unwrap().loaded, asked()), (0, before));
    v.load_missing_prices(BTC.into(), None, ticket)
        .await
        .unwrap();
    let log = v.list_sync_log(crate::sync_log::SyncLogFilter::default());
    assert!(log.unwrap().iter().all(|l| !l.message.contains("Verlauf")));
    // a new ticket loads again
    assert_eq!(load_with(&v, &source, None).await.loaded, 325);
}

#[tokio::test]
async fn deleting_all_loaded_prices_ends_the_load_that_would_bring_them_back() {
    let (_d, v) = vault("coin-delete-running");
    own(&v, "BTC");
    let (vault, stop) = (v.clone(), ago(50));
    let known = move |day: &str| {
        if day == stop {
            let confirmed = vault.loaded_price_days(BTC.into()).unwrap();
            vault.delete_loaded_prices(BTC.into(), confirmed).unwrap();
        }
        true
    };
    let source = serve(known, |_| false).await;
    assert_eq!(load_with(&v, &source, None).await.loaded, 40);
    assert!(v.loaded_price_days(BTC.into()).unwrap().is_empty());
}

#[tokio::test]
async fn a_day_deleted_on_another_device_during_the_load_stays_deleted() {
    let (_d, v) = vault("coin-delete-synced");
    own(&v, "BTC");
    // deleted before the run: the user asks for it again
    row(&v, BTC_ISIN, &ago(60), 0, "service", 5);
    // so was the typed-in price of a day whose loaded price another device deletes, with an older stamp
    row(&v, BTC_ISIN, &ago(50), 0, "manual", 200);
    let (vault, stop) = (v.clone(), ago(45));
    let known = move |day: &str| {
        if day == stop && vault.loaded_price_days(BTC.into()).unwrap().len() == 40 {
            // what a sync brings; the other device had an imported price only for one of them
            row(&vault, BTC_ISIN, &ago(50), 0, "service", 5);
            row(&vault, BTC_ISIN, &ago(55), 0, "import", 5);
        }
        true
    };
    let source = serve(known, |_| false).await;
    let r = load_with(&v, &source, None).await;
    assert_eq!((r.loaded, r.remaining), (78, 287));
    let days = v.loaded_price_days(BTC.into()).unwrap();
    assert!(days.contains(&ago(60)) && !days.contains(&ago(50)) && !days.contains(&ago(55)));
    // the next click asks for them too
    let r = load_with(&v, &source, r.continue_before.as_deref()).await;
    assert_eq!((r.loaded, r.remaining), (287, 0));
}

#[tokio::test]
async fn a_restore_ends_the_load_and_gets_no_price_of_the_old_state() {
    let (dir, v) = vault("coin-restore");
    own(&v, "BTC");
    row(&v, BTC_ISIN, "2026-01-02", 1_000_000, "import", 5);
    let backup = dir.join("b.girocrab").to_string_lossy().to_string();
    v.write_backup(backup.clone(), "geheim-geheim".into())
        .unwrap();
    let (vault, stop) = (v.clone(), ago(50));
    let known = move |day: &str| {
        if day == stop {
            vault
                .restore_backup(backup.clone(), "geheim-geheim".into())
                .unwrap();
        }
        true
    };
    let source = serve(known, |_| false).await;
    assert_eq!(load_with(&v, &source, None).await.loaded, 40);
    assert_eq!(
        rows(&v),
        [format!("{BTC_ISIN}|2026-01-02|1000000|EUR|import||5")]
    );
}

#[tokio::test]
async fn a_loaded_price_hides_only_the_bank_price_of_its_day() {
    let (_d, v) = vault("coin-bank-gap");
    own(&v, "BTC");
    sql(
        &v,
        &format!("UPDATE depot_observations SET value_date = '{}'", ago(5)),
    );
    let gap = ago(5);
    let source = serve(move |day: &str| day != gap, |_| false).await;
    load_with(&v, &source, None).await;
    let sources = |days: i64| {
        let all = series(&v, BTC);
        all.into_iter().find(|p| p.0 == ago(days)).map(|p| p.2)
    };
    assert_eq!(sources(4).as_deref(), Some("service"));
    assert_eq!(sources(5).as_deref(), Some("bank"), "the service has none");
    // an imported series still hides it: a portal may state other units
    row(&v, BTC, &ago(8), 1_000_000, "import", 1);
    row(&v, BTC, &ago(2), 1_000_000, "import", 1);
    assert_eq!(sources(5), None);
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

/// What a version before the coin keys shows for an ISIN, by day and source.
fn older_app(v: &Vault, isin: &str) -> Vec<(String, i64, String)> {
    let db = v.db().unwrap();
    let mut q = db
        .prepare(
            "SELECT date, price_micros, source FROM security_prices
             WHERE key = ?1 AND price_micros > 0 ORDER BY date, source",
        )
        .unwrap();
    let all = q.query_map([isin], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)));
    all.unwrap().map(Result::unwrap).collect()
}

fn reopen(dir: &TempDir, v: Arc<Vault>) -> Arc<Vault> {
    drop(v);
    Vault::open(dir.join("a.db").to_string_lossy().into(), vec![9; 32]).unwrap()
}

#[test]
fn prices_under_the_isin_of_a_coin_stay_there_for_an_older_app() {
    let (dir, v) = vault("coin-isin");
    for isin in [BTC_ISIN, "XF000ETH0019", "XF000SOL0012", "XF000XRP0018"] {
        row(&v, isin, "2026-01-02", 1_000_000, "import", 5);
    }
    // a coin whose ISIN nobody has confirmed, and a security
    row(&v, "XF000ADA0018", "2026-01-02", 1_000_000, "import", 5);
    row(&v, "DE0007164600", "2026-01-02", 1_000_000, "import", 5);
    let before = rows(&v);
    let v = reopen(&dir, v);
    assert_eq!(rows(&v), before, "opening writes nothing");
    let price = |day: &str, micros, source: &str| (day.to_string(), micros, source.to_string());
    for coin in [BTC, "crypto:ETH", "crypto:SOL", "crypto:XRP"] {
        assert_eq!(series(&v, coin), [price("2026-01-02", 1_000_000, "import")]);
    }

    // imported, typed in, loaded and deleted here: the older app sees it
    let file =
        "Datum;Kurs;Währung\n2026-01-02;2,00;EUR\n2026-01-03;3,00;EUR\n2026-01-04;4,00;EUR\n";
    v.import_price_data(BTC.into(), file.into(), None, None)
        .unwrap();
    v.set_security_price(BTC.into(), "2026-01-03".into(), 9_000_000, "EUR".into())
        .unwrap();
    v.delete_security_price(BTC.into(), "2026-01-04".into())
        .unwrap();
    assert_eq!(
        older_app(&v, BTC_ISIN),
        [
            price("2026-01-02", 2_000_000, "import"),
            price("2026-01-03", 3_000_000, "import"),
            price("2026-01-03", 9_000_000, "manual"),
        ]
    );
    assert!(rows(&v).iter().all(|r| !r.starts_with("crypto:")));
    let days = v.imported_price_days(BTC.into()).unwrap();
    v.delete_imported_prices(BTC.into(), days).unwrap();
    assert_eq!(
        older_app(&v, BTC_ISIN),
        [price("2026-01-03", 9_000_000, "manual")]
    );
}

#[test]
fn prices_under_both_keys_are_one_series_and_nothing_deleted_comes_back() {
    let (dir, v) = vault("coin-both-keys");
    let later = crate::dates::now_ms() + 1_000_000; // written by a device whose clock is ahead
    row(&v, BTC_ISIN, "2026-01-02", 1_000_000, "import", 5);
    row(&v, BTC, "2026-01-02", 2_000_000, "import", later);
    row(&v, BTC_ISIN, "2026-01-03", 3_000_000, "import", 9);
    row(&v, BTC, "2026-01-03", 4_000_000, "import", 5);
    // deleted under one key, older price under the other
    row(&v, BTC_ISIN, "2026-01-04", 0, "import", 9);
    row(&v, BTC, "2026-01-04", 5_000_000, "import", 5);
    row(&v, BTC_ISIN, "2026-01-05", 6_000_000, "import", 5);
    row(&v, BTC, "2026-01-05", 0, "import", 9);
    // one source each
    row(&v, BTC_ISIN, "2026-01-06", 7_000_000, "service", 5);
    row(&v, BTC, "2026-01-06", 8_000_000, "manual", 5);
    let shown = |v: &Vault| -> Vec<i64> { series(v, BTC).iter().map(|p| p.1).collect() };
    assert_eq!(shown(&v), [2_000_000, 3_000_000, 8_000_000]);
    let coverage = v.imported_price_coverage(BTC.into()).unwrap();
    assert_eq!(
        (coverage.days, coverage.date_to.as_deref()),
        (2, Some("2026-01-03"))
    );

    // a change wins over both, also against the clock
    v.import_price_data(
        BTC.into(),
        "Datum;Kurs;Währung\n2026-01-02;3,50;EUR\n".into(),
        None,
        None,
    )
    .unwrap();
    assert_eq!(shown(&v), [3_500_000, 3_000_000, 8_000_000]);
    v.delete_security_price(BTC.into(), "2026-01-02".into())
        .unwrap();
    assert_eq!(shown(&v), [3_000_000, 8_000_000]);
    let days = v.imported_price_days(BTC.into()).unwrap();
    assert_eq!(v.delete_imported_prices(BTC.into(), days).unwrap(), 1);
    assert_eq!(shown(&v), [8_000_000]);
    v.delete_security_price(BTC.into(), "2026-01-06".into())
        .unwrap();
    assert!(shown(&v).is_empty(), "the loaded one of the day too");
    // only what had been deleted under the other key alone
    let left = older_app(&v, BTC_ISIN);
    assert_eq!(
        left,
        [("2026-01-05".to_string(), 6_000_000, "import".to_string())]
    );

    // the other device still has the old prices: they do not come back
    let (other_dir, other) = vault("coin-both-keys-other");
    row(&other, BTC_ISIN, "2026-01-02", 1_000_000, "import", 5);
    row(&other, BTC, "2026-01-02", 2_000_000, "import", later);
    row(&other, BTC, "2026-01-06", 8_000_000, "manual", 5);
    let other_path = other_dir.join("a.db").to_string_lossy().to_string();
    v.merge_other_vault(other_path, vec![9; 32]).unwrap();
    assert!(shown(&v).is_empty());
    assert!(shown(&reopen(&dir, v)).is_empty());
}

#[test]
fn devices_with_an_older_and_this_app_agree_after_syncing_both_ways() {
    let (old_dir, old) = vault("coin-sync-old");
    let (new_dir, new) = vault("coin-sync-new");
    let path = |dir: &TempDir| dir.join("a.db").to_string_lossy().to_string();
    let sync = || {
        new.merge_other_vault(path(&old_dir), vec![9; 32]).unwrap();
        old.merge_other_vault(path(&new_dir), vec![9; 32]).unwrap();
    };
    // the older app knows only the ISIN
    row(&old, BTC_ISIN, "2026-01-02", 1_000_000, "import", 5);
    row(&old, BTC_ISIN, "2026-01-03", 2_000_000, "import", 5);
    sync();
    assert_eq!(series(&new, BTC).len(), 2);
    new.set_security_price(BTC.into(), "2026-01-02".into(), 7_000_000, "EUR".into())
        .unwrap();
    new.delete_security_price(BTC.into(), "2026-01-03".into())
        .unwrap();
    sync();
    let of = |v: &Vault| older_app(v, BTC_ISIN);
    assert_eq!(of(&old).len(), 2, "changed: typed in over imported");
    assert!(of(&old).iter().all(|p| p.0 == "2026-01-02"));
    // deleted in the older app: gone here too
    sql(
        &old,
        "UPDATE security_prices SET price_micros = 0, imported_ms = imported_ms + 1 WHERE date = '2026-01-02'",
    );
    sync();
    assert!(series(&new, BTC).is_empty());
    assert_eq!(rows(&old), rows(&new));
}

#[test]
fn a_backup_keeps_the_prices_for_both_versions() {
    let (dir, v) = vault("coin-backup");
    row(&v, BTC_ISIN, "2026-01-02", 1_000_000, "import", 5);
    row(&v, BTC, "2026-01-03", 2_000_000, "import", 5); // from a test version
    v.set_security_price(BTC.into(), "2026-01-04".into(), 3_000_000, "EUR".into())
        .unwrap();
    v.delete_security_price(BTC.into(), "2026-01-03".into())
        .unwrap();
    let (before, shown) = (rows(&v), series(&v, BTC));
    let backup = dir.join("b.girocrab").to_string_lossy().to_string();
    v.write_backup(backup.clone(), "geheim-geheim".into())
        .unwrap();
    let days = v.imported_price_days(BTC.into()).unwrap();
    v.delete_imported_prices(BTC.into(), days).unwrap();
    v.restore_backup(backup, "geheim-geheim".into()).unwrap();
    assert_eq!(rows(&v), before);
    assert_eq!(series(&v, BTC), shown);
    let days: Vec<_> = older_app(&v, BTC_ISIN).into_iter().map(|p| p.0).collect();
    assert_eq!(days, ["2026-01-02", "2026-01-04"]);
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
    let r = v
        .load_missing_prices(BTC.into(), None, v.price_load_ticket())
        .await
        .unwrap();
    assert_eq!((r.loaded, r.remaining, r.without_price), (3, 0, 0), "{r:?}");
    let loaded: Vec<_> = series(&v, BTC)
        .into_iter()
        .filter(|p| p.2 == "service")
        .collect();
    assert!(loaded.iter().all(|p| p.1 > 1_000_000_000), "{loaded:?}");
    println!("{loaded:?}");
}
