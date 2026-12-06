use super::*;
use crate::{Vault, models::ConnectorKind};

const TRADE: &str = r#"{
    "transactionId":"fictional-trade","executedAt":"2026-01-05T12:00:00Z",
    "type":"buy","sentCurrency":"EUR","sentAmount":"100.00",
    "receivedCurrency":"BTC","receivedAmount":"0.001",
    "feesCurrency":"EUR","feesAmount":"0.25"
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
fn closed_position_keeps_its_activities_and_links_only_matching_cash_ids() {
    let dir = crate::test_support::TempDir::new("bitvavo-activities");
    let vault = Vault::open(dir.join("test.db").to_string_lossy().into(), vec![4; 32]).unwrap();
    let kind = ConnectorKind::Bitvavo;
    let connection = vault
        .add_bank_connection(kind, "Bitvavo".into(), "fixture".into())
        .unwrap();
    let buy: Event = serde_json::from_str(TRADE).unwrap();
    let sell: Event = serde_json::from_str(
        r#"{
        "transactionId":"fictional-sale","executedAt":"2026-01-08T12:00:00Z",
        "type":"sell","sentCurrency":"BTC","sentAmount":"0.001",
        "receivedCurrency":"EUR","receivedAmount":"120.00",
        "feesCurrency":"EUR","feesAmount":"0.30"
    }"#,
    )
    .unwrap();
    let store =
        |result| super::super::persist::store_fetch(&vault, kind, connection, result).unwrap();
    let cash = || account(CASH, "Bitvavo EUR", AccountKind::Checking, 2_000);
    let mut unrelated = buy.booking().unwrap().unwrap();
    unrelated.external_id = "same-date-and-value".into();
    unrelated.counterparty = "Andere Buchung".into();
    store(FetchResult {
        accounts: vec![cash()],
        transactions: vec![unrelated],
        ..Default::default()
    });
    for _ in 0..2 {
        let mut result = FetchResult::default();
        add_depot(&mut result, &[], vec![]).unwrap();
        buy.append_to(None, Some("2026-01-01"), &mut result)
            .unwrap();
        sell.append_to(None, Some("2026-01-01"), &mut result)
            .unwrap();
        assert!(result.transactions.is_empty());
        store(result);
    }
    let depot_id = vault
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|account| account.kind == AccountKind::Brokerage)
        .unwrap()
        .id;
    assert!(vault.list_holdings(depot_id).unwrap().is_empty());
    let activities = vault.list_security_transactions(depot_id).unwrap();
    assert_eq!(activities.len(), 2);
    assert!(
        activities
            .iter()
            .all(|activity| activity.cash_transaction_id.is_none())
    );
    assert_eq!(activities[0].name, "BTC");
    assert_eq!(activities[0].direction, SecurityDirection::Sell);
    assert_eq!(activities[0].quantity, 0.001);
    assert_eq!(activities[0].value_cents, 12_000);
    assert_eq!(activities[0].price_cents, 12_000_000);
    assert_eq!(activities[0].fees_cents, 30);

    let mut result = FetchResult {
        accounts: vec![cash()],
        ..Default::default()
    };
    buy.append_to(Some("2026-01-01"), None, &mut result)
        .unwrap();
    sell.append_to(Some("2026-01-01"), None, &mut result)
        .unwrap();
    assert!(result.security_transactions.is_empty());
    store(result);
    let bookings = vault
        .list_transactions(Default::default())
        .unwrap()
        .transactions;
    let activities = vault.list_security_transactions(depot_id).unwrap();
    assert_eq!(activities.len(), 2);
    for activity in activities {
        let cash_id = activity.cash_transaction_id.unwrap();
        let booking = bookings
            .iter()
            .find(|booking| booking.id == cash_id)
            .unwrap();
        let expected = if activity.direction == SecurityDirection::Buy {
            -10_025
        } else {
            11_970
        };
        assert_eq!(booking.amount_cents, expected);
        assert_ne!(booking.counterparty, "Andere Buchung");
    }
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
        let booking = trade.booking().unwrap().unwrap();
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
        add_depot(&mut out, &[&asset], prices).unwrap();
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
    assert!(add_depot(&mut out, &[&valid, &invalid], vec![]).is_err());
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
    add_depot(&mut result, &balances.iter().collect::<Vec<_>>(), tickers).unwrap();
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

#[test]
fn repeated_history_enriches_legacy_text_without_replacing_manual_edits() {
    use crate::i18n::{Lang, with_language};
    let dir = crate::test_support::TempDir::new("bitvavo-text");
    let vault = Vault::open(dir.join("test.db").to_string_lossy().into(), vec![4; 32]).unwrap();
    let kind = ConnectorKind::Bitvavo;
    let connection = vault
        .add_bank_connection(kind, "Bitvavo".into(), "fixture".into())
        .unwrap();
    let booking = with_language(Lang::De, || {
        serde_json::from_str::<Event>(TRADE)
            .unwrap()
            .booking()
            .unwrap()
            .unwrap()
    });
    assert_eq!(booking.counterparty, "Kauf BTC");
    assert_eq!(
        booking.purpose,
        "0,001 BTC · Kurs: 100000,00 EUR · Gebühr: 0,25 EUR"
    );
    let mut legacy = booking.clone();
    legacy.counterparty.clear();
    legacy.purpose = "buy".into();
    let store = |booking| {
        super::super::persist::store_fetch(
            &vault,
            kind,
            connection,
            FetchResult {
                accounts: vec![account(CASH, "Bitvavo EUR", AccountKind::Checking, 13_456)],
                transactions: vec![booking],
                ..Default::default()
            },
        )
        .unwrap()
    };
    let bookings = || {
        vault
            .list_transactions(Default::default())
            .unwrap()
            .transactions
    };
    store(legacy);
    let original = bookings()[0].id;
    store(booking.clone());
    let refreshed = bookings();
    assert_eq!(refreshed.len(), 1);
    assert_eq!(refreshed[0].id, original);
    assert_eq!(refreshed[0].purpose, booking.purpose);
    assert_eq!(refreshed[0].counterparty, "Kauf BTC");
    vault
        .update_transaction_text(original, "Eigener Titel".into(), "Eigener Text".into())
        .unwrap();
    store(booking);
    let edited = bookings();
    assert_eq!(edited.len(), 1);
    assert_eq!(edited[0].purpose, "Eigener Text");
    assert_eq!(edited[0].counterparty, "Eigener Titel");
}
