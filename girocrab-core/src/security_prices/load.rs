//! „Fehlende Kurse nachladen“: the daily EUR prices of a coin from the price source the app already uses
//! for coins (`crypto::prices`), stored with source `service`. Only on the user's request; a request
//! names the ticker and the day, never quantities or amounts.
//!
//! A run belongs to a ticket ([`Vault::price_load_ticket`]). [`Vault::cancel_price_load`] ends it: when the
//! vault is locked, swapped or restored, and when the user closes the price history. No request starts after
//! that; those under way end unused. The batches stored before stay, also one whose writing had begun.

use std::collections::HashSet;
use std::sync::atomic::Ordering;

use futures_util::{StreamExt, stream};
use jiff::civil::Date;
use rusqlite::Connection;

use super::{NewPrice, SERVICE, coins, history_start, put, stored};
use crate::crypto::prices::{PriceSource, Spot};
use crate::dates::{iso, parse_iso, today};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};
use crate::sync_log::{SyncLogOutcome, SyncLogSource, store_now};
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
    /// Days still to ask for: more than one run takes, a network problem, or further back than a longer
    /// time without any price.
    pub remaining: u32,
    /// Days asked for that the source has no price for, e.g. before the coin was traded there.
    pub without_price: u32,
    /// Where the next run goes on (`before` of [`Vault::load_missing_prices`]), while days remain.
    pub continue_before: Option<String>,
    /// The first network problem.
    pub error: Option<String>,
}

/// The days without a stored price, newest first: from the start of the position, at least a year, to
/// yesterday (today has no final price yet). `before`: only days before this one.
fn missing_days(conn: &Connection, key: &str, before: Option<Date>) -> CoreResult<Vec<Date>> {
    let year = today() - crate::dates::days(MIN_DAYS_BACK);
    let start = history_start(conn, key)?.and_then(|d| parse_iso(&d));
    let first = start.map_or(year, |d| d.min(year));
    let known: HashSet<String> = stored(conn, key)?.into_iter().map(|p| p.date).collect();
    let mut out = Vec::new();
    let mut day = before.map_or(today(), |d| d.min(today()));
    while let Ok(earlier) = day.yesterday()
        && earlier >= first
    {
        day = earlier;
        if !known.contains(&iso(day)) {
            out.push(day);
        }
    }
    Ok(out)
}

