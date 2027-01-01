//! Booking print and PDF report (GitHub #3066): the stylesheet and paginator every
//! platform puts into the report HTML, and the HTML builder itself
//! ([`render_print_report`]), a pure function of the prepared rows and accounts.
//!
//! The Swift `PrintReportBuilder` was the reference: for the same input and a German
//! format description the builder writes the same HTML byte for byte. Amounts and
//! dates follow the [`PrintReportFormat`] the platform passes; the statement style
//! ("Umsatzliste") is always German.

mod format;
mod html;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use crate::models::{Booking, BookingFilter, BookingKpiShare, BookingPart};

use html::printed_rows;
pub use html::render_print_report;

const REPORT_CSS: &str = include_str!("print/report.css");
const PAGINATOR_JS: &str = include_str!("print/paginator.js");

/// Stylesheet and paginator body of the print report.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PrintReportAssets {
    /// Content of the `<style>` element.
    pub css: String,
    /// Paginator script after its variable line, ending with `})();`.
    pub paginator: String,
}

/// The files end with a newline; the report HTML has none after them.
pub fn print_report_assets() -> PrintReportAssets {
    PrintReportAssets {
        css: REPORT_CSS.trim_end().to_string(),
        paginator: PAGINATOR_JS.trim_end().to_string(),
    }
}

/// Which bookings to print, by the sign of the amount shown for them
/// (`shown_cents`, else `amount_cents`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PrintReportDirection {
    All,
    Income,
    Expenses,
}

impl PrintReportDirection {
    /// Whether a row showing `cents` is printed.
    pub fn includes(self, cents: i64) -> bool {
        match self {
            Self::All => true,
            Self::Income => cents > 0,
            Self::Expenses => cents < 0,
        }
    }

    /// Name of the filter in the report header.
    pub fn title(self) -> &'static str {
        use crate::i18n::tr;
        match self {
            Self::All => tr("Einnahmen und Ausgaben"),
            Self::Income => tr("Nur Einnahmen"),
            Self::Expenses => tr("Nur Ausgaben"),
        }
    }
}

/// Where the GiroCrab logo appears on the printout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PrintReportLogo {
    Off,
    Header,
    Watermark,
}

/// Choices of the print dialog (the platforms keep and persist their own copy).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PrintReportOptions {
    pub show_category: bool,
    pub show_note: bool,
    pub show_totals: bool,
    pub group_by_account: bool,
    pub show_current_balance: bool,
    pub show_daily_balance: bool,
    pub first_line_only: bool,
    pub direction: PrintReportDirection,
    pub newest_first: bool,
    pub logo: PrintReportLogo,
    /// Statement export ("Umsatzliste"): German dates and amounts, owner and IBAN in
    /// the header, opening and closing balance, no totals.
    pub statement_style: bool,
    /// Omit the opening and closing balances from a statement (independent of daily balances).
    #[cfg_attr(feature = "serde", serde(default))]
    pub hide_period_balances: bool,
}

impl Default for PrintReportOptions {
    fn default() -> Self {
        Self {
            show_category: true,
            show_note: true,
            show_totals: true,
            group_by_account: false,
            show_current_balance: true,
            show_daily_balance: false,
            first_line_only: false,
            direction: PrintReportDirection::All,
            newest_first: true,
            logo: PrintReportLogo::Header,
            statement_style: false,
            hide_period_balances: false,
        }
    }
}

/// Paper size in millimetres; the paginator lays out pages of this size.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PrintReportPaper {
    pub width_mm: f64,
    pub height_mm: f64,
}

impl Default for PrintReportPaper {
    /// A4 portrait.
    fn default() -> Self {
        Self {
            width_mm: 210.0,
            height_mm: 297.0,
        }
    }
}

/// How the platform writes numbers and dates in the user's region. The currency
/// symbol comes from the core's own short table.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PrintReportFormat {
    /// "," in German, "." in English.
    pub decimal_separator: String,
    /// "." in German, "," in English.
    pub grouping_separator: String,
    /// Symbol in front of the amount ("€1.00") instead of after it ("1,00 €").
    pub symbol_before: bool,
    /// Between symbol and amount: "\u{a0}" in German, "" in English. With "", a
    /// symbol of letters ("CHF") still gets a no-break space, as the platforms do.
    pub symbol_separator: String,
    /// Day pattern with the tokens `dd`, `MM` and `yyyy`, e.g. "dd.MM.yyyy" or
    /// "MM/dd/yyyy" (what the template `ddMMyyyy` gives in the user's region).
    pub date_pattern: String,
    /// Language code for `<html lang>`, e.g. "de".
    pub language: String,
}

