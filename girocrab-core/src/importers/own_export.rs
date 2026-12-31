//! GiroCrab's own booking CSV ([`crate::export::export_csv`]) read back in (#4444): „Konto“ names
//! the own account, a category is the path joined by „ › “, a payee is written as the list shows
//! it, and a split booking has one line per part. Everything else is read and merged like any
//! other CSV export.

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use super::moneymoney_import::{Field, MmRow};
use crate::error::CoreResult;
use crate::merchants::MerchantRules;

/// The columns in the order the export writes them; `true` = always there.
const COLUMNS: [(&str, bool); 14] = [
    ("datum", true),
    ("wertstellung", false),
    ("konto", true),
    ("bank", false),
    ("name", true),
    ("iban", false),
    ("verwendungszweck", true),
    ("kategorie", false),
    ("notiz", false),
    ("tags", false),
    ("betrag", true),
    ("währung", true),
    ("saldo", false),
    ("tagessaldo", false),
];

pub(super) struct Layout;

impl Layout {
    /// Recognises the export by its header and corrects the meaning of its columns: „Konto“ and
    /// „Bank“ are the own ones, not the counterparty's.
    pub(super) fn detect(headers: &[String], cols: &mut [Option<Field>]) -> Option<Self> {
        let mut left = headers.iter().peekable();
        for (name, required) in COLUMNS {
            if left.next_if(|h| *h == name).is_none() && required {
                return None;
            }
        }
        if left.next().is_some() {
            return None;
        }
        for (header, col) in headers.iter().zip(cols) {
            if header == "konto" || header == "bank" {
                *col = None;
            }
        }
        Some(Self)
    }

    /// Undoes what the export did to the texts of a row.
    pub(super) fn complete(&self, row: &mut MmRow) {
        for text in [
            &mut row.name,
            &mut row.purpose,
            &mut row.category,
            &mut row.note,
        ] {
            // the guard against formulas in a spreadsheet (`csv_text`)
            if let Some(plain) = text.strip_prefix('\'')
                && plain.starts_with(['=', '+', '-', '@'])
            {
                *text = plain.to_string();
            }
        }
        row.category_parts = row
            .category
            .split(" › ")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        row.own_export = true;
    }
}

/// A booking of the target account as the export would write it.
struct Stored {
    shown_name: String,
    name: String,
    iban: String,
    purpose: String,
    currency: String,
    amount_cents: i64,
    parts: Vec<i64>,
}

impl Stored {
    fn wrote(&self, row: &MmRow) -> bool {
        self.shown_name == row.name
            && self.currency.eq_ignore_ascii_case(&row.currency)
            && (row.iban.is_empty() || crate::iban::normalize_iban(&self.iban) == row.iban)
    }
}

/// Gives the rows of an own export the stored texts of the booking in `target` they were written
/// from, and joins the lines of a split booking, so that the import finds each booking again.
/// Rows without such a booking and other formats pass unchanged.
pub(super) fn restore_stored(
    conn: &Connection,
    rows: Vec<MmRow>,
    target: Option<i64>,
    merchants: &MerchantRules,
) -> CoreResult<Vec<MmRow>> {
    let Some(id) = target.filter(|_| rows.iter().any(|r| r.own_export)) else {
        return Ok(rows);
    };
    let mut stored = stored_by_day(conn, id, &rows, merchants)?;
    let mut out = Vec::with_capacity(rows.len());
    let mut rows = rows.as_slice();
    while let [row, rest @ ..] = rows {
        rows = rest;
        let mut row = row.clone();
        let day = stored.get_mut(&row.booking_date);
        // each stored booking once: two equal payments of a day stay two
        if let Some(day) = day.filter(|_| row.own_export)
            && let Some(at) = day.iter().position(|s| {
                s.wrote(&row)
                    && if s.parts.is_empty() {
                        s.amount_cents == row.amount_cents
                    } else {
                        s.parts[0] == row.amount_cents && lines_of(&row, rest, &s.parts[1..])
                    }
            })
        {
            let s = day.remove(at);
            if !s.parts.is_empty() {
                // the booking here keeps its parts with their categories and notes
                rows = &rest[s.parts.len() - 1..];
                row.amount_cents = s.amount_cents;
                row.category.clear();
                row.category_parts.clear();
                row.note.clear();
            }
            (row.name, row.iban, row.purpose) = (s.name, s.iban, s.purpose);
        }
        out.push(row);
    }
    Ok(out)
}

/// Whether the lines after `first` are the other `parts` of the same booking.
fn lines_of(first: &MmRow, rest: &[MmRow], parts: &[i64]) -> bool {
    rest.len() >= parts.len()
        && rest.iter().zip(parts).all(|(r, cents)| {
            r.amount_cents == *cents
                && (&r.booking_date, &r.name, &r.iban, &r.purpose)
                    == (
                        &first.booking_date,
                        &first.name,
                        &first.iban,
                        &first.purpose,
                    )
        })
}

/// The bookings of the account on the days of `rows`, deleted ones included: they are not
/// imported again either.
fn stored_by_day(
    conn: &Connection,
    account: i64,
    rows: &[MmRow],
    merchants: &MerchantRules,
) -> CoreResult<HashMap<String, Vec<Stored>>> {
    let days: HashSet<&str> = rows.iter().map(|r| r.booking_date.as_str()).collect();
    let mut parts: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut q = conn.prepare(
        "SELECT s.transaction_id, s.amount_cents
           FROM transaction_splits s JOIN transactions t ON t.id = s.transaction_id
          WHERE t.account_id = ?1 ORDER BY s.transaction_id, s.position, s.id",
    )?;
    let mut found = q.query([account])?;
    while let Some(r) = found.next()? {
        parts.entry(r.get(0)?).or_default().push(r.get(1)?);
    }
    let mut out: HashMap<String, Vec<Stored>> = HashMap::new();
    let mut q = conn.prepare(
        "SELECT id, booking_date, counterparty, counterparty_iban, purpose, currency, amount_cents
           FROM transactions WHERE account_id = ?1 ORDER BY deleted_ms IS NOT NULL, id",
    )?;
    let mut found = q.query([account])?;
    while let Some(r) = found.next()? {
        let (booking, day): (i64, String) = (r.get(0)?, r.get(1)?);
        if !days.contains(day.as_str()) {
            continue;
        }
        let (name, purpose): (String, String) = (r.get(2)?, r.get(4)?);
        let shown = merchants.resolve(&name, &purpose).name;
        let shown = if shown.is_empty() { &name } else { &shown };
        out.entry(day).or_default().push(Stored {
            shown_name: crate::text::clean_bank_text(shown.trim()),
            name,
            iban: r.get(3)?,
            purpose,
            currency: r.get(5)?,
            amount_cents: r.get(6)?,
            parts: parts.remove(&booking).unwrap_or_default(),
        });
    }
    Ok(out)
}
