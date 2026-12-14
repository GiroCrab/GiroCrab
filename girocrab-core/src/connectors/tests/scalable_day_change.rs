//! Scalable positions carry the day change from the quote's `ONE_DAY` performance (#2927).
//! Its own file, so the fix-proof can run it against the code before the fix.

use serde_json::{Value, json};

use crate::connectors::scalable::map_holdings;
use crate::models::Holding;

/// One inventory item as `BrokerHoldings` sends it, with the quote's performances.
fn item(quantity: Value, valuation: &str, quote: Value) -> Value {
    json!({
        "isin": "DE0000000001", "name": "Synthetic Fund", "type": "ETF",
        "inventory": {"position": {"filled": quantity, "pending": 0, "blocked": 0, "fifoPrice": "80.00"}},
        "portfolioIsinPerformance": {"valuation": valuation, "currency": "EUR"},
        "quoteTick": quote,
    })
}

fn quote(mid: Value, currency: &str, one_day: Value) -> Value {
    json!({
        "midPrice": mid, "currency": currency, "isOutdated": false,
        "performanceDate": {"date": "2026-12-11"},
        "performancesByTimeframe": [
            {"timeframe": "ONE_WEEK", "performance": 0.5, "simpleAbsoluteReturn": 30},
            one_day,
        ],
    })
}

fn one(item: Value) -> Holding {
    let h = map_holdings(&json!({"items": [item]}));
    assert_eq!(h.len(), 1);
    h.into_iter().next().unwrap()
}

#[test]
fn scalable_positions_report_the_day_change_from_the_quote() {
    // up: 98.00 yesterday, 100.00 now
    let up = one(item(
        json!(10),
        "1000.00",
        quote(
            json!("100.00"),
            "EUR",
            json!({"timeframe": "ONE_DAY", "performance": 0.020408, "simpleAbsoluteReturn": "2.00"}),
        ),
    ));
    assert_eq!(up.prev_day_price_cents, Some(98_00));
    assert_eq!(up.prev_day_value_cents, Some(980_00));
    assert_eq!(up.profit_loss_prev_day_cents, Some(20_00));
    assert!((up.profit_loss_prev_day_rel.unwrap() - 2.0408).abs() < 0.001);

    // down: 100.00 yesterday, 98.00 now
    let down = one(item(
        json!(10),
        "980.00",
        quote(
            json!(98),
            "EUR",
            json!({"timeframe": "ONE_DAY", "performance": "-0.02", "simpleAbsoluteReturn": -2}),
        ),
    ));
    assert_eq!(down.prev_day_value_cents, Some(1000_00));
    assert_eq!(down.profit_loss_prev_day_cents, Some(-20_00));
    assert!((down.profit_loss_prev_day_rel.unwrap() + 2.0).abs() < 1e-9);

    // unchanged price: a day change of zero, not a missing one
    let flat = one(item(
        json!(10),
        "1000.00",
        quote(
            json!(100),
            "",
            json!({"timeframe": "ONE_DAY", "performance": 0, "simpleAbsoluteReturn": 0}),
        ),
    ));
    assert_eq!(flat.prev_day_value_cents, Some(1000_00));
    assert_eq!(flat.profit_loss_prev_day_cents, Some(0));

    // the previous value follows the bank's valuation, also when it is not quantity × price
    let fractional = one(item(
        json!("12.5"),
        "1234.56",
        quote(
            json!("98.76"),
            "EUR",
            json!({"timeframe": "ONE_DAY", "performance": 0.018144, "simpleAbsoluteReturn": 1.76}),
        ),
    ));
    assert_eq!(fractional.prev_day_price_cents, Some(97_00));
    assert_eq!(fractional.prev_day_value_cents, Some(1212_56));
    assert_eq!(fractional.profit_loss_prev_day_cents, Some(22_00));

    // figures as text are read like the price and the valuation, grouping included
    let text = one(item(
        json!(10),
        "12.340,00",
        quote(
            json!("1.234,00"),
            "EUR",
            json!({"timeframe": "ONE_DAY", "performance": "0,0283333", "simpleAbsoluteReturn": "34,00"}),
        ),
    ));
    assert_eq!(text.current_price_cents, 1234_00);
    assert_eq!(text.prev_day_price_cents, Some(1200_00));
    assert_eq!(text.prev_day_value_cents, Some(12000_00));
    assert_eq!(text.profit_loss_prev_day_cents, Some(340_00));
}

#[test]
fn scalable_day_change_stays_empty_without_reliable_figures() {
    let day = |performance: Value, abs: Value| json!({"timeframe": "ONE_DAY", "performance": performance, "simpleAbsoluteReturn": abs});
    let cases = [
        // the plain query (fallback) has no performances at all
        (
            "no performances",
            item(
                json!(10),
                "1000.00",
                json!({"midPrice": 100, "currency": "EUR"}),
            ),
        ),
        (
            "no ONE_DAY",
            item(
                json!(10),
                "1000.00",
                quote(
                    json!(100),
                    "EUR",
                    json!({"timeframe": "ONE_MONTH", "performance": 0.1, "simpleAbsoluteReturn": 9}),
                ),
            ),
        ),
        (
            "null figures",
            item(
                json!(10),
                "1000.00",
                quote(json!(100), "EUR", day(Value::Null, Value::Null)),
            ),
        ),
        (
            "quote in another currency",
            item(
                json!(10),
                "1000.00",
                quote(json!(100), "USD", day(json!(0.020408), json!(2))),
            ),
        ),
        (
            "no quote price",
            item(
                json!(10),
                "1000.00",
                quote(Value::Null, "EUR", day(json!(0.020408), json!(2))),
            ),
        ),
        (
            "performance in percent",
            item(
                json!(10),
                "1000.00",
                quote(json!(100), "EUR", day(json!(2.0408), json!(2))),
            ),
        ),
        (
            "absolute return per position, not per piece",
            item(
                json!(10),
                "1000.00",
                quote(json!(100), "EUR", day(json!(0.020408), json!(20))),
            ),
        ),
        (
            "no previous price",
            item(
                json!(10),
                "1000.00",
                quote(json!(100), "EUR", day(json!(1.0), json!(100))),
            ),
        ),
    ];
    for (case, it) in cases {
        let h = one(it);
        assert_eq!(h.prev_day_price_cents, None, "{case}");
        assert_eq!(h.prev_day_value_cents, None, "{case}");
        assert_eq!(h.profit_loss_prev_day_cents, None, "{case}");
        assert_eq!(h.profit_loss_prev_day_rel, None, "{case}");
        // the position itself is still there
        assert_eq!(h.value_cents, 1000_00, "{case}");
    }
}
