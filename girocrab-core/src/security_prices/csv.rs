//! Price import of one security from a file: parse → preview (dry run) → commit.
//!
//! The caller names the security (the position the import was started from). A CSV has a header with
//! a date and a price column: `Datum;Kurs(;Währung)` or a price portal's history
//! (`Date,Open,High,Low,Close,Adj Close,Volume`; `Close` counts, `Adj Close` is ignored). With an
//! `ISIN` column only the rows of that security are taken. A chart answer saved as a file (JSON,
//! [`super::chart_json`]) is read as well.
//!
//! Delimiter, decimal separator and date order are detected from the whole file. The currency is
//! never guessed: it comes from the file or from the caller. Unreadable rows are rejected with
//! their line and a reason that never repeats file content. The same file again changes nothing.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, params};

use super::coins::price_key;
use super::{IMPORT, holding_currency};
use crate::dates::{now_ms, today, ymd};
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;
use crate::vault::Vault;

/// A chart answer with 60 years of daily prices has about 2 MB.
const MAX_BYTES: usize = 5 * 1024 * 1024;
const MAX_ISSUES: usize = 50;
const SAMPLES: usize = 5;

/// A rejected row: its line (CSV) or entry number (JSON) and why.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PriceImportIssue {
    pub line: u32,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PriceImportSample {
    pub date: String,
    pub price_micros: i64,
    pub currency: String,
}

/// Dry run: what an import would do. Nothing is stored.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PriceImportPreview {
    pub new_prices: u32,
    pub overwritten: u32,
    pub unchanged: u32,
    pub rejected: u32,
    /// A rejected row is faulty, not just without a price: the file cannot replace the series.
    pub faulty: bool,
    /// The file is in other units than the stored prices (e.g. after a split): it is only imported
    /// if it replaces the series.
    pub other_units: bool,
    /// Days of imported prices the file does not state, oldest first; replacing the series removes
    /// them. [`Vault::import_price_data`] takes them as confirmed.
    pub not_in_file: Vec<String>,
    /// Rows replaced by a later row of the same file for the same day.
    pub duplicates_in_file: u32,
    /// The file names no currency: the user has to choose one, nothing else is filled in yet.
    pub needs_currency: bool,
    pub currencies: Vec<String>,
    /// The currency of the position if prices of the file are in another one: probably a listing
    /// at another exchange. The import stays possible, nothing is converted.
    pub differs_from_holding: Option<String>,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    /// Rejected rows, by line: at most 50, with more not always the first ones (`rejected` counts all).
    pub issues: Vec<PriceImportIssue>,
    /// A chart answer (JSON): the issues name entries instead of lines.
    pub is_json: bool,
    /// The symbol the file names for its security (JSON), to compare with the stored one.
    pub file_symbol: Option<String>,
    /// What was converted, e.g. prices in pence to pounds; empty if nothing.
    pub note: String,
    pub samples: Vec<PriceImportSample>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PriceImportResult {
    pub imported: u32,
    pub overwritten: u32,
    pub unchanged: u32,
    pub rejected: u32,
    /// Earlier imported prices the replaced series no longer has.
    pub removed: u32,
}

pub(super) struct Row {
    pub(super) date: String,
    pub(super) micros: i64,
    pub(super) currency: String,
}

#[derive(Default)]
pub(super) struct Parsed {
    pub(super) json: bool,
    pub(super) needs_currency: bool,
    pub(super) rows: Vec<Row>,
    pub(super) issues: Vec<PriceImportIssue>,
    pub(super) rejected: u32,
    /// A rejected row is faulty, not just without a price or of another security.
    pub(super) faulty: bool,
    pub(super) symbol: Option<String>,
    /// The prices are in the units of this day; empty: unknown.
    pub(super) units_date: String,
    pub(super) note: String,
}

impl Parsed {
    pub(super) fn reject(&mut self, line: usize, reason: &'static str) {
        self.faulty = true;
        self.skip(line, reason);
    }

    /// Rejects a row that is normal in such a file, e.g. a day without a price.
    pub(super) fn skip(&mut self, line: usize, reason: &'static str) {
        self.rejected += 1;
        if self.issues.len() < MAX_ISSUES {
            self.issues.push(PriceImportIssue {
                line: u32::try_from(line).unwrap_or(u32::MAX),
                reason: tr(reason).to_string(),
            });
        }
    }
}

