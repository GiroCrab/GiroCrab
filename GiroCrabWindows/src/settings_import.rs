//! Pure texts and checks behind the "Import, Export & Einstellungen" dialog
//! (`ui/settings_import_dialog.slint`, wired in `settings_import_ui.rs`): file checks before an
//! import, the Amazon capture check, export rows, backup rules, settings lines and the
//! Abrufprotokoll. No vault access here, so everything is unit-testable.

use std::collections::HashSet;

use girocrab_core::export::esc;
use girocrab_core::iban::has_iban_shape;
use girocrab_core::importers::amazon_orders::{
    Capture, bookings, is_asin, parse_date, price_cents,
};
use girocrab_core::importers::moneymoney_db::{
    MoneyMoneyDbAccount, MoneyMoneyDbAccountCheck, MoneyMoneyDbAccountChoice,
    MoneyMoneyDbImportProgress, MoneyMoneyDbImportResult,
};
use girocrab_core::importers::moneymoney_import::{
    MmRow, fingerprint, parse_camt_statement, parse_csv_export, parse_export,
    parse_mt940_statement, parse_xml_export, split_category,
};
use girocrab_core::sync_log::{SyncLogEntry, SyncLogOutcome, SyncLogSource};
use girocrab_core::{
    ConnectorKind, MoneyMoneyImportPreview, MoneyMoneyImportResult, SettingEntry, Vault,
};

/// One list line of the dialog.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Line {
    pub title: String,
    pub detail: String,
}

/// FinTS product registration choices, in menu order (stored values of the core).
pub const PRODUCT_MODES: [(&str, &str); 3] = [
    ("", "Noch nicht festgelegt"),
    ("builtin", "Eingebaute Registrierung"),
    ("own", "Eigene Produkt-ID"),
];

pub fn product_mode_names() -> Vec<String> {
    PRODUCT_MODES.iter().map(|m| m.1.to_string()).collect()
}

pub fn product_mode_index(mode: &str) -> i32 {
    PRODUCT_MODES.iter().position(|m| m.0 == mode).unwrap_or(0) as i32
}

pub fn product_mode_value(index: i32) -> &'static str {
    usize::try_from(index)
        .ok()
        .and_then(|i| PRODUCT_MODES.get(i))
        .map_or("", |m| m.0)
}

pub fn product_source_text(source: &str) -> String {
    match source {
        "builtin" => "Verwendet wird die eingebaute Registrierung.".into(),
        "own" => "Verwendet wird die eigene Produkt-ID.".into(),
        _ => "Es ist keine Registrierung verfügbar: eigene Produkt-ID eintragen.".into(),
    }
}

// ---- import file check ---------------------------------------------------------------------------

/// What a statement file contains, before the core's dry run.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FileCheck {
    pub format: &'static str,
    pub rows: usize,
    pub with_valid_iban: usize,
    /// Rows whose fingerprint already occurred earlier in the same file.
    pub repeated_in_file: usize,
    pub categories: Vec<String>,
}

/// Parses a statement with the parser of its format; unknown content falls back to detection.
pub fn parse_statement(name: &str, data: &[u8]) -> Result<(&'static str, Vec<MmRow>), String> {
    let lower = name.to_lowercase();
    let text = String::from_utf8_lossy(data);
    let (format, rows) = if lower.ends_with(".sta") || lower.ends_with(".mt940") {
        ("MT940", parse_mt940_statement(&text))
    } else if lower.ends_with(".csv") {
        ("CSV", parse_csv_export(&text).map_err(|e| e.to_string())?)
    } else if lower.ends_with(".xml") && text.contains("camt.053") {
        ("CAMT.053", parse_camt_statement(&text))
    } else if lower.ends_with(".xml") {
        ("XML", parse_xml_export(&text).map_err(|e| e.to_string())?)
    } else {
        ("Erkannt", parse_export(data).map_err(|e| e.to_string())?)
    };
    if rows.is_empty() {
        // The content may differ from the extension: let the core detect it.
        let rows = parse_export(data).map_err(|e| e.to_string())?;
        return Ok(("Erkannt", rows));
    }
    Ok((format, rows))
}

pub fn check_rows(format: &'static str, rows: &[MmRow]) -> FileCheck {
    let mut seen = HashSet::new();
    let mut repeated = 0;
    let mut cats: Vec<String> = vec![];
    for r in rows {
        let key = fingerprint(
            &r.booking_date,
            r.amount_cents,
            &r.iban,
            &r.name,
            &r.purpose,
        );
        if !seen.insert(key) {
            repeated += 1;
        }
        let path = if r.category_parts.is_empty() {
            split_category(&r.category)
        } else {
            r.category_parts.clone()
        };
        if !path.is_empty() {
            cats.push(path.join(" › "));
        }
    }
    cats.sort();
    cats.dedup();
    FileCheck {
        format,
        rows: rows.len(),
        with_valid_iban: rows.iter().filter(|r| has_iban_shape(&r.iban)).count(),
        repeated_in_file: repeated,
        categories: cats,
    }
}

pub fn file_check_text(c: &FileCheck) -> String {
    let mut s = format!(
        "{}: {} Zeilen, davon {} mit gültiger IBAN.",
        c.format, c.rows, c.with_valid_iban
    );
    if c.repeated_in_file > 0 {
        s.push_str(&format!(
            " {} Zeilen kommen in der Datei doppelt vor.",
            c.repeated_in_file
        ));
    }
    if !c.categories.is_empty() {
        s.push_str(&format!(" {} Kategorien erkannt.", c.categories.len()));
    }
    s
}

pub fn preview_text(p: &MoneyMoneyImportPreview, date: &dyn Fn(&str) -> String) -> String {
    let mut s = format!(
        "{} Zeilen: {} neu, {} bereits vorhanden",
        p.total_rows, p.new_bookings, p.duplicates_skipped_or_enriched
    );
    if let (Some(a), Some(b)) = (&p.date_range_start, &p.date_range_end) {
        s.push_str(&format!(", {} bis {}", date(a), date(b)));
    }
    if p.notes_count > 0 {
        s.push_str(&format!(", {} Notizen", p.notes_count));
    }
    s.push('.');
    s
}

pub fn import_result_text(r: &MoneyMoneyImportResult) -> String {
    format!(
        "Import: {} neu, {} bereits vorhanden, {} ergänzt{}.",
        r.imported,
        r.duplicates,
        r.enriched,
        if r.account_created {
            " (neues Konto angelegt)"
        } else {
            ""
        }
    )
}

/// The accounts a database import sends from here, without a target picker: each with its
/// suggested kind and target. One whose IBAN fits several accounts (#1993) stays out, as
/// neither a guess nor a new account is the user's choice; their number comes back for the result.
pub fn db_account_choices(
    accounts: &[MoneyMoneyDbAccount],
) -> (Vec<MoneyMoneyDbAccountChoice>, usize) {
    let choices = accounts
        .iter()
        .map(|a| MoneyMoneyDbAccountChoice {
            mm_id: a.mm_id,
            import: !a.target_needs_choice,
            kind: a.suggested_kind,
            target_account_id: a.existing_account_id,
        })
        .collect();
    let left_out = accounts.iter().filter(|a| a.target_needs_choice).count();
    (choices, left_out)
}

