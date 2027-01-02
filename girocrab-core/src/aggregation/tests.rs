use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use rusqlite::params;

use super::*;
use crate::grouping::BookingGroupBy;
use crate::models::{AccountKind, BookingScope, CategoryRole, TransactionSplitInput};
use crate::test_support::{TempDir, insert_account, open};

/// Money and bookings of income, expenses and invested.
type Figures = [(i64, u32); 3];

/// The bookings behind `expenses` and `invested`: the expense side of the list in this scope.
const OUTFLOWS: [(usize, BookingScope); 2] =
    [(1, BookingScope::Everyday), (2, BookingScope::Investments)];

/// An `Aggregation` by category, to compare.
#[derive(Debug, Default, PartialEq)]
struct Shown {
    total: Figures,
    /// Money and bookings of `FlowSide::Expenses`.
    outflows: (i64, u32),
    groups: BTreeMap<Option<i64>, Figures>,
    neutral: u32,
    /// Bookings of every currency left out.
    other_currency: BTreeMap<String, u32>,
}

struct World {
    v: Arc<Vault>,
    _dir: TempDir,
    giro: i64,
    dollar: i64,
    food: i64,
    fun: i64,
    pay: i64,
    funds: i64,
    loan: i64,
    own: i64,
}

fn world(name: &str) -> World {
    let (dir, v) = open(name);
    let category = |name: &str, role| {
        let id = v
            .create_category(name.into(), None, "tag".into(), "#808080".into())
            .unwrap();
        v.set_category_role(id, Some(role)).unwrap();
        id
    };
    World {
        giro: insert_account(&v, "Giro", AccountKind::Checking, "EUR", 0, "", None),
        dollar: insert_account(&v, "Dollar", AccountKind::Cash, "USD", 0, "", None),
        food: category("Essen", CategoryRole::Consumption),
        fun: category("Freizeit", CategoryRole::Consumption),
        pay: category("Lohn", CategoryRole::Salary),
        funds: category("Anlegen", CategoryRole::Investment),
        loan: category("Kredit", CategoryRole::Loan),
        own: category("Umbuchung", CategoryRole::Neutral),
        v,
        _dir: dir,
    }
}

impl World {
    /// A booking in euros.
    fn book(&self, date: &str, cents: i64, category: i64) -> i64 {
        self.book_on(self.giro, "EUR", date, cents, Some(category), "")
    }