/// The main unit of a code for prices in its hundredth.
pub(super) fn main_unit(code: &str) -> Option<&'static str> {
    match code {
        "GBp" | "GBX" => Some("GBP"),
        "ZAc" | "ZAC" => Some("ZAR"),
        "ILA" => Some("ILS"),
        _ => None,
    }
}

/// Three capital letters, and not a subunit such as `GBX`.
pub(super) fn is_currency(c: &str) -> bool {
    c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase()) && main_unit(c).is_none()
}

fn decode(data: &[u8]) -> String {
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    match std::str::from_utf8(data) {
        Ok(s) => s.to_string(),
        // Excel's "CSV" in Western Europe is Windows-1252; Latin-1 covers its letters
        Err(_) => data.iter().map(|&b| b as char).collect(),
    }
}

/// The fields of a line; `None` if quotes are not closed or stand inside a field.
fn split_fields(line: &str, delim: char) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut rest = line.trim_matches(|c: char| c.is_whitespace() && c != delim);
    loop {
        let field;
        if let Some(mut quoted) = rest.trim_start_matches(' ').strip_prefix('"') {
            let mut text = String::new();
            loop {
                let (part, after) = quoted.split_once('"')?;
                text.push_str(part);
                match after.strip_prefix('"') {
                    Some(more) => {
                        text.push('"');
                        quoted = more;
                    }
                    None => {
                        rest = after.trim_start_matches(' ');
                        break;
                    }
                }
            }
            if !rest.is_empty() && !rest.starts_with(delim) {
                return None;
            }
            field = text;
        } else {
            let end = rest.find(delim).unwrap_or(rest.len());
            field = rest[..end].to_string();
            if field.contains('"') {
                return None;
            }
            rest = &rest[end..];
        }
        out.push(field.trim().to_string());
        match rest.strip_prefix(delim) {
            Some(more) => rest = more,
            None => return Some(out),
        }
    }
}

#[derive(Default)]
struct Columns {
    date: Option<usize>,
    price: Option<usize>,
    isin: Option<usize>,
    currency: Option<usize>,
}

fn columns(header: &[String]) -> Columns {
    let mut c = Columns::default();
    let mut weak_price = None;
    for (i, h) in header.iter().enumerate() {
        let slot = match h.to_lowercase().as_str() {
            "date" | "datum" | "tag" | "day" | "stichtag" => &mut c.date,
            "close" | "schlusskurs" | "schluss" => &mut c.price,
            "kurs" | "price" | "preis" | "last" | "letzter" | "zuletzt" => &mut weak_price,
            "isin" => &mut c.isin,
            "währung" | "waehrung" | "currency" | "curr" | "whg" => &mut c.currency,
            _ => continue, // Open, High, Low, Adj Close, Volume …
        };
        slot.get_or_insert(i);
    }
    c.price = c.price.or(weak_price);
    c
}

#[derive(Clone, Copy, PartialEq)]
enum SlashOrder {
    DayFirst,
    MonthFirst,
    Unclear,
}

/// `a/b/yyyy`: which of the two numbers is the month, from all dates of the file.
fn slash_order<'a>(dates: impl Iterator<Item = &'a str>) -> SlashOrder {
    let (mut day_first, mut month_first) = (false, false);
    for d in dates {
        let p: Vec<&str> = d.split('/').collect();
        if let [a, b, _] = p[..] {
            // 13 to 31 can only be a day; a larger number is an error and proves nothing
            let is_day = |s: &str| s.parse::<u32>().is_ok_and(|n| (13..=31).contains(&n));
            day_first |= is_day(a);
            month_first |= is_day(b);
        }
    }
    match (day_first, month_first) {
        (true, false) => SlashOrder::DayFirst,
        (false, true) => SlashOrder::MonthFirst,
        _ => SlashOrder::Unclear,
    }
}