/// What the result adds for the accounts [`db_account_choices`] left out. A count, no names:
/// the line stays on screen when privacy mode is switched on (like the export status).
pub fn db_left_out_text(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => " 1 Konto nicht importiert, weil mehrere Konten zur IBAN passen.".into(),
        n => format!(" {n} Konten nicht importiert, weil mehrere Konten zur IBAN passen."),
    }
}

/// `names`: list the accounts whose check failed; `false` gives counts only (privacy mode and
/// the status line, which stays on screen when privacy mode is switched on).
pub fn db_result_text(r: &MoneyMoneyDbImportResult, names: bool) -> String {
    let line = format!(
        "Datenimport: {} neue Umsätze, {} Duplikate, {} ergänzt, {} Konten neu, {} zusammengeführt, {} Kategorien angelegt.",
        r.bookings_new,
        r.bookings_duplicates,
        r.bookings_enriched,
        r.accounts_created,
        r.accounts_merged,
        r.categories_created
    );
    line + &db_checks_text(&r.account_checks, names)
}

/// Warning for the accounts whose check after the import failed (`ok == false`, #2216).
/// The core already treats a difference to a balance kept by the bank as fine, so only
/// `ok` decides. Empty when every check passed. Without `names` a count only.
fn db_checks_text(checks: &[MoneyMoneyDbAccountCheck], names: bool) -> String {
    let bad: Vec<&str> = checks
        .iter()
        .filter(|c| !c.ok)
        .map(|c| c.name.as_str())
        .collect();
    if bad.is_empty() {
        return String::new();
    }
    let mut s = format!(
        " Achtung: {} von {} Konten weichen von den importierten Daten ab",
        bad.len(),
        checks.len()
    );
    if names {
        s.push_str(": ");
        s.push_str(&bad.join(", "));
    }
    s.push('.');
    s
}

/// The persistent status line gets counts only. A separate, temporary line can show the name.
pub fn progress_text(p: &MoneyMoneyDbImportProgress, names: bool) -> String {
    if p.account_index == 0 {
        return "Datenbank wird gelesen …".into();
    }
    if p.account_name.is_empty() {
        return "Wird abgeschlossen …".into();
    }
    let mut line = format!("Konto {} von {}", p.account_index, p.account_count);
    if names {
        line.push_str(": ");
        line.push_str(&p.account_name);
    }
    line + &format!(" ({} von {} Umsätzen)", p.bookings_done, p.bookings_total)
}

// ---- Amazon capture ------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AmazonCheck {
    pub orders: usize,
    pub cancelled: usize,
    pub items: usize,
    pub items_without_asin: usize,
    pub bad_dates: usize,
    pub bookings: usize,
    pub total_cents: i64,
    /// Orders whose summary rows carry a readable price.
    pub priced_orders: usize,
}

pub fn amazon_check(json: &str) -> Result<AmazonCheck, String> {
    let capture: Capture = serde_json::from_str(json)
        .map_err(|_| "Das ist kein Bestell-Export (JSON).".to_string())?;
    if capture.orders.is_empty() {
        return Err("Keine Bestellungen erkannt.".into());
    }
    let items: Vec<_> = capture.orders.iter().flat_map(|o| &o.items).collect();
    let bks = bookings(&capture.orders);
    Ok(AmazonCheck {
        orders: capture.orders.len(),
        cancelled: capture.orders.iter().filter(|o| o.cancelled).count(),
        items: items.len(),
        items_without_asin: items.iter().filter(|i| !is_asin(&i.asin)).count(),
        bad_dates: capture
            .orders
            .iter()
            .filter(|o| parse_date(&o.date).is_none())
            .count(),
        bookings: bks.len(),
        total_cents: bks.iter().map(|b| b.cents).sum(),
        priced_orders: capture
            .orders
            .iter()
            .filter(|o| o.rows.iter().any(|r| price_cents(&r.value).is_some()))
            .count(),
    })
}

pub fn amazon_text(c: &AmazonCheck, eur: &dyn Fn(i64) -> String) -> String {
    let mut s = format!(
        "{} Bestellungen ({} storniert), {} Artikel, {} Buchungen über {}.",
        c.orders,
        c.cancelled,
        c.items,
        c.bookings,
        eur(c.total_cents)
    );
    if c.bad_dates > 0 {
        s.push_str(&format!(
            " {} Bestellungen ohne lesbares Datum.",
            c.bad_dates
        ));
    }
    if c.items_without_asin > 0 {
        s.push_str(&format!(
            " {} Artikel ohne Produkt-ID.",
            c.items_without_asin
        ));
    }
    s
}

// ---- export ----------------------------------------------------------------------------------------

/// Column switches of the CSV export tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CsvOptions {
    pub category: bool,
    pub note: bool,
    pub iban: bool,
    pub running_balance: bool,
    pub value_date: bool,
    pub bank: bool,
}

/// Maps the switches onto the core's CSV columns (daily balance and tags are not
/// offered here).
pub fn csv_columns(o: CsvOptions) -> girocrab_core::export::ExportCsvColumns {
    girocrab_core::export::ExportCsvColumns {
        category: o.category,
        note: o.note,
        daily_balance: false,
        running_balance: o.running_balance,
        iban: o.iban,
        tags: false,
        value_date: o.value_date,
        bank: o.bank,
    }
}

/// How a CSV export writes its files (#2400): file-splitting mode stays separate from
/// the account scope so a group scope with "Pro Konto eine Datei" writes one file per
/// account in the scope rather than a single combined file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CsvTarget {
    Combined(Vec<i64>),
    /// `Some(ids)` = one file per account in `ids`; `None` = every eligible account.
    PerAccount(Option<Vec<i64>>),
}

/// Resolves the CSV output plan from the file-splitting switch, optional sidebar scope,
/// archived-account toggle, and the dropdown account.
pub fn csv_target(
    per_account: bool,
    scope: Option<&crate::nav::ExportScope>,
    include_archived: bool,
    dropdown_account: Option<i64>,
) -> Result<CsvTarget, String> {
    let scope_ids = scope.map(|s| export_ids(&s.ids, &s.archived, include_archived));
    if scope_ids.as_ref().is_some_and(Vec::is_empty) {
        return Err("Kein aktives Konto in der Auswahl.".to_string());
    }
    if per_account {
        Ok(CsvTarget::PerAccount(scope_ids))
    } else if let Some(ids) = scope_ids {
        Ok(CsvTarget::Combined(ids))
    } else if let Some(id) = dropdown_account {
        Ok(CsvTarget::Combined(vec![id]))
    } else {
        Err("Kein Konto vorhanden.".to_string())
    }
}

/// Pure decision for a right-clicked sidebar row's export action (#2400).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SideExportAction {
    BlockedPrivacy,
    Open(crate::nav::ExportScope),
    Empty,
    Ignored,
}

pub fn side_export_action(
    privacy: bool,
    key: &str,
    accounts: &[girocrab_core::Account],
    groups: &[girocrab_core::UserGroup],
    mode: crate::nav::GroupMode,
) -> SideExportAction {
    if privacy {
        return SideExportAction::BlockedPrivacy;
    }
    match crate::nav::export_scope(key, accounts, groups, mode) {
        Some(s) if !s.ids.is_empty() => SideExportAction::Open(s),
        Some(_) => SideExportAction::Empty,
        None => SideExportAction::Ignored,
    }
}

