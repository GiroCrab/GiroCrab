//! Wealth histories for "Vermögen" (#3728). This first part is the Sachwerte sum.
//!
//! No valuation of its own: each item is valued by [`crate::assets::item_value_series`]
//! (`value_at` per item, with the item's own interpolation setting), under one lock.
//!
//! EUR only (#569): items in Sachwerte accounts of another currency do not count.

use jiff::civil::Date;

use crate::error::CoreError;
use crate::models::{Account, DailyBalance};
use crate::vault::Vault;

#[uniffi::export]
impl Vault {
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

#[cfg(test)]
mod tests {
    use crate::assets::{AssetInterpolation, AssetItemSetup, MANUAL_SOURCE};
    use crate::test_support::{day_ago, open};
    use crate::vault::Vault;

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
    }

    #[test]
    fn an_empty_or_unknown_list_gives_no_days() {
        let (_dir, v) = open("wealth-history");
        assert!(v.asset_items_history(vec![], 0).unwrap().is_empty());
        assert!(v.asset_items_history(vec![9999], 0).unwrap().is_empty());
    }
}
