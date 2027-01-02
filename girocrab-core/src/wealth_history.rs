//! Overall wealth history per asset class (#3728), for "Vermögen › Alles" and the Sachwerte page.
//!
//! No valuation of its own: each class comes from the history that already exists for it, all
//! read under one lock and one account list, then put on one date range.
//! - cash: [`Vault::balance_history_of`] over the cash accounts (bookings walked back, #2781),
//! - securities: [`Vault::depot_value_history_of`] (depot values, with coverage),
//! - Sachwerte: [`crate::assets::item_value_series`] (`value_at` per item, its interpolation),
//! - cards and loans: [`Vault::balance_history_of`] per account, split into debt and credit.
//!
//! EUR only (#569): accounts in another currency are dropped from every list.

use std::collections::HashMap;

use jiff::civil::Date;

use crate::error::CoreError;
use crate::models::{
    Account, AccountKind, CurrencyWealthHistory, DailyBalance, DepotValuePoint, WealthHistoryPoint,
};
use crate::vault::Vault;

/// Upper bound of the range of `days == 0` (100 years), used to find the first depot value.
const WHOLE_SPAN_DAYS: u32 = 36_500;

#[uniffi::export]
impl Vault {
    /// Daily wealth per class from the first known day to today (EUR), oldest first.
    ///
    /// Each list names the accounts (items) of its class: an **empty list means no values of that
    /// class** (0), not "all". Accounts in another currency are dropped from every list; an id
    /// in the wrong list does not count (a Sachwerte account or depot in `cash_ids`, a cash
    /// account in `depot_ids`, …), so nothing counts twice. `item_ids` are the Sachwerte items
    /// (the client leaves out hidden ones, e.g. real estate). All lists empty: empty result.
    ///
    /// `days`: as in [`Vault::balance_history_aggregate`]: `n > 0` gives the `n` days up to and
    /// including today; `0` the whole history, from the day before the oldest booking (or the
    /// first depot value, or the first purchase of an item) on. All classes share the range.
    /// Before its first value a class is 0, between values the last one carries on, and an
    /// archived account ends the day before its archive day (#2781).
    ///
    /// `card_credit_cents` are the positive and `liabilities_cents` the negative balances of the
    /// `liability_ids` accounts (summed per account and day).
    pub fn wealth_history(
        &self,
        cash_ids: Vec<i64>,
        depot_ids: Vec<i64>,
        item_ids: Vec<i64>,
        liability_ids: Vec<i64>,
        days: u32,
    ) -> Result<Vec<WealthHistoryPoint>, CoreError> {
        let db = self.db()?;
        let accounts = Self::list_accounts_locked(&db)?;
        let lists = Lists::new(cash_ids, depot_ids, item_ids, liability_ids);
        wealth_history_in(&db, &accounts, "EUR", &lists, days)
    }

    /// [`Vault::wealth_history`] for every currency except EUR (#569): one entry per currency,
    /// sorted by code, none for a currency without a matching account. Each series sums only
    /// its own currency (nothing is converted). With `days == 0` each currency starts on its
    /// own first known day. `item_ids` are ignored: a Sachwerte account is always EUR.
    pub fn wealth_history_other_currencies(
        &self,
        cash_ids: Vec<i64>,
        depot_ids: Vec<i64>,
        item_ids: Vec<i64>,
        liability_ids: Vec<i64>,
        days: u32,
    ) -> Result<Vec<CurrencyWealthHistory>, CoreError> {
        let db = self.db()?;
        let accounts = Self::list_accounts_locked(&db)?;
        let lists = Lists::new(cash_ids, depot_ids, item_ids, liability_ids);
        let currencies: std::collections::BTreeSet<&str> = accounts
            .iter()
            .filter(|a| a.currency != "EUR")
            .filter(|a| {
                [&lists.cash, &lists.depots, &lists.liabilities]
                    .iter()
                    .any(|l| l.contains(&a.id))
            })
            .map(|a| a.currency.as_str())
            .collect();
        // one day for the whole batch: if midnight passes between two currencies, read all again
        loop {
            let today = crate::dates::today();
            let mut out = Vec::new();
            for &currency in &currencies {
                let points = wealth_history_in(&db, &accounts, currency, &lists, days)?;
                if !points.is_empty() {
                    out.push(CurrencyWealthHistory {
                        currency: currency.to_string(),
                        points,
                    });
                }
            }
            if crate::dates::today() == today {
                return Ok(out);
            }
        }
    }

