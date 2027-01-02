//! Excel CSV export and the booking CSV contract shared by the apps.

use std::collections::{BTreeMap, HashMap};

use crate::models::{
    Booking, BookingBalance, BookingDirection, BookingFilter, BookingPart, DailyBalance,
};

/// One CSV line, already in output order.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ExportCsvRow {
    pub date: String,
    pub account_name: String,
    pub counterparty: String,
    /// Counterparty IBAN (column "IBAN").
    #[uniffi(default)]
    #[cfg_attr(feature = "serde", serde(default))]
    pub counterparty_iban: String,
    pub purpose: String,
    pub category: String,
    pub note: String,
    /// Tag names, comma-separated (column "Tags", #228).
    #[uniffi(default)]
    #[cfg_attr(feature = "serde", serde(default))]
    pub tags: String,
    pub amount_cents: i64,
    pub currency: String,
    /// End-of-day balance, set on the last row of a day; `None` = empty cell.
    pub day_balance_cents: Option<i64>,
    /// Balance after this booking (#577); `None` = empty cell.
    #[uniffi(default)]
    #[cfg_attr(feature = "serde", serde(default))]
    pub balance_cents: Option<i64>,
    /// Split parts in their stored order, already narrowed by the export filter.
    #[uniffi(default)]
    #[cfg_attr(feature = "serde", serde(default))]
    pub parts: Vec<BookingPart>,
    /// Value date of the booking (column "Wertstellung", #2400).
    #[uniffi(default)]
    #[cfg_attr(feature = "serde", serde(default))]
    pub value_date: String,
    /// Bank of the account (column "Bank", #2400).
    #[uniffi(default)]
    #[cfg_attr(feature = "serde", serde(default))]
    pub bank: String,
}

impl ExportCsvRow {
    /// Write one line for an ordinary booking, or one line per selected split part.
    /// The bank's balance belongs to the end of the booking, after all its parts.
    pub(crate) fn write_lines(mut self, mut write: impl FnMut(&Self)) {
        let mut parts = std::mem::take(&mut self.parts).into_iter().peekable();
        if parts.peek().is_none() {
            write(&self);
            return;
        }
        while let Some(part) = parts.next() {
            let mut row = self.clone();
            row.amount_cents = part.amount_cents;
            // the full path like an ordinary booking's line (#2528)
            row.category = if part.category_path.is_empty() {
                part.category_name
            } else {
                part.category_path
            };
            if !part.note.is_empty() {
                row.note = part.note;
            }
            // a part carries its own tags (#2773)
            row.tags = part
                .tags
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            if parts.peek().is_some() {
                row.balance_cents = None;
                row.day_balance_cents = None;
            }
            write(&row);
        }
    }
}

/// `# Konto;Saldo;Währung;Datum` line above the header.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ExportCsvBalanceLine {
    pub name: String,
    pub balance_cents: i64,
    pub currency: String,
    pub date: String,
}

/// Optional CSV columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ExportCsvColumns {
    pub category: bool,
    pub note: bool,
    pub daily_balance: bool,
    /// "Saldo" after each booking (#577).
    #[uniffi(default)]
    #[cfg_attr(feature = "serde", serde(default))]
    pub running_balance: bool,
    /// Counterparty IBAN after "Name".
    #[uniffi(default)]
    #[cfg_attr(feature = "serde", serde(default))]
    pub iban: bool,
    /// Tag names after "Notiz".
    #[uniffi(default)]
    #[cfg_attr(feature = "serde", serde(default))]
    pub tags: bool,
    /// Value date after "Datum" (#2400).
    #[uniffi(default)]
    #[cfg_attr(feature = "serde", serde(default))]
    pub value_date: bool,
    /// Bank of the account after "Konto" (#2400).
    #[uniffi(default)]
    #[cfg_attr(feature = "serde", serde(default))]
    pub bank: bool,
}

/// Options for exporting bookings from the vault as the standard CSV.
#[derive(Debug, Clone, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BookingCsvRequest {
    pub filter: BookingFilter,
    /// None selects the current filter. An empty selection exports no bookings.
    pub booking_ids: Option<Vec<i64>>,
    pub direction: BookingDirection,
    pub columns: ExportCsvColumns,
    pub current_balance: bool,
    pub first_line_only: bool,
    pub newest_first: bool,
}