    fn book_on(
        &self,
        account: i64,
        currency: &str,
        date: &str,
        cents: i64,
        category: Option<i64>,
        purpose: &str,
    ) -> i64 {
        let db = self.v.db().unwrap();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, currency, counterparty, category_id, purpose) \
             VALUES (?1, ?2, ?3, ?4, ?5, 'Beispiel', ?6, ?7)",
            params![account, uuid::Uuid::new_v4().to_string(), date, cents, currency, category, purpose],
        )
        .unwrap();
        db.last_insert_rowid()
    }

    /// Splits a new booking into `(category, cents)`.
    fn split(&self, date: &str, parts: &[(i64, i64)]) -> i64 {
        let id = self.book(date, parts.iter().map(|p| p.1).sum(), self.food);
        let parts = parts.iter().map(|&(category, amount_cents)| {
            let category_id = Some(category);
            TransactionSplitInput {
                uuid: None,
                category_id,
                amount_cents,
                note: String::new(),
            }
        });
        self.v.set_transaction_splits(id, parts.collect()).unwrap();
        id
    }

    fn sums(&self, filter: &BookingFilter, spans: &[(&str, &str)]) -> Vec<Shown> {
        let spans: Vec<_> = spans
            .iter()
            .map(|&(from, to)| DateSpan { from, to })
            .collect();
        let figures = |s: &Sums| {
            [&s.income, &s.expenses, &s.invested].map(|m| (m.sum_cents(), m.booking_count()))
        };
        let db = self.v.db().unwrap();
        let out = self
            .v
            .aggregate_bookings(&db, filter, &spans, |e| e.category_id)
            .unwrap();
        out.spans
            .iter()
            .map(|a| {
                let outflows = a.total.side(FlowSide::Expenses);
                Shown {
                    total: figures(&a.total),
                    outflows: (outflows.sum_cents, outflows.booking_count),
                    groups: a.groups.iter().map(|(k, s)| (*k, figures(s))).collect(),
                    neutral: a.neutral_count(),
                    other_currency: a
                        .other_currencies
                        .iter()
                        .map(|(currency, bookings)| (currency.clone(), bookings.count))
                        .collect(),
                }
            })
            .collect()
    }

    /// The only period of `sums`, without bounds.
    fn all(&self, filter: &BookingFilter) -> Shown {
        self.sums(filter, &[("", "")]).remove(0)
    }

    /// Every period is what the filter with its dates gives: here, in `group_bookings` and in
    /// the sums of the booking list. Returns the periods.
    fn check(&self, filter: &BookingFilter, spans: &[(&str, &str)]) -> Vec<Shown> {
        let got = self.sums(filter, spans);
        assert_eq!(got.len(), spans.len());
        for (sums, &(from, to)) in got.iter().zip(spans) {
            let dated = BookingFilter {
                date_from: Some(from.into()),
                date_to: Some(to.into()),
                ..filter.clone()
            };
            let what = format!("{from}..{to} {filter:?}");
            assert_eq!(*sums, self.all(&dated), "{what}");

            let apart = (sums.neutral, sums.other_currency.values().sum());
            for (side, cents) in [
                (FlowSide::Income, sums.total[0].0),
                (FlowSide::Expenses, sums.outflows.0),
            ] {
                let by = BookingGroupBy::Category;
                let g = self.v.group_bookings(dated.clone(), by, side).unwrap();
                assert_eq!(g.total_cents, cents, "{side:?} {what}");
                assert_eq!((g.neutral_count, g.other_currency_count), apart, "{what}");
                assert_eq!(self.listed(&dated, side).0, cents, "{side:?} {what}");
            }
            for (at, scope) in OUTFLOWS {
                let only = BookingFilter {
                    scope,
                    ..dated.clone()
                };
                let listed = self.listed(&only, FlowSide::Expenses);
                assert_eq!(listed.0, sums.total[at].0, "{scope:?} {what}");
            }
        }
        got
    }

    /// Money and bookings of one side, as the booking list has them.
    fn listed(&self, filter: &BookingFilter, side: FlowSide) -> (i64, u32) {
        let filter = BookingFilter {
            side: Some(side),
            ..filter.clone()
        };
        let page = self.v.list_transactions(filter).unwrap();
        let cents = match side {
            FlowSide::Income => page.income_cents,
            FlowSide::Expenses => -page.expense_cents,
        };
        (cents, page.total_count)
    }
}

/// The first example of the request: what is invested stands apart, and `group_bookings` still
/// has it among the expenses.
#[test]
fn income_expenses_and_invested_stand_apart() {
    let w = world("agg-example");
    w.book("2026-01-02", 1_000_00, w.pay);
    let bought = w.book("2026-01-03", -80_00, w.food);
    let back = w.book("2026-01-04", 20_00, w.food);
    w.book("2026-01-05", -100_00, w.funds);
    w.book("2026-01-06", -200_00, w.own);
    w.book("2026-01-06", 200_00, w.own);
    w.book("2026-01-07", 300_00, w.funds);
    w.v.link_refund(back, String::new(), bought, String::new())
        .unwrap();
    let both = BookingFilter {
        account_ids: vec![w.giro, w.dollar],
        ..Default::default()
    };
    let mut want = Shown {
        total: [(1_000_00, 1), (60_00, 2), (100_00, 1)],
        outflows: (160_00, 3),
        groups: [
            (Some(w.pay), [(1_000_00, 1), (0, 0), (0, 0)]),
            (Some(w.food), [(0, 0), (60_00, 2), (0, 0)]),
            (Some(w.funds), [(0, 0), (0, 0), (100_00, 1)]),
        ]
        .into(),
        neutral: 3,
        other_currency: BTreeMap::new(),
    };
    for dollars in [false, true] {
        if dollars {
            w.book_on(w.dollar, "USD", "2026-01-08", -40_00, Some(w.food), "");
            want.other_currency = [("USD".to_string(), 1)].into();
        }
        for net_refunds in [false, true] {
            w.v.set_net_refunds_in_stats(net_refunds).unwrap();
            for filter in [&both, &BookingFilter::default()] {
                assert_eq!(w.check(filter, &[("", "")])[0], want);
            }
        }
    }
}

