//! Booking print and PDF report from the vault (#3066): the rows, KPI shares,
//! accounts and daily balances the report shows, read under one lock, then
//! [`crate::export::render_print_report`].

use std::collections::{HashMap, HashSet};

use super::Vault;
use crate::error::CoreError;
use crate::export::{BookingPrintReport, BookingPrintRequest, PrintReportAccount, PrintReportData};
use crate::export::{PrintReportRow, render_booking_print};

#[uniffi::export]
impl Vault {
    /// Builds the print or PDF report of the bookings `request.filter` matches (as
    /// `list_transactions` lists them, split shares narrowed by the filter), narrowed to
    /// `request.booking_ids`. Enriches every row: never call it for a count.
    pub fn print_booking_report(
        &self,
        request: BookingPrintRequest,
    ) -> Result<BookingPrintReport, CoreError> {
        let db = self.db()?;
        let mut filter = request.filter.clone();
        filter.limit = 0;
        filter.offset = 0;
        filter.with_balances = false;
        let mut bookings = match request.booking_ids.as_deref() {
            Some([]) => Vec::new(),
            ids => {
                let mut rows = self.list_page_full(&db, &filter)?.transactions;
                if let Some(ids) = ids {
                    // a set: "select all" on a long list would compare every row with every id
                    let ids: HashSet<i64> = ids.iter().copied().collect();
                    rows.retain(|b| ids.contains(&b.id));
                }
                rows
            }
        };
        let ids: Vec<i64> = bookings.iter().map(|b| b.id).collect();
        let kpi: HashMap<i64, _> = self
            .kpi_shares_locked(&db, &ids, filter)?
            .into_iter()
            .map(|k| (k.booking_id, k))
            .collect();
        let rows: Vec<PrintReportRow> = std::mem::take(&mut bookings)
            .into_iter()
            .map(|b| {
                let share = kpi.get(&b.id);
                PrintReportRow::from_booking(b, share, request.options.first_line_only)
            })
            .collect();
        let accounts = Self::list_accounts_locked(&db)?
            .into_iter()
            .map(|a| PrintReportAccount {
                id: a.id,
                name: a.name,
                iban: a.iban,
                balance_cents: a.balance_cents,
                balance_date: a.balance_date,
                currency: a.currency,
                owner: a.owner,
            })
            .collect();
        let daily_balances =
            if request.options.show_daily_balance || request.options.statement_style {
                daily_balances(&db, &rows)?
            } else {
                HashMap::new()
            };
        drop(db);
        let data = PrintReportData {
            title: request.title.clone(),
            period_label: request.period_label.clone(),
            filter_notes: request.filter_notes.clone(),
            rows,
            accounts,
            daily_balances,
            generated_date: request.generated_date.clone(),
            generated_time: request.generated_time.clone(),
            logo_url: request.logo_url.clone(),
        };
        Ok(render_booking_print(data, &request))
    }
}

/// End-of-day balances from the earliest printed day to today, per account of `rows`
/// and combined (key 0), as `balance_history` gives them.
fn daily_balances(
    db: &rusqlite::Connection,
    rows: &[PrintReportRow],
) -> Result<HashMap<i64, HashMap<String, i64>>, CoreError> {
    let (ids, first, _) = crate::export::print_rows_span(rows);
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let today = crate::dates::today();
    let start = crate::dates::parse_iso(&first).unwrap_or(today);
    let days = (crate::dates::days_between(start, today) + 1).clamp(1, i64::from(u32::MAX)) as u32;
    let history = |ids: Vec<i64>| -> Result<HashMap<String, i64>, CoreError> {
        Ok(Vault::balance_history_locked(db, ids, days, false)?
            .into_iter()
            .map(|p| (p.date, p.balance_cents))
            .collect())
    };
    let mut out = HashMap::from([(0, history(ids.clone())?)]);
    for id in ids {
        out.insert(id, history(vec![id])?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
