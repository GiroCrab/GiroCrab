use super::*;
use crate::models::{SecurityDirection, SecurityTransaction};

fn pay(date: &str, isin: &str, currency: &str, gross: i64, taxes: i64) -> Payment {
    Payment {
        date: date.into(),
        isin: isin.into(),
        name: format!("Name {isin}"),
        currency: currency.into(),
        gross_cents: gross,
        taxes_cents: taxes,
        ..Default::default()
    }
}

#[test]
fn rhythm_from_gaps() {
    use DistributionRhythm::*;
    let r = |d: &[&str]| rhythm(d);
    assert_eq!(r(&["2026-03-15"]), Unknown);
    assert_eq!(r(&[]), Unknown);
    assert_eq!(
        r(&["2026-01-02", "2026-02-02", "2026-03-03", "2026-04-01"]),
        Monthly
    );
    assert_eq!(
        r(&["2025-03-27", "2025-06-26", "2025-09-25", "2025-12-23"]),
        Quarterly
    );
    assert_eq!(r(&["2025-01-20", "2025-07-18"]), SemiAnnual);
    assert_eq!(r(&["2024-05-10", "2025-05-09", "2026-05-12"]), Annual);
    assert_eq!(r(&["2025-01-10", "2025-03-01", "2025-11-30"]), Irregular);
}

#[test]
fn close_payments_and_one_special_payment_keep_the_rhythm() {
    // the same payment from two depots, and one special dividend between annual ones
    let dates = [
        "2023-05-10",
        "2024-05-08",
        "2024-05-09",
        "2024-06-01",
        "2025-05-07",
        "2026-05-06",
    ];
    assert_eq!(rhythm(&dates), DistributionRhythm::Annual);
}

#[test]
fn sums_by_month_and_security_with_net_after_taxes() {
    let mut fee = pay("2026-03-20", "B", "EUR", 50_00, 0);
    fee.fees_cents = 1_00;
    let payments = [
        pay("2026-03-05", "A", "EUR", 100_00, 26_38),
        fee,
        pay("2026-04-02", "A", "EUR", 100_00, 26_38),
    ];
    let out = summarize(&payments, "", "");
    assert_eq!(out.len(), 1);
    let eur = &out[0];
    assert_eq!(
        eur.amounts,
        DistributionAmounts {
            gross_cents: 250_00,
            taxes_cents: 52_76,
            fees_cents: 1_00,
            net_cents: 196_24,
            count: 3,
        }
    );
    let months: Vec<(&str, i64)> = eur
        .months
        .iter()
        .map(|m| (m.month.as_str(), m.amounts.net_cents))
        .collect();
    assert_eq!(months, [("2026-03", 122_62), ("2026-04", 73_62)]);
    let cells: Vec<(&str, &str, i64)> = eur
        .cells
        .iter()
        .map(|c| {
            (
                c.month.as_str(),
                c.security_key.as_str(),
                c.amounts.net_cents,
            )
        })
        .collect();
    assert_eq!(
        cells,
        [
            ("2026-03", "A", 73_62),
            ("2026-03", "B", 49_00),
            ("2026-04", "A", 73_62)
        ]
    );
    // largest net first; last payment and name from the newest row
    let a = &eur.securities[0];
    assert_eq!((a.key.as_str(), a.amounts.net_cents), ("A", 147_24));
    assert_eq!(
        (a.last_date.as_str(), a.last_net_cents),
        ("2026-04-02", 73_62)
    );
    assert_eq!(eur.securities[1].key, "B");
}

#[test]
fn currencies_stay_apart_with_euro_first() {
    let payments = [
        pay("2026-01-10", "US1", "USD", 4_98, 0),
        pay("2026-01-11", "DE1", "EUR", 70_50, 18_59),
        pay("2026-01-12", "CH1", "CHF", 12_00, 4_20),
    ];
    let out = summarize(&payments, "", "");
    let currencies: Vec<(&str, i64)> = out
        .iter()
        .map(|c| (c.currency.as_str(), c.amounts.gross_cents))
        .collect();
    assert_eq!(currencies, [("EUR", 70_50), ("CHF", 12_00), ("USD", 4_98)]);
}

#[test]
fn the_period_limits_sums_but_not_rhythm_or_last_payment() {
    let payments = [
        pay("2025-03-26", "Q", "EUR", 30_00, 0),
        pay("2025-06-25", "Q", "EUR", 31_00, 0),
        pay("2025-09-24", "Q", "EUR", 32_00, 0),
        pay("2025-12-22", "Q", "EUR", 33_00, 0),
        pay("2026-03-25", "Q", "EUR", 34_00, 0),
    ];
    let out = summarize(&payments, "2025-06-01", "2025-12-31");
    let q = &out[0].securities[0];
    assert_eq!(q.amounts.gross_cents, 96_00);
    assert_eq!(q.rhythm, DistributionRhythm::Quarterly);
    assert_eq!(q.last_date, "2026-03-25");
    // a period without payments has no group at all
    assert!(summarize(&payments, "2024-01-01", "2024-12-31").is_empty());
}

