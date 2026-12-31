//! GiroCrab's own booking CSV ([`crate::export::export_csv`]) read back in (#4444): „Konto“ names
//! the own account, a category is the path joined by „ › “, a payee is written as the list shows
//! it, and a split booking has one line per part. Everything else is read and merged like any
//! other CSV export.

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use super::moneymoney_import::{Field, MmRow};
use crate::error::CoreResult;
use crate::export::csv_purpose;
use crate::iban::normalize_iban;
use crate::merchants::{MerchantRules, clean_purpose};
use crate::text::clean_bank_text;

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
    /// As the list shows it, and as stored (merchant recognition was off).
    names: [String; 2],
    /// For each of `names`, the whole purpose and only its first line.
    whole: [String; 2],
    first_line: [String; 2],
    name: String,
    iban: String,
    purpose: String,
    end_to_end: String,
    currency: String,
    amount_cents: i64,
    parts: Vec<i64>,
    deleted: bool,
    used: bool,
}

impl Stored {
    fn wrote(&self, row: &MmRow, first_line: bool) -> bool {
        let same_iban = normalize_iban(&self.iban) == row.iban;
        let purposes = if first_line {
            &self.first_line
        } else {
            &self.whole
        };
        purposes.contains(&row.purpose)
            && self.currency.eq_ignore_ascii_case(&row.currency)
            && if row.iban.is_empty() {
                self.names.contains(&row.name)
            } else {
                same_iban
            }
    }

    /// How many of `rows` are this booking, from the first one on: one, or one per part.
    fn lines(&self, rows: &[MmRow]) -> Option<usize> {
        let text = |r: &MmRow| {
            let own = (&r.booking_date, &r.name, &r.iban, &r.purpose);
            let first = &rows[0];
            own == (
                &first.booking_date,
                &first.name,
                &first.iban,
                &first.purpose,
            )
        };
        let split = !self.parts.is_empty()
            && rows.len() >= self.parts.len()
            && rows
                .iter()
                .zip(&self.parts)
                .all(|(r, cents)| r.amount_cents == *cents && text(r));
        if split {
            return Some(self.parts.len());
        }
        (rows[0].amount_cents == self.amount_cents).then_some(1)
    }
}

/// Gives the rows of an own export the stored texts of the booking in `target` they were written
/// from, and joins the lines of a split booking, so that the import finds each booking again.
/// Name and purpose have to be the exported ones: a row without such a booking stays as it is
/// and becomes a new one, since a booking twice is seen and a lost one is not.
pub(super) fn restore_stored(
    conn: &Connection,
    mut rows: Vec<MmRow>,
    target: Option<i64>,
    merchants: &MerchantRules,
) -> CoreResult<Vec<MmRow>> {
    let Some(id) = target.filter(|_| rows.iter().any(|r| r.own_export)) else {
        return Ok(rows);
    };
    let mut stored = stored_by_day(conn, id, &rows, merchants)?;
    let mut joined = vec![false; rows.len()];
    // The whole purposes of all rows first: a first line can be the whole purpose of another one.
    for first_line in [false, true] {
        for i in 0..rows.len() {
            if joined[i] || !rows[i].own_export {
                continue;
            }
            let Some(day) = stored.get_mut(&rows[i].booking_date) else {
                continue;
            };
            // up to the next line that belongs to a booking already
            let end = (i..rows.len())
                .find(|&n| joined[n] || !rows[n].own_export)
                .unwrap_or(rows.len());
            let mut hit: Option<(usize, usize)> = None;
            let mut alike = 0;
            for (n, s) in day.iter().enumerate() {
                if !s.wrote(&rows[i], first_line) {
                    continue;
                }
                let Some(lines) = s.lines(&rows[i..end]) else {
                    continue;
                };
                alike += usize::from(!s.deleted);
                if !s.used && hit.is_none_or(|(_, most)| lines > most) {
                    hit = Some((n, lines));
                }
            }
            let Some((n, lines)) = hit else { continue };
            let (s, row) = (&mut day[n], &mut rows[i]);
            s.used = true;
            // The parts here keep their categories and notes. Of several bookings the export
            // writes alike, nothing tells whose they are.
            if lines > 1 || !s.parts.is_empty() || alike > 1 {
                row.category.clear();
                row.category_parts.clear();
                row.note.clear();
            }
            row.amount_cents = s.amount_cents;
            row.name.clone_from(&s.name);
            row.iban.clone_from(&s.iban);
            row.purpose.clone_from(&s.purpose);
            row.end_to_end.clone_from(&s.end_to_end);
            row.own_export = false;
            joined[i + 1..i + lines].fill(true);
        }
    }
    let mut joined = joined.into_iter();
    rows.retain(|_| !joined.next().unwrap_or(false));
    Ok(rows)
}

/// The bookings of the account on the days of `rows`, deleted ones last: they are not imported
/// again either.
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
    let read = |text: &str| clean_bank_text(text.replace(['\r', '\n'], " ").trim());
    let mut out: HashMap<String, Vec<Stored>> = HashMap::new();
    let mut q = conn.prepare(
        "SELECT id, booking_date, counterparty, counterparty_iban, purpose, currency, amount_cents,
                end_to_end_id, deleted_ms IS NOT NULL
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
        let shown = if shown.is_empty() {
            name.clone()
        } else {
            shown
        };
        let clean = clean_purpose(&purpose);
        let written = |first_line| {
            [&shown, &name].map(|n| read(&csv_purpose(&purpose, &clean, n, first_line)))
        };
        out.entry(day).or_default().push(Stored {
            whole: written(false),
            first_line: written(true),
            names: [read(&shown), read(&name)],
            iban: r.get(3)?,
            currency: r.get(5)?,
            amount_cents: r.get(6)?,
            end_to_end: r.get(7)?,
            deleted: r.get(8)?,
            parts: parts.remove(&booking).unwrap_or_default(),
            used: false,
            name,
            purpose,
        });
    }
    Ok(out)
}