    /// Daily sum of the values of the Sachwerte `item_ids` (EUR; `value_at` per item with its own
    /// interpolation), oldest first, to today. An **empty list means no items**: empty result.
    ///
    /// `days`: `n > 0` gives the `n` days up to and including today; `0` the days from the
    /// first purchase of the items on. An item in an archived Sachwerte account counts up to the
    /// day before its archive day (#2781), as in [`Vault::balance_history_aggregate`].
    pub fn asset_items_history(
        &self,
        item_ids: Vec<i64>,
        days: u32,
    ) -> Result<Vec<DailyBalance>, CoreError> {
        if item_ids.is_empty() {
            return Ok(vec![]);
        }
        let db = self.db()?;
        let accounts = Self::list_accounts_locked(&db)?;
        let tangible = crate::assets::tangible_account_ids(&db)?;
        let item_accounts = tangible_in(&accounts, &tangible, "EUR");
        let today = crate::dates::today();
        let span = if days > 0 {
            days
        } else {
            match crate::assets::items_first_day(&db, &item_accounts, &item_ids)? {
                Some(first) => span_since(first, today),
                None => return Ok(vec![]),
            }
        };
        let start = window_start(today, span)?;
        // Without a contributing account (all archived before the window) the days stay, at 0.
        let values = item_values(&db, &item_accounts, &item_ids, start, today)?
            .unwrap_or_else(|| vec![0; span as usize]);
        Ok(values
            .into_iter()
            .enumerate()
            .map(|(i, balance_cents)| DailyBalance {
                date: crate::dates::iso(start + crate::dates::days(i as i64)),
                balance_cents,
            })
            .collect())
    }
}

/// The four id lists of a call.
struct Lists {
    cash: Vec<i64>,
    depots: Vec<i64>,
    items: Vec<i64>,
    liabilities: Vec<i64>,
}

impl Lists {
    fn new(cash: Vec<i64>, depots: Vec<i64>, items: Vec<i64>, liabilities: Vec<i64>) -> Self {
        Self {
            cash,
            depots,
            items,
            liabilities,
        }
    }
}

