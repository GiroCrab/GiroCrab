//! Backfill of the value history of a crypto depot: the days a depot has no value (a gap, see
//! `depot_values::coverage`) are estimated from the daily EUR price of each ticker held, times
//! today's quantity. The values are stored as observations of the source `prices` and derived with
//! quality `estimated`; a fetched or imported value of the same day always wins. A request names
//! only the ticker and the day, never quantities.

use std::collections::HashMap;

use jiff::civil::Date;
use rusqlite::Connection;

use super::NEWEST_OF_TICKER;
use super::prices::{Spot, client, fetch_spot_at};
use crate::depot_values::observations::{KIND_TOTAL, ObservedValue, SOURCE_PRICES, record_as};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};
use crate::sync_log::SyncLogOutcome;
use crate::vault::Vault;

/// Days one run asks prices for (newest gaps first): each day is one request per ticker.
const MAX_DAYS: usize = 60;

/// What [`Vault::backfill_crypto_history`] did.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CryptoBackfill {
    /// Days that got an estimated value.
    pub filled_days: u32,
    /// Days of gaps still without a value (more than one run asks for, or no price).
    pub remaining_days: u32,
    /// Tickers the price source does not know.
    pub unknown: Vec<String>,
    /// The first network problem.
    pub error: Option<String>,
}

/// What a run needs: the tickers held with their quantity and the days to estimate.
#[derive(Debug, PartialEq)]
struct Plan {
    holdings: Vec<(String, f64)>,
    /// `YYYY-MM-DD`, newest first, at most [`MAX_DAYS`].
    days: Vec<String>,
    /// All days of the depot's gaps.
    gap_days: u32,
}

/// Tickers and quantities of a crypto depot: its crypto positions, else (a depot of fetched
/// holdings) the holdings, each confirmed direct crypto with a ticker. A holding without one
/// (e.g. only an ISIN) is an error: a total without it would be too low.
fn held(conn: &Connection, account_id: i64) -> CoreResult<Vec<(String, f64)>> {
    let mut q = conn.prepare(&format!(
        "SELECT symbol, quantity FROM crypto_positions p
          WHERE account_id = ?1 AND deleted_ms IS NULL AND {NEWEST_OF_TICKER} ORDER BY symbol"
    ))?;
    let own: Vec<(String, f64)> = q
        .query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    if !own.is_empty() {
        return Ok(own);
    }
    let mut q = conn.prepare(
        "SELECT upper(trim(COALESCE(h.wkn, ''))), h.quantity, COALESCE(c.direct_crypto, 0) FROM holdings h
           LEFT JOIN holding_classifications c ON c.holding_id = h.id
          WHERE h.account_id = ?1 AND h.quantity > 0
          ORDER BY 1",
    )?;
    let rows: Vec<(String, f64, bool)> = q
        .query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    if rows
        .iter()
        .any(|(ticker, _, direct)| ticker.is_empty() || !direct)
    {
        return Err(CoreError::invalid(tr(
            "Nicht jede Position des Depots hat ein Kürzel mit Tageskurs; fehlende Kurse lassen sich nicht nachladen.",
        )));
    }
    Ok(rows.into_iter().map(|(t, q, _)| (t, q)).collect())
}

fn plan(conn: &Connection, account_id: i64) -> CoreResult<Plan> {
    let Some(row) = crate::depot_values::depot_row(conn, account_id)? else {
        return Err(CoreError::NotFound {
            what: tr("Depot").into(),
        });
    };
    if row.currency != "EUR" {
        return Err(CoreError::invalid(tr(
            "Fehlende Kurse lassen sich nur für Depots in Euro nachladen.",
        )));
    }
    let holdings = held(conn, account_id)?;
    let mut days = Vec::new();
    if !holdings.is_empty() {
        let cov = crate::depot_values::coverage::depot_coverage(
            conn,
            account_id,
            String::new(),
            row.currency,
            crate::dates::today(),
        )?;
        for g in &cov.gaps {
            let (Some(from), Some(to)) = (
                crate::dates::parse_iso(&g.from),
                crate::dates::parse_iso(&g.to),
            ) else {
                continue;
            };
            let mut d: Date = from;
            while d <= to {
                days.push(crate::dates::iso(d));
                let Ok(next) = d.tomorrow() else { break };
                d = next;
            }
        }
    }
    days.sort_unstable_by(|a, b| b.cmp(a));
    let gap_days = days.len() as u32;
    days.truncate(MAX_DAYS);
    Ok(Plan {
        holdings,
        days,
        gap_days,
    })
}