/// `YYYY-MM-DD` (also followed by a time), `DD.MM.YYYY`, or `a/b/YYYY` in the file's order.
fn parse_date(s: &str, order: SlashOrder) -> Result<String, &'static str> {
    const BAD: &str = "Datum nicht lesbar";
    let day = s.split(['T', ' ']).next().unwrap_or_default();
    let sep = ['-', '.', '/'].into_iter().find(|c| day.contains(*c));
    let parts: Vec<&str> = sep.map_or(vec![], |c| day.split(c).collect());
    let (y, m, d) = match (sep, &parts[..], order) {
        (Some('-'), [y, m, d], _) | (Some('.'), [d, m, y], _) => (y, m, d),
        (Some('/'), [d, m, y], SlashOrder::DayFirst) => (y, m, d),
        (Some('/'), [m, d, y], SlashOrder::MonthFirst) => (y, m, d),
        (Some('/'), [_, _, _], SlashOrder::Unclear) => {
            return Err("Datumsformat nicht eindeutig (Tag/Monat oder Monat/Tag)");
        }
        _ => return Err(BAD),
    };
    let date = match (y.parse::<i32>(), m.parse(), d.parse()) {
        (Ok(y), Ok(m), Ok(d)) if (1900..=9999).contains(&y) => ymd(y, m, d).ok_or(BAD)?,
        _ => return Err(BAD),
    };
    if date > today() {
        return Err("Datum liegt in der Zukunft");
    }
    Ok(date.to_string())
}

/// The decimal separator a number proves on its own; `None` for `7` and for `1.234`, which may be
/// 1234 or 1.234.
fn proven_decimal(s: &str) -> Option<char> {
    let other = |c| if c == '.' { ',' } else { '.' };
    let last = s.rfind(['.', ','])?;
    let sep = if s[last..].starts_with('.') { '.' } else { ',' };
    if s.contains(other(sep)) {
        return Some(sep);
    }
    if s.matches(sep).count() > 1 {
        return Some(other(sep)); // 1.234.567
    }
    let (int, frac) = (&s[..last], &s[last + 1..]);
    (frac.len() != 3 || int.len() > 3 || matches!(int, "" | "0")).then_some(sep)
}

/// The decimal separators the prices of a file prove.
#[derive(Clone, Copy, Default)]
struct Decimals {
    point: bool,
    comma: bool,
}

/// A price as millionths. What `1.234` means is decided by the other prices of the file; with
/// contradicting hints it is unreadable. [`parse`] refuses a file without any hint.
fn parse_micros(s: &str, file: Decimals) -> Option<i64> {
    let decimal = match (proven_decimal(s), file.point, file.comma) {
        (Some(c), _, _) => c,
        (None, true, true) if s.contains(['.', ',']) => return None,
        (None, true, _) => '.',
        (None, false, true) => ',',
        (None, false, false) => s.chars().find(|c| ".,".contains(*c)).unwrap_or('.'),
    };
    let group = if decimal == '.' { ',' } else { '.' };
    let (int, frac) = s.split_once(decimal).unwrap_or((s, ""));
    let groups: Vec<&str> = int.split(group).collect();
    let grouped = groups.len() > 1;
    if grouped && (!(1..=3).contains(&groups[0].len()) || groups[1..].iter().any(|g| g.len() != 3))
    {
        return None;
    }
    let int = groups.concat();
    let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    if int.len() + frac.len() == 0 || int.len() > 12 || !digits(&int) || !digits(frac) {
        return None;
    }
    // seven decimals, the last one only for rounding
    let tenths: i64 = format!("{int}{:0<7}", &frac[..frac.len().min(7)])
        .parse()
        .ok()?;
    Some(tenths.checked_add(5)? / 10)
}