/// [`Vault::wealth_history`] of the accounts in `currency`, under the caller's lock.
fn wealth_history_in(
    db: &rusqlite::Connection,
    accounts: &[Account],
    currency: &str,
    lists: &Lists,
    days: u32,
) -> Result<Vec<WealthHistoryPoint>, CoreError> {
    let tangible = crate::assets::tangible_account_ids(db)?;
    let pick = |ids: &[i64], keep: &dyn Fn(&Account) -> bool| -> Vec<i64> {
        accounts
            .iter()
            .filter(|a| a.currency == currency && ids.contains(&a.id) && keep(a))
            .map(|a| a.id)
            .collect()
    };
    // an account without a reported balance has no course (depots bring their own values)
    let cash = pick(&lists.cash, &|a| {
        !a.balance_unknown
            && !matches!(
                a.kind,
                AccountKind::Brokerage | AccountKind::CreditCard | AccountKind::Loan
            )
    });
    let depots = pick(&lists.depots, &|a| {
        a.kind == AccountKind::Brokerage && !tangible.contains(&a.id)
    });
    let liabilities = pick(&lists.liabilities, &|a| {
        !a.balance_unknown && matches!(a.kind, AccountKind::CreditCard | AccountKind::Loan)
    });
    // a Sachwerte account is always EUR: another currency has no items
    let item_ids: &[i64] = if currency == "EUR" { &lists.items } else { &[] };
    let item_accounts = tangible_in(accounts, &tangible, currency);
    // like the other lists: only items that exist in a Sachwerte account of `currency` count
    let item_ids = &crate::assets::live_item_ids(db, &item_accounts, item_ids)?;
    let first_item = crate::assets::items_first_day(db, &item_accounts, item_ids)?;
    if cash.is_empty() && depots.is_empty() && liabilities.is_empty() && item_ids.is_empty() {
        return Ok(vec![]);
    }
    let today = crate::dates::today();
    // a window past jiff's date range is an error before any history is read
    if days > 0 {
        window_start(today, days)?;
    }

    // the depot points first: with `days == 0` they say where the range starts
    let depot_points = if depots.is_empty() {
        vec![]
    } else {
        // no query for the first depot value exists: `days == 0` reads the whole span
        let span = if days == 0 { WHOLE_SPAN_DAYS } else { days };
        // every day with its real coverage: a day without a covered depot stays visible (0 of n)
        Vault::depot_value_points_of(db, accounts, currency, depots.clone(), span, true, false)?
    };
    let span = if days > 0 {
        days
    } else {
        let mut manual_loans = Vec::new();
        for id in &liabilities {
            if let Some(anchor) = crate::loans::manual_loan_anchor(db, *id)? {
                manual_loans.push((*id, anchor));
            }
        }
        let booked: Vec<i64> = [&cash[..], &depots[..], &liabilities[..]].concat();
        let mut span = Vault::whole_history_days(db, &booked, &manual_loans, today)?;
        if let Some(first) = depot_points
            .first()
            .and_then(|p| crate::dates::parse_iso(&p.date))
        {
            span = span.max(span_since(first, today));
        }
        if let Some(first) = first_item {
            span = span.max(span_since(first, today));
        }
        span
    };
    let start = window_start(today, span)?;
    let dates: Vec<String> = (0..i64::from(span))
        .map(|i| crate::dates::iso(start + crate::dates::days(i)))
        .collect();

    let cash_values = if cash.is_empty() {
        vec![0; dates.len()]
    } else {
        let points =
            Vault::balance_history_of(db, accounts, currency, cash, span, true, false)?.points;
        on_dates(&points, &dates)
    };
    let mut credit = vec![0_i64; dates.len()];
    let mut debt = vec![0_i64; dates.len()];
    for id in liabilities {
        let points =
            Vault::balance_history_of(db, accounts, currency, vec![id], span, true, false)?.points;
        for (i, v) in on_dates(&points, &dates).into_iter().enumerate() {
            credit[i] += v.max(0);
            debt[i] += v.min(0);
        }
    }
    let tangible_values = item_values(db, &item_accounts, item_ids, start, today)?
        .unwrap_or_else(|| vec![0; dates.len()]);
    // The histories read the clock themselves. If midnight passed meanwhile, their windows no
    // longer match `dates`: read again on the new day (all under the same lock).
    if crate::dates::today() != today {
        return wealth_history_in(db, accounts, currency, lists, days);
    }
    let mut depot_at = DepotCursor::new(&depot_points);

    Ok(dates
        .into_iter()
        .enumerate()
        .map(|(i, date)| {
            let depot = depot_at.on(&date);
            let gross = cash_values[i] + depot.value_cents + tangible_values[i] + credit[i];
            WealthHistoryPoint {
                date,
                cash_cents: cash_values[i],
                securities_cents: depot.value_cents,
                tangibles_cents: tangible_values[i],
                card_credit_cents: credit[i],
                liabilities_cents: debt[i],
                gross_cents: gross,
                net_cents: gross + debt[i],
                covered_depots: depot.covered_depots,
                total_depots: depot.total_depots,
                coverage_changed: depot.coverage_changed,
            }
        })
        .collect())
}

/// Days from `first` to `today`, both included (at least 1).
fn span_since(first: Date, today: Date) -> u32 {
    (crate::dates::days_between(first, today) + 1).clamp(1, i64::from(u32::MAX)) as u32
}

/// The first day of a window of `span` days up to and including `today`; an error past
/// jiff's date range (e.g. `days = u32::MAX`).
fn window_start(today: Date, span: u32) -> Result<Date, CoreError> {
    crate::dates::add_days(today, 1 - i64::from(span))
        .ok_or_else(|| CoreError::invalid(crate::i18n::tr("Ungültiger Zeitraum.")))
}

/// The Sachwerte accounts among `tangible` in `currency`.
fn tangible_in(accounts: &[Account], tangible: &[i64], currency: &str) -> Vec<i64> {
    accounts
        .iter()
        .filter(|a| a.currency == currency && tangible.contains(&a.id))
        .map(|a| a.id)
        .collect()
}

/// The daily values of `item_ids` in the Sachwerte accounts `item_accounts` over `start..=today`
/// (one per day), `None` without any.
fn item_values(
    db: &rusqlite::Connection,
    item_accounts: &[i64],
    item_ids: &[i64],
    start: Date,
    today: Date,
) -> Result<Option<Vec<i64>>, CoreError> {
    if item_ids.is_empty() {
        return Ok(None);
    }
    crate::assets::item_value_series(db, item_accounts, item_ids, start, today, true)
}

/// `points` on `dates`: 0 on a day without a point (before the first one).
fn on_dates(points: &[DailyBalance], dates: &[String]) -> Vec<i64> {
    let by_day: HashMap<&str, i64> = points
        .iter()
        .map(|p| (p.date.as_str(), p.balance_cents))
        .collect();
    dates
        .iter()
        .map(|d| by_day.get(d.as_str()).copied().unwrap_or(0))
        .collect()
}

