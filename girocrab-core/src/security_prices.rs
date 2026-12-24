//! Daily prices of a security, kept apart from the values a depot reports
//! (`docs/adr/0015-price-series-vs-value-history.md`).
//!
//! `security_prices` holds one price per ISIN, day and source. The file import ([`csv`],
//! [`chart_json`]) writes source `import`, a correction by hand ([`edit`]) `manual`; `service` is
//! reserved. An import replaces only prices of its own source. When several sources know a day, [`SOURCE_PRECEDENCE`] decides which
//! one is shown. Prices are never converted and enter no sum.

use rusqlite::{Connection, OptionalExtension};

use crate::error::CoreResult;
use crate::vault::Vault;

mod chart_json;
pub mod csv;
mod edit;
pub mod series;
#[cfg(test)]
mod tests;

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS security_prices (
    key          TEXT    NOT NULL,   -- ISIN (upper case)
    date         TEXT    NOT NULL,   -- YYYY-MM-DD, the day at the exchange
    price_micros INTEGER NOT NULL,   -- millionths of the currency unit; 0 = removed
    currency     TEXT    NOT NULL,   -- ISO code as stated by the source or chosen by the user
    source       TEXT    NOT NULL,   -- manual | import | service | bank
    units_date   TEXT    NOT NULL DEFAULT '', -- the price is in the units (splits) of this day; '' = unknown
    imported_ms  INTEGER NOT NULL,   -- newest import wins on merge
    PRIMARY KEY (key, date, source)
) WITHOUT ROWID;
";

/// Prices the user typed in ([`edit`]).
const MANUAL: &str = "manual";
/// The source of prices read from a file.
const IMPORT: &str = "import";
/// Prices of an online service (reserved).
const SERVICE: &str = "service";
/// The bank's price; today derived from the depot fetches ([`series`]), not stored.
const BANK: &str = "bank";

/// Which source wins on a day several of them know; the first is the strongest, an unknown one
/// (written by a newer version) the weakest. A bank's price is not restated after a split and may
/// come from another exchange, so it only fills days nobody else knows.
const SOURCE_PRECEDENCE: [&str; 4] = [MANUAL, IMPORT, SERVICE, BANK];

/// A price of a security on a day.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SecurityPricePoint {
    pub key: String,
    pub date: String,
    pub price_micros: i64,
    pub currency: String,
    pub source: String,
}

/// What is stored for a security: days with a price (any source) and their span.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PriceCoverage {
    pub days: u32,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    /// Currencies of the stored prices (normally one).
    pub currencies: Vec<String>,
}

fn rank(source: &str) -> usize {
    SOURCE_PRECEDENCE
        .iter()
        .position(|s| *s == source)
        .unwrap_or(SOURCE_PRECEDENCE.len())
}

/// The stored prices of `key`, one per day (strongest source), oldest first.
fn stored(conn: &Connection, key: &str) -> CoreResult<Vec<SecurityPricePoint>> {
    let mut q = conn.prepare(
        "SELECT key, date, price_micros, currency, source FROM security_prices
         WHERE key = ?1 AND price_micros > 0 ORDER BY date, source",
    )?;
    let rows = q.query_map([key], |r| {
        Ok(SecurityPricePoint {
            key: r.get(0)?,
            date: r.get(1)?,
            price_micros: r.get(2)?,
            currency: r.get(3)?,
            source: r.get(4)?,
        })
    })?;
    let mut out: Vec<SecurityPricePoint> = Vec::new();
    for p in rows {
        let p = p?;
        match out.last_mut().filter(|last| last.date == p.date) {
            Some(last) if rank(&p.source) < rank(&last.source) => *last = p,
            Some(_) => {}
            None => out.push(p),
        }
    }
    Ok(out)
}