/// Reads the prices of `key` (normalized) from `data`.
fn parse(data: &[u8], key: &str, currency: Option<&str>) -> CoreResult<Parsed> {
    if data.len() > MAX_BYTES {
        return Err(CoreError::invalid(tr(
            "Die Datei ist zu groß (mehr als 5 MB).",
        )));
    }
    let chosen = currency.map(str::trim).filter(|c| !c.is_empty());
    if chosen.is_some_and(|c| !is_currency(c)) {
        return Err(CoreError::invalid(tr(
            "Die Währung muss ein Code aus drei Großbuchstaben sein, z. B. EUR.",
        )));
    }
    let text = decode(data);
    if text.trim_start().starts_with('{') {
        return super::chart_json::parse(&text, chosen);
    }
    let mut lines = text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty());
    let Some((_, head)) = lines.next() else {
        return Err(CoreError::invalid(tr("Die Datei ist leer.")));
    };
    let delim = [',', '\t', ';']
        .into_iter()
        .max_by_key(|d| head.matches(*d).count())
        .unwrap_or(';');
    let header = split_fields(head, delim).unwrap_or_default();
    let cols = columns(&header);
    let (Some(date_col), Some(price_col)) = (cols.date, cols.price) else {
        return Err(CoreError::invalid(tr(
            "Die erste Zeile braucht Spalten für Datum und Kurs (z. B. „Datum;Kurs;Währung“ oder „Date,Close“).",
        )));
    };
    let mut p = Parsed::default();
    if cols.currency.is_none() && chosen.is_none() {
        p.needs_currency = true;
        return Ok(p);
    }
    let mut body: Vec<(usize, Vec<String>, String)> = Vec::new();
    for (n, l) in lines {
        // `1,23` in a file separated by commas is one field too many, not a price of 1
        match split_fields(l, delim).filter(|f| f.len() == header.len()) {
            Some(f) => {
                // thousands may also be set apart by a space or an apostrophe
                let price = f[price_col].replace(|c: char| c.is_whitespace() || c == '\'', "");
                body.push((n + 1, f, price));
            }
            None => p.reject(
                n + 1,
                "Falsche Zahl von Feldern oder fehlerhafte Anführungszeichen",
            ),
        }
    }
    let order = slash_order(body.iter().map(|(_, f, _)| f[date_col].as_str()));
    let mut valid: Vec<(usize, String, String, &str)> = Vec::new();
    for (line, f, price) in &body {
        if let Some(c) = cols.isin {
            match price_key(&f[c]) {
                Some(own) if own == key => {}
                Some(_) => {
                    p.skip(*line, "Die Zeile gehört nicht zu diesem Wertpapier");
                    continue;
                }
                None => {
                    p.reject(*line, "ISIN fehlt oder ist ungültig");
                    continue;
                }
            }
        }
        let date = match parse_date(&f[date_col], order) {
            Ok(d) => d,
            Err(reason) => {
                p.reject(*line, reason);
                continue;
            }
        };
        if price.is_empty() || price.eq_ignore_ascii_case("null") {
            p.skip(*line, "Kein Schlusskurs für diesen Tag");
            continue;
        }
        let stated = cols
            .currency
            .map(|c| f[c].clone())
            .filter(|c| !c.is_empty())
            .or_else(|| chosen.map(Into::into));
        let Some(currency) = stated else {
            p.reject(*line, "Währung fehlt");
            continue;
        };
        if !is_currency(&currency) {
            p.reject(*line, "Währung ist kein Code aus drei Großbuchstaben");
            continue;
        }
        valid.push((*line, date, currency, price));
    }
    // only rows that are valid otherwise tell how the file writes numbers
    let mut decimals = Decimals::default();
    let mut ambiguous = false;
    for (_, _, _, price) in &valid {
        if parse_micros(price, Decimals::default()).is_none_or(|p| p == 0) {
            continue; // `n.a.` proves nothing
        }
        match proven_decimal(price) {
            Some('.') => decimals.point = true,
            Some(_) => decimals.comma = true,
            None => ambiguous |= price.contains(['.', ',']),
        }
    }
    if ambiguous && !decimals.point && !decimals.comma {
        return Err(CoreError::invalid(tr(
            "In der Datei ist nicht erkennbar, ob Punkt oder Komma die Nachkommastellen trennt (z. B. bei „1.234“). Es wurde nichts importiert.",
        )));
    }
    for (line, date, currency, price) in valid {
        match parse_micros(price, decimals) {
            None => p.reject(line, "Kurs fehlt oder ist nicht lesbar"),
            Some(0) => p.reject(line, "Kurs muss größer als 0 sein"),
            Some(micros) => p.rows.push(Row {
                date,
                micros,
                currency,
            }),
        }
    }
    p.issues.sort_by_key(|i| i.line);
    Ok(p)
}

