// synthetic data
use super::*;
use std::sync::Arc;

fn temp_vault() -> (Arc<Vault>, std::path::PathBuf) {
    let p = crate::test_support::thread_temp_path("crypto.db");
    let v = Vault::open(p.to_string_lossy().to_string(), vec![7u8; 32]).unwrap();
    (v, p)
}

/// A fetched price, written directly (no network in tests).
fn price(v: &Vault, symbol: &str, eur: f64) {
    v.db()
        .unwrap()
        .execute(
            "INSERT OR REPLACE INTO crypto_prices(symbol, price_eur, fetched_ms) VALUES (?1, ?2, ?3)",
            params![symbol, eur, now_ms()],
        )
        .unwrap();
}

fn balance(v: &Vault, acc: i64) -> i64 {
    v.list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == acc)
        .unwrap()
        .balance_cents
}

/// The next edit gets a later stamp: waits until the clock has moved past the
/// current millisecond (not a fixed sleep, so a stalled clock cannot tie them).
fn tick() {
    let now = now_ms();
    while now_ms() <= now {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn positions_show_as_depot_holdings_with_balance_and_history() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account(" Wallet ".into()).unwrap();
    assert_eq!(v.list_crypto_account_ids().unwrap(), vec![acc]);
    let a = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == acc)
        .unwrap();
    assert_eq!(
        (a.name.as_str(), a.kind),
        ("Wallet", AccountKind::Brokerage)
    );
    assert!(v.list_holdings(acc).unwrap().is_empty());

    price(&v, "BTC", 80_000.0);
    price(&v, "SHIB", 0.000_012_34);
    v.save_crypto_position(acc, None, "btc".into(), 0.5, Some(30_000.0))
        .unwrap();
    v.save_crypto_position(acc, None, " shib".into(), 10_000_000.0, None)
        .unwrap();

    let p = v.list_crypto_positions(acc).unwrap();
    assert_eq!(p.len(), 2);
    assert_eq!((p[0].symbol.as_str(), p[0].value_cents), ("BTC", 40_000_00));
    // a tiny price keeps its precision: 10 M × 0.00001234 € = 123.40 €
    assert_eq!((p[1].symbol.as_str(), p[1].value_cents), ("SHIB", 123_40));

    let h = v.list_holdings(acc).unwrap();
    assert_eq!(h.len(), 2);
    assert_eq!((h[0].wkn.as_str(), h[0].isin.as_str()), ("BTC", ""));
    assert_eq!(h[0].purchase_price_cents, 30_000_00);
    assert_eq!(h[0].current_price_cents, 80_000_00);
    assert_eq!(balance(&v, acc), 40_123_40);

    let history = v.depot_value_history(vec![acc], 30).unwrap();
    assert_eq!(history.last().unwrap().value_cents, 40_123_40);
}

#[test]
fn a_position_without_price_is_kept_with_value_zero() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account(String::new()).unwrap();
    v.save_crypto_position(acc, None, "ETH".into(), 2.0, None)
        .unwrap();
    let p = &v.list_crypto_positions(acc).unwrap()[0];
    assert_eq!((p.price_eur, p.value_cents), (None, 0));
    assert_eq!(v.list_holdings(acc).unwrap().len(), 1);
    // no total in the history while a price is missing
    assert!(
        v.depot_value_history(vec![acc], 30)
            .unwrap()
            .iter()
            .all(|d| d.covered_depots == 0)
    );

    // a change values it once the price is known
    price(&v, "ETH", 3_000.0);
    v.save_crypto_position(acc, Some("eth".into()), "ETH".into(), 3.0, None)
        .unwrap();
    assert_eq!(balance(&v, acc), 9_000_00);

    v.delete_crypto_position(acc, "ETH".into()).unwrap();
    assert!(v.list_crypto_positions(acc).unwrap().is_empty());
    assert!(v.list_holdings(acc).unwrap().is_empty());
    assert_eq!(balance(&v, acc), 0);
}