/// Walks the depot points along ascending dates. The points have every day from the first covered
/// one to the last one with a depot, with its real coverage (each depot's gaps already carried);
/// before and after them (the depots ended, #2781) the value is 0 of 0 depots.
struct DepotCursor<'a> {
    points: &'a [DepotValuePoint],
    next: usize,
    current: Option<&'a DepotValuePoint>,
}

impl<'a> DepotCursor<'a> {
    fn new(points: &'a [DepotValuePoint]) -> Self {
        Self {
            points,
            next: 0,
            current: None,
        }
    }

    fn on(&mut self, date: &str) -> DepotValuePoint {
        while self.next < self.points.len() && self.points[self.next].date.as_str() <= date {
            self.current = Some(&self.points[self.next]);
            self.next += 1;
        }
        let none = DepotValuePoint {
            date: date.to_string(),
            value_cents: 0,
            covered_depots: 0,
            total_depots: 0,
            coverage_changed: false,
        };
        match self.current {
            Some(p) if p.date == date => p.clone(),
            // a day inside the series without a covered depot: nothing is known, so 0
            Some(p) if self.next < self.points.len() => DepotValuePoint {
                date: date.to_string(),
                value_cents: 0,
                covered_depots: 0,
                total_depots: p.total_depots,
                coverage_changed: false,
            },
            _ => none,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::{AssetInterpolation, AssetItemSetup, MANUAL_SOURCE};
    use crate::depot_values::observations::{KIND_TOTAL, ObservedValue, record_import};
    use crate::models::ConnectorKind;
    use crate::test_support::{day_ago, insert_account, insert_tx, open};
    use rusqlite::params;

    fn account(v: &Vault, kind: AccountKind, currency: &str, cents: i64, conn: i64) -> i64 {
        insert_account(
            v,
            "Testkonto",
            kind,
            currency,
            cents,
            &day_ago(0),
            Some(conn),
        )
    }

    fn book(v: &Vault, account_id: i64, date: &str, cents: i64) {
        insert_tx(v, account_id, date, cents, "EUR", false);
    }

    fn depot_value(v: &Vault, depot: i64, date: &str, cents: i64) {
        let currency: String = v
            .db()
            .unwrap()
            .query_row(
                "SELECT currency FROM accounts WHERE id = ?1",
                [depot],
                |r| r.get(0),
            )
            .unwrap();
        let row = ObservedValue {
            kind: KIND_TOTAL,
            position: String::new(),
            source_ref: String::new(),
            name: String::new(),
            currency,
            observed_ms: 1_000,
            value_date: date.into(),
            value_cents: cents,
        };
        let db = v.db().unwrap();
        record_import(&db, depot, &[row]).unwrap();
        crate::depot_values::rebuild(&db, depot, None).unwrap();
    }

    /// A manual item bought `ago` days back at `start`, with a value of `end` today.
    fn item(
        v: &Vault,
        acc: i64,
        ago: i64,
        start: i64,
        end: i64,
        interp: AssetInterpolation,
    ) -> i64 {
        let id = v
            .save_asset_item(
                acc,
                None,
                AssetItemSetup {
                    name: "Bild".into(),
                    price_source: MANUAL_SOURCE.into(),
                    weight_grams: 0.0,
                    purity_permille: 1000.0,
                    interpolation: interp,
                    purchase_date: day_ago(ago),
                    quantity: 1.0,
                    purchase_price_cents: None,
                    start_value_cents: Some(start),
                    note: String::new(),
                    symbol: String::new(),
                },
            )
            .unwrap();
        v.set_asset_value(id, day_ago(0), end).unwrap();
        id
    }

    fn archive(v: &Vault, account_id: i64, days_back: i64) {
        let day = crate::dates::today() - crate::dates::days(days_back);
        let ts = jiff::tz::TimeZone::system()
            .to_ambiguous_timestamp(day.at(12, 0, 0, 0))
            .compatible()
            .unwrap()
            .as_second();
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET archived_unix = ?1, archived_ms = ?2 WHERE id = ?3",
                params![ts, ts * 1000, account_id],
            )
            .unwrap();
    }

    fn conn(v: &Vault) -> i64 {
        v.add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap()
    }

    #[test]
    fn every_class_adds_up_to_gross_and_net() {
        let (_dir, v) = open("wealth-history");
        let c = conn(&v);
        let giro = account(&v, AccountKind::Checking, "EUR", 100_000, c);
        book(&v, giro, &day_ago(3), 20_000);
        let debt = account(&v, AccountKind::CreditCard, "EUR", -30_000, c);
        book(&v, debt, &day_ago(1), -10_000);
        let credit = account(&v, AccountKind::CreditCard, "EUR", 5_000, c);
        let depot = account(&v, AccountKind::Brokerage, "EUR", 0, c);
        depot_value(&v, depot, &day_ago(3), 50_000);
        depot_value(&v, depot, &day_ago(1), 60_000);
        let tangible = v.create_tangible_account("Sachwerte".into()).unwrap();
        let bild = item(
            &v,
            tangible,
            4,
            1_000_000,
            1_400_000,
            AssetInterpolation::Linear,
        );

        let h = v
            .wealth_history(vec![giro], vec![depot], vec![bild], vec![debt, credit], 5)
            .unwrap();
        assert_eq!(h.len(), 5);
        assert_eq!(h[0].date, day_ago(4));
        assert_eq!(h[4].date, day_ago(0));
        // per day: cash, securities, tangibles, card credit, liabilities, gross, net
        let rows: Vec<_> = h
            .iter()
            .map(|p| {
                (
                    p.cash_cents,
                    p.securities_cents,
                    p.tangibles_cents,
                    p.card_credit_cents,
                    p.liabilities_cents,
                    p.gross_cents,
                    p.net_cents,
                )
            })
            .collect();
        assert_eq!(
            rows,
            vec![
                (80_000, 0, 1_000_000, 5_000, -20_000, 1_085_000, 1_065_000),
                // the depot value of day -3 carries on over day -2
                (
                    100_000, 50_000, 1_100_000, 5_000, -20_000, 1_255_000, 1_235_000
                ),
                (
                    100_000, 50_000, 1_200_000, 5_000, -20_000, 1_355_000, 1_335_000
                ),
                (
                    100_000, 60_000, 1_300_000, 5_000, -30_000, 1_465_000, 1_435_000
                ),
                (
                    100_000, 60_000, 1_400_000, 5_000, -30_000, 1_565_000, 1_535_000
                ),
            ]
        );
        let cover = |p: &WealthHistoryPoint| (p.covered_depots, p.total_depots);
        assert_eq!((cover(&h[0]), cover(&h[4])), ((0, 0), (1, 1)));
        let last = &h[4];
        // whole history: same days to today, ending the same way
        let all = v
            .wealth_history(vec![giro], vec![depot], vec![bild], vec![debt, credit], 0)
            .unwrap();
        assert_eq!(all.last().unwrap(), last);
        assert!(all.len() >= 5);
        assert_eq!(all[all.len() - 5..], h[..]);
    }

    #[test]
    fn an_empty_list_means_none_of_that_class() {
        let (_dir, v) = open("wealth-history");
        let c = conn(&v);
        let giro = account(&v, AccountKind::Checking, "EUR", 100_000, c);
        let card = account(&v, AccountKind::CreditCard, "EUR", -7_000, c);
        let only_cash = v
            .wealth_history(vec![giro], vec![], vec![], vec![], 3)
            .unwrap();
        assert!(only_cash.iter().all(|p| p.cash_cents == 100_000
            && p.securities_cents == 0
            && p.tangibles_cents == 0
            && p.liabilities_cents == 0
            && p.card_credit_cents == 0
            && p.net_cents == 100_000));
        let only_card = v
            .wealth_history(vec![], vec![], vec![], vec![card], 3)
            .unwrap();
        assert!(only_card.iter().all(|p| p.cash_cents == 0
            && p.liabilities_cents == -7_000
            && p.gross_cents == 0
            && p.net_cents == -7_000));
        // all lists empty (or none of their ids usable): no points
        assert!(
            v.wealth_history(vec![], vec![], vec![], vec![], 3)
                .unwrap()
                .is_empty()
        );
        // a card in the cash list does not count: nothing is left
        assert!(
            v.wealth_history(vec![card], vec![], vec![], vec![], 3)
                .unwrap()
                .is_empty()
        );
        assert!(v.asset_items_history(vec![], 3).unwrap().is_empty());
    }

    #[test]
    fn archived_accounts_end_the_day_before_their_archive_day() {
        let (_dir, v) = open("wealth-history");
        let c = conn(&v);
        let giro = account(&v, AccountKind::Checking, "EUR", 100_000, c);
        let depot = account(&v, AccountKind::Brokerage, "EUR", 0, c);
        depot_value(&v, depot, &day_ago(4), 50_000);
        let tangible = v.create_tangible_account("Sachwerte".into()).unwrap();
        let bild = item(&v, tangible, 4, 10_000, 10_000, AssetInterpolation::Linear);
        for id in [giro, depot, tangible] {
            archive(&v, id, 2);
        }
        let h = v
            .wealth_history(vec![giro], vec![depot], vec![bild], vec![], 5)
            .unwrap();
        let rows: Vec<(i64, i64, i64)> = h
            .iter()
            .map(|p| (p.cash_cents, p.securities_cents, p.tangibles_cents))
            .collect();
        // days -4..=-3 valued, from the archive day (-2) on 0
        let valued = (100_000, 50_000, 10_000);
        assert_eq!(rows, vec![valued, valued, (0, 0, 0), (0, 0, 0), (0, 0, 0)]);
        let items = v.asset_items_history(vec![bild], 5).unwrap();
        assert_eq!(
            items.iter().map(|p| p.balance_cents).collect::<Vec<_>>(),
            vec![10_000, 10_000, 0, 0, 0]
        );
    }

    #[test]
    fn depot_coverage_comes_through() {
        let (_dir, v) = open("wealth-history");
        let c = conn(&v);
        let a = account(&v, AccountKind::Brokerage, "EUR", 0, c);
        let b = account(&v, AccountKind::Brokerage, "EUR", 0, c);
        depot_value(&v, a, &day_ago(3), 30_000);
        depot_value(&v, b, &day_ago(1), 20_000);
        let h = v
            .wealth_history(vec![], vec![a, b], vec![], vec![], 5)
            .unwrap();
        let cov: Vec<(u32, u32, bool)> = h
            .iter()
            .map(|p| (p.covered_depots, p.total_depots, p.coverage_changed))
            .collect();
        assert_eq!(
            cov,
            vec![
                (0, 0, false),
                (1, 2, false),
                (1, 2, false),
                (2, 2, true),
                (2, 2, false)
            ]
        );
        assert_eq!(h[4].securities_cents, 50_000);
        assert_eq!(h[4].net_cents, 50_000);
    }

    fn cents(points: &[crate::models::DailyBalance]) -> Vec<i64> {
        points.iter().map(|p| p.balance_cents).collect()
    }

    #[test]
    fn item_history_sums_the_items_with_their_interpolation() {
        let (_dir, v) = open("wealth-history");
        let tangible = v.create_tangible_account("Sachwerte".into()).unwrap();
        let a = item(
            &v,
            tangible,
            2,
            100_000,
            300_000,
            AssetInterpolation::Linear,
        );
        let b = item(&v, tangible, 1, 10_000, 10_000, AssetInterpolation::Linear);
        let all = v.asset_items_history(vec![a, b], 0).unwrap();
        assert_eq!(all.first().unwrap().date, day_ago(2));
        assert_eq!(cents(&all), vec![100_000, 210_000, 310_000]);
        let only_a = v.asset_items_history(vec![a], 2).unwrap();
        assert_eq!(cents(&only_a), vec![200_000, 300_000]);
    }

    #[test]
    fn a_step_item_keeps_its_value_until_the_next_valuation() {
        let (_dir, v) = open("wealth-history");
        let tangible = v.create_tangible_account("Sachwerte".into()).unwrap();
        let house = item(&v, tangible, 2, 100_000, 300_000, AssetInterpolation::Step);
        let h = v.asset_items_history(vec![house], 0).unwrap();
        assert_eq!(cents(&h), vec![100_000, 100_000, 300_000]);
    }

    #[test]
    fn an_archived_selection_keeps_its_days_at_zero() {
        let (_dir, v) = open("wealth-history");
        let tangible = v.create_tangible_account("Sachwerte".into()).unwrap();
        let a = item(&v, tangible, 2, 100_000, 100_000, AssetInterpolation::Step);
        let now = jiff::Timestamp::now().as_second();
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET archived_unix = ?1, archived_ms = ?2 WHERE id = ?3",
                rusqlite::params![now, now * 1000, tangible],
            )
            .unwrap();
        assert_eq!(cents(&v.asset_items_history(vec![a], 1).unwrap()), vec![0]);
    }