/// How an incoming dialog-load request updates the active export scope (#2400).
/// Tracks a request generation so superseded or failed loads never overwrite a newer
/// selection or leak a stale scope into a subsequent normal open.
#[derive(Debug, Default)]
pub struct ExportScopeState {
    pub scope: Option<crate::nav::ExportScope>,
    load_gen: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppliedScope {
    /// Stale load completion (superseded by a newer request); caller must ignore it.
    Stale,
    /// Normal open: clear any previous group scope, keep dropdown at index 0.
    Cleared,
    /// Single-account right-click: clear any previous group scope, disable `per_account`,
    /// and select the account's dropdown index (if still present).
    SingleAccount(Option<usize>),
    /// Multi-account right-click: replace the dropdown with the scope chip.
    MultiAccount(crate::nav::ExportScope),
}

impl ExportScopeState {
    pub fn begin_load(&mut self) -> u64 {
        self.load_gen += 1;
        self.load_gen
    }

    pub fn finish_load(
        &mut self,
        generation: u64,
        account_ids: &[i64],
        requested: Option<crate::nav::ExportScope>,
    ) -> AppliedScope {
        if generation != self.load_gen {
            return AppliedScope::Stale;
        }
        self.scope = None;
        let Some(scope) = requested else {
            return AppliedScope::Cleared;
        };
        if scope.ids.len() == 1 {
            let idx = account_ids.iter().position(|&id| id == scope.ids[0]);
            return AppliedScope::SingleAccount(idx);
        }
        self.scope = Some(scope.clone());
        AppliedScope::MultiAccount(scope)
    }

    pub fn clear(&mut self) {
        self.scope = None;
    }
}

/// The account ids an export writes (#2400). `include_archived` false drops the
/// archived ones — except for a scope of a single account: a right-clicked account
/// (archived or not) always exports itself, the switch is not offered for it. The
/// result must not be handed to the core empty: an empty `account_ids` filter
/// means "every account".
pub fn export_ids(ids: &[i64], archived: &[i64], include_archived: bool) -> Vec<i64> {
    if include_archived || ids.len() == 1 {
        return ids.to_vec();
    }
    ids.iter()
        .copied()
        .filter(|id| !archived.contains(id))
        .collect()
}

/// Comparison key for file names as NTFS sees them: each character uppercased on its own,
/// one to one (so `ς`, `σ` and `Σ` collide); multi-character mappings (`ß` → `SS`) are not applied.
fn ntfs_key(name: &str) -> String {
    name.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(u), None) => u,
                _ => c,
            }
        })
        .collect()
}

/// `name` for the first try (`i` < 2), then `stem-2.ext`, `stem-3.ext`, …
pub fn numbered_file_name(name: &str, i: u32) -> String {
    if i < 2 {
        return name.to_string();
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem}-{i}.{ext}"),
        _ => format!("{name}-{i}"),
    }
}

/// One CSV file name per account, in the given order: cleaned account name, unique within the
/// batch (case-insensitive like NTFS, see `ntfs_key`) and not taken in the folder (`exists`);
/// clashes get `-2`, `-3`, … The fixed prefix rules out reserved device names (`CON`, `NUL`, …).
pub fn per_account_file_names(
    names: &[String],
    today: &str,
    exists: impl Fn(&str) -> bool,
) -> Vec<String> {
    let mut taken = std::collections::HashSet::new();
    names
        .iter()
        .map(|n| {
            let base = crate::lists::safe_file_name(&n.replace(['/', '\\'], "_"), "Konto");
            let stem = format!("girocrab-umsaetze-{base}-{today}");
            let mut name = format!("{stem}.csv");
            let mut i = 2;
            while taken.contains(&ntfs_key(&name)) || exists(&name) {
                name = format!("{stem}-{i}.csv");
                i += 1;
            }
            taken.insert(ntfs_key(&name));
            name
        })
        .collect()
}

/// `YYYY-MM-DD` as typed; empty = no limit. Anything else is an error.
pub fn parse_day(text: &str) -> Result<Option<String>, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let ok = t.len() == 10
        && t.char_indices().all(|(i, c)| match i {
            4 | 7 => c == '-',
            _ => c.is_ascii_digit(),
        })
        && matches!(t[5..7].parse::<u32>(), Ok(1..=12))
        && t[8..10].parse::<u32>().is_ok_and(|d| {
            let (y, m) = (
                t[..4].parse::<u32>().unwrap_or(0),
                t[5..7].parse::<u32>().unwrap_or(0),
            );
            let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
            let days = match m {
                2 if leap => 29,
                2 => 28,
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            };
            (1..=days).contains(&d)
        });
    if ok {
        Ok(Some(t.to_string()))
    } else {
        Err(format!("„{t}“ ist kein Datum (JJJJ-MM-TT)."))
    }
}

/// Period menu of the export tab (`settings_import_dialog.slint`): 0 this month, 1 this year,
/// 2 all, 3 own Von/Bis, 4 the range of the main list.
pub const PERIOD_CUSTOM: i32 = 3;
pub const PERIOD_SELECTION: i32 = 4;

/// Maps the period menu onto the core's `date_from` / `date_to` (like the Mac export sheet).
/// `today` is `YYYY-MM-DD`; `list_from` is the start of the main list's range ("" = all).
/// An own range with Von after Bis (or a malformed day) is an error.
pub fn export_period(
    preset: i32,
    today: &str,
    from: &str,
    to: &str,
    list_from: &str,
) -> Result<(Option<String>, Option<String>), String> {
    match preset {
        0 => Ok((today.get(..7).map(|m| format!("{m}-01")), None)),
        1 => Ok((today.get(..4).map(|y| format!("{y}-01-01")), None)),
        PERIOD_CUSTOM => {
            let (from, to) = (parse_day(from)?, parse_day(to)?);
            match (&from, &to) {
                (Some(f), Some(t)) if f > t => Err(format!(
                    "„Von“ ({f}) liegt nach „Bis“ ({t}). Bitte den Zeitraum korrigieren."
                )),
                _ => Ok((from, to)),
            }
        }
        PERIOD_SELECTION => parse_day(list_from).map(|from| (from, Some(today.to_string()))),
        _ => Ok((None, None)),
    }
}

/// Hint below the period row; empty = the export buttons are enabled.
pub fn export_period_hint(preset: i32, from: &str, to: &str) -> String {
    if preset != PERIOD_CUSTOM {
        return String::new();
    }
    export_period(preset, "", from, to, "")
        .err()
        .unwrap_or_default()
}

/// CAMT version menu: 0 = `camt.053.001.02` (older programs), otherwise `camt.053.001.08`.
pub fn camt_version(index: i32) -> girocrab_core::export::CamtVersion {
    if index == 0 {
        girocrab_core::export::CamtVersion::V02
    } else {
        girocrab_core::export::CamtVersion::V08
    }
}

pub fn export_file_name(kind: &str, today: &str) -> String {
    match kind {
        "camt" => format!("girocrab-camt053-{today}.xml"),
        _ => format!("girocrab-umsaetze-{today}.csv"),
    }
}

