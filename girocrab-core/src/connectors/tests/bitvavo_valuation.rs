use super::*;
use crate::models::{AccountKind, ConnectorKind};

fn add(
    ledger: &mut Ledger,
    id: &str,
    time: &str,
    kind: &str,
    sent: (&str, &str),
    received: (&str, &str),
    fee: (&str, &str),
) {
    let event: Event = serde_json::from_value(serde_json::json!({
        "transactionId": id, "executedAt": time, "type": kind,
        "sentCurrency": sent.0, "sentAmount": sent.1,
        "receivedCurrency": received.0, "receivedAmount": received.1,
        "feesCurrency": fee.0, "feesAmount": fee.1,
    }))
    .unwrap();
    ledger
        .events
        .insert(id.into(), Entry::from_event(&event).unwrap().unwrap());
}

fn btc(quantity: &str) -> Balance {
    Balance {
        symbol: "BTC".into(),
        available: quantity.into(),
        in_order: "0".into(),
    }
}

fn example() -> Ledger {
    let mut ledger = Ledger::default();
    add(
        &mut ledger,
        "buy-a",
        "2026-01-01T12:00:00Z",
        "buy",
        ("EUR", "100"),
        ("BTC", "0.01"),
        ("EUR", "1"),
    );
    add(
        &mut ledger,
        "buy-b",
        "2026-01-02T12:00:00Z",
        "buy",
        ("EUR", "200"),
        ("BTC", "0.01"),
        ("EUR", "2"),
    );
    add(
        &mut ledger,
        "sale",
        "2026-01-03T12:00:00Z",
        "sell",
        ("BTC", "0.015"),
        ("EUR", "450"),
        ("EUR", "4"),
    );
    ledger
}

#[test]
fn fifo_allocates_lots_and_preserves_partial_cost_and_fees() {
    let ledger = example();
    let (report, positions, complete) = ledger.reconcile(&[btc("0.005")]);
    assert!(complete);
    // 446 EUR payout less 101 EUR for lot A and 101 EUR for half of lot B.
    assert_eq!(report.realized["sale"], 24_400);
    assert_eq!(report.cost["BTC"].1, 10_100);
    let first = jiff::civil::date(2026, 1, 1);
    assert_eq!(positions["BTC"].amounts[&first], Decimal::new(1, 2));
    let prices = BTreeMap::from([(
        "BTC".into(),
        Candles {
            closes: BTreeMap::from([
                ("2026-01-01".into(), "11000".into()),
                ("2026-01-03".into(), "32000".into()),
            ]),
            ..Default::default()
        },
    )]);
    let values = daily_values(&positions, &prices, first, jiff::civil::date(2026, 1, 4));
    assert_eq!(
        values,
        BTreeMap::from([("2026-01-01".into(), 11_000), ("2026-01-03".into(), 16_000)])
    );
}

#[test]
fn external_movements_or_wrong_balance_do_not_produce_estimates() {
    let mut ledger = example();
    let (report, _, complete) = ledger.reconcile(&[btc("0.0001")]);
    assert!(!complete);
    assert!(report.cost.is_empty() && report.realized.is_empty());
    add(
        &mut ledger,
        "external",
        "2026-01-04T12:00:00Z",
        "deposit",
        ("", ""),
        ("BTC", "0.005"),
        ("", ""),
    );
    let (report, _, complete) = ledger.reconcile(&[btc("0.01")]);
    assert!(!complete);
    assert!(report.cost.is_empty() && report.realized.is_empty());
}

#[test]
fn closed_coin_retains_realized_result_after_reconciliation() {
    let mut ledger = example();
    add(
        &mut ledger,
        "close",
        "2026-01-04T12:00:00Z",
        "sell",
        ("BTC", "0.005"),
        ("EUR", "180"),
        ("EUR", "1"),
    );
    let (report, _, complete) = ledger.reconcile(&[]);
    assert!(complete);
    assert!(report.cost.is_empty());
    assert_eq!(report.realized["close"], 7_800);
}

#[test]
fn loaded_bitvavo_report_fills_view_without_overwriting_manual_basis() {
    let dir = crate::test_support::TempDir::new("bitvavo-fifo-view");
    let vault =
        crate::Vault::open(dir.join("test.db").to_string_lossy().into(), vec![4; 32]).unwrap();
    let kind = ConnectorKind::Bitvavo;
    let connection = vault
        .add_bank_connection(kind, "Bitvavo".into(), "fixture".into())
        .unwrap();
    let mut ledger = example();
    ledger.report = ledger.reconcile(&[btc("0.005")]).0;
    let today = crate::dates::today();
    ledger
        .report
        .daily_values
        .insert(iso(today - days(3)), 12_000);
    ledger
        .report
        .daily_values
        .insert(iso(today - days(1)), 15_000);
    let mut fetched = super::super::super::FetchResult::default();
    let ticker = super::super::Ticker {
        market: "BTC-EUR".into(),
        price: Some("32000".into()),
    };
    super::super::add_depot(&mut fetched, &[&btc("0.005")], vec![ticker]).unwrap();
    fetched.state = Some(SecretJson::encode(&ledger).unwrap());
    super::super::super::persist::store_fetch(&vault, kind, connection, fetched).unwrap();
    let account = vault
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|account| account.kind == AccountKind::Brokerage)
        .unwrap();
    let holdings = vault.classified_assets(account.id).unwrap();
    assert_eq!(holdings[0].holding.calculated_cost_cents, Some(10_100));
    let history = vault.depot_value_history(vec![account.id], 5).unwrap();
    assert_eq!(
        history
            .iter()
            .map(|day| (day.reconstructed, day.covered_depots, day.value_cents))
            .collect::<Vec<_>>(),
        [
            (true, 1, 12_000),
            (true, 0, 0),
            (true, 1, 15_000),
            (false, 1, 16_000)
        ]
    );
    {
        let db = vault.db().unwrap();
        let day = iso(today - days(2));
        db.execute(
            "INSERT INTO depot_values(account_id, value_date, value_cents) VALUES (?1, ?2, ?3)",
            rusqlite::params![account.id, day, 14_000],
        )
        .unwrap();
    }
    let history = vault.depot_value_history(vec![account.id], 5).unwrap();
    assert!(!history[1].reconstructed);
    assert_eq!(history[1].value_cents, 14_000);
    assert!(history[2].reconstructed);
    vault
        .set_holding_purchase_price(account.id, "".into(), "BTC".into(), 1_000_000)
        .unwrap();
    let manual = vault.list_holdings(account.id).unwrap();
    assert_eq!(manual[0].purchase_price_cents, 1_000_000);
    assert_eq!(manual[0].calculated_cost_cents, None);
}