/// The marks of deleted prices: day, source and stamp. A deleted day has them only for the sources it had.
fn deletions(conn: &Connection, key: &str) -> CoreResult<HashSet<(String, String, i64)>> {
    let mut q = conn.prepare_cached(
        "SELECT date, source, imported_ms FROM security_prices
         WHERE key IN (?1, ?2) AND price_micros = 0",
    )?;
    let rows = q.query_map(coins::storage_keys(key), |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl Vault {
    fn load_cancelled(&self, ticket: u64) -> bool {
        self.price_loads.load(Ordering::SeqCst) != ticket
    }

    pub(super) async fn load_from(
        &self,
        source: &PriceSource,
        (key, ticker): (&str, &str),
        before: Option<Date>,
        ticket: u64,
    ) -> CoreResult<MissingPricesLoad> {
        let (days, deleted) = {
            let db = self.db()?;
            if self.load_cancelled(ticket) {
                return Ok(MissingPricesLoad::default());
            }
            (missing_days(&db, key, before)?, deletions(&db, key)?)
        };
        let mut out = MissingPricesLoad::default();
        let mut reached = before;
        for batch in days[..days.len().min(MAX_DAYS)].chunks(BATCH) {
            // checked before each request: a cancelled run ends with those under way
            let answers: Vec<_> = stream::iter(batch.iter().copied())
                .map(|day| async move {
                    match self.load_cancelled(ticket) {
                        true => None,
                        false => Some((day, source.price(ticker, Some(day)).await)),
                    }
                })
                .buffered(PARALLEL)
                .collect()
                .await;
            let mut prices = Vec::new();
            let mut unknown = 0;
            let priced;
            for (day, answer) in answers.into_iter().flatten() {
                match answer {
                    // a price below a millionth cannot be stored
                    Ok(Spot::Price(eur)) if eur >= 0.000_001 => {
                        prices.push((iso(day), (eur * 1e6).round() as i64));
                    }
                    Ok(_) => unknown += 1,
                    Err(e) => {
                        out.error.get_or_insert(e.to_string());
                    }
                }
            }
            {
                let db = self.db()?;
                // with the connection held: a restore takes it before it replaces the data
                if self.load_cancelled(ticket) {
                    break;
                }
                let tx = db.unchecked_transaction()?;
                // deleted since the run began, e.g. on another device: stays deleted
                let now = deletions(&tx, key)?;
                let new: HashSet<&str> = now.difference(&deleted).map(|d| d.0.as_str()).collect();
                priced = prices.len();
                prices.retain(|(day, _)| !new.contains(day.as_str()));
                for (day, micros) in &prices {
                    let price = NewPrice {
                        date: day,
                        micros: *micros,
                        currency: "EUR",
                        source: SERVICE,
                        units_date: "",
                    };
                    put(&tx, key, &price)?;
                }
                tx.commit()?;
            }
            out.loaded += count(prices.len());
            out.without_price += count(unknown);
            // a day left out stays open: the next run starts before this batch
            if out.error.is_some() || prices.len() < priced {
                break;
            }
            reached = batch.last().copied();
            // nothing in a whole batch: the source does not know the coin, or not that long ago. The rest is
            // asked for only when the user goes on.
            if unknown == batch.len() && before.is_none() {
                break;
            }
        }
        out.remaining = count(days.len()).saturating_sub(out.loaded + out.without_price);
        out.continue_before = reached.filter(|_| out.remaining > 0).map(iso);
        Ok(out)
    }
}

#[uniffi::export]
impl Vault {
    /// The ticket of a load that starts now, for [`Self::load_missing_prices`]. Taken before the call, so a
    /// cancellation in between counts.
    pub fn price_load_ticket(&self) -> u64 {
        self.price_loads.load(Ordering::SeqCst)
    }

    /// Ends the running load of missing prices. Does not wait for the database.
    pub fn cancel_price_load(&self) {
        self.price_loads.fetch_add(1, Ordering::SeqCst);
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl Vault {
    /// Loads the missing daily EUR prices of a coin (`key`: `crypto:<ticker>`), newest first, up to 1,000
    /// days a run. Imported and typed-in prices stay. Network problems don't fail: the days stay open.
    /// `before`: where the last run ended (`continue_before`), `None` starts with the newest day. `ticket`
    /// is from [`Self::price_load_ticket`]; a cancelled load returns what it had stored.
    pub async fn load_missing_prices(
        &self,
        key: String,
        before: Option<String>,
        ticket: u64,
    ) -> Result<MissingPricesLoad, CoreError> {
        // only a valid ticker goes into a request
        let key = coins::price_key(&key).unwrap_or_default();
        let ticker = coins::ticker(&key).ok_or_else(|| {
            CoreError::invalid(tr(
                "Tageskurse lassen sich nur für Kryptowährungen nachladen.",
            ))
        })?;
        let source = PriceSource::new(self)?;
        let before = before.and_then(|d| parse_iso(&d));
        let result = self
            .load_from(&source, (&key, ticker), before, ticket)
            .await;
        // the log names no ticker: it says what the user holds
        let (outcome, message, loaded) = match &result {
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
                (outcome, message, r.loaded)
            }
            Err(e) => {
                let message = trf("Crypto-Verlauf: {0}", &[&e.to_string()]);
                (SyncLogOutcome::Error, message, 0)
            }
        };
        // checked with the connection held, like the prices: no entry in a closed or restored vault
        if let Ok(db) = self.db()
            && !self.load_cancelled(ticket)
        {
            let _ = store_now(
                &db,
                (None, SyncLogSource::Manual, outcome, &message, loaded),
            );
        }
        result
    }
}