/// Days since 1970-01-01 → (year, month, day), proleptic Gregorian.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// `2025-03-31T12:00:00+00:00` for the `CreDtTm` of a CAMT export.
pub fn iso_utc(unix_secs: i64) -> String {
    let (y, m, d) = civil(unix_secs.div_euclid(86_400));
    let s = unix_secs.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}+00:00",
        s / 3600,
        s % 3600 / 60,
        s % 60
    )
}

pub fn today(unix_secs: i64) -> String {
    iso_utc(unix_secs)[..10].to_string()
}

// ---- backup ------------------------------------------------------------------------------------------

pub fn validate_backup_password(pw: &str, repeat: &str, writing: bool) -> Result<(), String> {
    if pw.is_empty() {
        return Err("Bitte ein Passwort für die Sicherung angeben.".into());
    }
    // Same floor as the core's `write_backup` (and the Mac dialog): the backup is only
    // as strong as this password. Restoring takes any password, older backups may be shorter.
    if writing && pw.chars().count() < 8 {
        return Err("Das Passwort für die Sicherung muss mindestens 8 Zeichen lang sein.".into());
    }
    if writing && pw != repeat {
        return Err("Die beiden Passwörter stimmen nicht überein.".into());
    }
    Ok(())
}

// ---- settings --------------------------------------------------------------------------------------------

pub fn setting_lines(list: &[SettingEntry]) -> Vec<Line> {
    list.iter()
        .map(|s| Line {
            title: s.label.clone(),
            detail: format!(
                "{} · {}",
                s.group_title,
                if s.is_secret {
                    if s.has_value {
                        "gesetzt (verborgen)".to_string()
                    } else {
                        "nicht gesetzt".to_string()
                    }
                } else if s.value.is_empty() {
                    "leer".to_string()
                } else {
                    s.value.clone()
                }
            ),
        })
        .collect()
}

// ---- TAN-Verfahren (#2047) -------------------------------------------------------------------------------

/// A FinTS login in „TAN-Verfahren“ (Mac: `ConnectionEditSheet` › „TAN-Verfahren“): the methods
/// its bank allowed at the last sync and the stored choice ("" = automatic).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TanLogin {
    pub id: i64,
    pub name: String,
    pub synced: bool,
    pub offered: Vec<TanMethod>,
    pub chosen: String,
}

/// A method of the bank: its code as stored and its name (`Vault::fints_tan_functions`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TanMethod {
    pub code: String,
    pub name: String,
}

pub fn tan_choice_key(id: i64) -> String {
    format!("fints.tan_function.{id}")
}

/// The FinTS logins of `v` that answer TANs (a RAH-10 key file login has none). A stored choice
/// the bank no longer offers shows as automatic, as the core then picks automatically.
pub fn tan_logins(v: &Vault) -> Result<Vec<TanLogin>, String> {
    let mut out = Vec::new();
    for c in v.list_bank_connections().map_err(|e| e.to_string())? {
        let fints = matches!(
            c.connector,
            ConnectorKind::VolksbankKasselGoettingen
                | ConnectorKind::Direkt1822
                | ConnectorKind::FinTsGeneric
        );
        if !fints
            || v.connection_key(c.id)
                .map_err(|e| e.to_string())?
                .ends_with(":rah10")
        {
            continue;
        }
        let offered: Vec<TanMethod> = v
            .fints_tan_functions(c.id)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|f| TanMethod {
                code: f.code,
                name: f.name,
            })
            .collect();
        let stored = v
            .get_setting(tan_choice_key(c.id))
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
        let chosen = if offered.iter().any(|f| f.code == stored) {
            stored
        } else {
            String::new()
        };
        out.push(TanLogin {
            id: c.id,
            name: c.display_name,
            synced: c.last_sync_unix.is_some(),
            offered,
            chosen,
        });
    }
    Ok(out)
}

/// The picker's entries: „Automatisch“, then the bank's methods.
pub fn tan_choice_names(login: &TanLogin) -> Vec<String> {
    std::iter::once("Automatisch".to_string())
        .chain(login.offered.iter().map(|f| f.name.clone()))
        .collect()
}

pub fn tan_choice_index(login: &TanLogin) -> i32 {
    login
        .offered
        .iter()
        .position(|f| f.code == login.chosen)
        .map_or(0, |i| i as i32 + 1)
}

/// The code of picker entry `index` ("" = automatic).
pub fn tan_choice_code(login: &TanLogin, index: i32) -> String {
    usize::try_from(index - 1)
        .ok()
        .and_then(|i| login.offered.get(i))
        .map_or_else(String::new, |f| f.code.clone())
}

/// After saving `code`: only a stored value becomes the login's choice, so after a failed write
/// the picker goes back to the stored one. Returns the entry the picker shows.
pub fn tan_choice_after_save(login: &mut TanLogin, code: &str, saved: bool) -> i32 {
    if saved {
        login.chosen = code.to_string();
    }
    tan_choice_index(login)
}

/// The line under the picker: why it is locked, or what a choice does.
pub fn tan_hint(login: &TanLogin) -> &'static str {
    if !login.offered.is_empty() {
        "Automatisch: GiroCrab wählt das Verfahren. Ein gewähltes Verfahren gilt, solange die Bank es anbietet."
    } else if login.synced {
        "Keine wählbaren Verfahren bekannt. Der nächste Abruf aktualisiert die Liste."
    } else {
        "Nach dem ersten Abruf wählbar."
    }
}

// ---- Abrufprotokoll ----------------------------------------------------------------------------------------

pub fn outcome_name(o: SyncLogOutcome) -> &'static str {
    match o {
        SyncLogOutcome::Ok => "Erfolgreich",
        SyncLogOutcome::Partial => "Teilweise",
        SyncLogOutcome::Error => "Fehler",
        SyncLogOutcome::Cancelled => "Abgebrochen",
        SyncLogOutcome::Skipped => "Übersprungen",
    }
}

pub fn source_name(s: SyncLogSource) -> &'static str {
    match s {
        SyncLogSource::Manual => "Manuell",
        SyncLogSource::Automatic => "Automatisch",
        SyncLogSource::Statements => "Kontoauszüge",
    }
}

/// `dd.mm.yyyy hh:mm` (UTC) of a log timestamp.
pub fn stamp(ms: i64) -> String {
    let iso = iso_utc(ms.div_euclid(1000));
    format!(
        "{}.{}.{} {}",
        &iso[8..10],
        &iso[5..7],
        &iso[..4],
        &iso[11..16]
    )
}

pub fn log_lines(list: &[SyncLogEntry]) -> Vec<Line> {
    list.iter()
        .map(|e| {
            let mut detail = format!(
                "{} · {} · {}",
                stamp(e.timestamp_ms),
                outcome_name(e.outcome),
                source_name(e.source)
            );
            if matches!(e.outcome, SyncLogOutcome::Ok | SyncLogOutcome::Partial) {
                detail.push_str(&format!(" · {} neu", e.imported));
            }
            if !e.message.is_empty() {
                detail.push_str(&format!(" · {}", e.message));
            }
            Line {
                title: e.connection_name.clone(),
                detail,
            }
        })
        .collect()
}

/// [`log_lines`] in privacy mode: connection name and message covered. A search matched the
/// covered text, so its hits (and their number) are not shown at all.
pub fn masked_log_lines(list: &[SyncLogEntry], searched: bool) -> Vec<Line> {
    if searched {
        return Vec::new();
    }
    let cover = |s: &str| if s.is_empty() { "" } else { "••••" }.to_string();
    let covered: Vec<SyncLogEntry> = list
        .iter()
        .map(|e| SyncLogEntry {
            connection_name: cover(&e.connection_name),
            message: cover(&e.message),
            ..e.clone()
        })
        .collect();
    log_lines(&covered)
}

