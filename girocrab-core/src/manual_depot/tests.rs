use super::*;
use crate::test_support::thread_temp_path;

fn vault(tag: &str) -> std::sync::Arc<Vault> {
    Vault::open(
        thread_temp_path(tag).to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap()
}

/// A depot with a bank connection, holding one unit of `isin` at `price` cents.
fn connected_depot(v: &Vault, name: &str, isin: &str, price: i64, currency: &str) {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO bank_connections(connector, display_name) VALUES ('fints', ?1)",
        [name],
    )
    .unwrap();
    let cid = db.last_insert_rowid();
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, kind, currency, last_fetch_unix)
         VALUES (?1, 1, ?2, ?3, 'brokerage', ?4, 1000)",
        params![cid, format!("depot-{name}"), name, currency],
    )
    .unwrap();
    let acc = db.last_insert_rowid();
    db.execute(
        "INSERT INTO holdings(account_id, isin, name, quantity, current_price_cents, value_cents)
         VALUES (?1, ?2, 'Vanguard FTSE All-World UCITS ETF', 1, ?3, ?3)",
        params![acc, isin, price],
    )
    .unwrap();
}

/// The price a connected depot last reported, handed over to the manual depots.
fn hand_over(v: &Vault, isin: &str, price: i64) -> u32 {
    let db = v.db().unwrap();
    apply_prices(
        &db,
        &[(
            isin.into(),
            price,
            "Vanguard FTSE All-World".into(),
            "Demo-Broker".into(),
        )],
    )
    .unwrap()
}

fn count(v: &Vault, account_id: i64, kind: &str) -> i64 {
    v.db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM depot_observations WHERE account_id = ?1 AND kind = ?2",
            params![account_id, kind],
            |r| r.get(0),
        )
        .unwrap()
}

fn balance(v: &Vault, account_id: i64) -> i64 {
    v.list_accounts()
        .unwrap()
        .iter()
        .find(|a| a.id == account_id)
        .unwrap()
        .balance_cents
}

fn position(v: &Vault, account_id: i64, isin: &str) -> ManualPosition {
    v.list_manual_positions(account_id)
        .unwrap()
        .iter()
        .find(|p| p.isin == isin)
        .unwrap()
        .clone()
}

