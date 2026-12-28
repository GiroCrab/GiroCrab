//! Daily prices of a security, kept apart from the values a depot reports
//! (`docs/adr/0015-price-series-vs-value-history.md`).
//!
//! `security_prices` holds one price per key (ISIN, or `crypto:<ticker>` for a coin, [`coins`]), day and
//! source; a coin with a known ISIN keeps its prices under that ([`coins::storage_keys`]). The file import ([`csv`], [`chart_json`]) writes source `import`, a correction by hand ([`edit`])
//! `manual`, the daily prices of a coin loaded on request ([`load`]) `service`. An import replaces only prices of its own source. When several sources know a day, [`SOURCE_PRECEDENCE`] decides which
//! one is shown. Prices are never converted and enter no sum.

use rusqlite::{Connection, OptionalExtension, params};

use crate::dates::now_ms;
use crate::error::CoreResult;
use crate::vault::Vault;
use coins::{Scope, storage_keys};

mod chart_json;
#[cfg(test)]
mod coin_tests;
pub(crate) mod coins;
pub mod csv;
mod edit;
pub mod load;
pub mod series;
#[cfg(test)]
mod tests;

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS security_prices (
    key          TEXT    NOT NULL,   -- ISIN (upper case), crypto:<ticker> for a coin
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
/// Daily prices of a coin from the price source ([`load`]).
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

/// The prices a series has now, one per day and source; ?1, ?2 = [`storage_keys`]. Under two keys the newer
/// state counts, also a deletion; equal stamps as in [`merge_attached`].
const CURRENT: &str = "(SELECT date, price_micros, currency, source, units_date, imported_ms FROM (
         SELECT *, ROW_NUMBER() OVER (PARTITION BY date, source ORDER BY imported_ms DESC,
             price_micros DESC, currency DESC, units_date DESC) AS nth
         FROM security_prices WHERE key IN (?1, ?2))
     WHERE nth = 1 AND price_micros > 0)";