fn noon_ms(day: &str) -> i64 {
    crate::dates::parse_iso(day)
        .and_then(|d| jiff::tz::TimeZone::UTC.to_timestamp(d.at(12, 0, 0, 0)).ok())
        .map_or(0, |t| t.as_millisecond())
}

/// Stores the estimated total of each day all tickers have a price for; derives the depot again.
/// Returns the days stored.
fn apply(
    conn: &Connection,
    account_id: i64,
    plan: &Plan,
    prices: &HashMap<(String, String), f64>,
) -> CoreResult<u32> {
    let mut rows = Vec::new();
    for day in &plan.days {
        let mut cents: i64 = 0;
        let mut complete = true;
        for (symbol, quantity) in &plan.holdings {
            match prices.get(&(symbol.clone(), day.clone())) {
                Some(p) => {
                    cents = super::value_cents(*quantity, *p)?
                        .checked_add(cents)
                        .filter(|c| c.abs() <= super::MAX_VALUE_CENTS)
                        .ok_or_else(super::too_large)?;
                }
                None => complete = false,
            }
        }
        if complete && cents > 0 {
            rows.push(ObservedValue {
                kind: KIND_TOTAL,
                position: String::new(),
                source_ref: String::new(),
                name: String::new(),
                currency: "EUR".into(),
                // the day's noon: the same estimate twice is one row
                observed_ms: noon_ms(day),
                value_date: day.clone(),
                value_cents: cents,
            });
        }
    }
    if rows.is_empty() {
        return Ok(0);
    }
    let added = record_as(conn, account_id, SOURCE_PRICES, &rows)?;
    crate::depot_values::rebuild(conn, account_id, None)?;
    Ok(added)
}

#[uniffi::export(async_runtime = "tokio")]
impl Vault {
    /// Estimates the days a crypto depot has no value for (its gaps, newest first, up to 60 days a
    /// run) from the daily EUR prices and today's quantities. Fetched or imported values stay
    /// as they are. Network problems don't fail: the days stay open.
    pub async fn backfill_crypto_history(
        &self,
        account_id: i64,
    ) -> Result<CryptoBackfill, CoreError> {
        // bound first: the vault guard is gone before a failure is logged
        let planned = self.db().and_then(|db| plan(&db, account_id));
        let plan = planned.map_err(|e| self.backfill_failed(e))?;
        let mut out = CryptoBackfill {
            remaining_days: plan.gap_days,
            ..Default::default()
        };
        if plan.days.is_empty() {
            return Ok(out);
        }
        let client = client()?;
        let mut prices = HashMap::new();
        'tickers: for (symbol, _) in &plan.holdings {
            for day in &plan.days {
                match fetch_spot_at(&client, symbol, Some(day)).await {
                    Ok(Spot::Price(p)) => {
                        prices.insert((symbol.clone(), day.clone()), p);
                    }
                    Ok(Spot::Unknown) => {
                        out.unknown.push(symbol.clone());
                        continue 'tickers;
                    }
                    Err(e) => {
                        out.error.get_or_insert(e.to_string());
                        continue 'tickers;
                    }
                }
            }
        }
        let stored = (|| {
            let db = self.db()?;
            let tx = db.unchecked_transaction()?;
            let n = apply(&tx, account_id, &plan, &prices)?;
            tx.commit()?;
            Ok::<_, CoreError>(n)
        })();
        match stored {
            Ok(n) => {
                out.filled_days = n;
                out.remaining_days = plan.gap_days.saturating_sub(n);
                let message = trf("Crypto-Verlauf: Kurse für {0} Tage nachgeladen", &[&n]);
                let outcome = match (&out.error, out.unknown.is_empty(), n) {
                    (None, true, _) => SyncLogOutcome::Ok,
                    (_, _, 0) => SyncLogOutcome::Error,
                    _ => SyncLogOutcome::Partial,
                };
                self.log_price_fetch(outcome, message, n);
                Ok(out)
            }
            // logged once the transaction is done and the vault free again
            Err(e) => Err(self.backfill_failed(e)),
        }
    }
}

impl Vault {
    /// A run that failed goes into the Abrufprotokoll as an error.
    fn backfill_failed(&self, e: CoreError) -> CoreError {
        let message = trf("Crypto-Verlauf: {0}", &[&e.to_string()]);
        self.log_price_fetch(SyncLogOutcome::Error, message, 0);
        e
    }
}

#[cfg(test)]
mod tests;