#[test]
fn overlapping_periods_count_a_booking_in_each() {
    let w = world("agg-overlap");
    w.book("2025-12-24", -1_00, w.food);
    w.book("2026-01-24", -12_00, w.food);
    w.book("2026-01-25", -25_00, w.food);
    w.book("2026-02-25", -2_00, w.food);
    let spans = [
        ("2025-12-25", "2026-01-24"),
        ("2026-01-25", "2026-02-24"),
        ("2026-01-24", "2026-01-25"),
        ("2026-01-24", "2026-01-24"),
    ];
    let got = w.check(&BookingFilter::default(), &spans);
    let expenses: Vec<_> = got.iter().map(|s| s.total[1]).collect();
    assert_eq!(expenses, [(12_00, 1), (25_00, 1), (37_00, 2), (12_00, 1)]);
}

/// A day is `booking_date` as the list compares it, whatever else the booking is stamped with.
#[test]
fn a_period_has_the_days_of_the_booking_list() {
    let w = world("agg-days");
    for (date, cents) in [
        ("2025-12-31", -1),
        ("2026-01-01", -10),
        ("2026-01-31", -100),
        ("2026-02-01", -1_000),
        ("2026-02-28", -10_000),
        ("2026-03-01", -100_000),
    ] {
        let id = w.book(date, cents, w.food);
        // the bank's day and the value date lie elsewhere
        let db = w.v.db().unwrap();
        db.execute(
            "UPDATE transactions SET date_ms = 1767225600000, value_date = '2026-02-10' WHERE id = ?1",
            [id],
        )
        .unwrap();
    }
    let spans = [
        ("2025-01-01", "2025-12-31"),
        ("2026-01-01", "2026-12-31"),
        ("2026-01-01", "2026-01-31"),
        ("2026-02-01", "2026-02-28"),
        // open on one side, as in the filter
        ("", "2026-01-01"),
        ("2026-02-28", ""),
    ];
    let got = w.check(&BookingFilter::default(), &spans);
    let expenses: Vec<_> = got.iter().map(|s| s.total[1].0).collect();
    assert_eq!(expenses, [1, 111_110, 110, 11_000, 11, 110_000]);
    // the dates of the filter apply on top
    let filter = BookingFilter {
        date_from: Some("2026-01-31".into()),
        date_to: Some("2026-02-28".into()),
        ..Default::default()
    };
    let got = w.sums(&filter, &[("2026-01-01", "2026-02-01"), ("", "")]);
    assert_eq!([got[0].total[1].0, got[1].total[1].0], [1_100, 11_100]);
}

#[test]
fn a_period_without_bookings_is_empty() {
    let w = world("agg-empty");
    w.book("2026-01-10", -5_00, w.food);
    w.book("2026-01-11", 9_00, w.pay);
    let all = BookingFilter::default();
    assert!(w.sums(&all, &[]).is_empty());
    let spans = [
        ("2026-02-01", "2026-02-28"),
        ("2026-01-31", "2026-01-01"), // reversed
        ("2026-01-11", "2026-01-10"),
        ("2026-01-01", "2026-01-31"),
    ];
    let got = w.check(&all, &spans);
    for empty in &got[..3] {
        assert_eq!(*empty, Shown::default());
    }
    // one period around everything is the same as none
    assert_eq!(got[3], w.all(&all));
    assert_eq!(got[3].total, [(9_00, 1), (5_00, 1), (0, 0)]);
}