pub fn log_xml(list: &[SyncLogEntry]) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<syncLog>\n");
    for e in list {
        out.push_str(&format!(
            "  <entry time=\"{}\" connection=\"{}\" source=\"{}\" outcome=\"{}\" imported=\"{}\">{}</entry>\n",
            esc(&stamp(e.timestamp_ms)),
            esc(&e.connection_name),
            source_name(e.source),
            outcome_name(e.outcome),
            e.imported,
            esc(&e.message)
        ));
    }
    out.push_str("</syncLog>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tan_login(chosen: &str) -> TanLogin {
        TanLogin {
            id: 7,
            name: "Musterbank".into(),
            synced: true,
            offered: vec![
                TanMethod {
                    code: "913".into(),
                    name: "chipTAN-QR".into(),
                },
                TanMethod {
                    code: "910".into(),
                    name: "chipTAN manuell".into(),
                },
            ],
            chosen: chosen.into(),
        }
    }

    /// „TAN-Verfahren“ (#2047): „Automatisch“ first, then the bank's methods; entry and code
    /// map onto each other, out-of-range entries are automatic.
    #[test]
    fn tan_picker_maps_entries_to_codes() {
        let l = tan_login("910");
        assert_eq!(
            tan_choice_names(&l),
            ["Automatisch", "chipTAN-QR", "chipTAN manuell"]
        );
        assert_eq!(tan_choice_index(&l), 2);
        assert_eq!(tan_choice_index(&tan_login("")), 0);
        assert_eq!(tan_choice_code(&l, 0), "");
        assert_eq!(tan_choice_code(&l, 1), "913");
        assert_eq!(tan_choice_code(&l, 2), "910");
        assert_eq!(tan_choice_code(&l, 3), "");
        assert_eq!(tan_choice_code(&l, -1), "");
        assert_eq!(tan_choice_key(7), "fints.tan_function.7");
    }

    /// Only a stored choice counts: after a failed write the picker shows the stored one again.
    #[test]
    fn tan_choice_follows_only_a_stored_value() {
        let mut l = tan_login("913");
        assert_eq!(tan_choice_after_save(&mut l, "910", false), 1);
        assert_eq!(l.chosen, "913");
        assert_eq!(tan_choice_after_save(&mut l, "910", true), 2);
        assert_eq!(l.chosen, "910");
        assert_eq!(tan_choice_after_save(&mut l, "", true), 0);
    }

    #[test]
    fn tan_hint_says_why_the_picker_is_locked() {
        let mut l = tan_login("");
        assert!(tan_hint(&l).starts_with("Automatisch: GiroCrab wählt"));
        l.offered.clear();
        assert_eq!(
            tan_hint(&l),
            "Keine wählbaren Verfahren bekannt. Der nächste Abruf aktualisiert die Liste."
        );
        l.synced = false;
        assert_eq!(tan_hint(&l), "Nach dem ersten Abruf wählbar.");
    }

    /// The demo's FinTS logins are listed, other connectors are not; a stored choice the bank
    /// does not offer shows as automatic.
    #[test]
    fn tan_logins_of_the_demo_vault() {
        let path = crate::test_tmp::path("tan-logins.sqlite");
        let v = Vault::open(path.display().to_string(), vec![7; 32]).expect("vault");
        v.seed_demo_data().expect("demo data");
        let conns = v.list_bank_connections().unwrap();
        let fints = conns
            .iter()
            .find(|c| c.connector == ConnectorKind::VolksbankKasselGoettingen)
            .expect("a demo FinTS login");
        v.set_setting(tan_choice_key(fints.id), "910".into())
            .unwrap();
        let logins = tan_logins(&v).unwrap();
        let l = logins
            .iter()
            .find(|l| l.id == fints.id)
            .expect("the FinTS login is listed");
        assert_eq!(
            l.offered
                .iter()
                .map(|m| (m.code.as_str(), m.name.as_str()))
                .collect::<Vec<_>>(),
            vec![("946", "SecureGo plus")]
        );
        assert_eq!(l.chosen, "");
        assert_eq!(l.synced, fints.last_sync_unix.is_some());
        for c in conns.iter().filter(|c| {
            !matches!(
                c.connector,
                ConnectorKind::VolksbankKasselGoettingen
                    | ConnectorKind::Direkt1822
                    | ConnectorKind::FinTsGeneric
            )
        }) {
            assert!(logins.iter().all(|l| l.id != c.id), "{:?}", c.connector);
        }
    }

    fn row(date: &str, cents: i64, iban: &str, cat: &str) -> MmRow {
        let mut row = MmRow::default();
        row.booking_date = date.into();
        row.amount_cents = cents;
        row.iban = iban.into();
        row.name = "Shop".into();
        row.purpose = "Kauf".into();
        row.category = cat.into();
        row
    }

    #[test]
    fn csv_switches_map_to_core_columns() {
        let off = csv_columns(CsvOptions::default());
        assert!(!off.category && !off.note && !off.iban && !off.running_balance);
        assert!(!off.daily_balance && !off.tags);
        let on = csv_columns(CsvOptions {
            category: true,
            note: true,
            iban: true,
            running_balance: true,
            value_date: true,
            bank: true,
        });
        assert!(on.category && on.note && on.iban && on.running_balance);
        assert!(on.value_date && on.bank);
        assert!(!on.daily_balance && !on.tags);
        let only_iban = csv_columns(CsvOptions {
            iban: true,
            ..Default::default()
        });
        assert!(only_iban.iban && !only_iban.running_balance && !only_iban.category);
    }

    #[test]
    fn value_date_and_bank_default_off_and_toggle_alone() {
        // both default off, like the macOS export sheet (#2400)
        let off = csv_columns(CsvOptions::default());
        assert!(!off.value_date && !off.bank);
        // each one maps on its own, without the other
        let value_date = csv_columns(CsvOptions {
            value_date: true,
            ..Default::default()
        });
        assert!(value_date.value_date && !value_date.bank);
        let bank = csv_columns(CsvOptions {
            bank: true,
            ..Default::default()
        });
        assert!(bank.bank && !bank.value_date);
    }

    #[test]
    fn include_archived_switch_filters_the_export_ids() {
        // on keeps the archived accounts, like the booking list
        assert_eq!(export_ids(&[1, 2, 3], &[3], true), vec![1, 2, 3]);
        // off drops them
        assert_eq!(export_ids(&[1, 2, 3], &[3], false), vec![1, 2]);
        assert_eq!(export_ids(&[1, 2], &[1, 2], false), Vec::<i64>::new());
        // a right-clicked single account exports itself even when it is archived
        assert_eq!(export_ids(&[7], &[7], false), vec![7]);
    }

    #[test]
    fn csv_target_separates_file_splitting_from_scope_ids() {
        let group = crate::nav::ExportScope {
            label: "Hausbank".into(),
            ids: vec![1, 2, 3],
            archived: vec![3],
        };
        // Group + combined -> single file with group IDs.
        assert_eq!(
            csv_target(false, Some(&group), true, Some(9)),
            Ok(CsvTarget::Combined(vec![1, 2, 3]))
        );
        // Group + per-account -> per-account loop restricted to the group IDs!
        assert_eq!(
            csv_target(true, Some(&group), false, Some(9)),
            Ok(CsvTarget::PerAccount(Some(vec![1, 2])))
        );
        // No scope + per-account -> per-account loop across every eligible account.
        assert_eq!(
            csv_target(true, None, true, Some(9)),
            Ok(CsvTarget::PerAccount(None))
        );
        // No scope + combined -> dropdown account only.
        assert_eq!(
            csv_target(false, None, true, Some(9)),
            Ok(CsvTarget::Combined(vec![9]))
        );
        // Scope with only archived accounts + include_archived=false -> error.
        let archived_only = crate::nav::ExportScope {
            label: "Alt".into(),
            ids: vec![3, 4],
            archived: vec![3, 4],
        };
        assert!(csv_target(true, Some(&archived_only), false, Some(9)).is_err());
    }

    #[test]
    fn export_scope_lifecycle_replaces_group_rejects_stale_and_drops_failed_loads() {
        let mut st = ExportScopeState::default();
        let group = crate::nav::ExportScope {
            label: "Hausbank".into(),
            ids: vec![1, 2],
            archived: vec![],
        };
        let single = crate::nav::ExportScope {
            label: "Konto 3".into(),
            ids: vec![3],
            archived: vec![],
        };

        // 1. Overlapping loads: stale load 1 finishing after load 2 must not clobber load 2.
        let g1 = st.begin_load();
        let g2 = st.begin_load();
        assert_eq!(
            st.finish_load(g2, &[1, 2, 3], Some(single.clone())),
            AppliedScope::SingleAccount(Some(2))
        );
        assert_eq!(st.finish_load(g1, &[1, 2, 3], None), AppliedScope::Stale);
        assert_eq!(st.scope, None);

        // 2. Group scope followed by single-account right-click clears the old group scope.
        let g3 = st.begin_load();
        assert_eq!(
            st.finish_load(g3, &[1, 2, 3], Some(group.clone())),
            AppliedScope::MultiAccount(group.clone())
        );
        assert!(st.scope.is_some());
        let g4 = st.begin_load();
        assert_eq!(
            st.finish_load(g4, &[1, 2, 3], Some(single)),
            AppliedScope::SingleAccount(Some(2))
        );
        assert_eq!(st.scope, None);

        // 3. Failed load (never calls finish_load) does not leak its scope into a later normal open.
        let _failed_gen = st.begin_load();
        let g5 = st.begin_load();
        assert_eq!(st.finish_load(g5, &[1, 2, 3], None), AppliedScope::Cleared);
        assert_eq!(st.scope, None);
    }

    #[test]
    fn privacy_blocks_sidebar_export_and_masks_scope_chip() {
        let a = girocrab_core::Account {
            id: 1,
            connection_id: None,
            connector: None,
            group_id: 1,
            name: "Giro".into(),
            bank_name: "Hausbank".into(),
            owner: String::new(),
            iban: String::new(),
            iban_editable: false,
            account_number: String::new(),
            currency: "EUR".into(),
            kind: girocrab_core::AccountKind::Checking,
            balance_cents: 0,
            balance_date: String::new(),
            balance_unknown: false,
            sf_symbol: String::new(),
            custom_symbol: false,
            sort_order: 0,
            transaction_count: 0,
            uncategorized_count: 0,
            new_count: 0,
            initial_balance_cents: None,
            user_group_uuid: None,
            in_total: true,
            in_history: true,
            include_in_total: true,
            color_hex: String::new(),
            archived_unix: None,
            access_revoked: false,
            opening_balance_cents: None,
            opening_balance_date: String::new(),
            balance_derived: false,
            note: String::new(),
            bank_label: None,
            last_fetch_unix: None,
            credit_limit_cents: None,
            available_credit_cents: None,
        };
        assert_eq!(
            side_export_action(
                true,
                "acct:1",
                std::slice::from_ref(&a),
                &[],
                crate::nav::GroupMode::Banks
            ),
            SideExportAction::BlockedPrivacy
        );
        assert!(matches!(
            side_export_action(false, "acct:1", std::slice::from_ref(&a), &[], crate::nav::GroupMode::Banks),
            SideExportAction::Open(s) if s.ids == vec![1]
        ));
        // Scope chip in Slint masks `scope-label` when privacy mode is toggled on.
        let slint = include_str!("../ui/settings_import_dialog.slint");
        assert!(slint.contains("root.privacy ? \"••••\" : SettingsImportState.scope-label"));
    }

    #[test]
    fn same_named_accounts_get_unique_files() {
        let names: Vec<String> = vec!["Girokonto".into(), "Girokonto".into(), "girokonto".into()];
        assert_eq!(
            per_account_file_names(&names, "2025-03-31", |_| false),
            vec![
                "girocrab-umsaetze-Girokonto-2025-03-31.csv",
                "girocrab-umsaetze-Girokonto-2025-03-31-2.csv",
                "girocrab-umsaetze-girokonto-2025-03-31-3.csv",
            ]
        );
    }

    #[test]
    fn account_names_are_cleaned() {
        let names: Vec<String> = vec!["Giro/Spar: Haushalt".into(), "".into(), "...".into()];
        assert_eq!(
            per_account_file_names(&names, "2025-03-31", |_| false),
            vec![
                "girocrab-umsaetze-Giro_Spar_ Haushalt-2025-03-31.csv",
                "girocrab-umsaetze-Konto-2025-03-31.csv",
                "girocrab-umsaetze-Konto-2025-03-31-2.csv",
            ]
        );
    }

    #[test]
    fn existing_files_are_not_overwritten() {
        let names: Vec<String> = vec!["Giro".into()];
        let taken = "girocrab-umsaetze-Giro-2025-03-31.csv";
        assert_eq!(
            per_account_file_names(&names, "2025-03-31", |f| f == taken),
            vec!["girocrab-umsaetze-Giro-2025-03-31-2.csv"]
        );
    }

    #[test]
    fn batch_names_collide_like_ntfs() {
        // ς, σ and Σ uppercase to the same letter on NTFS
        let names: Vec<String> = vec!["Kontoσ".into(), "Kontoς".into(), "KontoΣ".into()];
        assert_eq!(
            per_account_file_names(&names, "2025-03-31", |_| false),
            vec![
                "girocrab-umsaetze-Kontoσ-2025-03-31.csv",
                "girocrab-umsaetze-Kontoς-2025-03-31-2.csv",
                "girocrab-umsaetze-KontoΣ-2025-03-31-3.csv",
            ]
        );
        // NTFS maps one to one: ß does not become SS
        let names: Vec<String> = vec!["Straße".into(), "STRASSE".into()];
        assert_eq!(
            per_account_file_names(&names, "2025-03-31", |_| false),
            vec![
                "girocrab-umsaetze-Straße-2025-03-31.csv",
                "girocrab-umsaetze-STRASSE-2025-03-31.csv",
            ]
        );
    }

    #[test]
    fn numbered_names() {
        assert_eq!(numbered_file_name("a.csv", 1), "a.csv");
        assert_eq!(numbered_file_name("a.csv", 2), "a-2.csv");
        assert_eq!(numbered_file_name("a-2.csv", 3), "a-2-3.csv");
        assert_eq!(numbered_file_name("ohne", 2), "ohne-2");
        assert_eq!(numbered_file_name(".csv", 2), ".csv-2");
    }

    #[test]
    fn dates_and_stamps() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00+00:00");
        assert_eq!(iso_utc(1_743_422_400), "2025-03-31T12:00:00+00:00");
        assert_eq!(today(1_743_422_400), "2025-03-31");
        assert_eq!(stamp(1_743_422_400_000), "31.03.2025 12:00");
        assert_eq!(iso_utc(-1), "1969-12-31T23:59:59+00:00");
    }

    #[test]
    fn day_input() {
        assert_eq!(parse_day("  "), Ok(None));
        assert_eq!(parse_day("2025-03-01"), Ok(Some("2025-03-01".into())));
        assert!(parse_day("01.03.2025").is_err());
        assert!(parse_day("2025-13-01").is_err());
        assert!(parse_day("2026-02-30").is_err());
        assert!(parse_day("2026-02-29").is_err());
        assert!(parse_day("2026-04-31").is_err());
        assert_eq!(parse_day("2024-02-29"), Ok(Some("2024-02-29".into())));
        assert!(parse_day("1900-02-29").is_err());
        assert_eq!(parse_day("2000-02-29"), Ok(Some("2000-02-29".into())));
        assert!(export_period_hint(PERIOD_CUSTOM, "2026-02-30", "").contains("kein Datum"));
    }

    #[test]
    fn export_period_presets() {
        let t = "2026-11-23";
        assert_eq!(
            export_period(0, t, "", "", ""),
            Ok((Some("2026-11-01".into()), None))
        );
        assert_eq!(
            export_period(1, t, "", "", ""),
            Ok((Some("2026-01-01".into()), None))
        );
        // Von/Bis only count for the own range, even when they are reversed.
        assert_eq!(
            export_period(2, t, "2026-04-01", "2026-03-31", ""),
            Ok((None, None))
        );
    }

    #[test]
    fn custom_period_validation() {
        let t = "2026-11-23";
        assert_eq!(
            export_period(PERIOD_CUSTOM, t, " 2026-02-01 ", "2026-03-31", ""),
            Ok((Some("2026-02-01".into()), Some("2026-03-31".into())))
        );
        assert_eq!(
            export_period(PERIOD_CUSTOM, t, "", "2026-03-31", ""),
            Ok((None, Some("2026-03-31".into())))
        );
        assert!(export_period(PERIOD_CUSTOM, t, "2026-03-31", "2026-03-31", "").is_ok());
        assert!(export_period(PERIOD_CUSTOM, t, "2026-04-01", "2026-03-31", "").is_err());
        assert!(export_period(PERIOD_CUSTOM, t, "31.03.2026", "", "").is_err());
        assert_eq!(
            export_period_hint(PERIOD_CUSTOM, "2026-02-01", "2026-03-31"),
            ""
        );
        assert!(
            export_period_hint(PERIOD_CUSTOM, "2026-04-01", "2026-03-31").contains("liegt nach")
        );
        assert_eq!(export_period_hint(2, "2026-04-01", "2026-03-31"), "");
    }

    #[test]
    fn selection_period_and_camt_version() {
        let t = "2026-11-23";
        assert_eq!(
            export_period(PERIOD_SELECTION, t, "x", "y", "2026-08-25"),
            Ok((Some("2026-08-25".into()), Some(t.into())))
        );
        assert_eq!(
            export_period(PERIOD_SELECTION, t, "", "", ""),
            Ok((None, Some(t.into())))
        );
        assert_eq!(camt_version(0), girocrab_core::export::CamtVersion::V02);
        assert_eq!(camt_version(1), girocrab_core::export::CamtVersion::V08);
    }

    #[test]
    fn file_check_counts() {
        let rows = vec![
            row("2025-01-01", -500, "DE89370400440532013000", "Essen / Café"),
            row("2025-01-01", -500, "DE89370400440532013000", "Essen / Café"),
            row("2025-01-02", 100, "kaputt", ""),
        ];
        let c = check_rows("CSV", &rows);
        assert_eq!(c.rows, 3);
        assert_eq!(c.with_valid_iban, 2);
        assert_eq!(c.repeated_in_file, 1);
        assert_eq!(c.categories, vec!["Essen › Café".to_string()]);
        let t = file_check_text(&c);
        assert!(t.contains("3 Zeilen") && t.contains("1 Zeilen kommen"));
    }

    #[test]
    fn statement_parsing_by_name() {
        assert!(parse_statement("x.csv", b"nonsense").is_err());
        let csv = "\"Datum\";\"Wertstellung\";\"Kategorie\";\"Name\";\"Verwendungszweck\";\"Konto\";\"Bank\";\"Betrag\";\"Währung\"\n\"01.02.2025\";\"01.02.2025\";\"\";\"Shop\";\"Kauf\";\"DE89370400440532013000\";\"\";\"-5,00\";\"EUR\"\n";
        let (f, rows) = parse_statement("auszug.csv", csv.as_bytes()).unwrap();
        assert!(f == "CSV" || f == "Erkannt");
        assert_eq!(rows.len(), 1);
    }

    #[test]
    fn amazon_capture() {
        assert!(amazon_check("kein json").is_err());
        assert!(amazon_check("{\"orders\":[]}").is_err());
        let json = r#"{"orders":[{"code":"028-1234567-1234567","date":"12. März 2025",
            "items":[{"title":"A","qty":1,"asin":"B012345678"},{"title":"B","asin":""}],
            "rows":[{"label":"Gesamtsumme","value":"45,98 €"}]}]}"#;
        let c = amazon_check(json).unwrap();
        assert_eq!((c.orders, c.items, c.items_without_asin), (1, 2, 1));
        assert_eq!(c.bad_dates, 0);
        assert_eq!(c.priced_orders, 1);
        assert_eq!(c.total_cents, -4598);
        assert!(amazon_text(&c, &|v| v.to_string()).contains("1 Bestellungen"));
    }

    #[test]
    fn backup_rules() {
        assert!(validate_backup_password("", "", true).is_err());
        assert!(validate_backup_password("geheim123", "geheim124", true).is_err());
        assert!(validate_backup_password("a", "", false).is_ok());
        // writing needs 8 characters, like the core
        assert!(validate_backup_password("a", "a", true).is_err());
        assert!(validate_backup_password("1234567", "1234567", true).is_err());
        assert!(validate_backup_password("geheim123", "geheim123", true).is_ok());
    }

    #[test]
    fn product_modes() {
        assert_eq!(product_mode_index("own"), 2);
        assert_eq!(product_mode_index("?"), 0);
        assert_eq!(product_mode_value(1), "builtin");
        assert_eq!(product_mode_value(-1), "");
        assert!(product_source_text("").contains("keine"));
    }

    #[test]
    fn settings_hide_secrets() {
        let e = |secret, has, value: &str| SettingEntry {
            key: "k".into(),
            label: "Label".into(),
            help: String::new(),
            group: "g".into(),
            group_title: "Gruppe".into(),
            value: value.into(),
            is_secret: secret,
            has_value: has,
        };
        let l = setting_lines(&[e(true, true, ""), e(false, true, "x"), e(false, false, "")]);
        assert!(l[0].detail.contains("verborgen") && !l[0].detail.contains(" x"));
        assert!(l[1].detail.ends_with("x"));
        assert!(l[2].detail.ends_with("leer"));
    }

    #[test]
    fn log_text_and_xml_escape() {
        let e = SyncLogEntry {
            id: 1,
            timestamp_ms: 1_743_422_400_000,
            connection_id: None,
            connection_name: "A & B".into(),
            source: SyncLogSource::Automatic,
            outcome: SyncLogOutcome::Error,
            message: "<boom>".into(),
            imported: 0,
        };
        let l = log_lines(std::slice::from_ref(&e));
        assert!(l[0].detail.contains("Fehler") && l[0].detail.contains("Automatisch"));
        let x = log_xml(&[e]);
        assert!(x.contains("A &amp; B") && x.contains("&lt;boom&gt;"));
    }

    #[test]
    fn privacy_mode_covers_the_log_and_hides_search_hits() {
        let e = SyncLogEntry {
            id: 1,
            timestamp_ms: 1_743_422_400_000,
            connection_id: None,
            connection_name: "Musterbank Erika".into(),
            source: SyncLogSource::Manual,
            outcome: SyncLogOutcome::Partial,
            message: "Tagesgeld Beispiel: Saldo fehlt".into(),
            imported: 2,
        };
        let l = masked_log_lines(std::slice::from_ref(&e), false);
        assert_eq!(l[0].title, "••••");
        assert!(l[0].detail.ends_with("2 neu · ••••") && !l[0].detail.contains("Beispiel"));
        assert!(masked_log_lines(&[e], true).is_empty());
    }

    #[test]
    fn import_progress_status_never_contains_an_account_name() {
        let p = MoneyMoneyDbImportProgress {
            account_index: 2,
            account_count: 3,
            account_name: "Musterkonto".into(),
            bookings_done: 17,
            bookings_total: 40,
            ..Default::default()
        };
        assert_eq!(
            progress_text(&p, false),
            "Konto 2 von 3 (17 von 40 Umsätzen)"
        );
        assert_eq!(
            progress_text(&p, true),
            "Konto 2 von 3: Musterkonto (17 von 40 Umsätzen)"
        );
    }

    #[test]
    fn progress_phases() {
        let mut p = MoneyMoneyDbImportProgress::default();
        assert_eq!(progress_text(&p, false), "Datenbank wird gelesen …");
        assert_eq!(progress_text(&p, true), progress_text(&p, false));
        p.account_index = 2;
        p.account_count = 3;
        assert_eq!(progress_text(&p, false), "Wird abgeschlossen …");
        assert_eq!(progress_text(&p, true), progress_text(&p, false));
    }

    fn db_account(
        mm_id: i64,
        name: &str,
        existing: Option<i64>,
        needs_choice: bool,
    ) -> MoneyMoneyDbAccount {
        MoneyMoneyDbAccount {
            mm_id,
            name: name.into(),
            iban: "DE89370400440532013000".into(),
            account_number: String::new(),
            currency: "EUR".into(),
            bank_code: String::new(),
            bank_name: String::new(),
            owner: String::new(),
            group_name: String::new(),
            mm_bank_id: None,
            is_portfolio: false,
            suggested_kind: girocrab_core::AccountKind::Checking,
            existing_account_id: existing,
            existing_account_name: None,
            target_needs_choice: needs_choice,
            booking_count: 0,
            changed_booking_count: 0,
            new_booking_count: 0,
            pending_count: 0,
            holding_count: 0,
            value_history_count: 0,
            notes_count: 0,
            first_date: None,
            last_date: None,
            statement_count: 0,
            computed_balance_cents: 0,
            balance_source: String::new(),
            closed: false,
            reused_account_id: None,
            ambiguous_category_paths: Vec::new(),
        }
    }

    #[test]
    fn an_account_needing_a_target_choice_is_left_out_and_counted() {
        // #1993: no picker here, so neither the guess nor a new account
        let (choices, left_out) = db_account_choices(&[
            db_account(1, "Wallet EUR", Some(7), false),
            db_account(2, "Wallet USD", None, true),
        ]);
        let sent: Vec<(i64, bool, Option<i64>)> = choices
            .iter()
            .map(|c| (c.mm_id, c.import, c.target_account_id))
            .collect();
        assert_eq!(sent, vec![(1, true, Some(7)), (2, false, None)]);
        assert_eq!(left_out, 1);
        // a count only: no account names in the status line (privacy mode)
        let text = db_left_out_text(left_out);
        assert_eq!(
            text,
            " 1 Konto nicht importiert, weil mehrere Konten zur IBAN passen."
        );
        assert!(!text.contains("Wallet"));
        assert!(db_left_out_text(2).starts_with(" 2 Konten"));
        assert_eq!(db_left_out_text(0), "");
    }

    fn db_check(name: &str, ok: bool, balance_from_bank: bool) -> MoneyMoneyDbAccountCheck {
        MoneyMoneyDbAccountCheck {
            mm_id: 1,
            account_id: 1,
            name: name.into(),
            currency: "EUR".into(),
            mm_bookings: 3,
            found_bookings: 3,
            deleted_bookings: 0,
            other_bookings: 0,
            mm_balance_cents: 1000,
            mm_balance_shown: true,
            girocrab_balance_cents: if balance_from_bank { 2000 } else { 1000 },
            balance_from_bank,
            ok,
        }
    }

    #[test]
    fn a_failed_account_check_is_named_in_the_result() {
        // #2216: one good, one failed check
        let r = MoneyMoneyDbImportResult {
            account_checks: vec![
                db_check("Girokonto Test", true, false),
                db_check("Tagesgeld Test", false, false),
            ],
            ..Default::default()
        };
        let text = db_result_text(&r, true);
        assert!(text.starts_with("Datenimport:"));
        assert!(text.contains("1 von 2 Konten weichen"));
        assert!(text.contains("Tagesgeld Test"));
        assert!(!text.contains("Girokonto Test"));
    }

    #[test]
    fn a_failed_account_check_shows_only_a_count_without_names() {
        // privacy mode / status line: the warning stays, the account names do not
        let r = MoneyMoneyDbImportResult {
            account_checks: vec![
                db_check("Girokonto Test", true, false),
                db_check("Tagesgeld Test", false, false),
            ],
            ..Default::default()
        };
        let text = db_result_text(&r, false);
        assert!(text.contains("Achtung: 1 von 2 Konten weichen von den importierten Daten ab."));
        assert!(!text.contains("Tagesgeld Test"));
        assert!(!text.contains("Girokonto Test"));
    }

    #[test]
    fn only_passing_account_checks_show_the_plain_summary() {
        // a balance kept by the bank differs by design: `ok` is true, no warning
        let r = MoneyMoneyDbImportResult {
            account_checks: vec![
                db_check("Girokonto Test", true, false),
                db_check("Bankkonto Test", true, true),
            ],
            ..Default::default()
        };
        let text = db_result_text(&r, true);
        assert!(!text.contains("Achtung"));
        assert!(!text.contains("weichen"));
        assert_eq!(
            text,
            db_result_text(&MoneyMoneyDbImportResult::default(), true)
        );
        assert_eq!(text, db_result_text(&r, false));
    }
}