#[test]
fn invalid_input_is_rejected() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account("Wallet".into()).unwrap();
    v.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    for (symbol, quantity, purchase) in [
        ("", 1.0, None),               // no ticker
        ("BTC-EUR", 1.0, None),        // not a plain ticker
        ("ETH", 0.0, None),            // no quantity
        ("ETH", f64::NAN, None),       // not a number
        ("ETH", 1.0, Some(-0.01)),     // negative purchase price
        ("btc", 2.0, None),            // already held
        ("ETH", 1e12, Some(50_000.0)), // cost beyond the value limit
    ] {
        assert!(
            v.save_crypto_position(acc, None, symbol.into(), quantity, purchase)
                .is_err(),
            "{symbol}/{quantity}/{purchase:?}"
        );
    }
    assert!(v.create_crypto_account("x".repeat(101)).is_err());
    // only crypto accounts take positions
    let tangible = v.create_tangible_account("Gold".into()).unwrap();
    assert!(
        v.save_crypto_position(tangible, None, "ETH".into(), 1.0, None)
            .is_err()
    );
    assert!(v.list_crypto_positions(tangible).is_err());
    assert!(v.delete_crypto_position(acc, "DOGE".into()).is_err());
    assert!(v.delete_crypto_position(tangible, "BTC".into()).is_err());
    assert!(
        v.save_crypto_position(acc, Some("DOGE".into()), "DOGE".into(), 1.0, None)
            .is_err(),
        "nothing to change"
    );
}

#[test]
fn vault_merge_brings_positions_and_keeps_deletions() {
    let (a, pa) = temp_vault();
    let acc = a.create_crypto_account("Wallet".into()).unwrap();
    price(&a, "BTC", 80_000.0);
    a.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    a.save_crypto_position(acc, None, "ETH".into(), 2.0, None)
        .unwrap();

    let (b, pb) = temp_vault();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let bacc = b.list_crypto_account_ids().unwrap()[0];
    assert_eq!(b.list_crypto_positions(bacc).unwrap().len(), 2);
    assert_eq!(b.list_holdings(bacc).unwrap().len(), 2);
    assert_eq!(balance(&b, bacc), 80_000_00, "the price came along");

    // A deletes ETH, B changes BTC later: both survive a merge each way
    a.delete_crypto_position(acc, "ETH".into()).unwrap();
    tick();
    b.save_crypto_position(bacc, Some("BTC".into()), "BTC".into(), 1.5, None)
        .unwrap();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    a.merge_other_vault(pb.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    for (v, acc) in [(&a, acc), (&b, bacc)] {
        let p = v.list_crypto_positions(acc).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].symbol.as_str(), p[0].quantity), ("BTC", 1.5));
        assert_eq!(balance(v, acc), 120_000_00);
    }
}

/// The latest value the depot history holds for position `symbol`.
fn last_observed(v: &Vault, acc: i64, symbol: &str) -> i64 {
    v.db()
        .unwrap()
        .query_row(
            "SELECT value_cents FROM depot_observations WHERE account_id = ?1 AND kind = 'position'
               AND name = ?2 ORDER BY observed_ms DESC LIMIT 1",
            params![acc, symbol],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn a_removed_position_is_closed_in_the_history_while_another_lacks_a_price() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account("Wallet".into()).unwrap();
    price(&v, "BTC", 80_000.0);
    v.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    v.save_crypto_position(acc, None, "ETH".into(), 2.0, None)
        .unwrap();
    assert_eq!(last_observed(&v, acc, "BTC"), 80_000_00);
    v.delete_crypto_position(acc, "BTC".into()).unwrap();
    assert_eq!(last_observed(&v, acc, "BTC"), 0, "closing zero");
}

#[test]
fn the_same_ticker_added_on_two_devices_is_one_position_after_a_merge() {
    let (a, pa) = temp_vault();
    let acc = a.create_crypto_account("Wallet".into()).unwrap();
    let (b, pb) = temp_vault();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let bacc = b.list_crypto_account_ids().unwrap()[0];
    price(&a, "BTC", 80_000.0);
    price(&b, "BTC", 80_000.0);
    a.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    tick();
    b.save_crypto_position(bacc, None, "BTC".into(), 2.0, None)
        .unwrap();
    for _ in 0..2 {
        a.merge_other_vault(pb.to_string_lossy().to_string(), vec![7u8; 32])
            .unwrap();
        b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
            .unwrap();
    }
    for (v, acc) in [(&a, acc), (&b, bacc)] {
        let p = v.list_crypto_positions(acc).unwrap();
        assert_eq!(p.len(), 1, "one BTC");
        assert_eq!(p[0].quantity, 2.0, "the newer one");
        assert_eq!(balance(v, acc), 160_000_00);
    }
}

#[test]
fn on_equal_stamps_a_deletion_wins_the_merge() {
    let (a, pa) = temp_vault();
    let acc = a.create_crypto_account("Wallet".into()).unwrap();
    a.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    let (b, _pb) = temp_vault();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let bacc = b.list_crypto_account_ids().unwrap()[0];
    let stamp: i64 = a
        .db()
        .unwrap()
        .query_row("SELECT changed_ms FROM crypto_positions", [], |r| r.get(0))
        .unwrap();
    a.db()
        .unwrap()
        .execute(
            "UPDATE crypto_positions SET deleted_ms = ?1, changed_ms = ?1",
            [stamp],
        )
        .unwrap();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    assert!(b.list_crypto_positions(bacc).unwrap().is_empty());
}

/// A deletion merged in from a device whose clock was ahead carries a stamp
/// in the future: a position saved afterwards must still be the one shown.
#[test]
fn a_saved_position_outranks_a_deletion_stamped_in_the_future() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account("Wallet".into()).unwrap();
    let ahead = now_ms() + 3_600_000;
    for symbol in ["BTC", "SOL"] {
        v.save_crypto_position(acc, None, symbol.into(), 1.0, None)
            .unwrap();
        v.delete_crypto_position(acc, symbol.into()).unwrap();
        v.db()
            .unwrap()
            .execute(
                "UPDATE crypto_positions SET changed_ms = ?1 WHERE symbol = ?2",
                params![ahead, symbol],
            )
            .unwrap();
    }

    // insert branch: added again
    v.save_crypto_position(acc, None, "BTC".into(), 2.0, None)
        .unwrap();
    // update branch: another position renamed to the deleted ticker
    v.save_crypto_position(acc, None, "ETH".into(), 3.0, None)
        .unwrap();
    v.save_crypto_position(acc, Some("ETH".into()), "SOL".into(), 3.0, None)
        .unwrap();

    let p = v.list_crypto_positions(acc).unwrap();
    let shown: Vec<_> = p.iter().map(|p| (p.symbol.as_str(), p.quantity)).collect();
    assert_eq!(shown, vec![("BTC", 2.0), ("SOL", 3.0)]);
    assert_eq!(v.list_holdings(acc).unwrap().len(), 2);
}

