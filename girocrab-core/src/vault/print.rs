//! Booking print and PDF report from the vault (#3066): the rows, KPI shares,
//! accounts and daily balances the report shows, read under one lock, then
//! [`crate::export::render_print_report`].

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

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
                let mut rows = self.list_page_matching_parts(&db, &filter)?.transactions;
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
        let listed = Self::list_accounts_locked(&db)?;
        let accounts = listed
            .into_iter()
            .map(|a| PrintReportAccount {
                known_from: start_balance(&a).map(|s| s.0).unwrap_or_default(),
                id: a.id,
                name: a.name,
                iban: a.iban,
                balance_cents: a.balance_cents,
                balance_date: a.balance_date,
                currency: a.currency,
                owner: a.owner,
            })
            .collect();
        let daily_balances = if request.options.show_daily_balance
            || (request.options.statement_style && !request.options.hide_period_balances)
        {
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

/// End-of-day balances (ISO day → cents) of each account of `rows`, as `balance_history`
/// gives them, from the day before the first booking day (the opening balance, whatever
/// the selection leaves out of that day, #3098) to today. On the booking days after today
/// and the days before them: today's balance plus the bookings up to that day that move it,
/// as the list's running balance counts them (#577). An account with a dated start balance
/// (#212) has no history before that day: the day before ends at the start balance. The
/// report sums the accounts of one currency itself.
fn daily_balances(
    db: &rusqlite::Connection,
    rows: &[PrintReportRow],
) -> Result<HashMap<i64, HashMap<String, i64>>, CoreError> {
    let (ids, first, _) = crate::export::print_rows_span(rows);
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let today = crate::dates::today();
    let today_iso = crate::dates::iso(today);
    let start = crate::dates::parse_iso(&first).map_or(today, |d| d - crate::dates::days(1));
    let days = (crate::dates::days_between(start, today) + 1).clamp(1, i64::from(u32::MAX)) as u32;
    let mut ahead = BTreeSet::new();
    for date in rows
        .iter()
        .map(|r| r.date.as_str())
        .filter(|d| *d > today_iso.as_str())
    {
        ahead.insert(date.to_string());
        let before = crate::dates::parse_iso(date).map(|d| d - crate::dates::days(1));
        if let Some(before) = before.filter(|b| *b > today) {
            ahead.insert(crate::dates::iso(before));
        }
    }
    let starts: HashMap<i64, (String, i64)> = Vault::list_accounts_locked(db)?
        .iter()
        .filter_map(|a| Some((a.id, start_balance(a)?)))
        .collect();
    let mut out = HashMap::new();
    for id in ids {
        let mut eod: HashMap<String, i64> =
            Vault::balance_history_locked(db, vec![id], days, false)?
                .into_iter()
                .map(|p| (p.date, p.balance_cents))
                .collect();
        if let Some((day, cents)) = starts.get(&id)
            && let Some(before) = crate::dates::parse_iso(day).map(|d| d - crate::dates::days(1))
            && before >= start
        {
            eod.entry(crate::dates::iso(before)).or_insert(*cents);
        }
        if let (Some(&now), Some(until)) = (eod.get(&today_iso), ahead.last()) {
            let booked: BTreeMap<String, i64> =
                super::balances::booked_per_day(db, &[id], &today_iso, Some(until))?
                    .into_iter()
                    .collect();
            for day in &ahead {
                let moved: i64 = booked.range(..=day.clone()).map(|(_, c)| c).sum();
                eod.insert(day.clone(), now + moved);
            }
        }
        out.insert(id, eod);
    }
    Ok(out)
}

/// Dated start balance of a computed balance (#212): its day and the balance at its start.
fn start_balance(a: &crate::models::Account) -> Option<(String, i64)> {
    let dated = a.balance_derived && !a.opening_balance_date.is_empty();
    let cents = a.opening_balance_cents.filter(|_| dated)?;
    Some((a.opening_balance_date.clone(), cents))
}

#[cfg(test)]
mod tests;