impl Default for BookingCsvRequest {
    fn default() -> Self {
        Self {
            filter: BookingFilter::default(),
            booking_ids: None,
            direction: BookingDirection::All,
            columns: ExportCsvColumns {
                category: true,
                ..ExportCsvColumns::default()
            },
            current_balance: false,
            first_line_only: true,
            newest_first: false,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BookingCsvFile {
    pub text: String,
    pub filename: String,
    pub booking_count: u32,
}

pub(crate) fn render_booking_csv(
    mut bookings: Vec<Booking>,
    request: &BookingCsvRequest,
    balances: (Vec<BookingBalance>, Vec<DailyBalance>),
    mut balance_lines: Vec<ExportCsvBalanceLine>,
    banks: HashMap<i64, String>,
) -> BookingCsvFile {
    let accounts: BTreeMap<_, _> = bookings
        .iter()
        .map(|b| (b.account_id, &b.account_name))
        .collect();
    let clean_name = |name: &str| {
        name.trim()
            .chars()
            .take(80)
            .map(|c| {
                if c.is_control() || "<>:\"/\\|?*".contains(c) {
                    '-'
                } else {
                    c
                }
            })
            .collect::<String>()
    };
    let account = match accounts.len() {
        0 => "Umsaetze".into(),
        1 => format!("Umsaetze-{}", clean_name(accounts.values().next().unwrap())),
        n => format!("Umsaetze-{n}-Konten"),
    };
    let filename = match (bookings.last(), bookings.first()) {
        (Some(oldest), Some(newest)) if oldest.booking_date != newest.booking_date => {
            format!(
                "{account}-{}_{}.csv",
                clean_name(&oldest.booking_date),
                clean_name(&newest.booking_date)
            )
        }
        (_, Some(newest)) => format!("{account}-{}.csv", clean_name(&newest.booking_date)),
        _ => format!("{account}.csv"),
    };
    if !request.newest_first {
        bookings.reverse();
    }
    let booking_count = bookings.len() as u32;
    let running: HashMap<_, _> = balances
        .0
        .into_iter()
        .map(|b| (b.booking_id, b.balance_cents))
        .collect();
    let daily: HashMap<_, _> = balances
        .1
        .into_iter()
        .map(|b| (b.date, b.balance_cents))
        .collect();
    balance_lines.sort_by(|a, b| a.name.cmp(&b.name));
    let mut bookings = bookings.into_iter().peekable();
    let mut previous_date = None;
    let mut rows = Vec::with_capacity(booking_count as usize);
    while let Some(b) = bookings.next() {
        let day_edge = if request.newest_first {
            previous_date.as_ref() != Some(&b.booking_date)
        } else {
            bookings
                .peek()
                .is_none_or(|next| next.booking_date != b.booking_date)
        };
        let day_balance_cents = day_edge
            .then(|| daily.get(&b.booking_date).copied())
            .flatten();
        previous_date = Some(b.booking_date.clone());
        let counterparty = csv_name(&b).to_string();
        let purpose = csv_purpose(
            &b.purpose,
            &b.clean_purpose,
            &counterparty,
            request.first_line_only,
        );
        rows.push(ExportCsvRow {
            date: b.booking_date,
            account_name: b.account_name,
            counterparty,
            counterparty_iban: b.counterparty_iban,
            purpose,
            category: b.category_path,
            note: b.note,
            tags: b
                .tags
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            amount_cents: b.amount_cents,
            currency: b.currency,
            day_balance_cents,
            balance_cents: running.get(&b.id).copied(),
            parts: b.parts,
            value_date: b.value_date.chars().take(10).collect(),
            bank: banks.get(&b.account_id).cloned().unwrap_or_default(),
        });
    }
    BookingCsvFile {
        text: export_csv(rows, request.columns, balance_lines),
        filename,
        booking_count,
    }
}

/// The name the export writes for a booking: the one the list shows.
pub(crate) fn csv_name(b: &Booking) -> &str {
    if b.merchant_name.is_empty() {
        &b.counterparty
    } else {
        &b.merchant_name
    }
}

/// The purpose as the export writes it; empty when it only repeats the counterparty.
pub(crate) fn csv_purpose(
    purpose: &str,
    clean_purpose: &str,
    counterparty: &str,
    first_line_only: bool,
) -> String {
    let text = if first_line_only {
        let first = purpose
            .trim()
            .split(['\r', '\n'])
            .next()
            .unwrap_or_default()
            .trim();
        let clean = crate::merchants::clean_purpose(first);
        if clean.is_empty() {
            first.into()
        } else {
            clean
        }
    } else if clean_purpose.is_empty() {
        purpose.to_string()
    } else {
        clean_purpose.to_string()
    };
    if text.trim().to_lowercase() == counterparty.trim().to_lowercase() {
        return String::new();
    }
    text
}

/// Excel CSV (UTF-8 BOM, semicolon, decimal comma, CRLF).
pub fn export_csv(
    rows: Vec<ExportCsvRow>,
    columns: ExportCsvColumns,
    balance_lines: Vec<ExportCsvBalanceLine>,
) -> String {
    let mut out = String::from("\u{FEFF}");
    for l in &balance_lines {
        out.push_str(&format!(
            "# {};{};{};{}\r\n",
            csv_text(&l.name),
            csv_amount(l.balance_cents),
            csv_text(&l.currency),
            csv_text(&l.date)
        ));
    }
    let mut header = vec!["Datum"];
    if columns.value_date {
        header.push("Wertstellung");
    }
    header.push("Konto");
    if columns.bank {
        header.push("Bank");
    }
    header.push("Name");
    if columns.iban {
        header.push("IBAN");
    }
    header.push("Verwendungszweck");
    if columns.category {
        header.push("Kategorie");
    }
    if columns.note {
        header.push("Notiz");
    }
    if columns.tags {
        header.push("Tags");
    }
    header.extend(["Betrag", "Währung"]);
    if columns.running_balance {
        header.push("Saldo");
    }
    if columns.daily_balance {
        header.push("Tagessaldo");
    }
    out.push_str(&header.join(";"));
    out.push_str("\r\n");
    for booking in rows {
        booking.write_lines(|r| {
            let mut cols = vec![csv_text(&r.date)];
            if columns.value_date {
                cols.push(csv_text(&r.value_date));
            }
            cols.push(csv_text(&r.account_name));
            if columns.bank {
                cols.push(csv_text(&r.bank));
            }
            cols.push(csv_text(&r.counterparty));
            if columns.iban {
                cols.push(csv_text(&r.counterparty_iban));
            }
            cols.push(csv_text(&r.purpose));
            if columns.category {
                cols.push(csv_text(&r.category));
            }
            if columns.note {
                cols.push(csv_text(&r.note));
            }
            if columns.tags {
                cols.push(csv_text(&r.tags));
            }
            cols.push(csv_amount(r.amount_cents));
            cols.push(csv_text(&r.currency));
            if columns.running_balance {
                cols.push(r.balance_cents.map(csv_amount).unwrap_or_default());
            }
            if columns.daily_balance {
                cols.push(r.day_balance_cents.map(csv_amount).unwrap_or_default());
            }
            out.push_str(&cols.join(";"));
            out.push_str("\r\n");
        });
    }
    out
}

/// Quotes a CSV field (semicolon dialect); line breaks become spaces.
pub(crate) fn csv_field(v: &str) -> String {
    let s = v.replace(['\r', '\n'], " ");
    if s.contains([';', '"']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

/// [`csv_field`] with the formula guard for free text: a leading `=`, `+`,
/// `-`, `@`, tab or CR makes Excel/Numbers evaluate the cell (`-2+3`,
/// `=HYPERLINK(…)`), so it is prefixed with `'`. A text that already looks
/// guarded gets one more, or [`csv_unguard`] would take its own away.
pub(crate) fn csv_text(v: &str) -> String {
    if looks_like_formula(v) {
        csv_field(&format!("'{v}"))
    } else {
        csv_field(v)
    }
}

/// The text [`csv_text`] wrote, without its guard.
pub(crate) fn csv_unguard(v: &str) -> &str {
    v.strip_prefix('\'')
        .filter(|text| looks_like_formula(text))
        .unwrap_or(v)
}

fn looks_like_formula(v: &str) -> bool {
    v.trim_start_matches('\'')
        .starts_with(['=', '+', '-', '@', '\t', '\r'])
}

/// Formats cents as `-1234,56` (German decimal comma, no grouping).
pub(crate) fn csv_amount(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let a = cents.unsigned_abs();
    format!("{sign}{},{:02}", a / 100, a % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_booking_csv_has_deterministic_selection_and_text() {
        use crate::offline::ManualBookingSetup;
        use crate::{AccountKind, Vault};
        let dir = crate::test_support::TempDir::new("standard-csv");
        let vault = Vault::open(dir.join("v.db").display().to_string(), vec![7; 32]).unwrap();
        let account = vault
            .create_offline_account("Kasse / Test".into(), AccountKind::Cash, "EUR".into(), 0)
            .unwrap();
        let save = |day: &str, counterparty: &str, purpose: &str, amount_cents| {
            vault
                .save_manual_booking(
                    account,
                    None,
                    ManualBookingSetup {
                        booking_date: day.into(),
                        amount_cents,
                        counterparty: counterparty.into(),
                        purpose: purpose.into(),
                        category_id: None,
                        note: String::new(),
                    },
                )
                .unwrap()
        };
        let expense = save(
            "2025-03-01",
            "Kassenprobe",
            "Erste Zeile\nZweite Zeile",
            -1500,
        );
        let income = save("2025-03-02", "Testeingang", "", 2000);
        let request = BookingCsvRequest {
            filter: BookingFilter {
                account_ids: vec![account],
                ..Default::default()
            },
            booking_ids: Some(vec![income, expense, expense]),
            ..Default::default()
        };
        let file = vault.export_booking_csv(request.clone()).unwrap();
        assert_eq!(file.booking_count, 2);
        assert_eq!(
            file.filename,
            "Umsaetze-Kasse - Test-2025-03-01_2025-03-02.csv"
        );
        assert_eq!(
            file.text,
            concat!(
                "\u{FEFF}Datum;Konto;Name;Verwendungszweck;Kategorie;Betrag;Währung\r\n",
                "2025-03-01;Kasse / Test;Kassenprobe;Erste Zeile;;-15,00;EUR\r\n",
                "2025-03-02;Kasse / Test;Testeingang;;;20,00;EUR\r\n",
            )
        );
        let expenses = BookingCsvRequest {
            direction: BookingDirection::Expense,
            ..request.clone()
        };
        assert_eq!(vault.count_booking_csv(expenses.clone()).unwrap(), 1);
        assert!(
            vault
                .export_booking_csv(expenses)
                .unwrap()
                .text
                .ends_with(";;-15,00;EUR\r\n")
        );
        for empty in [
            BookingCsvRequest {
                booking_ids: Some(vec![]),
                ..request.clone()
            },
            BookingCsvRequest {
                filter: BookingFilter {
                    direction: BookingDirection::Income,
                    ..request.filter.clone()
                },
                direction: BookingDirection::Expense,
                ..request
            },
        ] {
            assert_eq!(vault.count_booking_csv(empty.clone()).unwrap(), 0);
            assert_eq!(vault.export_booking_csv(empty).unwrap().booking_count, 0);
        }
    }

    #[test]
    fn booking_csv_balances_follow_the_requested_account_scope() {
        use crate::offline::ManualBookingSetup;
        use crate::{AccountKind, Vault};
        let dir = crate::test_support::TempDir::new("csv-balance-scope");
        let vault = Vault::open(dir.join("v.db").display().to_string(), vec![7; 32]).unwrap();
        let account = vault
            .create_offline_account("Kasse".into(), AccountKind::Cash, "EUR".into(), 10_000)
            .unwrap();
        let reserve = vault
            .create_offline_account("Reserve".into(), AccountKind::Cash, "EUR".into(), 5_000)
            .unwrap();
        let booking = vault
            .save_manual_booking(
                account,
                None,
                ManualBookingSetup {
                    booking_date: crate::dates::iso(crate::dates::today()),
                    amount_cents: -1_000,
                    counterparty: "Kassenprobe".into(),
                    purpose: String::new(),
                    category_id: None,
                    note: String::new(),
                },
            )
            .unwrap();
        let mut request = BookingCsvRequest {
            booking_ids: Some(vec![booking]),
            columns: ExportCsvColumns {
                daily_balance: true,
                running_balance: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let all_accounts = vault.export_booking_csv(request.clone()).unwrap();
        assert_eq!(all_accounts.booking_count, 1);
        assert!(
            all_accounts.text.ends_with(";140,00;140,00\r\n"),
            "{all_accounts:?}"
        );

        request.filter.account_ids = vec![account];
        let one_account = vault.export_booking_csv(request.clone()).unwrap();
        assert!(
            one_account.text.ends_with(";90,00;90,00\r\n"),
            "{one_account:?}"
        );

        // an account opened as a group of all accounts shows its own balance, in the list too
        request.filter.account_ids = Vec::new();
        request.filter.opened_account = Some(account);
        let opened = vault.export_booking_csv(request.clone()).unwrap();
        assert_eq!(opened.text, one_account.text);
        let page = vault
            .list_transactions(crate::BookingFilter {
                with_balances: true,
                ..request.filter.clone()
            })
            .unwrap();
        assert_eq!(page.running_balances[0].balance_cents, 9_000);
        assert_eq!(page.day_balances[0].balance_cents, 9_000);

        // without a row the balance line still names the chosen or opened account
        request.filter.opened_account = Some(reserve);
        request.booking_ids = None;
        request.current_balance = true;
        let empty_group = vault.export_booking_csv(request.clone()).unwrap();
        request.filter.opened_account = None;
        request.filter.account_ids = vec![reserve];
        let empty_period = vault.export_booking_csv(request).unwrap();
        assert_eq!(empty_group.text, empty_period.text);
        assert_eq!(empty_period.booking_count, 0);
        assert!(
            empty_period
                .text
                .starts_with("\u{FEFF}# Reserve;50,00;EUR;"),
            "{empty_period:?}"
        );
        assert_eq!(empty_period.text.lines().count(), 2);
    }

    #[test]
    fn standard_csv_exports_selected_split_parts_and_one_balance() {
        use crate::models::{BookingScope, CategoryRole, TransactionSplitInput};
        use crate::offline::ManualBookingSetup;
        use crate::{AccountKind, Vault};
        let dir = crate::test_support::TempDir::new("standard-split-csv");
        let vault = Vault::open(dir.join("v.db").display().to_string(), vec![7; 32]).unwrap();
        let account = vault
            .create_offline_account("Kasse".into(), AccountKind::Cash, "EUR".into(), 50_000)
            .unwrap();
        let groceries = vault
            .create_category("Lebensmittel".into(), None, String::new(), String::new())
            .unwrap();
        let depot = vault
            .create_category("Depot".into(), None, String::new(), String::new())
            .unwrap();
        vault
            .set_category_role(depot, Some(CategoryRole::Investment))
            .unwrap();
        let id = vault
            .save_manual_booking(
                account,
                None,
                ManualBookingSetup {
                    booking_date: crate::dates::iso(crate::dates::today()),
                    amount_cents: -15_000,
                    counterparty: "Kassenprobe".into(),
                    purpose: String::new(),
                    category_id: None,
                    note: String::new(),
                },
            )
            .unwrap();
        vault
            .set_transaction_splits(
                id,
                vec![
                    TransactionSplitInput {
                        uuid: None,
                        category_id: Some(depot),
                        amount_cents: -10_000,
                        note: String::new(),
                    },
                    TransactionSplitInput {
                        uuid: None,
                        category_id: Some(groceries),
                        amount_cents: -6_000,
                        note: String::new(),
                    },
                    TransactionSplitInput {
                        uuid: None,
                        category_id: None,
                        amount_cents: 1_000,
                        note: String::new(),
                    },
                ],
            )
            .unwrap();
        let request = BookingCsvRequest {
            filter: BookingFilter {
                account_ids: vec![account],
                ..Default::default()
            },
            booking_ids: Some(vec![id, id]),
            columns: ExportCsvColumns {
                category: true,
                daily_balance: true,
                running_balance: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let file = vault.export_booking_csv(request.clone()).unwrap();
        let lines: Vec<_> = file.text.lines().collect();
        assert_eq!(file.booking_count, 1);
        assert_eq!(lines.len(), 4);
        assert!(lines[1].ends_with(";Depot;-100,00;EUR;;"), "{file:?}");
        assert!(lines[2].ends_with(";Lebensmittel;-60,00;EUR;;"), "{file:?}");
        assert!(lines[3].ends_with(";;10,00;EUR;350,00;350,00"), "{file:?}");

        let mut filtered = request.clone();
        filtered.filter.category_id = Some(groceries);
        let file = vault.export_booking_csv(filtered).unwrap();
        assert_eq!(file.booking_count, 1);
        assert_eq!(file.text.lines().count(), 2);
        assert!(
            file.text
                .ends_with(";Lebensmittel;-60,00;EUR;350,00;350,00\r\n"),
            "{file:?}"
        );

        let mut scoped = request.clone();
        scoped.filter.scope = BookingScope::Investments;
        let file = vault.export_booking_csv(scoped).unwrap();
        assert_eq!(file.text.lines().count(), 2);
        assert!(
            file.text.ends_with(";Depot;-100,00;EUR;350,00;350,00\r\n"),
            "{file:?}"
        );

        let mut uncategorized = request.clone();
        uncategorized.filter.uncategorized_only = true;
        let file = vault.export_booking_csv(uncategorized).unwrap();
        assert_eq!(file.text.lines().count(), 2);
        assert!(
            file.text.ends_with(";;10,00;EUR;350,00;350,00\r\n"),
            "{file:?}"
        );

        // A filter keeps the balances of ordinary bookings as well.
        vault
            .save_manual_booking(
                account,
                None,
                ManualBookingSetup {
                    booking_date: crate::dates::iso(crate::dates::today() - crate::dates::days(1)),
                    amount_cents: -2_000,
                    counterparty: "Bäckerei".into(),
                    purpose: String::new(),
                    category_id: Some(groceries),
                    note: String::new(),
                },
            )
            .unwrap();
        let mut plain = request;
        plain.booking_ids = None;
        plain.filter.category_id = Some(groceries);
        let file = vault.export_booking_csv(plain).unwrap();
        let lines: Vec<_> = file.text.lines().collect();
        assert_eq!(lines.len(), 3, "{file:?}");
        let line = |name: &str| lines.iter().find(|l| l.contains(name)).unwrap();
        assert!(
            line("Kassenprobe").ends_with(";Lebensmittel;-60,00;EUR;330,00;330,00"),
            "{file:?}"
        );
        assert!(
            line("Bäckerei").ends_with(";Lebensmittel;-20,00;EUR;480,00;480,00"),
            "{file:?}"
        );
    }

    #[test]
    fn split_part_lines_carry_the_full_category_path() {
        use crate::models::TransactionSplitInput;
        use crate::offline::ManualBookingSetup;
        use crate::{AccountKind, Vault};
        let dir = crate::test_support::TempDir::new("split-csv-category-path");
        let vault = Vault::open(dir.join("v.db").display().to_string(), vec![7; 32]).unwrap();
        let account = vault
            .create_offline_account("Kasse".into(), AccountKind::Cash, "EUR".into(), 50_000)
            .unwrap();
        let food = vault
            .create_category("Essen".into(), None, String::new(), String::new())
            .unwrap();
        let groceries = vault
            .create_category(
                "Lebensmittel".into(),
                Some(food),
                String::new(),
                String::new(),
            )
            .unwrap();
        let booking = |counterparty: &str, amount_cents: i64, category_id: Option<i64>| {
            vault
                .save_manual_booking(
                    account,
                    None,
                    ManualBookingSetup {
                        booking_date: crate::dates::iso(crate::dates::today()),
                        amount_cents,
                        counterparty: counterparty.into(),
                        purpose: String::new(),
                        category_id,
                        note: String::new(),
                    },
                )
                .unwrap()
        };
        let split = booking("Wochenmarkt", -10_000, None);
        booking("Bäckerei", -2_000, Some(groceries));
        vault
            .set_transaction_splits(
                split,
                vec![
                    TransactionSplitInput {
                        uuid: None,
                        category_id: Some(groceries),
                        amount_cents: -6_000,
                        note: String::new(),
                    },
                    TransactionSplitInput {
                        uuid: None,
                        category_id: Some(food),
                        amount_cents: -4_000,
                        note: String::new(),
                    },
                ],
            )
            .unwrap();
        let file = vault
            .export_booking_csv(BookingCsvRequest {
                filter: BookingFilter {
                    account_ids: vec![account],
                    ..Default::default()
                },
                columns: ExportCsvColumns {
                    category: true,
                    ..Default::default()
                },
                ..Default::default()
            })
            .unwrap();
        let lines: Vec<_> = file.text.lines().collect();
        assert_eq!(lines.len(), 4, "{file:?}");
        let has =
            |name: &str, cell: &str| lines.iter().any(|l| l.contains(name) && l.contains(cell));
        assert!(
            has("Wochenmarkt", ";Essen › Lebensmittel;-60,00;"),
            "{file:?}"
        );
        assert!(has("Wochenmarkt", ";Essen;-40,00;"), "{file:?}");
        assert!(has("Bäckerei", ";Essen › Lebensmittel;-20,00;"), "{file:?}");
    }

    #[test]
    fn csv_formula_guard_and_escaping() {
        assert_eq!(csv_text("-2+3"), "'-2+3");
        assert_eq!(csv_text("=SUM(A1)"), "'=SUM(A1)");
        assert_eq!(csv_text("@x;y"), "\"'@x;y\"");
        assert_eq!(csv_text("\tx"), "'\tx");
        assert_eq!(csv_text("Miete"), "Miete");
        assert_eq!(csv_field("-12,50"), "-12,50");
        assert_eq!(csv_amount(-459), "-4,59");
        assert_eq!(csv_amount(250_000), "2500,00");
    }

    #[test]
    fn csv_columns_and_balance_lines() {
        let row = ExportCsvRow {
            date: "2025-03-02".into(),
            account_name: "Giro".into(),
            counterparty: "Supermarkt <Nord>".into(),
            counterparty_iban: "DE02120300000000202051".into(),
            purpose: "Einkauf".into(),
            category: "Lebensmittel".into(),
            note: "Woche".into(),
            tags: "Urlaub, Bar".into(),
            amount_cents: -4_599,
            currency: "EUR".into(),
            day_balance_cents: Some(1_000_000),
            balance_cents: Some(2_500),
            parts: Vec::new(),
            value_date: "2025-03-03".into(),
            bank: "Hausbank".into(),
        };
        let line = ExportCsvBalanceLine {
            name: "=HYPERLINK(\"x\")".into(),
            balance_cents: 1_000_000,
            currency: "EUR".into(),
            date: "2025-03-31".into(),
        };
        let all = ExportCsvColumns {
            category: true,
            note: true,
            daily_balance: true,
            running_balance: true,
            iban: true,
            tags: true,
            value_date: false,
            bank: false,
        };
        let csv = export_csv(vec![row.clone()], all, vec![line]);
        assert!(csv.starts_with('\u{FEFF}'));
        assert!(csv.contains("# \"'=HYPERLINK(\"\"x\"\")\";10000,00;EUR;2025-03-31\r\n"));
        assert!(csv.contains(
            "Datum;Konto;Name;IBAN;Verwendungszweck;Kategorie;Notiz;Tags;Betrag;Währung;Saldo;Tagessaldo\r\n"
        ));
        assert!(csv.contains(
            "2025-03-02;Giro;Supermarkt <Nord>;DE02120300000000202051;Einkauf;Lebensmittel;Woche;Urlaub, Bar;-45,99;EUR;25,00;10000,00\r\n"
        ));
        let lean = export_csv(vec![row], ExportCsvColumns::default(), vec![]);
        assert!(lean.contains("Datum;Konto;Name;Verwendungszweck;Betrag;Währung\r\n"));
        assert!(!lean.contains("Woche"));
    }

    /// Date and IBAN come from bank data unchecked: they get the formula guard too.
    #[test]
    fn csv_guards_bank_supplied_dates_and_ibans() {
        let row = ExportCsvRow {
            date: "=1+1".into(),
            account_name: "Giro".into(),
            counterparty: "Laden".into(),
            counterparty_iban: "=HYPERLINK(\"http://x.invalid\",\"a\")".into(),
            purpose: "Einkauf".into(),
            category: String::new(),
            note: String::new(),
            tags: String::new(),
            amount_cents: -100,
            currency: "EUR".into(),
            day_balance_cents: None,
            balance_cents: None,
            parts: Vec::new(),
            value_date: String::new(),
            bank: String::new(),
        };
        let line = ExportCsvBalanceLine {
            name: "Giro".into(),
            balance_cents: 0,
            currency: "EUR".into(),
            date: "@now".into(),
        };
        let cols = ExportCsvColumns {
            iban: true,
            ..ExportCsvColumns::default()
        };
        let csv = export_csv(vec![row], cols, vec![line]);
        assert!(csv.contains("# Giro;0,00;EUR;'@now\r\n"), "{csv}");
        assert!(
            csv.contains("'=1+1;Giro;Laden;\"'=HYPERLINK(\"\"http://x.invalid\"\",\"\"a\"\")\";"),
            "{csv}"
        );
    }

    /// #2400: "Wertstellung" and "Bank" columns; both come from bank data
    /// unchecked, so they get the formula guard too.
    #[test]
    fn csv_value_date_and_bank_columns() {
        let row = |value_date: &str, bank: &str| ExportCsvRow {
            date: "2025-03-02".into(),
            account_name: "Giro".into(),
            counterparty: "Laden".into(),
            counterparty_iban: String::new(),
            purpose: "Einkauf".into(),
            category: String::new(),
            note: String::new(),
            tags: String::new(),
            amount_cents: -4_599,
            currency: "EUR".into(),
            day_balance_cents: None,
            balance_cents: None,
            parts: Vec::new(),
            value_date: value_date.into(),
            bank: bank.into(),
        };
        let cols = ExportCsvColumns {
            value_date: true,
            bank: true,
            ..Default::default()
        };
        let csv = export_csv(
            vec![
                row("2025-03-03", "Hausbank"),
                row("=1+1", "=Bank"),
                row("+2+3", "+Bank"),
                row("-4+5", "-Bank"),
                row("@now", "@Bank"),
            ],
            cols,
            vec![],
        );
        assert_eq!(
            csv,
            concat!(
                "\u{FEFF}Datum;Wertstellung;Konto;Bank;Name;Verwendungszweck;Betrag;Währung\r\n",
                "2025-03-02;2025-03-03;Giro;Hausbank;Laden;Einkauf;-45,99;EUR\r\n",
                "2025-03-02;'=1+1;Giro;'=Bank;Laden;Einkauf;-45,99;EUR\r\n",
                "2025-03-02;'+2+3;Giro;'+Bank;Laden;Einkauf;-45,99;EUR\r\n",
                "2025-03-02;'-4+5;Giro;'-Bank;Laden;Einkauf;-45,99;EUR\r\n",
                "2025-03-02;'@now;Giro;'@Bank;Laden;Einkauf;-45,99;EUR\r\n",
            )
        );
    }

    /// #2400: "Bank" comes from `accounts.bank_name`, else from the live
    /// connection's display name; "Wertstellung" is cut to the date (10 chars).
    #[test]
    fn booking_csv_bank_column_and_value_date() {
        use crate::offline::ManualBookingSetup;
        use crate::{AccountKind, Vault};
        let dir = crate::test_support::TempDir::new("csv-bank-value-date");
        let vault = Vault::open(dir.join("v.db").display().to_string(), vec![7; 32]).unwrap();
        let giro = vault
            .create_offline_account("Giro".into(), AccountKind::Cash, "EUR".into(), 0)
            .unwrap();
        let spar = vault
            .create_offline_account("Spar".into(), AccountKind::Cash, "EUR".into(), 0)
            .unwrap();
        let save = |account, counterparty: &str, amount_cents: i64| {
            vault
                .save_manual_booking(
                    account,
                    None,
                    ManualBookingSetup {
                        booking_date: "2025-03-04".into(),
                        amount_cents,
                        counterparty: counterparty.into(),
                        purpose: String::new(),
                        category_id: None,
                        note: String::new(),
                    },
                )
                .unwrap()
        };
        let giro_booking = save(giro, "Kassenprobe", -1_500);
        let spar_booking = save(spar, "Zinsen", 1_500);
        {
            let db = vault.db().unwrap();
            db.execute(
                "UPDATE accounts SET bank_name = ' Sparkasse ' WHERE id = ?1",
                rusqlite::params![giro],
            )
            .unwrap();
            db.execute(
                "INSERT INTO bank_connections(id, connector, display_name)
                 VALUES (7, 'fints:10010010', ' Volksbank ')",
                [],
            )
            .unwrap();
            db.execute(
                "UPDATE accounts SET connection_id = 7 WHERE id = ?1",
                rusqlite::params![spar],
            )
            .unwrap();
            db.execute(
                "UPDATE transactions SET value_date = '2025-03-05T12:34:56+01:00'
                 WHERE id IN (?1, ?2)",
                rusqlite::params![giro_booking, spar_booking],
            )
            .unwrap();
        }
        let file = vault
            .export_booking_csv(BookingCsvRequest {
                columns: ExportCsvColumns {
                    value_date: true,
                    bank: true,
                    ..Default::default()
                },
                ..Default::default()
            })
            .unwrap();
        let lines: Vec<&str> = file.text.lines().collect();
        assert_eq!(lines.len(), 3, "{file:?}");
        assert_eq!(
            lines[0],
            "\u{FEFF}Datum;Wertstellung;Konto;Bank;Name;Verwendungszweck;Betrag;Währung"
        );
        assert!(
            lines.contains(&"2025-03-04;2025-03-05;Giro;Sparkasse;Kassenprobe;;-15,00;EUR"),
            "{file:?}"
        );
        assert!(
            lines.contains(&"2025-03-04;2025-03-05;Spar;Volksbank;Zinsen;;15,00;EUR"),
            "{file:?}"
        );
    }

    /// Front ends without UniFFI (Linux) send column sets as JSON that predate
    /// the "Wertstellung"/"Bank" switches; they must still decode, both off.
    #[cfg(feature = "serde")]
    #[test]
    fn export_csv_columns_json_without_new_flags_decodes() {
        let columns: ExportCsvColumns = serde_json::from_str(
            r#"{"category":true,"note":false,"daily_balance":false,
            "running_balance":true,"iban":false,"tags":false}"#,
        )
        .unwrap();
        assert_eq!(
            columns,
            ExportCsvColumns {
                category: true,
                note: false,
                daily_balance: false,
                running_balance: true,
                iban: false,
                tags: false,
                value_date: false,
                bank: false,
            }
        );
    }
}