#[test]
fn a_value_beyond_cents_is_refused() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account("Wallet".into()).unwrap();
    price(&v, "BTC", 60_000.0);
    // above 10 trillion EUR for one position
    assert!(
        v.save_crypto_position(acc, None, "BTC".into(), 2e8, None)
            .is_err()
    );
    v.save_crypto_position(acc, None, "BTC".into(), 1e8, None)
        .unwrap();
    // above any holding even without a price
    assert!(
        v.save_crypto_position(acc, None, "DOGE".into(), 1e13, None)
            .is_err()
    );
    assert_eq!(v.list_crypto_positions(acc).unwrap().len(), 1);
}

#[test]
fn a_merge_without_crypto_changes_records_no_valuation() {
    let (a, pa) = temp_vault();
    let acc = a.create_crypto_account("Wallet".into()).unwrap();
    price(&a, "BTC", 80_000.0);
    a.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    let (b, pb) = temp_vault();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let count = || -> i64 {
        a.db()
            .unwrap()
            .query_row(
                "SELECT count(*) FROM depot_observations WHERE account_id = ?1",
                [acc],
                |r| r.get(0),
            )
            .unwrap()
    };
    a.merge_other_vault(pb.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    // without any history a write of the merge would show, even one with today's values
    for v in [&a, &b] {
        v.db()
            .unwrap()
            .execute_batch("DELETE FROM depot_observations; DELETE FROM depot_values;")
            .unwrap();
    }
    tick();
    a.merge_other_vault(pb.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    assert_eq!(count(), 0);
}

#[test]
fn equal_price_stamps_end_with_the_same_price_on_both_devices() {
    let (a, pa) = temp_vault();
    let (b, pb) = temp_vault();
    for (v, eur) in [(&a, 100.0), (&b, 101.0)] {
        v.db()
            .unwrap()
            .execute(
                "INSERT INTO crypto_prices(symbol, price_eur, fetched_ms) VALUES ('BTC', ?1, 5)",
                [eur],
            )
            .unwrap();
    }
    let stored = |v: &Vault| -> f64 {
        v.db()
            .unwrap()
            .query_row("SELECT price_eur FROM crypto_prices", [], |r| r.get(0))
            .unwrap()
    };
    // the lower incoming price is refused, the higher one taken
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    assert_eq!(stored(&b), 101.0);
    a.merge_other_vault(pb.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    assert_eq!(stored(&a), 101.0);
}

#[test]
fn duplicate_cleanup_ends_the_same_in_every_merge_order() {
    // A adds BTC (x); C copies it; B adds BTC (y); C edits x last
    let (a, pa) = temp_vault();
    let acc = a.create_crypto_account("Wallet".into()).unwrap();
    let (b, pb) = temp_vault();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    a.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    let (c, pc) = temp_vault();
    c.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let (bacc, cacc) = (
        b.list_crypto_account_ids().unwrap()[0],
        c.list_crypto_account_ids().unwrap()[0],
    );
    tick();
    b.save_crypto_position(bacc, None, "BTC".into(), 2.0, None)
        .unwrap();
    tick();
    c.save_crypto_position(cacc, Some("BTC".into()), "BTC".into(), 3.0, None)
        .unwrap();

    let merge = |v: &Vault, from: &std::path::PathBuf| {
        v.merge_other_vault(from.to_string_lossy().to_string(), vec![7u8; 32])
            .unwrap()
    };
    merge(&a, &pb);
    merge(&c, &pb);
    merge(&a, &pc);
    merge(&b, &pa);
    merge(&c, &pa);
    for (v, acc) in [(&a, acc), (&b, bacc), (&c, cacc)] {
        let p = v.list_crypto_positions(acc).unwrap();
        assert_eq!(p.len(), 1, "one live BTC");
        assert_eq!(p[0].quantity, 3.0, "the newest edit");
    }
}

#[test]
fn a_price_beyond_cents_from_another_vault_is_not_taken() {
    let (a, pa) = temp_vault();
    a.db()
        .unwrap()
        .execute(
            "INSERT INTO crypto_prices(symbol, price_eur, fetched_ms) VALUES ('BTC', 1e17, 5), ('ETH', 1e14, 5)",
            [],
        )
        .unwrap();
    let (b, _pb) = temp_vault();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let n: i64 = b
        .db()
        .unwrap()
        .query_row("SELECT count(*) FROM crypto_prices", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0);
    // one stored anyway counts as no price: the position is kept, unvalued
    let acc = a.create_crypto_account("Wallet".into()).unwrap();
    a.save_crypto_position(acc, None, "BTC".into(), 0.001, None)
        .unwrap();
    let p = a.list_crypto_positions(acc).unwrap();
    assert_eq!((p[0].price_eur, p[0].value_cents), (None, 0));
    assert_eq!(a.list_holdings(acc).unwrap()[0].current_price_cents, 0);
}

#[test]
fn a_renamed_twin_survives_in_every_merge_order() {
    // A: x (BTC); B: y (BTC), added separately; C: y renamed to ETH
    let (a, pa) = temp_vault();
    let acc = a.create_crypto_account("Wallet".into()).unwrap();
    let (b, pb) = temp_vault();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let bacc = b.list_crypto_account_ids().unwrap()[0];
    a.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    tick();
    b.save_crypto_position(bacc, None, "BTC".into(), 2.0, None)
        .unwrap();
    let (c, pc) = temp_vault();
    c.merge_other_vault(pb.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let cacc = c.list_crypto_account_ids().unwrap()[0];
    tick();
    c.save_crypto_position(cacc, Some("BTC".into()), "ETH".into(), 2.0, None)
        .unwrap();
    // two copies of A merge B and C in opposite orders
    let (a2, _pa2) = temp_vault();
    a2.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let a2acc = a2.list_crypto_account_ids().unwrap()[0];
    for from in [&pb, &pc] {
        a.merge_other_vault(from.to_string_lossy().to_string(), vec![7u8; 32])
            .unwrap();
    }
    for from in [&pc, &pb] {
        a2.merge_other_vault(from.to_string_lossy().to_string(), vec![7u8; 32])
            .unwrap();
    }
    let held = |v: &Vault, acc| -> Vec<(String, f64)> {
        v.list_crypto_positions(acc)
            .unwrap()
            .into_iter()
            .map(|p| (p.symbol, p.quantity))
            .collect()
    };
    let expected = vec![("BTC".to_string(), 1.0), ("ETH".to_string(), 2.0)];
    assert_eq!(held(&a, acc), expected);
    assert_eq!(held(&a2, a2acc), expected);
}

#[test]
fn editing_a_merged_twin_retires_the_other() {
    let (a, pa) = temp_vault();
    let acc = a.create_crypto_account("Wallet".into()).unwrap();
    let (b, pb) = temp_vault();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let bacc = b.list_crypto_account_ids().unwrap()[0];
    b.save_crypto_position(bacc, None, "BTC".into(), 2.0, None)
        .unwrap();
    tick();
    a.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    a.merge_other_vault(pb.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    // the newest shows; editing it works and leaves one row
    assert_eq!(a.list_crypto_positions(acc).unwrap()[0].quantity, 1.0);
    a.save_crypto_position(acc, Some("BTC".into()), "BTC".into(), 5.0, None)
        .unwrap();
    let live: i64 = a
        .db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM crypto_positions WHERE deleted_ms IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(live, 1);
    a.delete_crypto_position(acc, "BTC".into()).unwrap();
    assert!(a.list_crypto_positions(acc).unwrap().is_empty());
}

#[test]
fn a_partial_balance_is_no_value_in_the_history() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account("Wallet".into()).unwrap();
    v.save_crypto_position(acc, None, "ETH".into(), 1.0, None)
        .unwrap();
    price(&v, "BTC", 80_000.0);
    v.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    assert_eq!(balance(&v, acc), 80_000_00, "shown: the priced part");
    assert!(
        v.depot_value_history(vec![acc], 30)
            .unwrap()
            .iter()
            .all(|d| d.covered_depots == 0),
        "ETH has no price: no depot value"
    );
}

#[test]
fn a_newer_deletion_hides_older_copies_in_both_merge_directions() {
    let (a, pa) = temp_vault();
    let acc = a.create_crypto_account("Wallet".into()).unwrap();
    let (b, pb) = temp_vault();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let bacc = b.list_crypto_account_ids().unwrap()[0];
    // A: x (BTC); B: y (BTC, newer); A sees both and shows y
    a.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    tick();
    b.save_crypto_position(bacc, None, "BTC".into(), 2.0, None)
        .unwrap();
    a.merge_other_vault(pb.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    assert_eq!(a.list_crypto_positions(acc).unwrap()[0].quantity, 2.0);
    // B deletes BTC without ever having seen x
    tick();
    b.delete_crypto_position(bacc, "BTC".into()).unwrap();
    a.merge_other_vault(pb.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    assert!(a.list_crypto_positions(acc).unwrap().is_empty());
    assert!(b.list_crypto_positions(bacc).unwrap().is_empty());
    // the ticker can be added again
    b.save_crypto_position(bacc, None, "BTC".into(), 3.0, None)
        .unwrap();
    assert_eq!(b.list_crypto_positions(bacc).unwrap()[0].quantity, 3.0);
}

#[test]
fn an_unpriced_ticker_ends_the_carried_total() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account("Wallet".into()).unwrap();
    price(&v, "BTC", 80_000.0);
    v.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    // that total was recorded yesterday
    let yesterday = crate::dates::iso(crate::dates::today() - crate::dates::days(1));
    v.db()
        .unwrap()
        .execute("UPDATE depot_values SET value_date = ?1", [&yesterday])
        .unwrap();
    v.save_crypto_position(acc, None, "ETH".into(), 1.0, None)
        .unwrap();
    let h = v.depot_value_history(vec![acc], 30).unwrap();
    let day = |d: &str| h.iter().find(|p| p.date == d).unwrap().covered_depots;
    assert_eq!(day(&yesterday), 1);
    // the last day, not today's date: midnight may pass between the query and the check
    assert_eq!(
        h.last().unwrap().covered_depots,
        0,
        "ETH has no price: today's value is unknown"
    );
}

#[test]
fn a_huge_position_meeting_a_price_leaves_the_account_usable() {
    let (a, pa) = temp_vault();
    let acc = a.create_crypto_account("Wallet".into()).unwrap();
    // no price yet: the quantity passes (within the cap)
    a.save_crypto_position(acc, None, "BTC".into(), 1e12, None)
        .unwrap();
    let (b, _pb) = temp_vault();
    price(&b, "BTC", 1e10);
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let bacc = b.list_crypto_account_ids().unwrap()[0];
    let p = b.list_crypto_positions(bacc).unwrap();
    assert_eq!(
        (p[0].price_eur, p[0].value_cents),
        (None, 0),
        "counts as unpriced"
    );
    assert_eq!(b.list_holdings(bacc).unwrap().len(), 1);
    // and it can still be corrected
    b.save_crypto_position(bacc, Some("BTC".into()), "BTC".into(), 1.0, None)
        .unwrap();
    assert_eq!(balance(&b, bacc), 1_000_000_000_000);
}

#[test]
fn an_edit_against_a_newer_deletion_ends_the_same_on_both_devices() {
    // A holds x and y (BTC, merged); C renames y to ETH; A, not knowing that, deletes BTC
    // later. Two edits of one position conflict: the newer one (the deletion) wins on both.
    let (a, pa) = temp_vault();
    let acc = a.create_crypto_account("Wallet".into()).unwrap();
    let (b, pb) = temp_vault();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let bacc = b.list_crypto_account_ids().unwrap()[0];
    a.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    tick();
    b.save_crypto_position(bacc, None, "BTC".into(), 2.0, None)
        .unwrap();
    a.merge_other_vault(pb.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let (c, pc) = temp_vault();
    c.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let cacc = c.list_crypto_account_ids().unwrap()[0];
    tick();
    c.save_crypto_position(cacc, Some("BTC".into()), "ETH".into(), 2.0, None)
        .unwrap();
    tick();
    a.delete_crypto_position(acc, "BTC".into()).unwrap();
    a.merge_other_vault(pc.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    c.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    for (v, id) in [(&a, acc), (&c, cacc)] {
        let p: Vec<String> = v
            .list_crypto_positions(id)
            .unwrap()
            .into_iter()
            .map(|p| p.symbol)
            .collect();
        assert!(p.is_empty(), "{p:?}");
    }
}

#[test]
fn a_held_position_without_a_value_is_not_closed_and_zero_cost_means_unknown() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account("Wallet".into()).unwrap();
    price(&v, "BTC", 80_000.0);
    price(&v, "ETH", 3_000.0);
    v.save_crypto_position(acc, None, "BTC".into(), 1.0, Some(0.0))
        .unwrap();
    assert_eq!(
        v.list_crypto_positions(acc).unwrap()[0].purchase_price_eur,
        None
    );
    // BTC's price no longer gives a value in cents; then ETH is edited
    v.db()
        .unwrap()
        .execute(
            "UPDATE crypto_prices SET price_eur = 1e14 WHERE symbol = 'BTC'",
            [],
        )
        .unwrap();
    v.save_crypto_position(acc, None, "ETH".into(), 1.0, None)
        .unwrap();
    assert_eq!(
        last_observed(&v, acc, "BTC"),
        80_000_00,
        "no closing 0: still held"
    );
}

#[test]
fn a_partial_balance_is_not_carried_back_in_the_balance_history() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account("Wallet".into()).unwrap();
    v.save_crypto_position(acc, None, "ETH".into(), 1.0, None)
        .unwrap();
    price(&v, "BTC", 80_000.0);
    v.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    assert_eq!(balance(&v, acc), 80_000_00);
    let h = v.balance_history(vec![acc], 30).unwrap();
    assert!(
        h.iter().all(|d| d.balance_cents == 0),
        "no value of earlier days from a partial balance"
    );
}

#[test]
fn an_unpriced_ticker_keeps_the_last_total_in_the_balance_history_without_coverage() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account("Wallet".into()).unwrap();
    price(&v, "BTC", 80_000.0);
    v.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    let yesterday = crate::dates::iso(crate::dates::today() - crate::dates::days(1));
    v.db()
        .unwrap()
        .execute("UPDATE depot_values SET value_date = ?1", [&yesterday])
        .unwrap();
    v.save_crypto_position(acc, None, "ETH".into(), 1.0, None)
        .unwrap();
    // the balance chart does not drop to 0 …
    let b = v.balance_history(vec![acc], 30).unwrap();
    assert_eq!(b.last().unwrap().balance_cents, 80_000_00);
    // … while the depot history does not count today as valued
    let d = v.depot_value_history(vec![acc], 30).unwrap();
    assert_eq!(d.last().unwrap().covered_depots, 0);
}

#[test]
fn cash_words_are_no_tickers_and_an_unchanged_quantity_may_stay() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account("Wallet".into()).unwrap();
    for t in ["CASH", "liquidity", "Liquiditaet"] {
        assert!(
            v.save_crypto_position(acc, None, t.into(), 1.0, None)
                .is_err(),
            "{t}"
        );
    }
    // a newer price makes the position unvaluable: its purchase price can still be edited
    v.save_crypto_position(acc, None, "BTC".into(), 1e9, None)
        .unwrap();
    price(&v, "BTC", 1e7);
    v.save_crypto_position(acc, Some("BTC".into()), "BTC".into(), 1e9, Some(1.0))
        .unwrap();
    assert!(
        v.save_crypto_position(acc, Some("BTC".into()), "BTC".into(), 2e9, None)
            .is_err(),
        "a changed quantity must give a value"
    );
}

#[test]
fn price_refreshes_on_two_days_are_two_prices_of_the_series() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account("Wallet".into()).unwrap();
    v.save_crypto_position(acc, None, "BTC".into(), 0.5, None)
        .unwrap();
    let refresh = |eur, ms| prices::store_prices(&v.db().unwrap(), &[("BTC".into(), eur, ms)]);
    assert_eq!(refresh(80_000.0, 1_000).unwrap(), 1);
    v.db()
        .unwrap()
        .execute(
            "UPDATE depot_observations SET value_date = '2026-01-05'",
            [],
        )
        .unwrap();
    assert_eq!(refresh(90_000.0, 2_000).unwrap(), 1);
    let series: Vec<_> = v
        .security_price_series("name:btc".into())
        .unwrap()
        .into_iter()
        .map(|p| (p.date, p.price_micros, p.currency))
        .collect();
    assert_eq!(
        series,
        [
            ("2026-01-05".into(), 80_000_000_000, "EUR".into()),
            (today_iso(), 90_000_000_000, "EUR".into()),
        ]
    );
}

#[test]
fn a_merged_price_updates_the_balance_but_records_no_observation() {
    let (a, pa) = temp_vault();
    let acc = a.create_crypto_account("Wallet".into()).unwrap();
    price(&a, "BTC", 80_000.0);
    a.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    let (b, pb) = temp_vault();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    a.merge_other_vault(pb.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let count = || -> i64 {
        a.db()
            .unwrap()
            .query_row(
                "SELECT count(*) FROM depot_observations WHERE account_id = ?1",
                [acc],
                |r| r.get(0),
            )
            .unwrap()
    };
    let before = count();
    // B received a newer price (written directly: no observation on B either)
    b.db()
        .unwrap()
        .execute(
            "UPDATE crypto_prices SET price_eur = 90000, fetched_ms = fetched_ms + 1000",
            [],
        )
        .unwrap();
    a.merge_other_vault(pb.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    assert_eq!(balance(&a, acc), 90_000_00);
    assert_eq!(count(), before);
}

#[test]
fn a_merge_removing_the_last_position_records_nothing_of_its_own() {
    let (a, pa) = temp_vault();
    let acc = a.create_crypto_account("Wallet".into()).unwrap();
    price(&a, "BTC", 80_000.0);
    a.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    let (b, _pb) = temp_vault();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    a.delete_crypto_position(acc, "BTC".into()).unwrap();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let bacc = b.list_crypto_account_ids().unwrap()[0];
    assert_eq!(balance(&b, bacc), 0);
    // B holds exactly A's observations (the closing 0 included), none of its own
    let count = |v: &Vault| -> i64 {
        v.db()
            .unwrap()
            .query_row("SELECT count(*) FROM depot_observations", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(count(&b), count(&a));
}

#[test]
fn a_purchase_price_below_a_cent_gives_the_gain() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account("Wallet".into()).unwrap();
    price(&v, "SHIB", 0.000_02);
    v.save_crypto_position(acc, None, "SHIB".into(), 10_000_000.0, Some(0.000_012_34))
        .unwrap();
    let p = &v.list_crypto_positions(acc).unwrap()[0];
    assert_eq!(p.purchase_price_eur, Some(0.000_012_34));
    // 200.00 € now, bought for 123.40 €
    let h = &v.list_holdings(acc).unwrap()[0];
    assert_eq!(h.profit_loss_purchase_cents, Some(76_60));
}

#[test]
fn a_cost_below_half_a_cent_still_gives_the_gain() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account("Wallet".into()).unwrap();
    price(&v, "SHIB", 0.01);
    v.save_crypto_position(acc, None, "SHIB".into(), 1.0, Some(0.000_012_34))
        .unwrap();
    let h = &v.list_holdings(acc).unwrap()[0];
    assert_eq!(h.profit_loss_purchase_cents, Some(1));
}

#[test]
fn archived_crypto_account_cuts_off_after_archive_date() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account("Wallet".into()).unwrap();
    price(&v, "BTC", 80_000.0);
    v.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    let today = crate::dates::today();
    let d = |n: i64| today - crate::dates::days(n);
    let f = |n: i64| crate::dates::iso(d(n));
    v.db()
        .unwrap()
        .execute("UPDATE depot_values SET value_date = ?1", [&f(4)])
        .unwrap();
    // Also add an unpriced ticker so `is_incomplete` is true (tests carry_unknown cutoff too).
    v.save_crypto_position(acc, None, "ETH".into(), 1.0, None)
        .unwrap();
    let arch_ts = jiff::tz::TimeZone::system()
        .to_ambiguous_timestamp(d(2).at(12, 0, 0, 0))
        .compatible()
        .unwrap()
        .as_second();
    v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET archived_unix = ?1, archived_ms = ?2 WHERE id = ?3",
            params![arch_ts, arch_ts * 1000, acc],
        )
        .unwrap();

    // Aggregate balance_history carries the last total before archive_date d(2), then cuts off to 0 on d(2).
    let bal = v.balance_history(vec![], 5).unwrap();
    let vals: Vec<(String, i64)> = bal.into_iter().map(|p| (p.date, p.balance_cents)).collect();
    assert_eq!(
        vals,
        vec![
            (f(4), 80_000_00),
            (f(3), 80_000_00),
            (f(2), 0),
            (f(1), 0),
            (f(0), 0),
        ]
    );

    // M1: Single-account balance_history preserves its history without zeroing out,
    // and single-account depot_value_history stops on archive_date d(2).
    let single_bal = v.balance_history(vec![acc], 5).unwrap();
    assert_eq!(
        single_bal
            .iter()
            .map(|p| p.balance_cents)
            .collect::<Vec<_>>(),
        vec![80_000_00; 5]
    );
    let dep = v.depot_value_history(vec![acc], 10).unwrap();
    assert_eq!(dep.first().unwrap().date, f(4));
    assert_eq!(dep.last().unwrap().date, f(2));
}

/// An unpriced ticker ends the carried total at the last total seen. A total seen on the archive
/// day still vouches for the days before it, although the aggregate chart ends on the day before.
#[test]
fn archiving_keeps_the_days_up_to_the_last_total_of_an_unpriced_holding() {
    let (v, _p) = temp_vault();
    let acc = v.create_crypto_account("Wallet".into()).unwrap();
    price(&v, "BTC", 80_000.0);
    v.save_crypto_position(acc, None, "BTC".into(), 1.0, None)
        .unwrap();
    let today = crate::dates::today();
    let d = |n: i64| today - crate::dates::days(n);
    let f = |n: i64| crate::dates::iso(d(n));
    // totals on "Monday" d(5) and "Thursday" d(2), archived on that Thursday
    v.db()
        .unwrap()
        .execute("UPDATE depot_values SET value_date = ?1", [&f(5)])
        .unwrap();
    v.save_crypto_position(acc, None, "ETH".into(), 1.0, None)
        .unwrap();
    let arch_ts = jiff::tz::TimeZone::system()
        .to_ambiguous_timestamp(d(2).at(12, 0, 0, 0))
        .compatible()
        .unwrap()
        .as_second();
    {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO depot_values(account_id, value_date, source, quality, value_cents)
             VALUES (?1, ?2, 'fetch', 'observed', 90_000_00)",
            params![acc, f(2)],
        )
        .unwrap();
        db.execute(
            "UPDATE accounts SET archived_unix = ?1, archived_ms = ?2 WHERE id = ?3",
            params![arch_ts, arch_ts * 1000, acc],
        )
        .unwrap();
    }

    let shape: Vec<(String, i64, u32, u32)> = v
        .depot_value_history(vec![], 10)
        .unwrap()
        .into_iter()
        .map(|p| (p.date, p.value_cents, p.covered_depots, p.total_depots))
        .collect();
    assert_eq!(
        shape,
        vec![
            (f(5), 80_000_00, 1, 1),
            (f(4), 80_000_00, 1, 1),
            (f(3), 80_000_00, 1, 1),
        ],
        "Tuesday and Wednesday stay covered, the archive day itself is left out"
    );
}

/// One depot loses its value on the day another gets its first: both days read "1 of 2", but
/// other depots stand behind the sums. The point says so, a chart must not draw that as growth.
#[test]
fn a_sum_handed_from_one_depot_to_another_says_that_its_coverage_changed() {
    let (v, _p) = temp_vault();
    let wallet = v.create_crypto_account("Wallet".into()).unwrap();
    price(&v, "BTC", 500.0);
    v.save_crypto_position(wallet, None, "BTC".into(), 1.0, None)
        .unwrap();
    let today = crate::dates::today();
    let f = |n: i64| crate::dates::iso(today - crate::dates::days(n));
    // the wallet's last total is from "Monday" d(2); an unpriced ticker ends it there
    v.db()
        .unwrap()
        .execute("UPDATE depot_values SET value_date = ?1", [&f(2)])
        .unwrap();
    v.save_crypto_position(wallet, None, "ETH".into(), 1.0, None)
        .unwrap();
    // a securities depot with its first value on "Tuesday" d(1)
    {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO accounts(group_id, name, kind, balance_cents, balance_date, currency)
             VALUES ((SELECT MIN(id) FROM account_groups), 'Depot', 'brokerage', 60_000, ?1, 'EUR')",
            [&f(1)],
        )
        .unwrap();
        db.execute(
            "INSERT INTO depot_values(account_id, value_date, source, quality, value_cents)
             VALUES (last_insert_rowid(), ?1, 'fetch', 'observed', 60_000)",
            [&f(1)],
        )
        .unwrap();
    }

    let shape: Vec<(String, i64, u32, u32, bool)> = v
        .depot_value_history(vec![], 10)
        .unwrap()
        .into_iter()
        .map(|p| {
            (
                p.date,
                p.value_cents,
                p.covered_depots,
                p.total_depots,
                p.coverage_changed,
            )
        })
        .collect();
    assert_eq!(
        shape,
        vec![
            (f(2), 50_000, 1, 2, false),
            (f(1), 60_000, 1, 2, true),
            (f(0), 60_000, 1, 2, false),
        ]
    );
}