impl PrintReportFormat {
    /// German (de_DE): "−1.234,56 €", "09.11.2026". The statement style always uses it.
    pub fn german() -> Self {
        Self {
            decimal_separator: ",".into(),
            grouping_separator: ".".into(),
            symbol_before: false,
            symbol_separator: "\u{a0}".into(),
            date_pattern: "dd.MM.yyyy".into(),
            language: "de".into(),
        }
    }
}

/// One booking as the printout needs it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrintReportRow {
    pub id: i64,
    pub account_id: i64,
    pub account_name: String,
    /// ISO day.
    pub date: String,
    pub amount_cents: i64,
    /// ISO code; "" means EUR.
    pub currency: String,
    /// Merchant name, else counterparty.
    pub counterparty: String,
    pub purpose: String,
    pub category: String,
    pub note: String,
    /// What the booking adds to the income / expense tiles (ADR 0003: the role of the
    /// category decides, never the sign); `expense_cents` is negative for spending.
    pub income_cents: i64,
    pub expense_cents: i64,
    /// Filtered share of a split booking when a filter narrows it (#1662).
    pub shown_cents: Option<i64>,
    /// Split parts in their stored order (#1662), only those the filter keeps; empty for
    /// ordinary bookings.
    pub parts: Vec<BookingPart>,
}

impl PrintReportRow {
    /// Amount counted and printed: the filtered share when narrowed, else the whole amount.
    pub fn display_amount_cents(&self) -> i64 {
        self.shown_cents.unwrap_or(self.amount_cents)
    }
}

/// Account header data.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrintReportAccount {
    pub id: i64,
    pub name: String,
    pub iban: String,
    pub balance_cents: i64,
    /// ISO day of the balance.
    pub balance_date: String,
    pub currency: String,
    pub owner: String,
    /// Day of a dated start balance (#212): the balance is known from that day on; "" =
    /// throughout. Summed with other accounts, the account adds nothing before it.
    pub known_from: String,
}

/// Everything one printout shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrintReportData {
    /// Sidebar selection, e.g. "Girokonto" or "Übersicht".
    pub title: String,
    /// Period label, e.g. "Letzter Monat".
    pub period_label: String,
    /// Active list filters to name in the header.
    pub filter_notes: Vec<String>,
    /// Selected bookings in any order; the builder filters and sorts them.
    pub rows: Vec<PrintReportRow>,
    pub accounts: Vec<PrintReportAccount>,
    /// End-of-day balances (ISO day → cents) per account id, from the day before the
    /// first booking day on; the report sums the printed accounts per currency.
    pub daily_balances: HashMap<i64, HashMap<String, i64>>,
    /// ISO day the report was made.
    pub generated_date: String,
    /// Time of day, already formatted by the platform ("21:45").
    pub generated_time: String,
    /// Logo image URL (a data URI on Apple, `qrc:` on Linux); `None` = no logo.
    pub logo_url: Option<String>,
}

/// A printout or PDF report of bookings, read from the vault (`Vault::print_booking_report`).
#[derive(Debug, Clone, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BookingPrintRequest {
    /// The list's filter; `limit` and `offset` are ignored.
    pub filter: BookingFilter,
    /// The ticked bookings; `None` prints everything the filter matches, an empty
    /// list prints none.
    pub booking_ids: Option<Vec<i64>>,
    pub options: PrintReportOptions,
    pub paper: PrintReportPaper,
    pub format: PrintReportFormat,
    /// Sidebar selection, e.g. "Girokonto"; the statement style names it itself.
    pub title: String,
    /// Period label, e.g. "Letzter Monat"; the statement style uses the bookings' days.
    pub period_label: String,
    /// Active list filters to name in the header.
    pub filter_notes: Vec<String>,
    /// ISO day the report is made.
    pub generated_date: String,
    /// Time of day, already formatted by the platform ("21:45").
    pub generated_time: String,
    /// Logo image URL; `None` = no logo.
    pub logo_url: Option<String>,
}

impl Default for BookingPrintRequest {
    fn default() -> Self {
        Self {
            filter: BookingFilter::default(),
            booking_ids: None,
            options: PrintReportOptions::default(),
            paper: PrintReportPaper::default(),
            format: PrintReportFormat::german(),
            title: String::new(),
            period_label: String::new(),
            filter_notes: Vec::new(),
            generated_date: String::new(),
            generated_time: String::new(),
            logo_url: None,
        }
    }
}