    #[test]
    fn a_window_past_the_date_range_is_an_error() {
        let (_dir, v) = open("wealth-history");
        let tangible = v.create_tangible_account("Sachwerte".into()).unwrap();
        let a = item(&v, tangible, 1, 100, 100, AssetInterpolation::Step);
        assert!(v.asset_items_history(vec![a], u32::MAX).is_err());
        assert!(
            v.wealth_history(vec![], vec![], vec![a], vec![], u32::MAX)
                .is_err()
        );
        // also with a depot: its history is not read before the window is checked
        let c = conn(&v);
        let depot = account(&v, AccountKind::Brokerage, "EUR", 0, c);
        depot_value(&v, depot, &day_ago(1), 10_000);
        assert!(
            v.wealth_history(vec![], vec![depot], vec![], vec![], u32::MAX)
                .is_err()
        );
    }

    #[test]
    fn unknown_item_ids_do_not_count() {
        let (_dir, v) = open("wealth-history");
        let usd = v.create_tangible_account("Sachwerte".into()).unwrap();
        v.db()
            .unwrap()
            .execute("UPDATE accounts SET currency = 'USD' WHERE id = ?1", [usd])
            .unwrap();
        let foreign = item(&v, usd, 1, 100, 100, AssetInterpolation::Step);
        // an EUR Sachwerte account with an item that is not asked for
        let eur = v.create_tangible_account("Sachwerte".into()).unwrap();
        item(&v, eur, 1, 100, 100, AssetInterpolation::Step);
        // an id without an item, and an item in a foreign-currency account: nothing is left
        for ids in [vec![9999], vec![foreign]] {
            for days in [0, 3] {
                assert!(
                    v.wealth_history(vec![], vec![], ids.clone(), vec![], days)
                        .unwrap()
                        .is_empty()
                );
            }
        }
    }