#[test]
fn a_split_booking_counts_once_per_period_group_and_measure() {
    let w = world("agg-split");
    w.book("2026-01-05", -5_00, w.fun);
    w.book("2026-01-06", -5_00, w.fun);
    // twice in one group, once in another, and in every measure
    w.split(
        "2026-01-07",
        &[
            (w.food, -10_00),
            (w.fun, -4_00),
            (w.food, -6_00),
            (w.funds, -30_00),
            (w.pay, 90_00),
            (w.own, -7_00),
        ],
    );
    w.split("2026-01-08", &[(w.own, -3_00), (w.own, -4_00)]);
    // the 7th is in both
    let spans = [("2026-01-01", "2026-01-07"), ("2026-01-07", "2026-01-31")];
    let got = w.check(&BookingFilter::default(), &spans);
    let [first, second] = &got[..] else {
        panic!("{got:?}")
    };
    assert_eq!(first.total, [(90_00, 1), (30_00, 3), (30_00, 1)]);
    assert_eq!(
        first.outflows,
        (60_00, 3),
        "expenses and invested share one"
    );
    let filter = BookingFilter {
        date_to: Some("2026-01-07".into()),
        ..Default::default()
    };
    let (by, side) = (BookingGroupBy::Account, FlowSide::Expenses);
    let giro = w.v.group_bookings(filter, by, side).unwrap().groups;
    assert_eq!((giro[0].sum_cents, giro[0].booking_count), first.outflows);
    assert_eq!(first.groups[&Some(w.food)][1], (16_00, 1));
    assert_eq!(first.groups[&Some(w.fun)][1], (14_00, 3));
    assert!(!first.groups.contains_key(&Some(w.own)));
    assert_eq!((first.neutral, second.neutral), (0, 1));
    assert_eq!(second.total, [(90_00, 1), (20_00, 1), (30_00, 1)]);
    assert_eq!(second.outflows, (50_00, 1));
}

/// Instalments are expenses, the payout is neutral; a card's bill is neutral on both accounts,
/// its purchases count.
#[test]
fn loans_and_card_bills() {
    let w = world("agg-loan");
    let card = insert_account(&w.v, "Karte", AccountKind::CreditCard, "EUR", 0, "", None);
    let loan = insert_account(&w.v, "Darlehen", AccountKind::Loan, "EUR", 0, "", None);
    w.v.set_account_iban(loan, "DE02120300000000202051".into())
        .unwrap();
    w.book("2026-01-02", 9_000_00, w.loan);
    let rate = "Rate DE02120300000000202051";
    w.book_on(w.giro, "EUR", "2026-01-30", -300_00, Some(w.loan), rate);
    w.book_on(w.giro, "EUR", "2026-02-27", -310_00, Some(w.loan), rate);
    w.book_on(card, "EUR", "2026-01-20", -45_00, Some(w.food), "");
    let bill = "Kreditkartenabrechnung";
    w.book_on(card, "EUR", "2026-02-03", 45_00, None, bill);
    w.book_on(w.giro, "EUR", "2026-02-03", -45_00, None, bill);
    let months = [("2026-01-01", "2026-01-31"), ("2026-02-01", "2026-02-28")];
    let got = w.check(&BookingFilter::default(), &months);
    let none = (0, 0);
    assert_eq!(got[0].total, [none, (345_00, 2), none]);
    assert_eq!(got[1].total, [none, (310_00, 1), none]);
    assert_eq!((got[0].neutral, got[1].neutral), (1, 2));
    // the loan lists its instalments on the other account
    let of_loan = BookingFilter {
        account_ids: vec![loan],
        ..Default::default()
    };
    let got = w.check(&of_loan, &months);
    assert_eq!(
        [got[0].total[1], got[1].total[1]],
        [(300_00, 1), (310_00, 1)]
    );
}