/// Whether any series still has a price: a removed one leaves a row, and maybe an older one under
/// the other key.
pub(crate) fn any_stored(conn: &Connection) -> CoreResult<bool> {
    let mut keys = conn.prepare("SELECT DISTINCT key FROM security_prices")?;
    let keys: Vec<String> = keys
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut current = conn.prepare(&format!("SELECT EXISTS (SELECT 1 FROM {CURRENT})"))?;
    for key in keys {
        if current.query_row(storage_keys(&lookup_key(&key)), |r| r.get(0))? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A price to store.
struct NewPrice<'a> {
    date: &'a str,
    micros: i64,
    currency: &'a str,
    source: &'a str,
    units_date: &'a str,
}

/// Stores a price, newer than every state of its day and source under both keys of the series, also when
/// this device's clock is behind.
fn put(conn: &Connection, key: &str, p: &NewPrice) -> CoreResult<()> {
    let [first, second] = storage_keys(key);
    conn.prepare_cached(
        "INSERT INTO security_prices(key, date, price_micros, currency, source, units_date, imported_ms)
         VALUES (?1, ?3, ?4, ?5, ?6, ?7, MAX(?8, IFNULL((SELECT MAX(imported_ms) + 1 FROM security_prices
             WHERE key IN (?1, ?2) AND date = ?3 AND source = ?6), 0)))
         ON CONFLICT(key, date, source) DO UPDATE SET
             price_micros = excluded.price_micros, currency = excluded.currency,
             units_date = excluded.units_date, imported_ms = excluded.imported_ms",
    )?
    .execute(params![
        first, second, p.date, p.micros, p.currency, p.source, p.units_date, now_ms()
    ])?;
    Ok(())
}

/// Deletes the prices of a day, of a source or both (`None`: all) from the whole series. What is left is
/// a price of 0, stamped like [`put`]: neither the other key nor another device brings the day back.
fn remove(
    conn: &Connection,
    key: &str,
    date: Option<&str>,
    source: Option<&str>,
) -> CoreResult<()> {
    let [first, second] = storage_keys(key);
    conn.prepare_cached(&format!(
        "INSERT INTO security_prices(key, date, price_micros, currency, source, units_date, imported_ms)
         SELECT ?1, date, 0, currency, source, units_date, MAX(?5, imported_ms + 1) FROM {CURRENT}
         WHERE (?3 IS NULL OR date = ?3) AND (?4 IS NULL OR source = ?4)
         ON CONFLICT(key, date, source) DO UPDATE SET
             price_micros = 0, currency = excluded.currency,
             units_date = excluded.units_date, imported_ms = excluded.imported_ms"
    ))?
    .execute(params![first, second, date, source, now_ms()])?;
    Ok(())
}

/// The stored prices of `key`, one per day (strongest source), oldest first.
fn stored(conn: &Connection, key: &str) -> CoreResult<Vec<SecurityPricePoint>> {
    let mut q = conn.prepare(&format!(
        "SELECT date, price_micros, currency, source FROM {CURRENT} ORDER BY date, source"
    ))?;
    let rows = q.query_map(storage_keys(key), |r| {
        Ok(SecurityPricePoint {
            key: key.to_string(),
            date: r.get(0)?,
            price_micros: r.get(1)?,
            currency: r.get(2)?,
            source: r.get(3)?,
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
    let at = Scope::of(conn, key)?;
    let observed = conn
        .query_row(
            &format!(
                "SELECT currency FROM depot_observations WHERE kind = 'position' AND {}
                 AND currency <> '' AND account_id IN (SELECT id FROM accounts WHERE deleted_ms IS NULL)
                 ORDER BY value_date DESC, observed_ms DESC LIMIT 1",
                Scope::OBSERVED
            ),
            [&at.positions],
            |r| r.get(0),
        )
        .optional()?;
    if observed.is_some() {
        return Ok(observed);
    }
    Ok(conn
        .query_row(
            &format!(
                "SELECT currency FROM security_transactions WHERE {} AND deleted_ms IS NULL
                 AND currency <> '' AND account_id IN (SELECT id FROM accounts WHERE deleted_ms IS NULL)
                 ORDER BY booking_date DESC, id DESC LIMIT 1",
                Scope::TRADED
            ),
            at.params(),
            |r| r.get(0),
        )
        .optional()?)
}

/// The first purchase or depot value of `key`, over all accounts that still count. A fee, tax or
/// dividend proves no holding from that day on; `other` may be a delivery in either direction.
fn history_start(conn: &Connection, key: &str) -> CoreResult<Option<String>> {
    let at = Scope::of(conn, key)?;
    Ok(conn.query_row(
        &format!(
            "SELECT MIN(day) FROM (
                 SELECT value_date AS day, account_id FROM depot_observations
                 WHERE kind = 'position' AND {} AND value_cents > 0
                 UNION ALL
                 SELECT booking_date, account_id FROM security_transactions
                 WHERE {} AND direction = 'buy' AND deleted_ms IS NULL)
             WHERE day <> '' AND account_id IN (SELECT id FROM accounts WHERE deleted_ms IS NULL)",
            Scope::OBSERVED,
            Scope::TRADED
        ),
        at.params(),
        |r| r.get(0),
    )?)
}

/// The key of the series ([`coins::price_key`]), else the name key of a position without one.
fn lookup_key(key: &str) -> String {
    coins::price_key(key).unwrap_or_else(|| key.trim().to_string())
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
    /// The key of the prices of a position: its ISIN, or `crypto:<ticker>` for a coin, the same
    /// in every depot. `position` is its key in one of the depots `account_ids` (`holding_position_key`).
    /// `None`: only its name is known, or its ticker may stand for something else too.
    pub fn security_price_key(
        &self,
        account_ids: Vec<i64>,
        position: String,
    ) -> CoreResult<Option<String>> {
        coins::key_of_position(&*self.db()?, &account_ids, &position)
    }

    /// The currency the holdings value `key` in: that of the latest fetch or import of the
    /// position, else of the latest trade. `None` without any.
    pub fn security_holding_currency(&self, key: String) -> CoreResult<Option<String>> {
        holding_currency(&*self.db()?, &lookup_key(&key))
    }

    /// The first day (`YYYY-MM-DD`) with a purchase or a depot value of `key`: how
    /// far back price data has to reach to cover the position. `None` without any.
    pub fn security_history_start(&self, key: String) -> CoreResult<Option<String>> {
        history_start(&*self.db()?, &lookup_key(&key))
    }

    /// Days with a stored price for `key` and the span they cover.
    pub fn security_price_coverage(&self, key: String) -> CoreResult<PriceCoverage> {
        let prices = stored(&*self.db()?, &lookup_key(&key))?;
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