#[test]
fn a_manual_depot_is_a_brokerage_account_without_a_connection() {
    let v = vault("manual-create");
    let id = v.create_manual_depot("".into()).unwrap();
    assert_eq!(v.list_manual_depot_ids().unwrap(), vec![id]);
    let (kind, connection, reference): (String, Option<i64>, String) = v
        .db()
        .unwrap()
        .query_row(
            "SELECT kind, connection_id, external_ref FROM accounts WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((kind, connection), ("brokerage".into(), None));
    assert!(reference.starts_with("manual-"));
    assert!(v.list_manual_positions(id).unwrap().is_empty());
    assert!(
        v.list_manual_positions(id + 1).is_err(),
        "not a manual depot"
    );
}

#[test]
fn an_invalid_isin_is_refused() {
    let v = vault("manual-isin");
    let id = v.create_manual_depot("Depot".into()).unwrap();
    for bad in [
        "",
        "IE00BK5BQT8",
        "X00BK5BQT80",
        "IE00BK5BQT81",
        "Vanguard All-World",
    ] {
        let e = v
            .save_manual_position(id, None, bad.into(), "Test".into(), 1.0, None, None)
            .unwrap_err()
            .to_string();
        assert!(e.contains("ISIN"), "{bad}: {e}");
    }
    // lower case and spaces are accepted and normalized
    v.save_manual_position(
        id,
        None,
        " ie00bk5bqt80 ".into(),
        "".into(),
        1.0,
        None,
        None,
    )
    .unwrap();
    assert_eq!(position(&v, id, "IE00BK5BQT80").name, "IE00BK5BQT80");
}

#[test]
fn the_isin_of_a_position_is_held_once_per_depot() {
    let v = vault("manual-duplicate");
    let id = v.create_manual_depot("Depot".into()).unwrap();
    v.save_manual_position(
        id,
        None,
        "IE00BK5BQT80".into(),
        "VWCE".into(),
        10.0,
        None,
        Some(10_000),
    )
    .unwrap();
    let e = v
        .save_manual_position(
            id,
            None,
            "IE00BK5BQT80".into(),
            "VWCE".into(),
            5.0,
            None,
            None,
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("bereits"), "{e}");
    // editing the position under its own ISIN works
    v.save_manual_position(
        id,
        Some("IE00BK5BQT80".into()),
        "IE00BK5BQT80".into(),
        "Vanguard All-World".into(),
        25.0,
        Some(12_000),
        None,
    )
    .unwrap();
    let p = position(&v, id, "IE00BK5BQT80");
    assert_eq!(
        (p.quantity, p.name.clone(), p.purchase_price_cents),
        (25.0, "Vanguard All-World".into(), Some(12_000))
    );
    assert_eq!(v.list_manual_positions(id).unwrap().len(), 1);
}

#[test]
fn the_price_of_a_connected_depot_values_the_manual_position() {
    let v = vault("manual-price");
    let manual = v.create_manual_depot("Depot".into()).unwrap();
    v.save_manual_position(
        manual,
        None,
        "IE00BK5BQT80".into(),
        "Vanguard All-World".into(),
        10.0,
        Some(15_000),
        None,
    )
    .unwrap();
    assert_eq!(position(&v, manual, "IE00BK5BQT80").value_cents, 0);
    connected_depot(&v, "Demo-Broker", "IE00BK5BQT80", 16_796, "EUR");
    assert_eq!(hand_over(&v, "IE00BK5BQT80", 16_796), 1);
    let p = position(&v, manual, "IE00BK5BQT80");
    assert_eq!(
        (p.price_cents, p.value_cents, p.price_source.clone()),
        (Some(16_796), 167_960, "Demo-Broker".into())
    );
    assert_eq!(
        v.list_holdings(manual).unwrap()[0].current_price_cents,
        16_796
    );
    assert_eq!(balance(&v, manual), 167_960);
    // a depot in another currency never prices a position (#569)
    connected_depot(&v, "US-Broker", "IE00BK5BQT80", 18_000, "USD");
    let db = v.db().unwrap();
    assert_eq!(
        depot_price(&db, "IE00BK5BQT80").unwrap().unwrap().source,
        "Demo-Broker"
    );
    // an ISIN no connection reports has no depot price
    assert!(depot_price(&db, "LU0290358497").unwrap().is_none());
}

#[test]
fn a_price_entered_by_hand_is_used_when_no_depot_knows_the_isin() {
    let v = vault("manual-hand");
    let id = v.create_manual_depot("Depot".into()).unwrap();
    v.save_manual_position(
        id,
        None,
        "LU0290358497".into(),
        "Geldmarkt-ETF".into(),
        2.5,
        None,
        Some(1_100),
    )
    .unwrap();
    let p = position(&v, id, "LU0290358497");
    assert_eq!(
        (p.price_cents, p.price_source.clone(), p.value_cents),
        (Some(1_100), String::new(), 2_750)
    );
    assert_eq!(v.list_holdings(id).unwrap()[0].value_cents, 2_750);
    assert_eq!(balance(&v, id), 2_750);
}

#[test]
fn an_unnamed_position_takes_the_name_the_connected_depot_uses() {
    let v = vault("manual-name");
    let id = v.create_manual_depot("Depot im Ausland".into()).unwrap();
    connected_depot(&v, "Demo-Broker", "IE00BK5BQT80", 16_796, "EUR");
    v.save_manual_position(id, None, "ie00bk5bqt80".into(), "".into(), 2.0, None, None)
        .unwrap();
    let p = position(&v, id, "IE00BK5BQT80");
    assert_eq!(
        p.name, "Vanguard FTSE All-World UCITS ETF",
        "the depot's own name"
    );
    assert_eq!(p.price_cents, Some(16_796));
    // a name the user typed wins
    v.save_manual_position(
        id,
        Some("IE00BK5BQT80".into()),
        "IE00BK5BQT80".into(),
        "Welt-ETF".into(),
        2.0,
        None,
        None,
    )
    .unwrap();
    assert_eq!(position(&v, id, "IE00BK5BQT80").name, "Welt-ETF");
    // without a depot that knows the ISIN, the display falls back to the ISIN itself
    v.save_manual_position(
        id,
        None,
        "LU0290358497".into(),
        "".into(),
        1.0,
        None,
        Some(1_100),
    )
    .unwrap();
    assert_eq!(position(&v, id, "LU0290358497").name, "LU0290358497");
}

#[test]
fn the_price_of_a_depot_outranks_a_price_entered_by_hand() {
    let v = vault("manual-overrule");
    let id = v.create_manual_depot("Depot".into()).unwrap();
    v.save_manual_position(
        id,
        None,
        "IE00BK5BQT80".into(),
        "VWCE".into(),
        2.0,
        None,
        Some(9_000),
    )
    .unwrap();
    assert_eq!(position(&v, id, "IE00BK5BQT80").price_cents, Some(9_000));
    connected_depot(&v, "Demo-Broker", "IE00BK5BQT80", 12_000, "EUR");
    // saving again still takes the depot price, not the field the user typed
    v.save_manual_position(
        id,
        Some("IE00BK5BQT80".into()),
        "IE00BK5BQT80".into(),
        "VWCE".into(),
        2.0,
        None,
        Some(9_000),
    )
    .unwrap();
    assert_eq!(position(&v, id, "IE00BK5BQT80").price_cents, Some(12_000));
    assert_eq!(v.refresh_manual_prices().unwrap(), 1);
}

#[test]
fn a_new_price_from_a_fetch_is_an_observation_an_unchanged_one_is_not() {
    let v = vault("manual-fetch");
    let manual = v.create_manual_depot("Depot".into()).unwrap();
    v.save_manual_position(
        manual,
        None,
        "IE00BK5BQT80".into(),
        "VWCE".into(),
        4.0,
        None,
        None,
    )
    .unwrap();
    connected_depot(&v, "Demo-Broker", "IE00BK5BQT80", 10_000, "EUR");
    hand_over(&v, "IE00BK5BQT80", 10_000);
    let after_first = count(&v, manual, "position");
    assert!(
        after_first > 0,
        "the price handover is recorded in the value history"
    );
    hand_over(&v, "IE00BK5BQT80", 10_000);
    assert_eq!(
        count(&v, manual, "position"),
        after_first,
        "an unchanged price is no new observation"
    );
    hand_over(&v, "IE00BK5BQT80", 10_500);
    assert_eq!(count(&v, manual, "position"), after_first + 1);
}

#[test]
fn a_position_with_a_stale_price_means_no_depot_total() {
    let v = vault("manual-fresh");
    let id = v.create_manual_depot("Depot".into()).unwrap();
    v.save_manual_position(
        id,
        None,
        "IE00BK5BQT80".into(),
        "VWCE".into(),
        1.0,
        None,
        Some(1_000),
    )
    .unwrap();
    v.save_manual_position(
        id,
        None,
        "LU0290358497".into(),
        "Geldmarkt".into(),
        2.0,
        None,
        None,
    )
    .unwrap();
    connected_depot(&v, "Demo-Broker", "IE00BK5BQT80", 1_200, "EUR");
    let before = count(&v, id, "total");
    hand_over(&v, "IE00BK5BQT80", 1_200);
    // only VWCE was observed today, so the depot total is not known and none is recorded
    assert_eq!(
        count(&v, id, "total"),
        before,
        "no total while a position keeps a stale price"
    );
    assert_eq!(v.list_manual_positions(id).unwrap().len(), 2);
    assert_eq!(position(&v, id, "IE00BK5BQT80").price_cents, Some(1_200));
}

#[test]
fn a_sold_manual_position_closes_in_the_history() {
    let v = vault("manual-delete");
    let id = v.create_manual_depot("Depot".into()).unwrap();
    v.save_manual_position(
        id,
        None,
        "IE00BK5BQT80".into(),
        "VWCE".into(),
        3.0,
        None,
        Some(1_000),
    )
    .unwrap();
    v.delete_manual_position(id, "IE00BK5BQT80".into()).unwrap();
    assert!(v.list_manual_positions(id).unwrap().is_empty());
    assert!(v.list_holdings(id).unwrap().is_empty());
    let closed = v
        .db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM depot_observations WHERE account_id = ?1 AND kind = 'position' AND value_cents = 0",
            [id],
            |r| r.get::<_, i64>(0),
        )
        .unwrap();
    assert_eq!(closed, 1, "the position was closed with 0");
    assert_eq!(balance(&v, id), 0);
}