/// A netted refund lowers its purchase, in the period of the purchase.
#[test]
fn a_refund_in_a_later_period() {
    let w = world("agg-refund");
    let bought = w.book("2026-01-20", -100_00, w.food);
    let back = w.book("2026-02-03", 130_00, w.fun);
    w.v.link_refund(back, String::new(), bought, String::new())
        .unwrap();
    let months = [("2026-01-01", "2026-01-31"), ("2026-02-01", "2026-02-28")];
    for (net, sums) in [(false, [100_00, -130_00]), (true, [0, -30_00])] {
        w.v.set_net_refunds_in_stats(net).unwrap();
        let got = w.check(&BookingFilter::default(), &months);
        assert_eq!([got[0].total[1], got[1].total[1]], sums.map(|s| (s, 1)));
    }
}

#[test]
fn a_dollar_account_alone_adds_up_dollars() {
    let w = world("agg-dollar");
    w.book_on(w.dollar, "USD", "2026-01-05", -40_00, Some(w.food), "");
    w.book_on(w.dollar, "usd", "2026-01-06", -60_00, Some(w.funds), "");
    w.book_on(w.dollar, "", "2026-02-06", 70_00, Some(w.pay), "");
    w.book_on(w.dollar, "EUR", "2026-02-07", -9_00, Some(w.food), "");
    w.book("2026-01-05", -1_00, w.food);
    let alone = BookingFilter {
        account_ids: vec![w.dollar],
        ..Default::default()
    };
    let months = [("2026-01-01", "2026-01-31"), ("2026-02-01", "2026-02-28")];
    // without a side the list adds a single account up whatever the currency, so it is asked
    // for one (`listed`)
    let got = w.check(&alone, &months);
    assert_eq!(got[0].total, [(0, 0), (40_00, 1), (60_00, 1)]);
    assert_eq!(got[1].total, [(70_00, 1), (0, 0), (0, 0)]);
    assert!(got[0].other_currency.is_empty());
    assert_eq!(got[1].other_currency, [("EUR".to_string(), 1)].into());
}

/// The sums say which currency they are in, and each period which ones it left out.
#[test]
fn currencies_are_named_in_upper_case() {
    let w = world("agg-currencies");
    let small = insert_account(&w.v, "Reise", AccountKind::Cash, "chf", 0, "", None);
    let currency = |account_ids: &[i64]| {
        let filter = BookingFilter {
            account_ids: account_ids.to_vec(),
            ..Default::default()
        };
        let db = w.v.db().unwrap();
        let out = w.v.aggregate_bookings(&db, &filter, &[], |_| ()).unwrap();
        out.currency
    };
    assert_eq!(currency(&[]), "EUR");
    assert_eq!(currency(&[w.giro, w.dollar]), "EUR");
    assert_eq!(currency(&[w.dollar]), "USD");
    assert_eq!(currency(&[small]), "CHF");

    w.book("2026-01-05", -1_00, w.food);
    for (code, date) in [
        ("USD", "2026-01-05"),
        ("chf", "2026-01-05"),
        ("usd", "2026-01-06"),
        ("Usd", "2026-02-05"),
    ] {
        w.book_on(w.dollar, code, date, -9_00, Some(w.food), "");
    }
    // two parts, one booking; a neutral one is left out as well
    let split = w.split("2026-01-07", &[(w.food, -2_00), (w.own, -3_00)]);
    let db = w.v.db().unwrap();
    db.execute(
        "UPDATE transactions SET currency = 'chf' WHERE id = ?1",
        [split],
    )
    .unwrap();
    drop(db);
    let spans = [
        ("2026-01-01", "2026-01-31"),
        ("2026-02-01", "2026-02-28"),
        ("2026-01-06", "2026-02-28"),
        ("2026-03-01", "2026-03-31"),
    ];
    let got = w.check(&BookingFilter::default(), &spans);
    let left_out: Vec<Vec<_>> = got
        .iter()
        .map(|s| {
            s.other_currency
                .iter()
                .map(|(c, n)| (c.as_str(), *n))
                .collect()
        })
        .collect();
    let want: [&[(&str, u32)]; 4] = [
        &[("CHF", 2), ("USD", 2)],
        &[("USD", 1)],
        &[("CHF", 1), ("USD", 2)],
        &[],
    ];
    assert_eq!(left_out, want);
    assert_eq!(got[0].total[1], (1_00, 1));
}

