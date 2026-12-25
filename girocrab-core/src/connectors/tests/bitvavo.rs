use super::*;
use crate::{Vault, models::ConnectorKind};

const TRADE: &str = r#"{
    "transactionId":"fictional-trade","executedAt":"2026-01-05T12:00:00Z",
    "type":"buy","sentCurrency":"EUR","sentAmount":"100.00",
    "receivedCurrency":"BTC","receivedAmount":"0.001",
    "feesCurrency":"EUR","feesAmount":"0.24500000"
}"#;

#[test]
fn signs_the_exact_request_path_including_query() {
    let sig = signature(
        b"invented-secret",
        "1740000000000",
        "/v2/account/history?page=2&maxItems=100",
    )
    .unwrap();
    assert!(sig.is_sensitive());
    assert_eq!(
        sig.to_str().unwrap(),
        "0246b3a391ad01341972f7dcf1ae5cfeb0a57f64ccf40ebec6bd924c6919e4ad"
    );
}

#[test]
fn incomplete_first_fetch_never_reports_a_partial_depot_total() {
    let dir = crate::test_support::TempDir::new("bitvavo-first");
    let vault = Vault::open(dir.join("test.db").to_string_lossy().into(), vec![4; 32]).unwrap();
    let kind = ConnectorKind::Bitvavo;
    let id = vault
        .add_bank_connection(kind, "Bitvavo".into(), "fixture".into())
        .unwrap();
    let store = |eth: Option<&str>| {
        let mut out = FetchResult::default();
        let assets = BTreeMap::from([("BTC".into(), Decimal::ONE), ("ETH".into(), Decimal::ONE)]);
        let prices = vec![
            Ticker {
                market: "BTC-EUR".into(),
                price: Some("100".into()),
            },
            Ticker {
                market: "ETH-EUR".into(),
                price: eth.map(str::to_owned),
            },
        ];
        add_depot(&mut out, assets, prices).unwrap();
        super::super::persist::store_fetch(&vault, kind, id, out).unwrap();
    };
    store(None);
    let depot = vault.list_accounts().unwrap().remove(0);
    assert_eq!(vault.list_holdings(depot.id).unwrap().len(), 2);
    assert!(
        vault
            .depot_value_history(vec![depot.id], 1)
            .unwrap()
            .is_empty()
    );
    assert_eq!(depot.balance_cents, 0);
    assert!(depot.balance_date.is_empty());
    store(Some("20"));
    let complete = vault.list_accounts().unwrap().remove(0);
    assert_eq!(complete.balance_cents, 12_000);
    assert!(!complete.balance_date.is_empty());
    let history = vault.depot_value_history(vec![depot.id], 1).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].value_cents, 12_000);
    assert_eq!(history[0].covered_depots, 1);

    let mut empty = FetchResult::default();
    add_depot(&mut empty, BTreeMap::new(), vec![]).unwrap();
    assert_eq!(empty.balances_reported, [DEPOT]);
    assert_eq!(empty.accounts[0].balance_cents, 0);
    assert!(!empty.accounts[0].balance_date.is_empty());
}