#[test]
fn a_real_depot_fetch_prices_and_names_the_manual_position() {
    use crate::connectors::{FetchResult, RemoteAccount, RemoteHolding, store_fetch};
    use crate::models::ConnectorKind;
    let v = vault("manual-fetch");
    let manual = v.create_manual_depot("Depot im Ausland".into()).unwrap();
    v.save_manual_position(
        manual,
        None,
        "IE00BK5BQT80".into(),
        "".into(),
        10.0,
        None,
        Some(10_000),
    )
    .unwrap();
    let conn = v
        .add_bank_connection(
            ConnectorKind::TradeRepublic,
            "Demo-Broker".into(),
            "tr".into(),
        )
        .unwrap();
    let eur = RemoteHolding {
        account_ref: "depot".into(),
        holding: Holding {
            isin: "IE00BK5BQT80".into(),
            name: "Vanguard FTSE All-World UCITS ETF".into(),
            quantity: 100.0,
            current_price_cents: 10_700,
            value_cents: 1_070_000,
            currency: "EUR".into(),
            ..Default::default()
        },
        classification: Default::default(),
        direct_crypto: false,
    };
    // the same fund in the US listing: its dollar price must not be used (#569)
    let usd = RemoteHolding {
        account_ref: "depot-us".into(),
        holding: Holding {
            isin: "IE00BK5BQT80".into(),
            name: "Vanguard FTSE All-World UCITS ETF".into(),
            quantity: 50.0,
            current_price_cents: 11_200,
            value_cents: 560_000,
            currency: "USD".into(),
            ..Default::default()
        },
        classification: Default::default(),
        direct_crypto: false,
    };
    store_fetch(
        &v,
        ConnectorKind::TradeRepublic,
        conn,
        FetchResult {
            accounts: vec![
                RemoteAccount {
                    external_ref: "depot".into(),
                    name: "Welt-Depot".into(),
                    owner: String::new(),
                    iban: String::new(),
                    account_number: "D1".into(),
                    currency: "EUR".into(),
                    kind: AccountKind::Brokerage,
                    balance_cents: 1_070_000,
                    balance_date: "2026-11-30".into(),
                },
                RemoteAccount {
                    external_ref: "depot-us".into(),
                    name: "US-Depot".into(),
                    owner: String::new(),
                    iban: String::new(),
                    account_number: "D2".into(),
                    currency: "USD".into(),
                    kind: AccountKind::Brokerage,
                    balance_cents: 560_000,
                    balance_date: "2026-11-30".into(),
                },
            ],
            holdings: vec![eur, usd],
            holdings_fetched: vec!["depot".into(), "depot-us".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let p = position(&v, manual, "IE00BK5BQT80");
    assert_eq!(
        p.price_cents,
        Some(10_700),
        "the euro price of the same ISIN"
    );
    assert_eq!(p.price_source, "Demo-Broker");
    assert_eq!(
        p.name, "Vanguard FTSE All-World UCITS ETF",
        "the depot's name fills the empty field"
    );
    assert_eq!(balance(&v, manual), 107_000);
}

#[test]
fn quantities_and_prices_beyond_cents_range_are_refused() {
    let v = vault("manual-large");
    let id = v.create_manual_depot("Depot".into()).unwrap();
    let e = v
        .save_manual_position(
            id,
            None,
            "IE00BK5BQT80".into(),
            "VWCE".into(),
            1e13,
            None,
            Some(10_000),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("zu groß"), "{e}");
    assert!(
        v.save_manual_position(
            id,
            None,
            "IE00BK5BQT80".into(),
            "VWCE".into(),
            0.0,
            None,
            None
        )
        .unwrap_err()
        .to_string()
        .contains("Stückzahl")
    );
    assert!(
        v.save_manual_position(
            id,
            None,
            "IE00BK5BQT80".into(),
            "VWCE".into(),
            1.0,
            Some(-5),
            None
        )
        .unwrap_err()
        .to_string()
        .contains("Einstandskurs")
    );
}

#[test]
fn vault_merge_brings_manual_positions_and_keeps_deletions() {
    let pa = thread_temp_path("manual-a");
    let pb = thread_temp_path("manual-b");
    let a = Vault::open(pa.to_string_lossy().to_string(), vec![7u8; 32]).unwrap();
    let b = Vault::open(pb.to_string_lossy().to_string(), vec![7u8; 32]).unwrap();
    let acc = a.create_manual_depot("Depot".into()).unwrap();
    a.save_manual_position(
        acc,
        None,
        "IE00BK5BQT80".into(),
        "VWCE".into(),
        10.0,
        None,
        Some(10_000),
    )
    .unwrap();
    a.save_manual_position(
        acc,
        None,
        "LU0290358497".into(),
        "Geldmarkt".into(),
        2.0,
        None,
        Some(1_000),
    )
    .unwrap();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let ids = b.list_manual_depot_ids().unwrap();
    assert_eq!(ids.len(), 1);
    assert_eq!(b.list_manual_positions(ids[0]).unwrap().len(), 2);
    // B deletes one position, A changes the other afterwards: both devices agree
    b.delete_manual_position(ids[0], "LU0290358497".into())
        .unwrap();
    a.save_manual_position(
        acc,
        Some("IE00BK5BQT80".into()),
        "IE00BK5BQT80".into(),
        "VWCE".into(),
        12.0,
        None,
        None,
    )
    .unwrap();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    a.merge_other_vault(pb.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let held = |v: &Vault| {
        let ids = v.list_manual_depot_ids().unwrap();
        v.list_manual_positions(ids[0])
            .unwrap()
            .iter()
            .map(|p| (p.isin.clone(), p.quantity))
            .collect::<Vec<_>>()
    };
    let (from_a, from_b) = (held(&a), held(&b));
    assert_eq!(
        from_a, from_b,
        "both devices end up with the same positions"
    );
    assert_eq!(from_a, vec![("IE00BK5BQT80".into(), 12.0)]);
}

#[test]
fn a_manual_position_is_classified_like_a_depot_position() {
    let v = vault("manual-class");
    let id = v.create_manual_depot("Depot".into()).unwrap();
    v.save_manual_position(
        id,
        None,
        "IE00BK5BQT80".into(),
        "Vanguard FTSE All-World UCITS ETF".into(),
        5.0,
        Some(12_000),
        Some(16_000),
    )
    .unwrap();
    let classified = v.classified_assets(id).unwrap();
    assert_eq!(classified.len(), 1);
    assert_eq!(
        (
            classified[0].classification.asset_class.as_str(),
            classified[0].classification.instrument.as_str()
        ),
        ("equity", "etf")
    );
    assert_eq!(
        classified[0].classification.security_key.as_deref(),
        Some("isin:IE00BK5BQT80")
    );
}