#[test]
fn accounts_outside_the_totals_count_only_when_asked() {
    let w = world("agg-totals");
    let club = insert_account(&w.v, "Verein", AccountKind::Checking, "EUR", 0, "", None);
    w.v.set_account_include_in_total(club, false).unwrap();
    w.book("2026-01-05", -1_00, w.food);
    w.book_on(club, "EUR", "2026-01-05", -2_00, Some(w.food), "");
    for (respect_in_total, want) in [(false, (3_00, 2)), (true, (1_00, 1))] {
        let filter = BookingFilter {
            respect_in_total,
            ..Default::default()
        };
        let got = w.check(&filter, &[("2026-01-01", "2026-01-31")]);
        assert_eq!(got[0].total[1], want);
    }
}

/// What the rules say a generated entry is: booking, day, category, cents, currency.
struct Made {
    id: i64,
    day: String,
    category: i64,
    cents: i64,
    currency: &'static str,
}

impl Made {
    fn is_euro(&self) -> bool {
        self.currency == "EUR"
    }
}

/// The sums of one period from the generated entries, without the code under test.
fn expected(w: &World, made: &[Made], from: &str, to: &str) -> Shown {
    let mut out = Shown::default();
    let inside = || {
        made.iter()
            .filter(|m| (from..=to).contains(&m.day.as_str()))
    };
    let measure = |m: &Made| match m.category {
        c if c == w.pay => Some((0, m.cents)),
        c if c == w.food || c == w.fun => Some((1, -m.cents)),
        c if c == w.loan && m.cents < 0 => Some((1, -m.cents)),
        c if c == w.funds && m.cents < 0 => Some((2, -m.cents)),
        _ => None,
    };
    let count = |keep: &dyn Fn(&Made) -> bool| -> u32 {
        let ids: HashSet<i64> = inside().filter(|m| keep(m)).map(|m| m.id).collect();
        ids.len() as u32
    };
    for m in inside().filter(|m| m.is_euro()) {
        if let Some((at, cents)) = measure(m) {
            out.total[at].0 += cents;
            out.groups.entry(Some(m.category)).or_default()[at].0 += cents;
        }
    }
    let is_in = |m: &Made, at: usize| m.is_euro() && measure(m).is_some_and(|x| x.0 == at);
    for at in 0..3 {
        out.total[at].1 = count(&|m| is_in(m, at));
        for (group, figures) in &mut out.groups {
            figures[at].1 = count(&|m| Some(m.category) == *group && is_in(m, at));
        }
    }
    out.outflows = (
        out.total[1].0 + out.total[2].0,
        count(&|m| is_in(m, 1) || is_in(m, 2)),
    );
    let counted = count(&|m| m.is_euro() && measure(m).is_some());
    for currency in ["CHF", "USD"] {
        let bookings = count(&|m| m.currency.eq_ignore_ascii_case(currency));
        if bookings > 0 {
            out.other_currency.insert(currency.into(), bookings);
        }
    }
    out.neutral = count(&|m| m.is_euro()) - counted;
    out
}

