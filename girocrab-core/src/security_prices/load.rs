//! „Fehlende Kurse nachladen“: the daily EUR prices of a coin from the price source the app already uses
//! for coins (`crypto::prices`), stored with source `service`. Only on the user's request; a request
//! names the ticker and the day, never quantities or amounts.

use futures_util::{StreamExt, stream};
use jiff::civil::Date;
use rusqlite::{Connection, params};

use super::{SERVICE, coins, history_start, stored};
use crate::crypto::prices::{PriceSource, Spot};
use crate::dates::{iso, now_ms, parse_iso, today};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};
use crate::sync_log::SyncLogOutcome;
use crate::vault::Vault;

/// A series reaches back at least this far, also for a position that is new.
const MIN_DAYS_BACK: i64 = 365;
/// Days one run asks for, newest first: each is a request of its own.
const MAX_DAYS: usize = 1_000;
/// Stored after each batch, so a run that ends early keeps what it has.
const BATCH: usize = 40;
const PARALLEL: usize = 8;

/// What [`Vault::load_missing_prices`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MissingPricesLoad {
    /// Days that got a price.
    pub loaded: u32,
    /// Days still to load: more than one run asks for, or a network problem.
    pub remaining: u32,
    /// Days the source has no price for, e.g. before the coin was traded there.
    pub without_price: u32,
    /// The first network problem.
    pub error: Option<String>,
}

/// The days without a stored price, newest first: from the start of the position, at least a year, to
/// yesterday (today has no final price yet).
fn missing_days(conn: &Connection, key: &str) -> CoreResult<Vec<Date>> {
    let year = today() - crate::dates::days(MIN_DAYS_BACK);
    let start = history_start(conn, key)?.and_then(|d| parse_iso(&d));
    let first = start.map_or(year, |d| d.min(year));
    let known: std::collections::HashSet<String> =
        stored(conn, key)?.into_iter().map(|p| p.date).collect();
    let mut out = Vec::new();
    let mut day = today();
    while let Ok(before) = day.yesterday()
        && before >= first
    {
        day = before;
        if !known.contains(&iso(day)) {
            out.push(day);
        }
    }
    Ok(out)
}

fn put(conn: &Connection, key: &str, prices: &[(Date, i64)]) -> CoreResult<()> {
    // newer than a deleted price of the day, also when this device's clock is behind
    let mut q = conn.prepare(
        "INSERT INTO security_prices(key, date, price_micros, currency, source, imported_ms)
         VALUES (?1, ?2, ?3, 'EUR', ?4, ?5)
         ON CONFLICT(key, date, source) DO UPDATE SET
             price_micros = excluded.price_micros, currency = excluded.currency,
             imported_ms = MAX(excluded.imported_ms, imported_ms + 1)",
    )?;
    for (day, micros) in prices {
        q.execute(params![key, iso(*day), micros, SERVICE, now_ms()])?;
    }
    Ok(())
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl Vault {
    pub(super) async fn load_from(
        &self,
        source: &PriceSource,
        key: &str,
        ticker: &str,
    ) -> CoreResult<MissingPricesLoad> {
        let days = missing_days(&*self.db()?, key)?;
        let mut out = MissingPricesLoad::default();
        let mut asked = 0;
        for batch in days[..days.len().min(MAX_DAYS)].chunks(BATCH) {
            let answers: Vec<_> = stream::iter(batch.iter().copied())
                .map(|day| async move { (day, source.price(ticker, Some(day)).await) })
                .buffered(PARALLEL)
                .collect()
                .await;
            let mut prices = Vec::new();
            let mut unknown = 0;
            for (day, answer) in answers {
                match answer {
                    // a price below a millionth cannot be stored
                    Ok(Spot::Price(eur)) if eur >= 0.000_001 => {
                        prices.push((day, (eur * 1e6).round() as i64));
                    }
                    Ok(_) => unknown += 1,
                    Err(e) => {
                        out.error.get_or_insert(e.to_string());
                    }
                }
            }
            {
                let db = self.db()?;
                let tx = db.unchecked_transaction()?;
                put(&tx, key, &prices)?;
                tx.commit()?;
            }
            asked += batch.len();
            out.loaded += count(prices.len());
            out.without_price += count(unknown);
            if out.error.is_some() {
                break;
            }
            // nothing in a whole batch: the source does not know the coin, or not that long ago
            if unknown == batch.len() {
                out.without_price += count(days.len() - asked);
                break;
            }
        }
        out.remaining = count(days.len()).saturating_sub(out.loaded + out.without_price);
        Ok(out)
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl Vault {
    /// Loads the missing daily EUR prices of a coin (`key`: `crypto:<ticker>`), newest first, up to 1,000
    /// days a run. Imported and typed-in prices stay. Network problems don't fail: the days stay open.
    pub async fn load_missing_prices(&self, key: String) -> Result<MissingPricesLoad, CoreError> {
        let key = super::lookup_key(&key);
        let ticker = coins::ticker(&key).ok_or_else(|| {
            CoreError::invalid(tr(
                "Tageskurse lassen sich nur für Kryptowährungen nachladen.",
            ))
        })?;
        let source = PriceSource::new(self)?;
        let result = self.load_from(&source, &key, ticker).await;
        // the log names no ticker: it says what the user holds
        match &result {
            Ok(r) => {
                let outcome = match (&r.error, r.loaded) {
                    (None, _) => SyncLogOutcome::Ok,
                    (Some(_), 0) => SyncLogOutcome::Error,
                    _ => SyncLogOutcome::Partial,
                };
                let message = trf(
                    "Crypto-Verlauf: Kurse für {0} Tage nachgeladen",
                    &[&r.loaded],
                );
                self.log_price_fetch(outcome, message, r.loaded);
            }
            Err(e) => {
                let message = trf("Crypto-Verlauf: {0}", &[&e.to_string()]);
                self.log_price_fetch(SyncLogOutcome::Error, message, 0);
            }
        }
        result
    }
}