/// The finished report and what a platform needs to name and title it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BookingPrintReport {
    pub html: String,
    /// Bookings in the printout, after the direction filter.
    pub booking_count: u32,
    /// Title and period label in the report header (the statement style computes them).
    pub title: String,
    pub period_label: String,
    /// Accounts of the selected bookings (before the direction filter), ascending.
    pub account_ids: Vec<i64>,
    /// ISO days of the first and last selected booking; empty without bookings.
    pub first_day: String,
    pub last_day: String,
}

impl PrintReportRow {
    /// A booking as listed (`list_transactions`) with its KPI share. With
    /// `first_line_only` the purpose is the first line of the raw text, cleaned (as in
    /// the CSV): the cleaned text joins the lines, so it could not be cut afterwards.
    pub(crate) fn from_booking(
        b: Booking,
        kpi: Option<&BookingKpiShare>,
        first_line_only: bool,
    ) -> Self {
        let purpose = if first_line_only {
            let first = format::first_line(&b.purpose);
            let clean = crate::merchants::clean_purpose(first);
            if clean.is_empty() {
                first.to_string()
            } else {
                clean
            }
        } else if b.clean_purpose.is_empty() {
            b.purpose
        } else {
            b.clean_purpose
        };
        Self {
            id: b.id,
            account_id: b.account_id,
            account_name: b.account_name,
            date: b.booking_date,
            amount_cents: b.amount_cents,
            currency: b.currency,
            counterparty: if b.merchant.name.is_empty() {
                b.counterparty
            } else {
                b.merchant.name
            },
            purpose,
            category: b.category_path,
            note: b.note,
            income_cents: kpi.map_or(0, |k| k.income_cents),
            expense_cents: kpi.map_or(0, |k| k.expense_cents),
            shown_cents: b.shown_cents,
            parts: b.parts,
        }
    }
}

/// Accounts of `rows`, ascending, and their first and last day.
pub(crate) fn rows_span(rows: &[PrintReportRow]) -> (Vec<i64>, String, String) {
    let mut ids: Vec<i64> = rows.iter().map(|r| r.account_id).collect();
    ids.sort_unstable();
    ids.dedup();
    let days = rows
        .iter()
        .map(|r| r.date.as_str())
        .filter(|d| !d.is_empty());
    let first = days.clone().min().unwrap_or_default().to_string();
    let last = days.max().unwrap_or_default().to_string();
    (ids, first, last)
}

/// Title, period and filter notes of a statement (Swift `prepareStatement`): the one
/// account's name (its name left out of the notes) or "Umsätze", and the bookings'
/// first and last day.
fn prepare_statement(data: &mut PrintReportData) {
    let (ids, first, last) = rows_span(&data.rows);
    if !first.is_empty() {
        let german = PrintReportFormat::german();
        data.period_label = if first == last {
            format::day(&first, &german)
        } else {
            format!(
                "{} – {}",
                format::day(&first, &german),
                format::day(&last, &german)
            )
        };
    }
    let used: Vec<&PrintReportAccount> = data
        .accounts
        .iter()
        .filter(|a| ids.contains(&a.id))
        .collect();
    if let [account] = used.as_slice() {
        let name = account.name.clone();
        data.filter_notes.retain(|n| !n.contains(&name));
        data.title = name;
    } else {
        // "Umsätze" is also a lower-case word in sentences ("transactions")
        let mut title = crate::i18n::tr("Umsätze").chars();
        data.title = title
            .next()
            .map(|c| c.to_uppercase().chain(title).collect())
            .unwrap_or_default();
    }
}

/// The report of `data` for `request`, with its statement title and period.
pub(crate) fn render_booking_print(
    mut data: PrintReportData,
    request: &BookingPrintRequest,
) -> BookingPrintReport {
    if request.options.statement_style {
        prepare_statement(&mut data);
    }
    let (account_ids, first_day, last_day) = rows_span(&data.rows);
    let booking_count = printed_rows(&data.rows, &request.options).len() as u32;
    BookingPrintReport {
        html: render_print_report(&data, &request.options, &request.paper, &request.format),
        booking_count,
        title: data.title,
        period_label: data.period_label,
        account_ids,
        first_day,
        last_day,
    }
}