/// The currency of the newest position observation, else of the newest trade. A deleted account keeps
/// its rows, but they no longer count.
fn holding_currency(conn: &Connection, key: &str) -> CoreResult<Option<String>> {
    for sql in [
        "SELECT currency FROM depot_observations WHERE kind = 'position' AND position = ?1
         AND currency <> '' AND account_id IN (SELECT id FROM accounts WHERE deleted_ms IS NULL)
         ORDER BY value_date DESC, observed_ms DESC LIMIT 1",
        "SELECT currency FROM security_transactions WHERE isin = ?1 AND deleted_ms IS NULL
         AND currency <> '' AND account_id IN (SELECT id FROM accounts WHERE deleted_ms IS NULL)
         ORDER BY booking_date DESC, id DESC LIMIT 1",
    ] {
        let found = conn.query_row(sql, [key], |r| r.get(0)).optional()?;
        if found.is_some() {
            return Ok(found);
        }
    }
    Ok(None)
}

/// The first purchase or depot value of `key`, over all accounts that still count. A fee, tax or
/// dividend proves no holding from that day on; `other` may be a delivery in either direction.
fn history_start(conn: &Connection, key: &str) -> CoreResult<Option<String>> {
    Ok(conn.query_row(
        "SELECT MIN(day) FROM (
             SELECT value_date AS day, account_id FROM depot_observations
             WHERE kind = 'position' AND position = ?1 AND value_cents > 0
             UNION ALL
             SELECT booking_date, account_id FROM security_transactions
             WHERE isin = ?1 AND direction = 'buy' AND deleted_ms IS NULL)
         WHERE day <> '' AND account_id IN (SELECT id FROM accounts WHERE deleted_ms IS NULL)",
        [key],
        |r| r.get(0),
    )?)
}

/// Merge with another device's vault (attached as `other`): the newest import per
/// `(key, date, source)` wins. Equal stamps are broken by price, currency and units (the greater one), so
/// both devices end up with the same row; a removed price (0) loses such a tie.
pub(crate) fn merge_attached(conn: &Connection) -> CoreResult<()> {
    conn.execute_batch(
        "INSERT INTO security_prices(key, date, price_micros, currency, source, units_date, imported_ms)
         SELECT key, date, price_micros, currency, source, units_date, imported_ms
         FROM other.security_prices WHERE true
         ON CONFLICT(key, date, source) DO UPDATE SET
             price_micros = excluded.price_micros, currency = excluded.currency,
             units_date = excluded.units_date, imported_ms = excluded.imported_ms
         WHERE (excluded.imported_ms, excluded.price_micros, excluded.currency,
                excluded.units_date) > (imported_ms, price_micros, currency, units_date);",
    )?;
    Ok(())
}

#[uniffi::export]
impl Vault {
    /// The currency the holdings value `key` (ISIN) in: that of the latest fetch or import of the
    /// position, else of the latest trade. `None` without any.
    pub fn security_holding_currency(&self, key: String) -> CoreResult<Option<String>> {
        holding_currency(&*self.db()?, &key.trim().to_uppercase())
    }

    /// The first day (`YYYY-MM-DD`) with a purchase or a depot value of `key` (ISIN): how
    /// far back price data has to reach to cover the position. `None` without any.
    pub fn security_history_start(&self, key: String) -> CoreResult<Option<String>> {
        history_start(&*self.db()?, &key.trim().to_uppercase())
    }

    /// Days with a stored price for `key` (ISIN) and the span they cover.
    pub fn security_price_coverage(&self, key: String) -> CoreResult<PriceCoverage> {
        let prices = stored(&*self.db()?, &key.trim().to_uppercase())?;
        let mut currencies: Vec<String> = prices.iter().map(|p| p.currency.clone()).collect();
        currencies.sort();
        currencies.dedup();
        Ok(PriceCoverage {
            days: u32::try_from(prices.len()).unwrap_or(u32::MAX),
            date_from: prices.first().map(|p| p.date.clone()),
            date_to: prices.last().map(|p| p.date.clone()),
            currencies,
        })
    }
}