#[test]
fn duplicate_fetch_and_missing_market_use_existing_storage_rules() {
    let dir = crate::test_support::TempDir::new("bitvavo");
    let vault = Vault::open(dir.join("test.db").to_string_lossy().into(), vec![4; 32]).unwrap();
    let kind = ConnectorKind::Bitvavo;
    let id = vault
        .add_bank_connection(kind, "Bitvavo".into(), "fixture".into())
        .unwrap();
    let asset: Balance =
        serde_json::from_str(r#"{"symbol":"BTC","available":"0.10","inOrder":"0.02"}"#).unwrap();
    let fetch = |priced| {
        let trade: Event = serde_json::from_str(TRADE).unwrap();
        let booking = i18n::with_language(Lang::De, || trade.booking().unwrap().unwrap());
        assert_eq!(booking.counterparty, "Kauf BTC");
        assert_eq!(
            booking.purpose,
            "0,001 BTC · Kurs: 100000,00 EUR · Gebühr: 0,25 EUR"
        );
        assert_eq!(booking.amount_cents, -10_025);
        assert_eq!(booking.external_id, "fictional-trade");
        let mut out = FetchResult {
            accounts: vec![account(CASH, "Bitvavo EUR", AccountKind::Checking, 13_456)],
            balances_reported: vec![CASH.into()],
            transactions: vec![booking],
            ..Default::default()
        };
        let prices = if priced {
            vec![Ticker {
                market: "BTC-EUR".into(),
                price: Some("60000.123".into()),
            }]
        } else {
            vec![Ticker {
                market: "BTC-USD".into(),
                price: Some("65000".into()),
            }]
        };
        add_depot(
            &mut out,
            inventory(std::slice::from_ref(&asset), vec![]).unwrap(),
            prices,
        )
        .unwrap();
        out
    };

    super::super::persist::store_fetch(&vault, kind, id, fetch(true)).unwrap();
    let unavailable = fetch(false);
    assert_eq!(unavailable.holdings[0].holding.quantity, 0.12);
    assert_eq!(unavailable.holdings[0].holding.current_price_cents, 0);
    assert_eq!(unavailable.balances_unknown, [DEPOT]);
    super::super::persist::store_fetch(&vault, kind, id, unavailable).unwrap();

    let accounts = vault.list_accounts().unwrap();
    let depot = accounts
        .iter()
        .find(|row| row.kind == AccountKind::Brokerage)
        .unwrap();
    assert_eq!(depot.balance_cents, 720_001);
    assert!(!depot.balance_date.is_empty());
    let zeroes: i64 = vault
        .db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM depot_observations WHERE account_id = ?1 AND value_cents = 0",
            [depot.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(zeroes, 0, "a missing quote is neither a loss nor a sale");
    assert_eq!(vault.list_holdings(depot.id).unwrap()[0].quantity, 0.12);
    assert_eq!(
        vault
            .list_transactions(Default::default())
            .unwrap()
            .transactions
            .len(),
        1
    );
}

#[test]
fn invalid_amount_cannot_replace_the_inventory() {
    let valid: Balance =
        serde_json::from_str(r#"{"symbol":"BTC","available":"0.10","inOrder":"0"}"#).unwrap();
    let invalid: Balance =
        serde_json::from_str(r#"{"symbol":"ETH","available":"broken","inOrder":"0"}"#).unwrap();
    let mut out = FetchResult::default();
    assert!(
        inventory(&[valid, invalid], vec![])
            .and_then(|assets| add_depot(&mut out, assets, vec![]))
            .is_err()
    );
    assert!(out.holdings_fetched.is_empty());
    assert!(out.holdings.is_empty());
    assert!(out.accounts.is_empty());
}

#[test]
fn null_tickers_do_not_block_the_depot() {
    let balances: Vec<Balance> = serde_json::from_str(
        r#"[
        {"symbol":"BTC","available":"0.001","inOrder":"0"},
        {"symbol":"ETH","available":"1.75","inOrder":"0.25"},
        {"symbol":"SOL","available":"3","inOrder":"0"}
    ]"#,
    )
    .unwrap();
    let tickers: Vec<Ticker> = serde_json::from_str(
        r#"[
        {"market":"UNHELD-EUR","price":null},
        {"market":"BTC-EUR","price":"50000"},
        {"market":"ETH-EUR","price":"2500"},
        {"market":"SOL-EUR","price":null}
    ]"#,
    )
    .unwrap();
    let mut result = FetchResult::default();
    add_depot(&mut result, inventory(&balances, vec![]).unwrap(), tickers).unwrap();
    assert_eq!(result.holdings_fetched, [DEPOT]);
    let positions: Vec<_> = result
        .holdings
        .iter()
        .map(|position| {
            assert!(position.direct_crypto);
            let holding = &position.holding;
            (&*holding.name, holding.quantity, holding.value_cents)
        })
        .collect();
    assert_eq!(
        positions,
        [
            ("BTC", 0.001, 5_000),
            ("ETH", 2.0, 500_000),
            ("SOL", 3.0, 0)
        ]
    );
    assert_eq!(result.balances_unknown, [DEPOT]);
}

#[test]
fn sell_shows_the_actual_asset_price_and_fee_currency() {
    let sale = crate::i18n::with_language(Lang::De, || {
        serde_json::from_str::<Event>(
            r#"{
            "transactionId":"fictional-sale","executedAt":"2026-01-05T12:00:00Z",
            "type":"sell","sentCurrency":"ETH","sentAmount":"0.5",
            "receivedCurrency":"EUR","receivedAmount":"1250",
            "priceCurrency":"EUR","priceAmount":"2500",
            "feesCurrency":"ETH","feesAmount":"0.001"
        }"#,
        )
        .unwrap()
        .booking()
        .unwrap()
        .unwrap()
    });
    assert_eq!(sale.counterparty, "Verkauf ETH");
    assert_eq!(
        sale.purpose,
        "0,5 ETH · Kurs: 2500,00 EUR · Gebühr: 0,001 ETH"
    );
    assert_eq!(sale.amount_cents, 125_000);
}

fn fixture(responses: &[(&str, Option<&str>)]) -> BitvavoConnector {
    let replies: Vec<_> = responses
        .iter()
        .map(|&(path, body)| {
            (
                path,
                if body.is_some() { 200 } else { 503 },
                body.unwrap_or_default(),
            )
        })
        .collect();
    http_fixture(&replies)
}

fn http_fixture(responses: &[(&str, u16, &str)]) -> BitvavoConnector {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let responses: Vec<_> = responses
        .iter()
        .map(|&(path, status, body)| (path.to_owned(), status, body.to_owned()))
        .collect();
    std::thread::spawn(move || {
        for (path, status, body) in responses {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&socket);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let target = line.strip_prefix("GET ").unwrap().trim_start_matches('/');
            assert!(target.starts_with(&format!("v2/{path}")), "{line}");
            loop {
                line.clear();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
            }
            write!(
                socket,
                "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    BitvavoConnector { host }
}

#[tokio::test]
async fn complete_and_failed_staking_fetches_preserve_the_inventory() {
    let dir = crate::test_support::TempDir::new("bitvavo-staking");
    let vault = Vault::open(dir.join("test.db").to_string_lossy().into(), vec![4; 32]).unwrap();
    let kind = ConnectorKind::Bitvavo;
    let id = vault
        .add_bank_connection(kind, "Demo".into(), "fixture-key".into())
        .unwrap();
    let ctx = ConnectContext {
        login_name: "fixture-key".into(),
        secret: "invented-secret".into(),
        only_account: Some(DEPOT.into()),
        ..Default::default()
    };
    let balance = r#"[{"symbol":"BTC","available":"1","inOrder":"0.5"}]"#;
    let staked = r#"[{"symbol":"ETH","amount":"2"},{"symbol":"BTC","amount":"0.5"}]"#;
    let prices = r#"[{"market":"BTC-EUR","price":"10"},{"market":"ETH-EUR","price":"5"}]"#;
    let mut complete = fixture(&[
        ("balance ", Some(balance)),
        ("stakingBalance ", Some(staked)),
        ("ticker/price ", Some(prices)),
    ]);
    let result = complete.fetch(&ctx).await.unwrap();
    assert_eq!(result.holdings_fetched, [DEPOT]);
    assert_eq!(result.holdings.len(), 2);
    for (row, symbol) in result.holdings.iter().zip(["BTC", "ETH"]) {
        assert_eq!(row.holding.wkn, symbol);
        assert_eq!(row.holding.quantity, 2.0);
    }
    super::super::persist::store_fetch(&vault, kind, id, result).unwrap();
    let mut failed = fixture(&[("balance ", Some("[]")), ("stakingBalance ", None)]);
    let partial = failed.fetch(&ctx).await.unwrap();
    assert_eq!(partial.balances_unknown, [DEPOT]);
    assert!(partial.holdings_fetched.is_empty());
    assert!(!partial.warnings.is_empty());
    super::super::persist::store_fetch(&vault, kind, id, partial).unwrap();
    let depot = vault.list_accounts().unwrap().pop().unwrap();
    assert_eq!(depot.balance_cents, 3_000);
    assert_eq!(vault.list_holdings(depot.id).unwrap().len(), 2);
}

#[tokio::test]
async fn incomplete_cash_history_preserves_the_request_and_successful_depot() {
    use crate::connectors::{HistoryRange, SyncSession, SyncStep};
    let dir = crate::test_support::TempDir::new("bitvavo-history");
    let vault = Vault::open(dir.join("test.db").to_string_lossy().into(), vec![4; 32]).unwrap();
    let kind = ConnectorKind::Bitvavo;
    let id = vault
        .add_bank_connection(kind, "Demo".into(), "fixture-key".into())
        .unwrap();
    let known = FetchResult {
        accounts: vec![account(CASH, "Bitvavo EUR", AccountKind::Checking, 2_500)],
        balances_reported: vec![CASH.into()],
        ..Default::default()
    };
    super::super::persist::store_fetch(&vault, kind, id, known).unwrap();
    vault
        .request_full_history(id, HistoryRange::Maximum)
        .unwrap();
    let first = format!(r#"{{"currentPage":1,"totalPages":2,"items":[{TRADE}]}}"#);
    let balances = r#"[{"symbol":"EUR","available":null,"inOrder":"0"},{"symbol":"BTC","available":"1","inOrder":"0"}]"#;
    let prices = r#"[{"market":"BTC-EUR","price":"25"}]"#;
    let last = format!(r#"{{"currentPage":2,"totalPages":2,"items":[{TRADE}]}}"#);
    let conflict = last.replace("100.00", "101.00");
    for (page_two, incomplete, requeue, disable_cash) in [
        (None, true, false, false),
        (Some(conflict.as_str()), true, false, false),
        (Some(last.as_str()), true, false, true),
        (Some(last.as_str()), false, true, false),
        (Some(last.as_str()), false, false, false),
    ] {
        let api = fixture(&[
            ("balance ", Some(balances)),
            ("stakingBalance ", Some("[]")),
            ("ticker/price ", Some(prices)),
            ("account/history?", Some(&first)),
            ("account/history?", page_two),
        ]);
        let ctx = vault
            .clone()
            .begin_sync(id, "invented-secret".into(), true)
            .unwrap()
            .clone_context()
            .unwrap();
        let request = crate::connectors::history::pending(&vault.db().unwrap(), id).unwrap();
        let session = SyncSession::new(vault.clone(), kind, Box::new(api), ctx, request);
        if requeue {
            vault.cancel_full_history(id).unwrap();
            vault
                .request_full_history(id, HistoryRange::Maximum)
                .unwrap();
        }
        if disable_cash {
            vault
                .clone()
                .set_connection_account_choices(id, vec![DEPOT.into()])
                .unwrap();
        }
        let SyncStep::Finished { summary } = session.start().await.unwrap() else {
            panic!("unexpected challenge")
        };
        if disable_cash {
            vault
                .clone()
                .set_connection_account_choices(id, vec![CASH.into(), DEPOT.into()])
                .unwrap();
        }
        assert_eq!(summary.history_incomplete, incomplete);
        assert_eq!(summary.warnings.len(), if incomplete { 2 } else { 1 });
        assert_eq!(
            vault.pending_full_history(id).unwrap(),
            (incomplete || requeue).then_some(HistoryRange::Maximum)
        );
        assert_eq!(
            vault
                .list_transactions(Default::default())
                .unwrap()
                .transactions
                .len(),
            usize::from(!incomplete)
        );
        let accounts = vault.list_accounts().unwrap();
        let cash = accounts
            .iter()
            .find(|row| row.kind == AccountKind::Checking)
            .unwrap();
        assert_eq!(cash.balance_cents, 2_500);
        let depot = accounts
            .iter()
            .find(|row| row.kind == AccountKind::Brokerage)
            .unwrap();
        assert_eq!(depot.balance_cents, 2_500);
        assert_eq!(vault.list_holdings(depot.id).unwrap()[0].quantity, 1.0);
    }
}

#[tokio::test]
async fn old_fetch_cannot_write_into_a_reopened_connection() {
    let dir = crate::test_support::TempDir::new("bitvavo-reopen");
    let vault = Vault::open(dir.join("test.db").to_string_lossy().into(), vec![4; 32]).unwrap();
    let add = || {
        vault
            .add_bank_connection(ConnectorKind::Bitvavo, "Demo".into(), "fixture-key".into())
            .unwrap()
    };
    let id = add();
    let session = vault
        .clone()
        .begin_sync(id, "fixture-secret".into(), true)
        .unwrap();
    // Replica tie-break: the login changes while both timestamps stay the same.
    vault
        .db()
        .unwrap()
        .execute(
            "UPDATE bank_connections SET login_name = 'fixture-other' WHERE id = ?1",
            [id],
        )
        .unwrap();
    assert!(matches!(
        session.start().await,
        Err(CoreError::SessionClosed)
    ));
    assert!(vault.pending_full_history(id).unwrap().is_some());
    assert!(vault.list_accounts().unwrap().is_empty());
    vault
        .db()
        .unwrap()
        .execute(
            "UPDATE bank_connections SET login_name = 'fixture-key' WHERE id = ?1",
            [id],
        )
        .unwrap();
    let session = vault
        .clone()
        .begin_sync(id, "fixture-secret".into(), true)
        .unwrap();
    let draft = vault.connection_edit_guard(id).unwrap();
    vault.delete_bank_connection(id).unwrap();
    assert!(vault.connection_edit_guard(id).is_err());
    assert_eq!(add(), id);
    assert_ne!(
        draft.created_ms,
        vault.connection_edit_guard(id).unwrap().created_ms
    );
    vault
        .set_connection_pin(id, Some("successor".into()))
        .unwrap();
    for pin in [Some("stale".into()), None] {
        assert!(
            vault
                .set_connection_pin_for_login(id, draft.clone(), pin.clone())
                .is_err()
        );
        assert!(
            vault
                .update_bank_connection_with_secret(
                    id,
                    "Stale".into(),
                    "fixture-key".into(),
                    draft.clone(),
                    pin,
                    Some(String::new())
                )
                .is_err()
        );
        assert_eq!(
            vault
                .get_setting(crate::vault::connections::pin_key(id))
                .unwrap()
                .as_deref(),
            Some("successor")
        );
        assert_eq!(
            vault.list_bank_connections().unwrap()[0].display_name,
            "Demo"
        );
    }
    let request = vault.pending_full_history(id).unwrap();
    assert!(request.is_some());
    assert!(session.start().await.is_err());
    assert_eq!(vault.pending_full_history(id).unwrap(), request);
    assert!(vault.list_accounts().unwrap().is_empty());
}

fn context() -> ConnectContext {
    ConnectContext {
        login_name: "fixture-key".into(),
        secret: "invented-secret".into(),
        since: "2025-01-01".into(),
        ..Default::default()
    }
}

#[test]
fn amounts_need_a_currency_but_absent_legs_are_valid() {
    for field in ["sentCurrency", "receivedCurrency", "feesCurrency"] {
        let mut row: serde_json::Value = serde_json::from_str(TRADE).unwrap();
        row.as_object_mut().unwrap().remove(field);
        assert!(
            serde_json::from_value::<Event>(row)
                .unwrap()
                .booking()
                .is_err(),
            "{field}"
        );
    }
    let mut trade: Event = serde_json::from_str(TRADE).unwrap();
    trade.fees_currency = None;
    trade.fees_amount = None;
    assert_eq!(trade.booking().unwrap().unwrap().amount_cents, -10_000);
}

#[tokio::test]
async fn malformed_rows_do_not_discard_valid_bookings_or_repeat_the_whole_period() {
    let bad_amount = TRADE.replace("100.00", "broken");
    let bad_id = TRADE.replace("fictional-trade", " ");
    let bad_date = TRADE.replace("2026-01-05", "invalid");
    let rows = format!(
        r#"{{"currentPage":1,"totalPages":1,"items":[null,{{}},{bad_amount},{bad_id},{bad_date},{TRADE},{TRADE}]}}"#
    );
    let mut api = fixture(&[("balance ", Some("[]")), ("account/history?", Some(&rows))]);
    let result = api
        .fetch(&ConnectContext {
            full_fetch: true,
            only_account: Some(CASH.into()),
            ..context()
        })
        .await
        .unwrap();
    assert_eq!(result.transactions.len(), 1);
    assert_eq!(result.transactions[0].external_id, "fictional-trade");
    assert!(!result.history_incomplete);
    assert_eq!(result.warnings.len(), 1);
    assert!(result.warnings[0].contains('5'));
    assert!(!result.warnings[0].contains("fictional-trade"));
}

#[tokio::test]
async fn skipped_cash_keeps_the_requested_history_pending() {
    let mut api = fixture(&[("balance ", Some("[]")), ("stakingBalance ", Some("[]"))]);
    let result = api
        .fetch(&ConnectContext {
            full_fetch: true,
            skipped_accounts: HashSet::from([CASH.into()]),
            ..context()
        })
        .await
        .unwrap();
    assert!(result.history_incomplete);
    assert!(!result.warnings.is_empty());
    assert_eq!(result.holdings_fetched, [DEPOT]);
}

#[tokio::test]
async fn private_errors_are_actionable_and_do_not_echo_the_response() {
    for status in [401, 403] {
        let mut api = http_fixture(&[("balance ", status, "fixture-key")]);
        assert!(
            matches!(api.fetch(&context()).await, Err(CoreError::Authentication { message }) if !message.contains("fixture-key"))
        );
        let mut api = http_fixture(&[
            ("balance ", 200, "[]"),
            ("account/history?", status, "fixture-key"),
        ]);
        let result = api
            .fetch(&ConnectContext {
                only_account: Some(CASH.into()),
                ..context()
            })
            .await
            .unwrap();
        assert!(result.history_incomplete);
        assert!(
            result
                .warnings
                .iter()
                .any(|w| w.contains("API") && !w.contains("fixture-key"))
        );
    }
}

#[test]
fn retry_only_once_for_a_short_server_window() {
    let mut headers = reqwest::header::HeaderMap::new();
    let reset = "bitvavo-ratelimit-resetat";
    assert_eq!(retry_delay(&headers, 1000, false), None);
    headers.insert(reset, HeaderValue::from_static("6000"));
    assert_eq!(
        retry_delay(&headers, 1000, false),
        Some(std::time::Duration::from_secs(5))
    );
    assert_eq!(retry_delay(&headers, 1000, true), None);
    assert_eq!(retry_delay(&headers, 999, false), None);
    assert_eq!(retry_delay(&headers, 6000, false), None);
    headers.insert(reset, HeaderValue::from_static("invalid"));
    assert_eq!(retry_delay(&headers, 1000, false), None);
}

#[tokio::test]
async fn private_rate_limit_without_reset_defers_remaining_requests() {
    let mut api = http_fixture(&[("balance ", 200, "[]"), ("stakingBalance ", 429, "")]);
    let result = api.fetch(&context()).await.unwrap();
    assert!(result.history_incomplete);
    assert!(result.warnings.iter().any(|w| w.contains("429")));
    assert!(result.holdings_fetched.is_empty());
}

#[tokio::test]
async fn public_ticker_rate_limit_keeps_the_depot_and_imports_eur_bookings() {
    let history = format!(r#"{{"currentPage":1,"totalPages":1,"items":[{TRADE}]}}"#);
    let balances = r#"[{"symbol":"BTC","available":"1","inOrder":"0"}]"#;
    let mut api = http_fixture(&[
        ("balance ", 200, balances),
        ("stakingBalance ", 200, "[]"),
        ("ticker/price ", 429, ""),
        ("account/history?", 200, &history),
    ]);
    let result = api
        .fetch(&ConnectContext {
            full_fetch: true,
            ..context()
        })
        .await
        .unwrap();

    assert_eq!(result.balances_unknown, [DEPOT]);
    assert!(result.holdings_fetched.is_empty());
    assert!(result.warnings.iter().any(|w| w.contains("429")));
    assert!(!result.history_incomplete);
    assert_eq!(result.transactions.len(), 1);
    assert_eq!(result.transactions[0].external_id, "fictional-trade");
}

#[tokio::test]
async fn cancelled_fetch_sends_no_request() {
    let ctx = context();
    ctx.cancelled.set();
    assert!(matches!(
        fixture(&[]).fetch(&ctx).await,
        Err(CoreError::SessionClosed)
    ));
}

#[tokio::test]
async fn no_fixed_staking_and_a_subcent_market_preserve_the_position_value() {
    use crate::asset_classification::{AssetClass, InstrumentKind};
    let mut api = fixture(&[
        (
            "balance ",
            Some(r#"[{"symbol":"SHIB","available":"1000000","inOrder":"0"}]"#),
        ),
        ("stakingBalance ", Some("[]")),
        (
            "ticker/price ",
            Some(r#"[{"market":"SHIB-EUR","price":"0.00002"}]"#),
        ),
    ]);
    let result = api
        .fetch(&ConnectContext {
            only_account: Some(DEPOT.into()),
            ..context()
        })
        .await
        .unwrap();
    assert_eq!(result.accounts[0].balance_cents, 2_000);
    let position = &result.holdings[0];
    assert_eq!(position.holding.value_cents, 2_000);
    assert_eq!(
        position.classification.asset_class,
        Some(AssetClass::Crypto)
    );
    assert_eq!(
        position.classification.instrument,
        Some(InstrumentKind::DirectHolding)
    );
    assert_eq!(
        crate::asset_classification::security_key(&position.holding, true),
        None
    );
}

#[test]
fn sale_rounds_the_displayed_eur_fee_and_final_delta_independently() {
    let sale: Event = serde_json::from_str(
        r#"{
        "transactionId":"fictional-sale","executedAt":"2026-01-05T12:00:00Z",
        "type":"sell","sentCurrency":"SHIB","sentAmount":"1000000",
        "receivedCurrency":"EUR","receivedAmount":"20.00",
        "priceCurrency":"EUR","priceAmount":"0.00002",
        "feesCurrency":"EUR","feesAmount":"0.245"
    }"#,
    )
    .unwrap();
    let tx = i18n::with_language(Lang::De, || sale.booking().unwrap().unwrap());
    assert_eq!(tx.amount_cents, 1_976);
    assert_eq!(
        tx.purpose,
        "1000000 SHIB · Kurs: 0,00002 EUR · Gebühr: 0,25 EUR"
    );
}

#[test]
fn key_rotation_keeps_the_account_but_never_another_logins_secret_or_history() {
    let dir = crate::test_support::TempDir::new("bitvavo-rotation");
    let vault = Vault::open(dir.join("test.db").to_string_lossy().into(), vec![4; 32]).unwrap();
    let add = |key: &str| {
        vault
            .add_bank_connection(ConnectorKind::Bitvavo, "Demo".into(), key.into())
            .unwrap()
    };
    let id = add("fixture-one");
    let other = add("fixture-two");
    vault
        .set_connection_pin(id, Some("invented-secret".into()))
        .unwrap();
    let change = |key: &str| vault.update_bank_connection(id, "Demo".into(), key.into());
    assert!(change(" FIXTURE-TWO ").is_err());
    assert!(change(" ").is_err());
    assert!(vault.connection_status(id).unwrap().has_pin);
    change("fixture-rotated").unwrap();
    assert!(!vault.connection_status(id).unwrap().has_pin);
    let logins = vault.list_bank_connections().unwrap();
    assert!(
        logins
            .iter()
            .any(|c| c.id == id && c.login_name == "fixture-rotated")
    );
    assert!(
        logins
            .iter()
            .any(|c| c.id == other && c.login_name == "fixture-two")
    );
}

#[test]
fn rotation_rolls_back_login_and_secret_when_secret_write_fails() {
    let dir = crate::test_support::TempDir::new("bitvavo-rollback");
    let vault = Vault::open(dir.join("test.db").to_string_lossy().into(), vec![4; 32]).unwrap();
    let add = |key: &str| {
        vault
            .add_bank_connection(ConnectorKind::Bitvavo, "Demo".into(), key.into())
            .unwrap()
    };
    let id = add("fixture-one");
    assert_eq!(add(" FIXTURE-ONE "), id);
    let known = FetchResult {
        accounts: vec![account(CASH, "Bitvavo EUR", AccountKind::Checking, 2_500)],
        balances_reported: vec![CASH.into()],
        ..Default::default()
    };
    super::super::persist::store_fetch(&vault, ConnectorKind::Bitvavo, id, known).unwrap();
    let account_id = vault.list_accounts().unwrap()[0].id;
    let history = crate::connectors::HistoryRange::Maximum;
    vault.request_full_history(id, history).unwrap();
    vault.db().unwrap().execute(
        "UPDATE bank_connections SET state_json = '{\"refresh_token\":\"fixture\"}' WHERE id = ?1",
        [id],
    ).unwrap();
    vault
        .set_connection_pin(id, Some("old-secret".into()))
        .unwrap();
    let first = vault.connection_edit_guard(id).unwrap();
    let rotate = |key: &str, secret: Option<String>| {
        vault.update_bank_connection_with_secret(
            id,
            "Updated".into(),
            key.into(),
            first.clone(),
            secret,
            None,
        )
    };
    let stored = || {
        vault
            .get_setting(crate::vault::connections::pin_key(id))
            .unwrap()
    };
    let login = || {
        vault
            .list_bank_connections()
            .unwrap()
            .into_iter()
            .find(|c| c.id == id)
            .unwrap()
    };
    vault
        .db()
        .unwrap()
        .execute_batch(
            "CREATE TEMP TRIGGER fail_secret BEFORE INSERT ON settings
         WHEN NEW.key LIKE 'pin.conn.%' BEGIN SELECT RAISE(ABORT, 'fixture'); END;",
        )
        .unwrap();
    assert!(rotate("fixture-two", Some("new-secret".into())).is_err());
    assert_eq!(login().login_name, "fixture-one");
    assert_eq!(login().display_name, "Demo");
    assert!(vault.connection_status(id).unwrap().has_session);
    assert_eq!(stored().as_deref(), Some("old-secret"));
    vault
        .db()
        .unwrap()
        .execute_batch("DROP TRIGGER fail_secret")
        .unwrap();
    vault
        .db()
        .unwrap()
        .execute_batch(
            "CREATE TEMP TRIGGER fail_period BEFORE INSERT ON settings
         WHEN NEW.key LIKE 'sync.history.%' BEGIN SELECT RAISE(ABORT, 'fixture'); END;
         CREATE TEMP TRIGGER fail_cancel BEFORE DELETE ON settings
         WHEN OLD.key LIKE 'sync.history.%' BEGIN SELECT RAISE(ABORT, 'fixture'); END;",
        )
        .unwrap();
    for period in ["365", ""] {
        for pin in [Some("replacement".into()), None] {
            assert!(
                vault
                    .update_bank_connection_with_secret(
                        id,
                        "Changed".into(),
                        "fixture-two".into(),
                        first.clone(),
                        pin,
                        Some(period.into())
                    )
                    .is_err()
            );
            assert_eq!(login().login_name, "fixture-one");
            assert_eq!(login().display_name, "Demo");
            assert!(vault.connection_status(id).unwrap().has_session);
            assert_eq!(stored().as_deref(), Some("old-secret"));
            assert_eq!(vault.pending_full_history(id).unwrap(), Some(history));
        }
    }
    vault
        .db()
        .unwrap()
        .execute_batch("DROP TRIGGER fail_period; DROP TRIGGER fail_cancel;")
        .unwrap();
    assert_ne!(add("fixture-other"), id);
    assert!(rotate(" FIXTURE-OTHER ", Some("new-secret".into())).is_err());
    assert!(rotate("fixture-two", Some("  ".into())).is_err());
    assert_eq!(login().login_name, "fixture-one");
    assert_eq!(stored().as_deref(), Some("old-secret"));
    rotate(" fixture-two\n", Some("new-secret".into())).unwrap();
    assert_eq!(login().login_name, "fixture-two");
    assert_eq!(login().display_name, "Updated");
    assert!(!vault.connection_status(id).unwrap().has_session);
    assert_eq!(vault.list_accounts().unwrap()[0].id, account_id);
    assert_eq!(vault.pending_full_history(id).unwrap(), Some(history));
    assert_eq!(stored().as_deref(), Some("new-secret"));
    let sync = |secret: &str| {
        vault
            .clone()
            .begin_sync(id, secret.into(), true)
            .unwrap()
            .clone_context()
            .unwrap()
    };
    let stored_pair = sync("");
    assert_eq!(stored_pair.login_name, "fixture-two");
    assert_eq!(stored_pair.secret.expose(), "new-secret");
    assert_eq!(sync("typed").secret.expose(), "typed");
    assert!(rotate("fixture-one", Some(String::new())).is_err());
    assert!(rotate("fixture-four", Some("stale".into())).is_err());
    let second = vault.connection_edit_guard(id).unwrap();
    vault
        .update_bank_connection_with_secret(
            id,
            "Renamed".into(),
            "fixture-two".into(),
            second.clone(),
            Some(String::new()),
            Some("365".into()),
        )
        .unwrap();
    assert_eq!(stored().as_deref(), Some("new-secret"));
    assert_eq!(login().login_name, "fixture-two");
    assert_eq!(
        vault.pending_full_history(id).unwrap(),
        Some(crate::connectors::HistoryRange::Days { days: 365 })
    );
    for pin in [Some("stale-secret".into()), None] {
        assert!(
            vault
                .set_connection_pin_for_login(id, first.clone(), pin)
                .is_err()
        );
        assert_eq!(stored().as_deref(), Some("new-secret"));
    }
    vault
        .set_connection_pin_for_login(id, second.clone(), Some("current".into()))
        .unwrap();
    assert_eq!(stored().as_deref(), Some("current"));
    vault
        .set_connection_pin_for_login(id, second.clone(), None)
        .unwrap();
    assert!(stored().is_none());
    vault
        .set_connection_pin(id, Some("current".into()))
        .unwrap();
    vault
        .update_bank_connection_with_secret(
            id,
            "Updated".into(),
            "fixture-three".into(),
            second,
            None,
            Some(String::new()),
        )
        .unwrap();
    assert!(vault.pending_full_history(id).unwrap().is_none());
    assert!(sync("").secret.is_empty());
    assert_eq!(login().login_name, "fixture-three");
    assert!(stored().is_none());
}
