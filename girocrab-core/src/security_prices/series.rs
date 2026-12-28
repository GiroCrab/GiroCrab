//! The price series of one security for its chart: what a source stated, nothing in between.
//!
//! Stored prices come first ([`super::SOURCE_PRECEDENCE`]). Before and after an imported series
//! of the same currency the bank's price fills the days: the value of the position in a depot fetch
//! divided by its quantity. Not in between: portals restate old prices after a split, the bank does not.
//! Coins know no split: between their loaded prices (service) the bank's fills the days without one. Trades are marks of their own. Nothing is converted, neither currencies nor splits.

use std::collections::HashMap;

use rusqlite::Connection;

use super::coins::{Scope, storage_keys};
use super::{BANK, CURRENT, IMPORT, SecurityPricePoint, lookup_key, stored};
use crate::depot_values::observations::{KIND_POSITION, SOURCE_FETCH};
use crate::error::CoreResult;
use crate::vault::Vault;

/// The purchases or the sales of a security on a day, at their average price (without fees).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SecurityTradeMark {
    pub date: String,
    pub price_micros: i64,
    pub currency: String,
    /// A purchase, else a sale.
    pub buy: bool,
}

/// Value (cents) ÷ quantity in millionths of the currency unit; `None` if that is no price.
fn unit_micros(value_cents: i64, quantity: f64) -> Option<i64> {
    let micros = (value_cents as f64 * 10_000.0 / quantity).round();
    (quantity > 0.0 && micros >= 1.0 && micros < i64::MAX as f64).then_some(micros as i64)
}

/// The bank's price per day and currency; with several fetches or depots the latest fetch counts.
fn bank_prices(conn: &Connection, key: &str) -> CoreResult<Vec<SecurityPricePoint>> {
    let at = Scope::of(conn, key)?;
    let mut q = conn.prepare(&format!(
        "SELECT value_date, currency, value_cents, quantity FROM depot_observations
         WHERE {} AND kind = ?2 AND source = ?3 AND value_cents > 0 AND quantity > 0
           AND currency <> '' AND account_id IN (SELECT id FROM accounts WHERE deleted_ms IS NULL)
         ORDER BY value_date, currency, observed_ms DESC, account_id",
        Scope::OBSERVED
    ))?;
    let rows = q.query_map([&at.positions, KIND_POSITION, SOURCE_FETCH], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
    })?;
    let mut out: Vec<SecurityPricePoint> = Vec::new();
    for row in rows {
        let (date, currency, value, quantity): (String, String, i64, f64) = row?;
        let known = out
            .last()
            .is_some_and(|p| p.date == date && p.currency == currency);
        if let Some(price_micros) = unit_micros(value, quantity).filter(|_| !known) {
            out.push(SecurityPricePoint {
                key: key.to_string(),
                date,
                price_micros,
                currency,
                source: BANK.to_string(),
            });
        }
    }
    Ok(out)
}

/// The first and last day of the imported prices per currency.
fn imported_spans(conn: &Connection, key: &str) -> CoreResult<HashMap<String, (String, String)>> {
    let mut q = conn.prepare(&format!(
        "SELECT currency, MIN(date), MAX(date) FROM {CURRENT} WHERE source = ?3 GROUP BY currency"
    ))?;
    let [first, second] = storage_keys(key);
    let rows = q.query_map([&first, &second, IMPORT], |r| {
        Ok((r.get(0)?, (r.get(1)?, r.get(2)?)))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn series(conn: &Connection, key: &str) -> CoreResult<Vec<SecurityPricePoint>> {
    let mut out = stored(conn, key)?;
    let imported = imported_spans(conn, key)?;
    let mut bank = bank_prices(conn, key)?;
    bank.retain(|b| {
        if let Some((first, last)) = imported.get(&b.currency)
            && (first..=last).contains(&&b.date)
        {
            return false;
        }
        // `stored` is sorted by day, one price each
        out.binary_search_by(|p| p.date.cmp(&b.date))
            .map_or(true, |i| out[i].currency != b.currency)
    });
    out.append(&mut bank);
    out.sort_by(|a, b| (&a.date, &a.currency).cmp(&(&b.date, &b.currency)));
    Ok(out)
}

#[uniffi::export]
impl Vault {
    /// The known prices of `key` (ISIN, `crypto:<ticker>`, or the key of a position without either), oldest first: one per
    /// day and currency. A stored price wins; the bank's (source `bank`) fills other days, but none
    /// between the first and the last imported price of its currency.
    /// Days nobody states a price for are missing.
    pub fn security_price_series(&self, key: String) -> CoreResult<Vec<SecurityPricePoint>> {
        series(&*self.db()?, &lookup_key(&key))
    }

    /// The purchases and sales of `key` in all depots, oldest first: one mark per day,
    /// direction and currency.
    pub fn security_trade_marks(&self, key: String) -> CoreResult<Vec<SecurityTradeMark>> {
        let db = self.db()?;
        let at = Scope::of(&db, &lookup_key(&key))?;
        let mut q = db.prepare(&format!(
            "SELECT booking_date, currency, direction = 'buy', SUM(value_cents), SUM(quantity)
             FROM security_transactions
             WHERE {} AND deleted_ms IS NULL AND direction IN ('buy', 'sell')
               AND value_cents > 0 AND quantity > 0 AND currency <> ''
               AND account_id IN (SELECT id FROM accounts WHERE deleted_ms IS NULL)
             GROUP BY booking_date, currency, direction ORDER BY booking_date, currency, direction",
            Scope::TRADED
        ))?;
        let rows = q.query_map(at.params(), |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (date, currency, buy, value, quantity): (String, String, bool, i64, f64) = row?;
            if let Some(price_micros) = unit_micros(value, quantity) {
                out.push(SecurityTradeMark {
                    date,
                    price_micros,
                    currency,
                    buy,
                });
            }
        }
        Ok(out)
    }
}
