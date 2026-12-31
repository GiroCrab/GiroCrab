//! GiroCrab's own booking CSV ([`crate::export::export_csv`]) read back in (#4444): „Konto“ names
//! the own account, a category is the path joined by „ › “, a payee is written as the list shows
//! it, and a split booking has one line per part. Everything else is read and merged like any
//! other CSV export.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, params};

use super::moneymoney_import::{Field, MmRow};
use crate::error::CoreResult;
use crate::export::{csv_name, csv_purpose, csv_unguard};
use crate::iban::normalize_iban;
use crate::text::clean_bank_text;
use crate::vault::Vault;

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
    /// „Bank“ are the own ones, not the counterparty's. `rows`: the lines below the header. Other
    /// programs name the same columns, but write no ISO dates into a German file.
    pub(super) fn detect(
        headers: &[String],
        cols: &mut [Option<Field>],
        rows: &[Vec<String>],
    ) -> Option<Self> {
        let mut left = headers.iter().peekable();
        for (name, required) in COLUMNS {
            if left.next_if(|h| *h == name).is_none() && required {
                return None;
            }
        }
        let iso = |r: &Vec<String>| {
            let date = r.first().map_or("", |d| d.trim());
            date.is_empty() || crate::dates::parse_iso(date).is_some()
        };
        if left.next().is_some() || !rows.iter().all(iso) {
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
            *text = csv_unguard(text).to_string();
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
    /// As the export writes it, and as stored (merchant recognition was off).
    names: [String; 2],
    /// For each of `names`, the whole purpose and only its first line.
    whole: [String; 2],
    first_line: [String; 2],
    id: i64,
    iban: String,
    currency: String,
    amount_cents: i64,
    parts: Vec<i64>,
    deleted: bool,
}

/// The booking a row was written from, with the lines after it that are its other parts.
struct Hit {
    id: i64,
    amount_cents: i64,
    lines: usize,
    /// Its category and note are none the file can tell.
    keeps_texts: bool,
}

impl Stored {
    fn wrote(&self, row: &MmRow, first_line: bool) -> bool {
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
                self.iban == row.iban
            }
    }

    /// How many of `rows` are this booking, from the first one on: one, or one per part.
    fn lines(&self, rows: &[MmRow]) -> Option<usize> {
        let text = |r: &MmRow| {
            let own = (&r.booking_date, &r.name, &r.iban, &r.purpose, &r.currency);
            let first = &rows[0];
            own == (
                &first.booking_date,
                &first.name,
                &first.iban,
                &first.purpose,
                &first.currency,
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

/// Finds the booking in `target` each row of an own export was written from (`stored_id`) and
/// joins the lines of a split booking.
/// Name and purpose have to be the exported ones: a row without such a booking stays as it is
/// and becomes a new one, since a booking twice is seen and a lost one is not.
pub(super) fn restore_stored(
    vault: &Vault,
    conn: &Connection,
    rows: Vec<MmRow>,
    target: Option<i64>,
) -> CoreResult<Vec<MmRow>> {
    let Some(id) = target.filter(|_| rows.iter().any(|r| r.own_export)) else {
        return Ok(rows);
    };
    let stored = stored_by_day(vault, conn, id, &rows)?;
    // One export writes all purposes whole or all as their first line. The file does not say
    // which: it is the form that finds more of its rows.
    let [whole, first_line] = [false, true].map(|form| find_bookings(&stored, &rows, form));
    let found = |hits: &[Option<Hit>]| hits.iter().flatten().map(|h| h.lines).sum::<usize>();
    let hits = if found(&first_line) > found(&whole) {
        first_line
    } else {
        whole
    };
    let mut out = Vec::with_capacity(rows.len());
    let mut joined = 0;
    for (mut row, hit) in rows.into_iter().zip(hits) {
        if joined > 0 {
            joined -= 1;
            continue;
        }
        if let Some(h) = hit {
            joined = h.lines - 1;
            row.amount_cents = h.amount_cents;
            row.stored_id = Some(h.id);
            if h.keeps_texts {
                row.category.clear();
                row.category_parts.clear();
                row.note.clear();
            }
        }
        out.push(row);
    }
    Ok(out)
}

/// For each row the booking it starts, if the purposes are written in this form; each booking
/// once: two equal payments of a day stay two.
fn find_bookings(
    stored: &HashMap<String, Vec<Stored>>,
    rows: &[MmRow],
    first_line: bool,
) -> Vec<Option<Hit>> {
    let mut used = HashSet::new();
    let mut hits: Vec<Option<Hit>> = Vec::with_capacity(rows.len());
    while let Some(row) = rows.get(hits.len()) {
        let rest = &rows[hits.len()..];
        let day = stored.get(&row.booking_date).map_or(&[][..], Vec::as_slice);
        let mut hit: Option<(&Stored, usize)> = None;
        let mut alike = 0;
        for s in day {
            let fits = s.wrote(row, first_line);
            if !fits && !s.wrote(row, !first_line) {
                continue;
            }
            let lines = s.lines(rest);
            // in either form, and also as a part of a split booking: the file does not say
            // which one a line is
            if lines.is_some() || s.parts.contains(&row.amount_cents) {
                alike += usize::from(!s.deleted);
            }
            if let Some(lines) = lines.filter(|_| fits && !used.contains(&s.id))
                && hit.is_none_or(|(_, most)| lines > most)
            {
                hit = Some((s, lines));
            }
        }
        let Some((s, lines)) = hit else {
            hits.push(None);
            continue;
        };
        used.insert(s.id);
        hits.push(Some(Hit {
            id: s.id,
            amount_cents: s.amount_cents,
            lines,
            // the parts here keep their own categories and notes
            keeps_texts: !s.parts.is_empty() || alike > 1,
        }));
        hits.extend((1..lines).map(|_| None));
    }
    hits
}

/// The bookings of the account on the days of `rows`, deleted ones last: they are not imported
/// again either.
fn stored_by_day(
    vault: &Vault,
    conn: &Connection,
    account: i64,
    rows: &[MmRow],
) -> CoreResult<HashMap<String, Vec<Stored>>> {
    let days = rows.iter().map(|r| r.booking_date.as_str());
    let (Some(first), Some(last)) = (days.clone().min(), days.max()) else {
        return Ok(HashMap::new());
    };
    let mut parts: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut q = conn.prepare(
        "SELECT s.transaction_id, s.amount_cents
           FROM transaction_splits s JOIN transactions t ON t.id = s.transaction_id
          WHERE t.account_id = ?1 AND t.booking_date BETWEEN ?2 AND ?3
          ORDER BY s.transaction_id, s.position, s.id",
    )?;
    let mut found = q.query(params![account, first, last])?;
    while let Some(r) = found.next()? {
        parts.entry(r.get(0)?).or_default().push(r.get(1)?);
    }
    let deleted: HashSet<i64> = conn
        .prepare(
            "SELECT id FROM transactions
              WHERE account_id = ?1 AND booking_date BETWEEN ?2 AND ?3 AND deleted_ms IS NOT NULL",
        )?
        .query_map(params![account, first, last], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut bookings = vault.account_bookings_with_deleted(conn, account, first, last)?;
    bookings.sort_by_key(|b| (deleted.contains(&b.id), b.id));
    let read = |text: &str| clean_bank_text(text.replace(['\r', '\n'], " ").trim());
    let mut out: HashMap<String, Vec<Stored>> = HashMap::new();
    for b in bookings {
        let names = [csv_name(&b), &b.counterparty];
        let written = |first_line| {
            names.map(|n| read(&csv_purpose(&b.purpose, &b.clean_purpose, n, first_line)))
        };
        let stored = Stored {
            id: b.id,
            whole: written(false),
            first_line: written(true),
            names: names.map(read),
            iban: normalize_iban(&b.counterparty_iban),
            currency: b.currency.clone(),
            amount_cents: b.amount_cents,
            deleted: deleted.contains(&b.id),
            parts: parts.remove(&b.id).unwrap_or_default(),
        };
        out.entry(b.booking_date).or_default().push(stored);
    }
    Ok(out)
}