    #[test]
    fn an_archived_depot_does_not_carry_over_a_day_without_coverage() {
        let (_dir, v) = open("wealth-history");
        let c = conn(&v);
        let old = account(&v, AccountKind::Brokerage, "EUR", 0, c);
        let new = account(&v, AccountKind::Brokerage, "EUR", 0, c);
        depot_value(&v, old, &day_ago(4), 30_000);
        archive(&v, old, 3);
        depot_value(&v, new, &day_ago(1), 20_000);
        let h = v
            .wealth_history(vec![], vec![old, new], vec![], vec![], 5)
            .unwrap();
        let rows: Vec<(i64, u32)> = h
            .iter()
            .map(|p| (p.securities_cents, p.covered_depots))
            .collect();
        // the old depot ends the day before its archive day (-3), the new one starts at -1
        assert_eq!(
            rows,
            vec![(30_000, 1), (0, 0), (0, 0), (20_000, 1), (20_000, 1)]
        );
        // in between the new depot is there without a value: 0 of 1, not 0 of 0
        let totals: Vec<u32> = h.iter().map(|p| p.total_depots).collect();
        assert_eq!(totals, vec![2, 1, 1, 1, 1]);
        assert!(h.iter().all(|p| p.net_cents == p.securities_cents));
    }

    #[test]
    fn an_empty_or_unknown_list_gives_no_days() {
        let (_dir, v) = open("wealth-history");
        assert!(v.asset_items_history(vec![], 0).unwrap().is_empty());
        assert!(v.asset_items_history(vec![9999], 0).unwrap().is_empty());
    }