#[test]
fn vault_reads_only_live_dividends_of_the_chosen_depots() {
    let dir = crate::test_support::TempDir::new("girocrab-distributions");
    let v = Vault::open(
        dir.join("d.db").to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap();
    let (depot, other) = {
        let db = v.db().unwrap();
        db.execute("INSERT INTO account_groups(name) VALUES ('G')", [])
            .unwrap();
        let g = db.last_insert_rowid();
        let mut ids = vec![];
        for r in ["d1", "d2"] {
            db.execute(
                "INSERT INTO accounts(group_id, external_ref, name, kind) VALUES (?1, ?2, ?2, 'depot')",
                rusqlite::params![g, r],
            )
            .unwrap();
            ids.push(db.last_insert_rowid());
        }
        let row = |id: &str, direction, value| SecurityTransaction {
            external_id: id.into(),
            booking_date: "2026-05-06".into(),
            isin: "DE0008404005".into(),
            name: "Allianz SE".into(),
            direction,
            currency: "EUR".into(),
            value_cents: value,
            taxes_cents: 29_12,
            ..Default::default()
        };
        let up = |acc, t| crate::security_transactions::upsert(&db, acc, &t).unwrap();
        up(ids[0], row("div", SecurityDirection::Dividend, 110_40));
        up(ids[0], row("buy", SecurityDirection::Buy, 2_000_00));
        up(ids[0], row("gone", SecurityDirection::Dividend, 1_00));
        up(ids[1], row("div2", SecurityDirection::Dividend, 55_20));
        db.execute(
            "UPDATE security_transactions SET deleted_ms = 1 WHERE external_id = 'gone'",
            [],
        )
        .unwrap();
        (ids[0], ids[1])
    };
    let gross = |ids: Vec<i64>| {
        v.distribution_summary(ids, String::new(), String::new())
            .unwrap()
            .iter()
            .map(|c| c.amounts.gross_cents)
            .sum::<i64>()
    };
    assert_eq!(gross(vec![depot]), 110_40);
    assert_eq!(gross(vec![other]), 55_20);
    assert_eq!(gross(vec![]), 165_60);
    let one = v
        .distribution_summary(vec![depot], String::new(), String::new())
        .unwrap();
    assert_eq!(one[0].amounts.net_cents, 81_28);
}

#[test]
fn a_bound_that_is_no_date_is_rejected_and_an_open_one_is_not() {
    let dir = crate::test_support::TempDir::new("girocrab-distributions-bounds");
    let v = Vault::open(
        dir.join("d.db").to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap();
    for (from, to) in [
        ("2026-02-30", ""),
        ("", "2026-13-01"),
        ("gestern", ""),
        ("2026-2-3", ""),
    ] {
        let err = v
            .distribution_summary(vec![], from.into(), to.into())
            .unwrap_err();
        assert!(matches!(err, CoreError::InvalidInput { .. }), "{from} {to}");
    }
    assert!(
        v.distribution_summary(vec![], String::new(), String::new())
            .unwrap()
            .is_empty()
    );
    assert!(
        v.distribution_summary(vec![], "2026-02-28".into(), "2026-12-31".into())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_demo_shows_rhythms_and_a_second_currency() {
    let dir = crate::test_support::TempDir::new("girocrab-distributions-demo");
    let v = Vault::open(
        dir.join("d.db").to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap();
    v.seed_demo_data().unwrap();
    let out = v
        .distribution_summary(vec![], String::new(), String::new())
        .unwrap();
    let currencies: Vec<&str> = out.iter().map(|c| c.currency.as_str()).collect();
    assert_eq!(currencies, ["EUR", "USD"]);
    let rhythm_of = |c: &DistributionCurrency, key: &str| {
        c.securities.iter().find(|s| s.key == key).unwrap().rhythm
    };
    assert_eq!(
        rhythm_of(&out[0], "IE00B3RBWM25"),
        DistributionRhythm::Quarterly
    );
    assert_eq!(
        rhythm_of(&out[0], "DE0008404005"),
        DistributionRhythm::Annual
    );
    assert_eq!(
        rhythm_of(&out[1], "US5949181045"),
        DistributionRhythm::Quarterly
    );
    // two years and more of months, taxes withheld
    assert!(out[0].months.len() >= 15);
    assert!(out[0].amounts.taxes_cents > 0);
}