#[test]
fn generated_bookings_add_up_as_the_rules_say() {
    let w = world("agg-generated");
    let mut seed = 20_260_102_u64;
    let mut next = |below: u64| {
        // an LCG: the same bookings in every run
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % below
    };
    let categories = [w.food, w.fun, w.pay, w.funds, w.loan, w.own];
    let (mut made, mut purchases, mut refunds) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..400 {
        let start = crate::dates::ymd(2025, 11, 20).unwrap();
        let day = crate::dates::iso(start + crate::dates::days(next(100) as i64));
        let mut entry = || {
            let cents = next(50_000) as i64 + 1;
            let category = categories[next(6) as usize];
            (category, if next(4) == 0 { cents } else { -cents })
        };
        let parts: Vec<(i64, i64)> = (0..4).map(|_| entry()).collect();
        let kind = next(5);
        let currency = match kind {
            0 => ["USD", "usd", "CHF"][next(3) as usize],
            _ => "EUR",
        };
        let (id, parts) = match kind {
            0 => {
                let (category, cents) = parts[0];
                let id = w.book_on(w.dollar, currency, &day, cents, Some(category), "");
                (id, &parts[..1])
            }
            // a booking over nothing cannot be split
            1 | 2 if parts.iter().map(|p| p.1).sum::<i64>() != 0 => {
                (w.split(&day, &parts), &parts[..])
            }
            _ => {
                let (category, cents) = parts[0];
                let id = w.book(&day, cents, category);
                if category == w.food || category == w.fun {
                    let list = if cents < 0 {
                        &mut purchases
                    } else {
                        &mut refunds
                    };
                    list.push(id);
                }
                (id, &parts[..1])
            }
        };
        made.extend(parts.iter().map(|&(category, cents)| Made {
            id,
            day: day.clone(),
            category,
            cents,
            currency,
        }));
    }
    let spans = [
        ("2025-11-25", "2025-12-24"),
        ("2025-12-25", "2026-01-24"),
        ("2026-01-25", "2026-02-24"),
        ("2025-12-01", "2025-12-31"),
        ("2026-01-01", "2026-01-31"),
        ("2025-12-31", "2026-01-01"),
        ("2026-01-10", "2026-01-10"),
        ("2025-11-20", "2026-02-27"),
    ];
    let all = BookingFilter::default();
    let got = w.check(&all, &spans);
    for (sums, (from, to)) in got.iter().zip(spans) {
        assert_eq!(*sums, expected(&w, &made, from, to), "{from}..{to}");
    }
    let last = &got[7];
    assert!(last.total.iter().all(|f| f.0 != 0 && f.1 > 20), "{last:?}");
    assert!(
        last.neutral > 20 && last.other_currency["USD"] > 20,
        "{last:?}"
    );

    // the number of bookings, against the list: of one account, which has no dollars
    let giro = BookingFilter {
        account_ids: vec![w.giro],
        ..all.clone()
    };
    // netted refunds change the sums; the list and every period still agree
    let mut linked = 0;
    for (refund, purchase) in refunds.iter().zip(&purchases) {
        linked +=
            w.v.link_refund(*refund, String::new(), *purchase, String::new())
                .is_ok() as u32;
    }
    assert!(linked > 5, "{linked}");
    for net_refunds in [false, true] {
        w.v.set_net_refunds_in_stats(net_refunds).unwrap();
        w.check(&all, &spans);
        for (sums, (from, to)) in w.check(&giro, &spans).iter().zip(spans) {
            let dated = BookingFilter {
                date_from: Some(from.into()),
                date_to: Some(to.into()),
                ..giro.clone()
            };
            let listed = |side| w.listed(&dated, side);
            assert_eq!(listed(FlowSide::Income), sums.total[0], "{from}..{to}");
            assert_eq!(listed(FlowSide::Expenses), sums.outflows, "{from}..{to}");
            for (at, scope) in OUTFLOWS {
                let only = BookingFilter {
                    scope,
                    ..dated.clone()
                };
                let listed = w.listed(&only, FlowSide::Expenses);
                assert_eq!(listed, sums.total[at], "{scope:?} {from}..{to}");
            }
        }
    }
    let changed = w.sums(&all, &spans);
    assert_ne!(
        changed[1].total[1].0, got[1].total[1].0,
        "nothing was netted"
    );
}