    #[test]
    fn other_currencies_are_listed_apart_and_never_mixed_into_eur() {
        let (_dir, v) = open("wealth-history");
        let c = conn(&v);
        let giro = account(&v, AccountKind::Checking, "EUR", 100_000, c);
        let usd = account(&v, AccountKind::Checking, "USD", 90_000, c);
        let usd2 = account(&v, AccountKind::Savings, "USD", 10_000, c);
        let chf = account(&v, AccountKind::Brokerage, "CHF", 0, c);
        depot_value(&v, chf, &day_ago(1), 40_000);
        let eur_depot = account(&v, AccountKind::Brokerage, "EUR", 0, c);
        depot_value(&v, eur_depot, &day_ago(1), 40_000);
        let tangible = v.create_tangible_account("Sachwerte".into()).unwrap();
        let bild = item(
            &v,
            tangible,
            2,
            200_000,
            200_000,
            AssetInterpolation::Linear,
        );
        let eur_before = v
            .wealth_history(vec![giro], vec![eur_depot], vec![bild], vec![], 3)
            .unwrap();
        // foreign and misplaced ids in every list: depots and the Sachwerte account in the cash list,
        // the giro in the depot list
        let cash = vec![giro, usd, usd2, chf, eur_depot, tangible];
        let depots = vec![chf, giro, usd, eur_depot];
        let eur = v
            .wealth_history(cash.clone(), depots.clone(), vec![bild], vec![giro], 3)
            .unwrap();
        assert_eq!(eur, eur_before);
        let last = eur.last().unwrap();
        assert_eq!(
            (last.cash_cents, last.securities_cents, last.tangibles_cents),
            (100_000, 40_000, 200_000)
        );
        assert_eq!((last.card_credit_cents, last.liabilities_cents), (0, 0));
        assert_eq!(last.gross_cents, 340_000);
        assert_eq!((last.covered_depots, last.total_depots), (1, 1));

        let other = v
            .wealth_history_other_currencies(cash, depots, vec![bild], vec![], 3)
            .unwrap();
        let codes: Vec<&str> = other.iter().map(|h| h.currency.as_str()).collect();
        assert_eq!(codes, vec!["CHF", "USD"]);
        let (chf_last, usd_last) = (
            other[0].points.last().unwrap(),
            other[1].points.last().unwrap(),
        );
        // the Sachwerte items are EUR: no value in another currency
        assert_eq!(
            (
                chf_last.securities_cents,
                chf_last.cash_cents,
                chf_last.tangibles_cents
            ),
            (40_000, 0, 0)
        );
        assert_eq!((chf_last.covered_depots, chf_last.total_depots), (1, 1));
        assert_eq!(
            (usd_last.cash_cents, usd_last.net_cents),
            (100_000, 100_000)
        );
        assert_eq!(other[1].points.len(), 3);
        // no foreign account in the lists: no entry
        assert!(
            v.wealth_history_other_currencies(vec![giro], vec![], vec![bild], vec![], 3)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn other_currencies_with_a_loan_the_whole_history_and_an_archived_account() {
        let (_dir, v) = open("wealth-history");
        let c = conn(&v);
        let usd = account(&v, AccountKind::Checking, "USD", 90_000, c);
        insert_tx(&v, usd, &day_ago(5), 10_000, "USD", false);
        let old = account(&v, AccountKind::Savings, "USD", 10_000, c);
        archive(&v, old, 2);
        let card = account(&v, AccountKind::CreditCard, "USD", -20_000, c);
        insert_tx(&v, card, &day_ago(3), -5_000, "USD", false);
        let cash = vec![usd, old];
        let h = v
            .wealth_history_other_currencies(cash, vec![], vec![], vec![card], 0)
            .unwrap();
        assert_eq!(h.len(), 1);
        let p = &h[0].points;
        // the day before the oldest booking up to today
        assert_eq!(p.len(), 7);
        assert_eq!(p[0].date, day_ago(6));
        let rows: Vec<(i64, i64, i64)> = p
            .iter()
            .map(|p| (p.cash_cents, p.liabilities_cents, p.net_cents))
            .collect();
        // the archived account ends the day before its archive day (day -2), the card was
        // 5_000 less in debt before its booking
        assert_eq!(
            rows,
            vec![
                (90_000, -15_000, 75_000),
                (100_000, -15_000, 85_000),
                (100_000, -15_000, 85_000),
                (100_000, -20_000, 80_000),
                (90_000, -20_000, 70_000),
                (90_000, -20_000, 70_000),
                (90_000, -20_000, 70_000),
            ]
        );
    }

    #[test]
    fn loans_count_as_liabilities_and_reduce_net() {
        let (_dir, v) = open("wealth-history");
        let c = conn(&v);
        let giro = account(&v, AccountKind::Checking, "EUR", 100_000, c);
        let bank_loan = account(&v, AccountKind::Loan, "EUR", -50_000, c);
        book(&v, bank_loan, &day_ago(1), 1_000);
        let manual = v
            .create_manual_loan(crate::loans::LoanSetup {
                name: "Privatkredit".into(),
                original_cents: None,
                anchor_date: day_ago(1),
                anchor_balance_cents: 8_000,
                interest_rate_ppm: None,
                match_expr: String::new(),
            })
            .unwrap();
        let h = v
            .wealth_history(vec![giro], vec![], vec![], vec![bank_loan, manual], 3)
            .unwrap();
        let rows: Vec<(i64, i64, i64)> = h
            .iter()
            .map(|p| (p.liabilities_cents, p.gross_cents, p.net_cents))
            .collect();
        // the manual loan is unknown before its anchor day; the bank loan walks back over its rate
        assert_eq!(
            rows,
            vec![
                (-51_000, 100_000, 49_000),
                (-58_000, 100_000, 42_000),
                (-58_000, 100_000, 42_000)
            ]
        );
        assert!(h.iter().all(|p| p.card_credit_cents == 0));
    }
}