/// What an import would write: the last row per day, split by what is stored already.
#[derive(Default)]
struct Plan {
    /// New or changed rows, oldest first.
    write: Vec<Row>,
    /// Stored days the file does not state.
    missing: Vec<String>,
    other_units: bool,
    new: u32,
    overwritten: u32,
    unchanged: u32,
    duplicates: u32,
    dates: Option<(String, String)>,
    currencies: BTreeSet<String>,
    samples: Vec<PriceImportSample>,
}

/// A price of an earlier import.
pub(super) struct Stored {
    micros: i64,
    currency: String,
    units_date: String,
}

/// The prices of `key` one source has stored, by day.
pub(super) fn stored_from(
    conn: &Connection,
    key: &str,
    source: &str,
) -> CoreResult<BTreeMap<String, Stored>> {
    let mut q = conn.prepare(
        "SELECT date, price_micros, currency, units_date FROM security_prices
         WHERE key = ?1 AND source = ?2 AND price_micros > 0",
    )?;
    let rows = q.query_map([key, source], |r| {
        let price = Stored {
            micros: r.get(1)?,
            currency: r.get(2)?,
            units_date: r.get(3)?,
        };
        Ok((r.get(0)?, price))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// After a split a portal restates its whole history (4:1 turns 400 into 100). A file in other units
/// than the stored prices shows as one clear factor on all common days (at least two: a single day is
/// a correction).
fn other_units(stored: &BTreeMap<String, Stored>, file: &BTreeMap<String, Row>) -> bool {
    let ratios: Vec<f64> = file
        .iter()
        .filter_map(|(day, new)| Some((stored.get(day)?, new)))
        .filter(|(old, new)| old.currency == new.currency)
        .map(|(old, new)| new.micros as f64 / old.micros as f64)
        .collect();
    let low = ratios.iter().copied().fold(f64::INFINITY, f64::min);
    let high = ratios.iter().copied().fold(0.0, f64::max);
    // the smallest usual split is 3:2; a price stored during the trading day may be a bit off
    ratios.len() > 1 && high <= low * 1.1 && (low >= 1.4 || high <= 1.0 / 1.4)
}

fn plan(conn: &Connection, key: &str, rows: Vec<Row>, units_date: &str) -> CoreResult<Plan> {
    let mut out = Plan::default();
    let mut file = BTreeMap::new();
    for r in rows {
        if file.insert(r.date.clone(), r).is_some() {
            out.duplicates += 1;
        }
    }
    let stored = stored_from(conn, key, IMPORT)?;
    out.other_units = other_units(&stored, &file);
    out.missing = stored
        .keys()
        .filter(|day| !file.contains_key(*day))
        .cloned()
        .collect();
    out.dates = file
        .first_key_value()
        .zip(file.last_key_value())
        .map(|((a, _), (b, _))| (a.clone(), b.clone()));
    for r in file.into_values() {
        out.currencies.insert(r.currency.clone());
        if out.samples.len() < SAMPLES {
            out.samples.push(PriceImportSample {
                date: r.date.clone(),
                price_micros: r.micros,
                currency: r.currency.clone(),
            });
        }
        match stored.get(&r.date) {
            Some(s) if s.micros == r.micros && s.currency == r.currency => {
                out.unchanged += 1;
                if units_date <= s.units_date.as_str() {
                    continue; // else the same price is now known to be in newer units
                }
            }
            Some(_) => out.overwritten += 1,
            None => out.new += 1,
        }
        out.write.push(r);
    }
    Ok(out)
}

fn count(days: &[String]) -> u32 {
    u32::try_from(days.len()).unwrap_or(u32::MAX)
}

/// The user confirmed a deletion of other prices than those stored now.
pub(super) fn changed_meanwhile() -> CoreError {
    CoreError::invalid(tr(
        "Die gespeicherten Kurse sind inzwischen andere. Es wurde nichts gelöscht oder übernommen. Bitte prüfen Sie die neuen Angaben.",
    ))
}

pub(super) fn checked_key(key: &str) -> CoreResult<String> {
    price_key(key)
        .ok_or_else(|| CoreError::invalid(tr("Die ISIN ist ungültig (Prüfziffer stimmt nicht).")))
}

#[uniffi::export]
impl Vault {
    /// Dry run of a price import for the security `key` (ISIN or `crypto:<ticker>`). `currency` is the one the user chose for a
    /// file that names none. Nothing is stored.
    pub fn preview_price_import(
        &self,
        key: String,
        data: Vec<u8>,
        currency: Option<String>,
    ) -> CoreResult<PriceImportPreview> {
        let key = checked_key(&key)?;
        let parsed = parse(&data, &key, currency.as_deref())?;
        let db = self.db()?;
        let plan = plan(&db, &key, parsed.rows, &parsed.units_date)?;
        let holding = holding_currency(&db, &key)?;
        let (date_from, date_to) = plan.dates.unzip();
        Ok(PriceImportPreview {
            new_prices: plan.new,
            overwritten: plan.overwritten,
            unchanged: plan.unchanged,
            rejected: parsed.rejected,
            faulty: parsed.faulty,
            other_units: plan.other_units,
            not_in_file: plan.missing,
            duplicates_in_file: plan.duplicates,
            needs_currency: parsed.needs_currency,
            differs_from_holding: holding.filter(|own| plan.currencies.iter().any(|c| c != own)),
            currencies: plan.currencies.into_iter().collect(),
            date_from,
            date_to,
            issues: parsed.issues,
            is_json: parsed.json,
            file_symbol: parsed.symbol,
            note: parsed.note,
            samples: plan.samples,
        })
    }

    /// Imports the prices of `key` all or nothing, see [`Self::preview_price_import`]. The same
    /// file again changes nothing. With `replacing` the file takes the place of all earlier
    /// imported prices of the security (typed-in ones stay); a file in other units needs it. Days
    /// the file has no price for are removed, so a file with faulty rows is refused. `replacing`
    /// names those days as the user confirmed them (`not_in_file` of the preview): if they are
    /// others by now, e.g. after a merge, nothing is written.
    pub fn import_price_data(
        &self,
        key: String,
        data: Vec<u8>,
        currency: Option<String>,
        replacing: Option<Vec<String>>,
    ) -> CoreResult<PriceImportResult> {
        let key = checked_key(&key)?;
        let parsed = parse(&data, &key, currency.as_deref())?;
        if parsed.needs_currency {
            return Err(CoreError::invalid(tr(
                "Die Währung fehlt. Es wurde nichts importiert.",
            )));
        }
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        let plan = plan(&tx, &key, parsed.rows, &parsed.units_date)?;
        if plan.other_units && replacing.is_none() {
            return Err(CoreError::invalid(tr(
                "Die Datei hat eine andere Stückelung als die gespeicherten Kurse, z. B. nach einem Aktiensplit. Sie kann die importierten Kurse nur vollständig ersetzen.",
            )));
        }
        // the day of a faulty row would count as missing and be removed
        if replacing.is_some() && parsed.faulty {
            return Err(CoreError::invalid(tr(
                "Die Datei enthält fehlerhafte Zeilen und kann die gespeicherten Kurse deshalb nicht ersetzen.",
            )));
        }
        // a file without any price replaces nothing
        let removed = match replacing.filter(|_| plan.dates.is_some()) {
            Some(confirmed) if confirmed != plan.missing => return Err(changed_meanwhile()),
            Some(_) => &plan.missing[..],
            None => &[],
        };
        let now = now_ms();
        {
            // strictly after the stored import, also when this device's clock is behind
            let mut put = tx.prepare(
                "INSERT INTO security_prices(key, date, price_micros, currency, source, units_date, imported_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(key, date, source) DO UPDATE SET
                     price_micros = excluded.price_micros, currency = excluded.currency,
                     units_date = excluded.units_date,
                     imported_ms = MAX(excluded.imported_ms, imported_ms + 1)",
            )?;
            for r in &plan.write {
                let units = &parsed.units_date;
                put.execute(params![
                    key, r.date, r.micros, r.currency, IMPORT, units, now
                ])?;
            }
            let mut remove = tx.prepare(
                "UPDATE security_prices SET price_micros = 0, imported_ms = MAX(?4, imported_ms + 1)
                 WHERE key = ?1 AND date = ?2 AND source = ?3",
            )?;
            for day in removed {
                remove.execute(params![key, day, IMPORT, now])?;
            }
        }
        tx.commit()?;
        Ok(PriceImportResult {
            imported: plan.new,
            overwritten: plan.overwritten,
            unchanged: plan.unchanged,
            rejected: parsed.rejected,
            removed: count(removed),
        })
    }
}
