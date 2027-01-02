//! GiroCrab for Windows (MVP): Slint front end directly on `girocrab_core`.
//! Unlock / create vault, demo mode (`GIROCRAB_DEMO_SEED=1`), accounts with balances,
//! bookings of the selected account and bank sync (FinTS PIN/TAN dialog, PSD2 browser redirect).

mod amount_filter;
mod analysis_server;
mod analysis_ui;
mod analytics;
mod announcements;
mod assets_loans;
mod assets_loans_ui;
#[cfg(test)]
mod test_tmp;
// Only the text builder so far; the „Problem melden“ dialog wires it in #384 part 2.
#[allow(dead_code)]
mod bug_report;
mod bug_report_ui;
mod cockpit;
mod command_palette;
mod daily;
mod diag;
mod girocode;
mod groups;
mod groups_ui;
mod history_ui;
mod lists;
mod logos;
mod manage;
mod manage_ui;
mod mandates_ui;
mod mandates_view;
mod nav;
mod offline;
mod offline_ui;
mod order_guard;
mod planning;
mod policy;
mod portfolio;
mod position_history_ui;
mod print;
mod print_ui;
mod recurring_ui;
mod recurring_view;
mod refunds_ui;
mod restore;
mod settings_import;
mod settings_import_ui;
mod stop;
mod sync_flow;
mod tags_ui;
mod transfer_flow;
mod updates;
mod vault_key;
mod views_ui;

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use girocrab_core::connectors::bank_directory::{BankAccessMode, BankSearchResult};
use girocrab_core::connectors::{CancelOutcome, PayeeCheck};
use girocrab_core::sync_log::{SyncLogOutcome, SyncLogSource};
use girocrab_core::{
    BookingFilter, Category, Challenge, ChallengeKind, ConnectorKind, PeriodGranularity, SyncStep,
    TransferStep, Vault,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use zeroize::Zeroizing;

use daily::{Filter, Row, StatusFilter, limit_lines};
use nav::Target;

mod view_prefs;

slint::include_modules!();

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn vault_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(
                std::env::var_os("HOME")
                    .or_else(|| std::env::var_os("USERPROFILE"))
                    .unwrap_or_default(),
            )
            .join(".local/share")
        })
        .join("GiroCrab");
    let _ = std::fs::create_dir_all(&base);
    base.join(if vault_key::bypassed() {
        "demo-vault.sqlite"
    } else {
        "vault.sqlite"
    })
}

/// Der Tresorpfad fürs Protokoll: der Benutzerordner wird zum Platzhalter. `C:\Users\Alice\…`
/// schreibt einen Namen in eine Datei, die an Fehlerberichte geht (#2032 review, CWE-532) — die
/// Zeile soll sagen, *wo* der Tresor liegt, nicht *wer* ihn benutzt.
fn vault_path_for_log() -> String {
    let name = vault_path()
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if std::env::var_os("LOCALAPPDATA").is_some() {
        format!("%LOCALAPPDATA%\\GiroCrab\\{name}")
    } else if std::env::var_os("XDG_DATA_HOME").is_some() {
        format!("$XDG_DATA_HOME/GiroCrab/{name}")
    } else {
        format!("~/.local/share/GiroCrab/{name}")
    }
}

/// Identity of the vault of the current, unlocked session (0 = locked). Background
/// workers hold their own `Arc<Vault>` and finish after the user locked the app;
/// they must not redraw real data nor reopen the window then, so every completion
/// that paints vault data checks [`is_current`] first (a generation-checked lock).
static SESSION: AtomicUsize = AtomicUsize::new(0);

fn session_id(vault: &Arc<Vault>) -> usize {
    Arc::as_ptr(vault) as *const () as usize
}

fn is_current(vault: &Arc<Vault>) -> bool {
    SESSION.load(Ordering::SeqCst) == session_id(vault)
}

const IMPORT_PICKER_STATUS: &str = "Import: Datei wählen …";

fn replace_session(win: &MainWindow, vault: Option<&Arc<Vault>>) {
    drop(take_import_prompt(win));
    if vault.is_some() {
        // Switching between the demo and the user's vault need not pass through Lock.
        settings_import_ui::clear_import_previews(win);
    }
    // A picker from the old session no longer owns the status line.
    let status = win.get_sync_status();
    let gs = win.global::<SettingsImportState>();
    if status == IMPORT_PICKER_STATUS || status == gs.get_import_lock_message() {
        win.set_sync_status(SharedString::new());
    }
    SESSION.store(vault.map_or(0, session_id), Ordering::SeqCst);
}

fn open_vault(demo: bool) -> Result<Arc<Vault>, String> {
    let path = vault_path();
    if demo {
        // The demo vault is throw-away: always start from fresh demo data.
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }
    let allow_create = std::fs::metadata(&path).map_or(true, |m| m.len() == 0);
    let unlocked = vault_key::unlock(allow_create)?;
    let vault = Vault::open(path.display().to_string(), unlocked.key.to_vec())
        .map_err(|e| e.to_string())?;
    if demo {
        // `seed_demo_data` is a no-op on a vault that already has categories, so the starter
        // categories must NOT be seeded first (that left the demo vault empty at 0,00 EUR).
        vault.seed_demo_data().map_err(|e| e.to_string())?;
    } else {
        vault.seed_starter_categories().map_err(|e| e.to_string())?;
    }
    Ok(vault)
}

/// `12.345`
fn grouped(whole: u64) -> String {
    let whole = whole.to_string();
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(c);
    }
    grouped
}

/// German amount with a currency symbol: `-1.234,50 €`.
fn money(cents: i64, currency: &str) -> String {
    let abs = cents.unsigned_abs();
    let grouped = grouped(abs / 100);
    let symbol = match currency {
        "EUR" | "" => "€",
        "USD" => "$",
        "GBP" => "£",
        other => other,
    };
    let sign = if cents < 0 { "-" } else { "" };
    format!("{sign}{grouped},{:02} {symbol}", abs % 100)
}

/// `2026-11-13` -> `13.11.2026`; anything else is returned unchanged.
fn german_date(iso: &str) -> String {
    let head = iso.get(..10).unwrap_or(iso);
    let parts: Vec<&str> = head.split('-').collect();
    match parts.as_slice() {
        [y, m, d]
            if y.len() == 4
                && m.len() == 2
                && d.len() == 2
                && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_digit())) =>
        {
            format!("{d}.{m}.{y}")
        }
        _ => iso.to_string(),
    }
}

/// Up to two capital letters for the account badge: initials of the first two words, or the
/// first two letters of a single word.
fn monogram(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let letters: Vec<char> = match words.as_slice() {
        [] => return "•".into(),
        [one] => one.chars().take(2).collect(),
        [a, b, ..] => a.chars().take(1).chain(b.chars().take(1)).collect(),
    };
    letters.iter().flat_map(|c| c.to_uppercase()).collect()
}

/// "•••• 1234" from the last four characters; never the whole IBAN on screen.
fn mask_iban(iban: &str, number: &str) -> String {
    let src: String = if iban.trim().is_empty() { number } else { iban }
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let n = src.chars().count();
    if n == 0 {
        return String::new();
    }
    let tail: String = src.chars().skip(n.saturating_sub(4)).collect();
    format!("•••• {tail}")
}

/// Stable accent colour per bank name (badge dot).
fn dot_color(name: &str) -> slint::Color {
    const PALETTE: [(u8, u8, u8); 7] = [
        (0x3b, 0x82, 0xf6),
        (0x10, 0xb9, 0x81),
        (0xd9, 0x77, 0x06),
        (0xa8, 0x55, 0xf7),
        (0xef, 0x44, 0x44),
        (0xe1, 0x1d, 0x48),
        (0x6e, 0x76, 0x81),
    ];
    let h = name
        .bytes()
        .fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize));
    let (r, g, b) = PALETTE[h % PALETTE.len()];
    slint::Color::from_rgb_u8(r, g, b)
}

fn hex_color(hex: &str) -> Option<slint::Color> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(slint::Color::from_rgb_u8(
        (v >> 16) as u8,
        (v >> 8) as u8,
        v as u8,
    ))
}

fn account_rows(vault: &Vault, privacy: bool) -> Result<(Vec<AccountRow>, String), String> {
    let accounts = vault.list_accounts().map_err(|e| e.to_string())?;
    let total: i64 = accounts
        .iter()
        .filter(|a| a.in_total && a.currency == "EUR" && a.archived_unix.is_none())
        .map(|a| a.balance_cents)
        .sum();
    // Accounts are grouped under their bank; the sort is stable, so the order inside a group stays.
    let mut sorted: Vec<&_> = accounts.iter().collect();
    sorted.sort_by_key(|a| a.bank_name.to_lowercase());
    let mut last_group = String::new();
    let rows = sorted
        .into_iter()
        .map(|a| {
            let group = if a.bank_name.trim().is_empty() {
                "Sonstige".to_string()
            } else {
                a.bank_name.clone()
            };
            let header = if group == last_group {
                String::new()
            } else {
                last_group = group.clone();
                group
            };
            AccountRow {
                header: header.into(),
                monogram: monogram(&a.name).into(),
                id: a.id as i32,
                name: a.name.clone().into(),
                bank: a.bank_name.clone().into(),
                iban: daily::mask(&mask_iban(&a.iban, &a.account_number), privacy).into(),
                dot: hex_color(&a.color_hex).unwrap_or_else(|| dot_color(&a.bank_name)),
                balance: daily::mask(&money(a.balance_cents, &a.currency), privacy).into(),
                currency: a.currency.clone().into(),
                negative: a.balance_cents < 0 && !privacy,
                archived: a.archived_unix.is_some(),
            }
        })
        .collect();
    Ok((rows, daily::mask(&money(total, "EUR"), privacy)))
}

/// Most bookings the list keeps in memory per account scope; filters run on these without the vault.
const ROW_LIMIT: u32 = 2000;

type LoadedRows = (Vec<Row>, daily::Balances, analytics::Page);

/// Bookings of a listing target (one account, all, unchecked, uncategorized or one category),
/// narrowed by the amount filter in the core (#357), so the row limit applies to the filtered set,
/// plus the running and day balances when the target is one account (#577).
fn load_rows(
    vault: &Vault,
    target: Target,
    limit: u32,
    amount: amount_filter::AmountFilter,
) -> Result<LoadedRows, String> {
    let single = matches!(target, Target::Account(_));
    let mut filter = BookingFilter {
        limit,
        with_balances: single,
        whole_days: true,
        ..nav::booking_filter(target)
    };
    amount.apply(&mut filter);
    let page = vault
        .list_transactions(filter.clone())
        .map_err(|e| e.to_string())?;
    let mut rows: Vec<Row> = page.transactions.iter().map(Row::from).collect();
    daily::attach_kpi(vault, &mut rows)?;
    let running = page
        .running_balances
        .iter()
        .map(|b| (b.booking_id, b.balance_cents))
        .collect();
    let days = page
        .day_balances
        .iter()
        .map(|d| (d.date.clone(), d.balance_cents))
        .collect();
    let balances = daily::Balances::for_scope(single, &rows, running, days);
    let filtered_ids: Vec<_> = rows
        .iter()
        .filter(|r| r.shown_cents.is_some())
        .map(|r| r.id)
        .collect();
    let truncated = page.total_count as usize > rows.len();
    // A page ending exactly at a month boundary still has a complete final month.
    // Count with the same filter without loading another batch of enriched bookings.
    let partial_month =
        if truncated && let Some(month) = rows.last().and_then(|r| r.booking_date.get(..7)) {
            let n = vault
                .count_transactions(BookingFilter {
                    date_from: Some(format!("{month}-01")),
                    ..filter.clone()
                })
                .map_err(|e| e.to_string())?;
            n as usize > rows.len()
        } else {
            false
        };
    let mut tags: Vec<_> = vault
        .list_tags()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|t| girocrab_core::tags::BookingTag {
            id: t.id,
            name: t.name,
            color_hex: t.color_hex,
        })
        .collect();
    tags.sort_by(|a, b| a.name.cmp(&b.name));
    let summary = analytics::Page {
        totals: (page.income_cents, -page.expense_cents),
        truncated,
        partial_month,
        tags,
        filtered: if filtered_ids.is_empty() {
            Default::default()
        } else {
            vault
                .booking_kpi_shares_for_filter(filtered_ids, filter)
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|s| (s.booking_id, (s.income_cents, s.expense_cents)))
                .collect()
        },
    };
    Ok((rows, balances, summary))
}

fn load_reveal_rows(
    vault: &Vault,
    target: Target,
    limit: u32,
    reveal: Option<i64>,
    amount: amount_filter::AmountFilter,
) -> Result<(LoadedRows, bool), String> {
    let rows = load_rows(vault, target, limit, amount)?;
    let Some(id) = reveal else {
        return Ok((rows, false));
    };
    if rows.0.iter().any(|r| r.id == id) {
        return Ok((rows, false));
    }
    let expanded = load_rows(vault, target, 0, amount)?;
    if !expanded.0.iter().any(|r| r.id == id) {
        return Ok((rows, true));
    }
    Ok((expanded, false))
}

/// UI-thread state behind the booking list, filter bar and inspector.
#[derive(Default)]
struct State {
    rows: Vec<Row>,
    shown: Vec<usize>,
    categories: Vec<Category>,
    filter: Filter,
    selected_booking: Option<i64>,
    reveal_limit: u32,
    pending_category: Option<category_edit::Pending>,
    pending_db_import: Option<(Arc<Vault>, PathBuf)>,
    /// Bookings ticked for a batch action.
    marked: std::collections::HashSet<i64>,
    /// The marked export writes one fixed filename, so only one job may run.
    marked_export_running: bool,
    /// Drops the result of a superseded background load.
    generation: u64,
    vault: std::sync::Weak<Vault>,
    /// (account id, label, bank name) of the accounts a transfer can start from.
    transfer_sources: Vec<(i64, String, String)>,
    /// Recipient rule per entry of `transfer_sources` (savings → reference account, #582).
    transfer_rules: Vec<transfer_flow::RecipientRule>,
    /// What the sidebar selected; decides which bookings `reload` loads.
    target: Target,
    /// Sidebar target that produced the rows currently on screen.
    rows_target: Target,
    /// Amount range / direction (#357); applied by the core in `load_rows`, not in memory.
    amount: amount_filter::AmountFilter,
    /// Decoded merchant logos by candidate key (`logos::key`); lives for the session.
    logos: std::collections::HashMap<String, slint::Image>,
    /// Keys already requested this session (hit or miss), so a miss is not retried on every redraw.
    logos_requested: std::collections::HashSet<String>,
    page: analytics::Page,
    report: Option<Result<analytics::Report, ()>>,
    report_request: u64,
    dashboard_request: u64,
    budget: (Vec<cockpit::Budget>, String),
    /// Running/day balances of a one-account scope (#577); empty otherwise.
    balances: daily::Balances,
}

impl State {
    fn begin_marked_csv_export(&mut self) -> Option<(BookingFilter, Vec<i64>)> {
        if self.marked_export_running {
            return None;
        }
        let ids: Vec<_> = self
            .rows
            .iter()
            .filter(|row| self.marked.contains(&row.id))
            .map(|row| row.id)
            .collect();
        if ids.is_empty() {
            return None;
        }
        self.marked_export_running = true;
        // The displayed IDs already include the client-side and amount filters.
        Some((nav::booking_filter(self.rows_target), ids))
    }
}

/// One-booking edit run against the vault for the selected booking id.
type EditFn = Box<dyn Fn(&Vault, i64) -> Result<(), String>>;

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn privacy_on(win: &MainWindow) -> bool {
    daily::effective_privacy(win.get_privacy(), win.get_unlocked())
}

fn tint(hex: &str) -> slint::Color {
    hex_color(hex).unwrap_or_else(|| slint::Color::from_rgb_u8(0x8e, 0x8e, 0x93))
}

/// Logo of a row, if loaded. Never in privacy mode: the logo would give the counterparty away.
fn logo_of(st: &State, r: &Row, privacy: bool) -> Option<slint::Image> {
    if privacy || r.logo_domains.is_empty() {
        return None;
    }
    st.logos.get(&logos::key(&r.logo_domains)).cloned()
}

/// Part amounts are in the currency of the booking. Keep the order supplied by the core.
fn split_lines(b: &Row, detailed: bool) -> String {
    b.parts
        .iter()
        .map(|p| {
            let label = if detailed && !p.category_path.is_empty() {
                &p.category_path
            } else if !p.category_name.is_empty() {
                &p.category_name
            } else {
                "Ohne Kategorie"
            };
            let mut line = format!("{} · {label}", money(p.amount_cents, &b.currency));
            if detailed && !p.note.is_empty() {
                line.push_str(" · ");
                line.push_str(&p.note);
            }
            line
        })
        .collect::<Vec<_>>()
        .join(if detailed { "\n" } else { "  /  " })
}

/// Detail line of the selected row (#224): full purpose, IBAN / mandate, value date.
fn expand_detail(b: &Row) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !b.parts.is_empty() {
        parts.push(split_lines(b, false));
    }
    let purpose = b.purpose.split_whitespace().collect::<Vec<_>>().join(" ");
    if !purpose.is_empty() {
        parts.push(purpose);
    }
    if !b.counterparty_iban.is_empty() {
        parts.push(format!("IBAN {}", b.counterparty_iban));
    }
    if let Some(m) = b.reference.lines().find(|l| l.contains("Mandat")) {
        parts.push(m.trim().to_string());
    }
    if !b.value_date.is_empty() {
        parts.push(format!("Valuta {}", b.value_date));
    }
    parts.join(" · ")
}

fn refund_amount(b: &Row) -> String {
    match (b.refund_cents > 0, b.refunded_cents > 0) {
        (true, true) => {
            if refunds_ui::english() {
                format!(
                    "Refund: {} · Refunded: {}",
                    money(b.refund_cents, &b.currency),
                    money(b.refunded_cents, &b.currency)
                )
            } else {
                format!(
                    "Erstattung: {} · Erstattet: {}",
                    money(b.refund_cents, &b.currency),
                    money(b.refunded_cents, &b.currency)
                )
            }
        }
        (true, false) => money(b.refund_cents, &b.currency),
        (false, true) => money(b.refunded_cents, &b.currency),
        _ => String::new(),
    }
}

fn booking_row(st: &State, b: &Row, privacy: bool) -> BookingRow {
    let logo = logo_of(st, b, privacy);
    let detail = if b.booking_text.is_empty() {
        b.purpose.clone()
    } else {
        cockpit::booking_type_label(&b.booking_text)
    };
    BookingRow {
        id: b.id as i32,
        refund_linked: b.refund_linked,
        refund: daily::mask(&refund_amount(b), privacy).into(),
        counterparty: daily::mask(&b.counterparty, privacy).into(),
        account: b.account_name.clone().into(),
        split: !privacy && b.split_count > 0,
        category: if b.split_count > 0 {
            if privacy {
                daily::MASK.into()
            } else {
                format!("{} Teile", b.split_count).into()
            }
        } else if b.category_name.is_empty() {
            "Ohne Kategorie".into()
        } else {
            b.category_name.clone().into()
        },
        category_color: tint(&b.category_color_hex),
        detail: daily::mask(&detail, privacy).into(),
        amount: daily::mask(
            &money(b.shown_cents.unwrap_or(b.amount_cents), &b.currency),
            privacy,
        )
        .into(),
        full_amount: if !privacy && b.shown_cents.is_some() {
            format!("von {}", money(b.amount_cents, &b.currency)).into()
        } else {
            Default::default()
        },
        balance: st.balances.row(&st.filter, b.id, privacy, money).into(),
        negative: b.shown_cents.unwrap_or(b.amount_cents) < 0 && !privacy,
        checked: b.checked,
        marked: st.marked.contains(&b.id),
        tags_text: if privacy {
            "".into()
        } else {
            b.tags
                .iter()
                .map(|t| format!("#{}", t.name))
                .collect::<Vec<_>>()
                .join(" ")
                .into()
        },
        has_note: !b.note.is_empty() && !privacy,
        expand_detail: if privacy {
            "".into()
        } else {
            expand_detail(b).into()
        },
        monogram: if privacy {
            "•".into()
        } else if b.monogram.is_empty() {
            monogram(&b.counterparty).into()
        } else {
            b.monogram.clone().into()
        },
        tint: tint(&b.tint_hex),
        has_logo: logo.is_some(),
        logo: logo.unwrap_or_default(),
    }
}

/// Only a change of filter or loaded page triggers a read. Logo updates and privacy
/// changes redraw the cached result. Never leave the previous scope's figures on screen.
fn refresh_analytics(win: &MainWindow) {
    let request = with_state(|st| {
        st.report_request += 1;
        st.report = None;
        // A pending reload owns the next report. Do not mix cached totals with new categories.
        if PENDING_AMOUNT.with(|p| p.get() != amount_filter::PendingAmount::NONE) {
            return None;
        }
        let currency = if matches!(st.rows_target, Target::Account(_)) {
            st.rows
                .first()
                .map(|r| r.currency.clone())
                .unwrap_or_else(|| "EUR".into())
        } else {
            "EUR".into()
        };
        let bar = &st.filter;
        let Some(f) = analytics::query(st.rows_target, st.amount, bar) else {
            st.report = Some(Ok(analytics::Report {
                currency,
                ..Default::default()
            }));
            return None;
        };
        if bar.with_documents || !bar.search.trim().is_empty() {
            let shown: Vec<_> = st.shown.iter().map(|&i| &st.rows[i]).collect();
            let category = match st.rows_target {
                Target::Category(id) => st.categories.iter().find(|c| c.id == id),
                _ => None,
            };
            st.report = Some(Ok(analytics::Report::visible(
                &shown, currency, &st.page, category,
            )));
            return None;
        }

        let unchanged = bar.status == StatusFilter::All
            && !bar.uncategorized_only
            && bar.from_date.is_empty()
            && bar.tag.is_none();
        Some((
            st.vault.upgrade()?,
            st.report_request,
            st.generation,
            f,
            currency,
            unchanged.then_some(st.page.totals),
        ))
    });
    let Some((vault, id, generation, f, currency, page)) = request else {
        return;
    };
    let weak = win.as_weak();
    std::thread::spawn(move || {
        let result = analytics::load(&vault, f, currency, page);
        let _ = weak.upgrade_in_event_loop(move |win| {
            if !is_current(&vault)
                || with_state(|st| st.report_request != id || st.generation != generation)
            {
                return;
            }
            with_state(|st| st.report = Some(result.map_err(|_| ())));
            render_analytics(&win, privacy_on(&win));
        });
    });
}

fn render_analytics(win: &MainWindow, privacy: bool) {
    let report = with_state(|st| st.report.clone());
    let pending = report.is_none();
    let failed = matches!(report, Some(Err(())));
    let analytics::Report {
        income: inc,
        expenses: exp,
        spending: exp_cats,
        earnings: inc_cats,
        by_tag: tags,
        currency,
        local,
    } = report.and_then(Result::ok).unwrap_or_default();
    let lines = |v: Vec<analytics::Slice>| -> ModelRc<BudgetLine> {
        ModelRc::new(VecModel::from(
            v.into_iter()
                .map(|s| {
                    let cents = s.cents;
                    BudgetLine {
                        name: daily::mask(&s.name, privacy).into(),
                        amount: daily::mask(
                            &if s.count == 0 {
                                format!("{} · {:.0} %", money(cents, &currency), s.share * 100.0)
                            } else {
                                format!(
                                    "{} · {} Posten · {:.0} %",
                                    money(cents, &currency),
                                    s.count,
                                    s.share * 100.0
                                )
                            },
                            privacy,
                        )
                        .into(),
                        progress: if privacy { 0.0 } else { s.share },
                        over: false,
                        color: tint(&s.color_hex),
                    }
                })
                .collect::<Vec<_>>(),
        ))
    };
    win.set_analytics_expense_cats(lines(exp_cats));
    win.set_analytics_income_cats(lines(inc_cats));
    win.set_analytics_tags(lines(tags));
    let prefix = if local { "Geladene Treffer · " } else { "" };
    let summary = if failed {
        "Auswertung nicht verfügbar".into()
    } else if pending {
        "Auswertung wird geladen …".into()
    } else {
        format!(
            "{prefix}Einnahmen {} · Ausgaben {} · Saldo {}",
            money(inc, &currency),
            money(exp, &currency),
            money(inc - exp, &currency)
        )
    };
    win.set_analytics_summary(daily::mask(&summary, privacy).into());
}

thread_local! {
    /// (vault, selected booking, list generation) the refund card and sheet were last loaded for.
    static REFUND_SHOWN: std::cell::Cell<Option<(usize, Option<i64>, u64)>> =
        const { std::cell::Cell::new(None) };
}

fn render_bookings(win: &MainWindow) {
    // A presentation-only redraw (filter, search, privacy) keeps the refund card: it reloads
    // only for another booking, another vault or a reloaded list (CodeRabbit #1728).
    let key = with_state(|st| {
        (
            st.vault.as_ptr() as usize,
            st.selected_booking,
            st.generation,
        )
    });
    if REFUND_SHOWN.with(|k| k.replace(Some(key))) != Some(key) {
        refunds_ui::refresh_card(win);
        if let Some(v) = with_state(|st| st.vault.upgrade()) {
            refunds_ui::refresh(win, v);
        }
    }
    render_booking_rows(win);
}

fn render_booking_rows(win: &MainWindow) {
    win.set_rf_can_open(with_state(|st| {
        st.rows
            .iter()
            .find(|r| Some(r.id) == st.selected_booking)
            .is_some_and(|r| refunds_ui::can_open(r.amount_cents, r.split_count))
    }));
    let privacy = privacy_on(win);
    let (count, tags, amount) = with_state(|st| {
        (
            st.shown.len(),
            st.page
                .tags
                .iter()
                .map(|t| SharedString::from(daily::mask(&t.name, privacy)))
                .collect::<Vec<_>>(),
            st.amount,
        )
    });
    win.set_booking_count(format!("{count} Buchungen").into());
    win.set_amount_filter_title(amount.title(privacy).into());
    win.set_amount_filter_active(amount.is_active());
    win.set_amount_filter_masked(privacy);
    let mut labels = vec![SharedString::from("Alle Tags")];
    labels.extend(tags);
    if win.get_tag_index() as usize >= labels.len() {
        win.set_tag_index(0);
    }
    win.set_tag_labels(ModelRc::new(VecModel::from(labels)));
    render_analytics(win, privacy);
    let (days, inspector, cat_index) = with_state(|st| {
        let shown: Vec<&Row> = st.shown.iter().map(|&i| &st.rows[i]).collect();
        let buckets = cockpit::group_by_day(&shown);
        let mut last_month = String::new();
        // Keep full shares for manual selections. Month headers follow the visible parts.
        let currency = if matches!(st.rows_target, Target::Account(_)) {
            shown.first().map_or("EUR", |r| r.currency.as_str())
        } else {
            "EUR"
        };
        let mut months = std::collections::HashMap::<&str, (i64, i64)>::new();
        for r in shown.iter().filter(|r| r.currency == currency) {
            let sums = months
                .entry(r.booking_date.get(..7).unwrap_or(""))
                .or_default();
            let (inc, exp) = st.page.kpi(r);
            sums.0 += inc;
            sums.1 += exp;
        }
        let days: Vec<DayGroup> = buckets
            .into_iter()
            .map(|d| {
                let ym = d.date.get(..7).unwrap_or("").to_string();
                let show_month = ym != last_month;
                let (inc, exp) = months.get(ym.as_str()).copied().unwrap_or_default();
                last_month = ym;
                let partial = st.page.truncated
                    && st.page.partial_month
                    && st
                        .rows
                        .last()
                        .is_some_and(|r| r.booking_date.starts_with(&last_month));
                let cur = if partial { "" } else { currency };
                (d, show_month, inc, exp, cur)
            })
            .map(|(d, show_month, inc, exp, cur)| DayGroup {
                show_month,
                month: cockpit::month_title(&d.date).into(),
                month_income: if cur.is_empty() {
                    Default::default()
                } else {
                    daily::mask(&money(inc, cur), privacy).into()
                },
                month_expense: if cur.is_empty() {
                    Default::default()
                } else {
                    daily::mask(&money(exp, cur), privacy).into()
                },
                title: cockpit::day_title(&d.date).into(),
                sum: daily::mask(
                    &cockpit::day_sum_text(d.sum_cents, &money, &d.currency),
                    privacy,
                )
                .into(),
                negative: d.sum_cents < 0 || privacy,
                balance: st.balances.day(&st.filter, &d.date, privacy, money).into(),
                rows: ModelRc::new(VecModel::from(
                    d.indices
                        .iter()
                        .map(|&i| booking_row(st, shown[i], privacy))
                        .collect::<Vec<_>>(),
                )),
            })
            .collect();
        let insp = st
            .selected_booking
            .and_then(|id| st.rows.iter().find(|r| r.id == id))
            .map(|r| {
                let logo = logo_of(st, r, privacy);
                let row = booking_row(st, r, privacy);
                let parts = if privacy {
                    String::new()
                } else {
                    split_lines(r, true)
                };
                (
                    daily::inspect(r, privacy, money),
                    row,
                    logo,
                    r.recurring,
                    parts,
                )
            });
        let idx = insp
            .as_ref()
            .and_then(|i| i.0.category_id)
            .and_then(|cid| st.categories.iter().position(|c| c.id == cid))
            .map_or(0, |p| p as i32 + 1);
        (days, insp, idx)
    });
    win.set_days(ModelRc::new(VecModel::from(days)));
    render_selection_summary(win, privacy);
    match inspector {
        Some((i, row, logo, recurring, parts)) => {
            // The note box keeps unsaved typing while the same booking stays selected.
            if win.get_selected_booking() != i.id as i32 {
                win.set_note_text(i.note.clone().into());
            }
            win.set_selected_booking(i.id as i32);
            win.set_inspector_checked(i.checked);
            let subtitle = [i.account.as_str(), i.purpose.as_str()]
                .iter()
                .filter(|t| !t.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join(" · ");
            win.set_inspector(InspectorData {
                counterparty: i.counterparty.into(),
                iban: i.iban.into(),
                purpose: i.purpose.into(),
                booking_date: german_date(&i.booking_date).into(),
                value_date: german_date(&i.value_date).into(),
                account: i.account.into(),
                amount: i.amount.into(),
                parts: parts.into(),
                note: i.note.into(),
                read_only: i.read_only,
                monogram: row.monogram,
                tint: row.tint,
                has_logo: logo.is_some(),
                logo: logo.unwrap_or_default(),
                subtitle: subtitle.into(),
                recurring,
                reference: i.reference.into(),
                transfer_reason: i.transfer_reason.into(),
                booking_text: i.booking_text.into(),
            });
            win.set_inspector_category(cat_index);
            win.set_has_inspector(true);
            tags_ui::refresh_inspector_tags(win);
        }
        None => clear_inspector(win),
    }
}

fn render_selection_summary(win: &MainWindow, privacy: bool) {
    // Marks only ever cover bookings in the visible list: an account, filter or search change
    // drops the rest, so the count, the sums and the batch actions use the same selection.
    win.set_marked_count(with_state(|st| {
        let visible: std::collections::HashSet<i64> = st
            .shown
            .iter()
            .filter_map(|&i| st.rows.get(i))
            .map(|r| r.id)
            .collect();
        prune_marked(&mut st.marked, &visible);
        st.marked.len()
    }) as i32);
    // Sums of the ticked bookings from the cached rows (#878): no new `list_transactions`.
    let summary = with_state(|st| {
        daily::selection_summary(st.rows.iter().filter(|r| st.marked.contains(&r.id)))
    });
    let texts = daily::selection_texts(&summary, privacy, money);
    win.set_selection_summary_visible(summary.count >= 2);
    win.set_selection_count_text(texts.count.into());
    win.set_selection_income(texts.income.into());
    win.set_selection_expense(texts.expense.into());
    win.set_selection_balance(texts.balance.into());
    win.set_selection_extra(texts.extra.into());
}

/// Hiding the inspector alone keeps the last booking's amounts and part notes in Slint.
fn clear_inspector(win: &MainWindow) {
    win.set_has_inspector(false);
    win.set_inspector(InspectorData::default());
    win.set_selected_booking(-1);
    win.set_note_text(Default::default());
    win.set_inspector_tags(Default::default());
}

/// Starts loading the logos of the loaded rows that are not known yet (off the UI thread).
fn request_logos(win: &MainWindow, vault: Arc<Vault>) {
    let wanted: Vec<Vec<String>> = with_state(|st| {
        let mut out: Vec<Vec<String>> = Vec::new();
        for r in st.rows.iter().filter(|r| !r.logo_domains.is_empty()) {
            let key = logos::key(&r.logo_domains);
            if out.len() < logos::MAX_PER_LOAD && st.logos_requested.insert(key) {
                out.push(r.logo_domains.clone());
            }
        }
        out
    });
    if wanted.is_empty() {
        return;
    }
    let weak = win.as_weak();
    logos::load(vault, wanted, move |batch| {
        let _ = weak.upgrade_in_event_loop(move |win| {
            with_state(|st| {
                for (key, buf) in batch {
                    st.logos.insert(key, slint::Image::from_rgba8(buf));
                }
            });
            render_booking_rows(&win);
        });
    });
}

/// Fills the cashflow chart and the budget card. The core calls run on a worker thread.
fn refresh_dashboard(win: &MainWindow, vault: Arc<Vault>) {
    let gran = match win.get_cashflow_period() {
        1 => PeriodGranularity::Quarter,
        2 => PeriodGranularity::Year,
        _ => PeriodGranularity::Month,
    };
    let (year, month) = cockpit::current_year_month();
    let period = win.get_cashflow_period();
    let (target, amount, request) = with_state(|st| {
        st.dashboard_request += 1;
        (st.target, st.amount, st.dashboard_request)
    });
    let weak = win.as_weak();
    std::thread::spawn(move || {
        let account = if let Target::Account(id) = target {
            Some(vec![id])
        } else {
            None
        };
        let overall = account.is_none();
        let flow = vault
            .cashflow_by_period(gran, 6, account, overall)
            .unwrap_or_default();
        let status = vault
            .list_category_budget_progress(year, month)
            .unwrap_or_default();
        let mut lines = cockpit::budgets(&status);
        let has_budgets = !lines.is_empty();
        let mut currency = "EUR".to_string();
        if !has_budgets {
            lines =
                analytics::top_spending(&vault, target, amount, year, month).unwrap_or_default();
            if let Target::Account(id) = target
                && let Some(account) = vault
                    .list_accounts()
                    .unwrap_or_default()
                    .into_iter()
                    .find(|a| a.id == id)
            {
                currency = account.currency;
            }
        }
        let _ = weak.upgrade_in_event_loop(move |win| {
            if !is_current(&vault)
                || win.get_cashflow_period() != period
                || with_state(|st| st.dashboard_request != request || st.target != target)
            {
                return;
            }
            let privacy = privacy_on(&win);
            let (bars, ticks) = cockpit::chart(&flow);
            let bars = bars
                .into_iter()
                .map(|b| BarGroup {
                    label: b.label.into(),
                    income: b.income,
                    expense: b.expense,
                })
                .collect();
            let ticks = ticks.into_iter().map(SharedString::from).collect();
            // Echte Werte merken, damit der Privatmodus-Schalter sofort umstellen kann.
            cashflow_view::set(&win, bars, ticks, privacy);
            win.set_budget_title(if has_budgets {
                "Monatsbudgets".into()
            } else {
                "Größte Ausgaben".into()
            });
            with_state(|st| st.budget = (lines, currency));
            render_budget(&win, privacy);
        });
    });
}

/// Switching privacy must mask the card on the same frame as the chart.
fn render_budget(win: &MainWindow, privacy: bool) {
    let (lines, currency) = with_state(|st| st.budget.clone());
    win.set_budget_lines(ModelRc::new(VecModel::from(
        lines
            .into_iter()
            .map(|l| {
                let spent = daily::mask(&money(l.spent_cents, &currency), privacy);
                BudgetLine {
                    name: daily::mask(&l.name, privacy).into(),
                    amount: match l.limit_cents {
                        Some(limit) if !privacy => format!(
                            "{} / {}",
                            money(l.spent_cents, &currency),
                            money(limit, "EUR")
                        )
                        .into(),
                        _ => spent.into(),
                    },
                    progress: if privacy { 0.0 } else { l.progress },
                    over: !privacy && l.limit_cents.is_some() && l.progress > 1.0,
                    color: match l.limit_cents {
                        _ if privacy => Default::default(),
                        Some(_) => tint(cockpit::budget_color_hex(l.progress)),
                        None => tint(&l.color_hex),
                    },
                }
            })
            .collect::<Vec<_>>(),
    )));
}

fn clear_dashboard(win: &MainWindow) {
    win.set_tag_labels(Default::default());
    win.set_tag_index(0);
    win.set_analytics_expense_cats(Default::default());
    win.set_analytics_income_cats(Default::default());
    win.set_analytics_tags(Default::default());
    win.set_analytics_summary(Default::default());
    win.set_budget_lines(Default::default());
    cashflow_view::set(win, vec![], vec![], true);
}

/// Re-apply local predicates now and request the matching aggregates off the UI thread.
fn apply_filter(win: &MainWindow) {
    with_state(|st| {
        st.filter = Filter {
            search: win.get_search_text().to_string(),
            uncategorized_only: win.get_uncategorized_only(),
            status: StatusFilter::from_index(win.get_status_index()),
            from_date: daily::range_from(win.get_range_index()),
            with_documents: win.get_documents_only(),
            tag: win
                .get_tag_index()
                .checked_sub(1)
                .and_then(|i| st.page.tags.get(i as usize))
                .map(|t| t.id),
        };
        st.shown = if st.filter.uncategorized_only && matches!(st.rows_target, Target::Category(_))
        {
            Vec::new()
        } else {
            daily::visible(&st.rows, &st.filter)
        };
        st.selected_booking = daily::keep_selection(&st.rows, &st.shown, st.selected_booking)
            .or_else(|| st.shown.first().map(|&i| st.rows[i].id));
    });
    refresh_analytics(win);
    render_bookings(win);
}

thread_local! {
    /// Amount filter of the newest load still running (UI thread only); see `PendingAmount`.
    static PENDING_AMOUNT: std::cell::Cell<amount_filter::PendingAmount> =
        const { std::cell::Cell::new(amount_filter::PendingAmount::NONE) };
}

/// Loads the bookings of the current account scope on a worker thread, then redraws. An amount
/// filter that was accepted but is still loading is carried along instead of being dropped.
fn reload(win: &MainWindow, vault: Arc<Vault>) {
    let committed = with_state(|st| st.amount);
    let amount = PENDING_AMOUNT.with(|p| p.get().resolve(committed));
    reload_with(win, vault, amount);
}

/// Takes the loaded rows into the state; the amount filter and the marks follow the rows, so a
/// failed load keeps the previous filter with the previous rows and no hidden booking stays marked.
fn commit_load(
    st: &mut State,
    rows: Vec<Row>,
    balances: daily::Balances,
    cats: Vec<Category>,
    target: Target,
    amount: amount_filter::AmountFilter,
) {
    let ids: std::collections::HashSet<i64> = rows.iter().map(|r| r.id).collect();
    st.marked.retain(|id| ids.contains(id));
    st.rows = rows;
    st.rows_target = target;
    st.balances = balances;
    st.categories = cats;
    st.amount = amount;
    // new rows: the next redraw reloads the refund card and sheet, even if a redraw between the
    // start of this load and now already recorded the same booking and generation
    REFUND_SHOWN.with(|k| k.set(None));
}

/// Clears the committed and the pending amount filter and its controls (e.g. before revealing a
/// linked booking the filter could hide).
pub(crate) fn clear_amount_filter(win: &MainWindow) {
    PENDING_AMOUNT.with(|p| p.set(amount_filter::PendingAmount::NONE));
    with_state(|st| st.amount = amount_filter::AmountFilter::default());
    win.set_amount_from("".into());
    win.set_amount_to("".into());
    win.set_amount_direction(0);
    win.set_amount_filter_open(false);
    win.set_amount_filter_error("".into());
}

/// Like `reload`, but with a new amount filter that is committed only when the load succeeds.
fn reload_with(win: &MainWindow, vault: Arc<Vault>, amount: amount_filter::AmountFilter) {
    if !is_current(&vault) {
        return;
    }
    views_ui::refresh_sidebar(win, &vault);
    let target = with_state(|st| st.target);
    let limit = with_state(|st| st.reveal_limit.max(ROW_LIMIT));
    let reveal = with_state(|st| {
        (st.reveal_limit > 0)
            .then_some(st.selected_booking)
            .flatten()
    });
    let generation = with_state(|st| {
        st.vault = Arc::downgrade(&vault);
        st.generation += 1;
        st.generation
    });
    PENDING_AMOUNT.with(|p| p.set(amount_filter::PendingAmount::of(amount)));
    let weak = win.as_weak();
    std::thread::spawn(move || {
        let rows = load_reveal_rows(&vault, target, limit, reveal, amount);
        let cats = vault.list_categories(None, None).map_err(|e| e.to_string());
        let _ = weak.upgrade_in_event_loop(move |win| {
            let vault = vault.clone();
            if !is_current(&vault)
                || with_state(|st| st.generation != generation || st.target != target)
            {
                return;
            }
            // Newest load settled: on success its filter is committed below, on failure the
            // previous one stays; either way later reloads use the committed filter again.
            PENDING_AMOUNT.with(|p| p.set(amount_filter::PendingAmount::NONE));
            match (rows, cats) {
                (Ok(((rows, balances, page), missing)), result) => {
                    if missing && with_state(|st| st.selected_booking == reveal) {
                        refunds_ui::cancel_reveal();
                        with_state(|st| {
                            st.reveal_limit = 0;
                            st.selected_booking = None;
                        });
                    }
                    let cats = match result {
                        Ok(cats) => cats,
                        Err(e) => {
                            win.set_sync_status(e.into());
                            with_state(|st| st.categories.clone())
                        }
                    };
                    let mut names = vec![SharedString::from("Ohne Kategorie")];
                    names.extend(cats.iter().map(|c| SharedString::from(c.path.as_str())));
                    win.set_category_names(ModelRc::new(VecModel::from(names)));
                    let mut tiles = vec![TileRow {
                        index: 0,
                        name: "Ohne Kategorie".into(),
                        color: tint(""),
                    }];
                    tiles.extend(cats.iter().enumerate().map(|(i, c)| TileRow {
                        index: i as i32 + 1,
                        name: c.name.clone().into(),
                        color: tint(&c.color_hex),
                    }));
                    win.set_category_tiles(ModelRc::new(VecModel::from(tiles)));
                    // Keep the tag by stable id across pagination, renames and reordering.
                    let tag_index = with_state(|st| {
                        let tag = st.filter.tag;
                        st.page = page;
                        commit_load(st, rows, balances, cats, target, amount);
                        amount_filter::tag_index(&st.page.tags, tag)
                    });
                    win.set_tag_index(tag_index);
                    refresh_dashboard(&win, vault.clone());
                    apply_filter(&win);
                    request_logos(&win, vault.clone());
                }
                (Err(e), _) => {
                    win.set_sync_status(e.into());
                    with_state(|st| st.report = Some(Err(())));
                    render_analytics(&win, privacy_on(&win));
                }
            }
        });
    });
}

/// How often a waiting dialog looks at its stop signal or its order's lock.
const REPLY_STEP: Duration = Duration::from_millis(50);

#[cfg(test)]
thread_local! {
    /// Told when this thread shows a prompt, so a test need not guess how long that takes.
    static PROMPT_SHOWN: RefCell<Option<Sender<()>>> = const { RefCell::new(None) };
}

/// The worker whose dialog is on screen. Set and read on the UI thread only.
type OnScreen = Arc<Mutex<Option<ThreadId>>>;

/// May worker `me` close the dialog? Not once another one has shown its own.
fn may_close(on_screen: &OnScreen, me: ThreadId) -> bool {
    on_screen.lock().unwrap().is_none_or(|owner| owner == me)
}

/// Bridges the sync worker thread to the Slint dialog. The worker blocks on `replies` until the
/// user answers (`Some(text)`) or cancels (`None`); PIN / TAN pass through here only.
struct DialogBridge {
    win: slint::Weak<MainWindow>,
    replies: Arc<Mutex<Receiver<Option<String>>>>,
    /// The manual sync's stop signal; `None` for payments.
    stop: Option<stop::Stop>,
    /// The payment order these dialogs belong to; `None` for syncs.
    order: Option<order_guard::Locked>,
    /// The dialog on screen is a sync's, shared by all bridges (`cancel_prompt`). Set on the
    /// UI thread, together with what it shows.
    sync_prompt: Arc<AtomicBool>,
    /// Shared by all bridges, for `hide`.
    on_screen: OnScreen,
}

/// "Abbrechen" on the PIN/TAN window, on the UI thread: it never waits for the answer queue,
/// which the waiting prompt holds. A sync's prompt ends by its stop signal and no answer is
/// queued, so none can reach the next connection. Payments have no stop signal and get the
/// answer. `true` = syncs were stopped.
fn cancel_prompt(
    sync_prompt: &AtomicBool,
    runs: &Mutex<stop::Runs>,
    replies: &Sender<Option<String>>,
) -> bool {
    if sync_prompt.load(Ordering::SeqCst) && runs.lock().unwrap().cancel() {
        return true;
    }
    let _ = replies.send(None);
    false
}

impl DialogBridge {
    /// The same window for one order: locking the vault ends its dialogs (#4048).
    fn for_order(&self, locked: &order_guard::Locked) -> Self {
        Self {
            win: self.win.clone(),
            replies: self.replies.clone(),
            on_screen: self.on_screen.clone(),
            sync_prompt: self.sync_prompt.clone(),
            stop: None,
            order: Some(locked.clone()),
        }
    }

    /// Has the sync of these dialogs been stopped, or their order been locked?
    fn stopped(&self) -> bool {
        self.stop.as_ref().is_some_and(stop::Stop::stopped)
            || self.order.as_ref().is_some_and(order_guard::Locked::is_set)
    }

    /// Updates the window, unless the sync was stopped or the order locked by the time the event
    /// runs: after a lock no PIN or TAN window may appear, and an old run or order must not
    /// close a newer one.
    fn post(&self, update: impl FnOnce(MainWindow) + Send + 'static) {
        let (stop, order) = (self.stop.clone(), self.order.clone());
        let _ = self.win.upgrade_in_event_loop(move |w| {
            if !stop.is_some_and(|s| s.stopped()) && !order.is_some_and(|o| o.is_set()) {
                update(w);
            }
        });
    }

    /// The dialog belongs to whoever holds the answer queue, from the prompt to its answer,
    /// so no sync or payment takes another's PIN or TAN. A sync stopped, or an order locked,
    /// while it waits for its turn gets `None`.
    fn turn(&self) -> Option<MutexGuard<'_, Receiver<Option<String>>>> {
        loop {
            if self.stopped() {
                return None;
            }
            match self.replies.try_lock() {
                Ok(replies) => return Some(replies),
                Err(TryLockError::Poisoned(p)) => return Some(p.into_inner()),
                Err(TryLockError::WouldBlock) => std::thread::sleep(REPLY_STEP),
            }
        }
    }

    /// Waits for an answer, at most `limit`; a stopped sync or a locked order stops waiting
    /// (`Ok(None)`).
    fn wait_reply(
        &self,
        replies: &Receiver<Option<String>>,
        limit: Option<Duration>,
    ) -> Result<Option<String>, RecvTimeoutError> {
        let deadline = limit.map(|l| Instant::now() + l);
        loop {
            if self.stopped() {
                return Ok(None);
            }
            let left = deadline.map_or(REPLY_STEP, |d| d.saturating_duration_since(Instant::now()));
            match replies.recv_timeout(left.min(REPLY_STEP)) {
                Err(RecvTimeoutError::Timeout) if deadline.is_none() || left > REPLY_STEP => {}
                reply => return reply,
            }
        }
    }

    /// Takes the dialog, shows the prompt and waits for the user; `None` = cancelled.
    fn prompt(&self, show: impl FnOnce()) -> Option<String> {
        let replies = self.turn()?;
        // a click left over from before does not answer this prompt
        while replies.try_recv().is_ok() {}
        show();
        let reply = self.wait_reply(&replies, None).ok().flatten();
        reply.filter(|_| !self.stopped())
    }

    fn show(&self, mode: &'static str, title: String, message: String, image: Option<Vec<u8>>) {
        #[cfg(test)]
        PROMPT_SHOWN.with_borrow(|shown| {
            shown.iter().for_each(|tx| {
                let _ = tx.send(());
            })
        });
        let (sync_prompt, sync) = (self.sync_prompt.clone(), self.stop.is_some());
        let (on_screen, me) = (self.on_screen.clone(), std::thread::current().id());
        self.post(move |w| {
            *on_screen.lock().unwrap() = Some(me);
            sync_prompt.store(sync, Ordering::SeqCst);
            let img = image.as_deref().and_then(decode_image);
            w.set_tan_has_image(img.is_some());
            w.set_tan_image(img.unwrap_or_default());
            w.set_tan_mode(mode.into());
            w.set_tan_title(title.into());
            w.set_tan_message(message.into());
            clear_tan_comparison(&w);
            w.set_tan_open(true);
        });
    }

    /// Order comparison (#949); queued after `show`, so it lands on the same dialog.
    fn show_comparison(&self, cmp: tan_comparison_ui::TanComparison) {
        self.post(move |w| {
            // a queued event may land after the vault was locked: no amounts then
            if !w.get_unlocked() {
                return;
            }
            w.set_tan_cmp_amount(cmp.amount.into());
            w.set_tan_cmp_prefix(cmp.prefix.into());
            w.set_tan_cmp_end(cmp.end_chars.into());
            w.set_tan_cmp_visible(true);
        });
    }

    /// Closes this worker's dialog; one that another worker has shown since stays open.
    fn hide(&self) {
        let (on_screen, me) = (self.on_screen.clone(), std::thread::current().id());
        self.post(move |w| {
            if may_close(&on_screen, me) {
                close_tan_dialog(&w);
            }
        });
    }

    /// Forgets clicks left over. `false` = stopped while another prompt was still open.
    fn drain(&self) -> bool {
        let Some(replies) = self.turn() else {
            return false;
        };
        while replies.try_recv().is_ok() {}
        true
    }

    /// One masked entry in the PIN dialog (`"pin"` = password field). Empty stays `Some("")`
    /// so the flow can name the missing field.
    fn ask_masked(&self, title: &str, message: String) -> Option<Zeroizing<String>> {
        self.prompt(|| self.show("pin", title.into(), message, None))
            .map(Zeroizing::new)
    }

    fn ask(&self, mode: &'static str, c: &Challenge) -> Option<Zeroizing<String>> {
        let title = if c.title.is_empty() {
            "TAN eingeben".to_string()
        } else {
            c.title.clone()
        };
        self.prompt(|| {
            self.show(mode, title, challenge_text(c), c.image.clone());
            // #949: only the order's own TAN gets the comparison, never login SCA or an account sync
            if let Some(cmp) = tan_comparison_ui::current() {
                self.show_comparison(cmp);
            }
        })
        .map(Zeroizing::new)
    }
}

fn close_tan_dialog(w: &MainWindow) {
    w.set_tan_open(false);
    w.set_tan_text(Default::default());
    w.set_tan_image(Default::default());
    w.set_tan_has_image(false);
    clear_tan_comparison(w);
}

fn clear_tan_comparison(w: &MainWindow) {
    w.set_tan_cmp_visible(false);
    w.set_tan_cmp_amount(Default::default());
    w.set_tan_cmp_prefix(Default::default());
    w.set_tan_cmp_end(Default::default());
}

fn challenge_text(c: &Challenge) -> String {
    match (c.method_name.is_empty(), c.message.is_empty()) {
        (true, _) => c.message.clone(),
        (false, true) => c.method_name.clone(),
        (false, false) => format!("{}\n{}", c.method_name, c.message),
    }
}

fn decode_image(bytes: &[u8]) -> Option<slint::Image> {
    let rgba = image::load_from_memory(bytes).ok()?.to_rgba8();
    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
    );
    Some(slint::Image::from_rgba8(buf))
}

impl sync_flow::Ui for DialogBridge {
    fn stopped(&self) -> bool {
        DialogBridge::stopped(self)
    }

    fn ask_secret(&self, bank: &str) -> Option<Zeroizing<String>> {
        self.ask_masked(
            "PIN eingeben",
            format!(
                "PIN / Passwort für {bank}. Sie wird nur für diesen Abruf im Speicher gehalten."
            ),
        )
    }

    fn ask_code(&self, c: &Challenge) -> Option<Zeroizing<String>> {
        match c.kind {
            ChallengeKind::Redirect => self.ask("redirect", c),
            _ => self.ask("code", c),
        }
    }

    fn wait_push(&self, c: &Challenge, interval: Duration, retrying: bool) -> bool {
        let title = if c.title.is_empty() {
            "Freigabe in der Bank-App".to_string()
        } else {
            c.title.clone()
        };
        let mode = if retrying { "push-retry" } else { "push" };
        let Some(replies) = self.turn() else {
            return false;
        };
        self.show(mode, title, challenge_text(c), None);
        // #949: the order's push approval shows the comparison as well; login push stays without
        if let Some(cmp) = tan_comparison_ui::current() {
            self.show_comparison(cmp);
        }
        let reply = self.wait_reply(&replies, Some(interval));
        match reply {
            Ok(None) | Err(RecvTimeoutError::Disconnected) => false,
            Ok(Some(_)) | Err(RecvTimeoutError::Timeout) => !self.stopped(),
        }
    }

    fn open_url(&self, url: &str) -> Result<(), String> {
        sync_flow::open_in_browser(url)
    }

    fn ask_api_signature(&self, bank: &str) -> Option<sync_flow::ApiSignature> {
        let hint = format!(
            "API-Zugangsdaten für {bank} (PayPal › Kontoeinstellungen › API-Zugriff), nicht das \
             Login-Passwort. Sie werden verschlüsselt im Tresor gespeichert."
        );
        Some(sync_flow::ApiSignature {
            username: self.ask_masked("PayPal API-Benutzername", hint.clone())?,
            password: self.ask_masked("PayPal API-Passwort", hint.clone())?,
            signature: self.ask_masked("PayPal API-Signatur", hint)?,
        })
    }
}

/// PayPal's API signature lives in the vault's encrypted settings (`paypal.api_*`, per login
/// `paypal.api_*.conn.<id>`, #1846).
impl sync_flow::SignatureStore for Vault {
    fn store(&self, key: &str, value: &str) -> Result<(), String> {
        // No `e.to_string()`: nothing near the value goes into the error text.
        self.set_setting(key.to_string(), value.to_string())
            .map_err(|_| "Die PayPal-Zugangsdaten konnten nicht gespeichert werden.".to_string())
    }

    fn value(&self, key: &str) -> Result<Zeroizing<String>, String> {
        let v = self
            .get_setting(key.to_string())
            .map_err(|_| "Die PayPal-Zugangsdaten konnten nicht gelesen werden.".to_string())?;
        Ok(Zeroizing::new(v.unwrap_or_default()))
    }
}

/// Manual sync: runs every connection to the end. Demo banks are simulated without network; real
/// banks go through the PIN / TAN / browser dialog. The signed banking policy is checked before
/// every connection (fail-closed: an unreadable or tampered policy blocks everything), and the
/// core enforces the same gate again inside `begin_sync`.
fn run_sync(vault: Arc<Vault>, demo: bool, ui: &DialogBridge) -> Result<String, String> {
    let connections = vault.list_bank_connections().map_err(|e| e.to_string())?;
    if connections.is_empty() {
        return Ok("Keine Bankverbindung eingerichtet.".into());
    }
    let rt = tokio_runtime()?;
    // Before bank contact: the current policy (the demo bank contacts nobody).
    if !demo {
        policy::refresh(VERSION);
    }
    let (mut done, mut imported, mut partial, mut problems) = (0u32, 0u32, 0u32, vec![]);
    let stop = ui.stop.clone().unwrap_or_default();
    for c in connections.iter().filter(|c| !c.all_accounts_archived) {
        // locked: no further connection (#3992)
        if !stop.next_connection() {
            break;
        }
        // a click that stopped the connection before must not answer this one; stopped while
        // waiting for it: nothing of this connection starts, no file dialog either
        if !ui.drain() {
            // the lock ends the run; "Abbrechen" is reported like any other
            problems.push(format!("{}: {}", c.display_name, sync_flow::CANCELLED));
            continue;
        }
        if policy::apply(VERSION).all {
            return Err(
                "Abruf gesperrt: Diese Version ist durch die Sicherheitssperre gesperrt.".into(),
            );
        }
        if demo || girocrab_core::demo::is_magic_demo_login(&c.login_name) {
            match sync_demo_connection(&vault, &rt, c.id) {
                Ok(()) => done += 1,
                Err(e) => problems.push(format!("{}: {e}", c.display_name)),
            }
            continue;
        }
        if sync_flow::auth_for(c.connector) == sync_flow::Auth::FileImport {
            let result = import_export_file(&vault, c.id, &c.display_name, &stop);
            match result {
                Ok(Some(s)) => {
                    done += 1;
                    imported += s.transactions_imported;
                }
                Ok(None) => {}
                Err(e) => problems.push(format!("{}: {e}", c.display_name)),
            }
            continue;
        }
        if sync_flow::auth_for(c.connector) == sync_flow::Auth::ApiSignature {
            // On this worker thread like the sync itself: the vault writes never block the UI.
            if let Err(e) = sync_flow::ensure_api_signature(
                &c.display_name,
                c.id,
                connections
                    .iter()
                    .any(|o| o.connector == c.connector && o.id != c.id),
                ui,
                &*vault,
            ) {
                problems.push(format!("{}: {e}", c.display_name));
                continue;
            }
        }
        let result = sync_flow::sync_connection(c.connector, &c.display_name, ui, |secret| {
            // `secret` moves into the core, which wipes it when the session ends.
            let session = vault
                .clone()
                .begin_sync(c.id, secret, false)
                .map_err(|e| e.to_string())?;
            Ok(stop::BlockingSession {
                session,
                rt: tokio_runtime()?,
                stop: stop.clone(),
                ends_dialog: stop::ends_dialog_on_cancel(c.connector),
                interrupted: Default::default(),
            })
        });
        // nothing is written for a locked vault, not even the log
        if stop.locked() {
            break;
        }
        // Do not leave an approval or retry visible during the next connection's sync.
        ui.hide();
        match result {
            Ok(s) => {
                done += 1;
                imported += s.transactions_imported;
                if !s.warnings.is_empty() {
                    partial += 1;
                }
                let _ = vault.log_sync(
                    Some(c.id),
                    SyncLogSource::Manual,
                    // what the bank would not give is no success (#1627)
                    if s.warnings.is_empty() {
                        SyncLogOutcome::Ok
                    } else {
                        SyncLogOutcome::Partial
                    },
                    sync_log_text(&s),
                    s.transactions_imported,
                );
            }
            Err(e) => {
                // the core scrubs logins, PINs, TANs and IBANs from the text
                let _ = vault.log_sync(
                    Some(c.id),
                    SyncLogSource::Manual,
                    SyncLogOutcome::Error,
                    e.clone(),
                    0,
                );
                problems.push(format!("{}: {e}", c.display_name));
            }
        }
    }
    ui.hide();
    Ok(sync_summary::text(done, imported, partial, &problems))
}

/// Text of a sync's log row: the documents not stored again because the vault had their content
/// (#4111), then what the bank would not give.
fn sync_log_text(s: &girocrab_core::connectors::SyncSummary) -> String {
    let duplicates = (s.documents_duplicate > 0)
        .then(|| format!("{} Dubletten übersprungen", s.documents_duplicate));
    duplicates
        .into_iter()
        .chain(s.warnings.iter().chain(&s.hints).cloned())
        .collect::<Vec<_>>()
        .join(" / ")
}

/// Closing note of a manual sync (#2215).
mod sync_summary {
    /// `partial` = connections the bank answered with warnings: they count as fetched,
    /// but the note must not read like a complete fetch (also not with 0 new bookings).
    pub fn text(done: u32, imported: u32, partial: u32, problems: &[String]) -> String {
        let mut msg = format!("{done} Verbindung(en) abgerufen, {imported} neue Umsätze.");
        if partial > 0 {
            msg.push_str(&format!(
                " Nicht alles abgerufen: {partial} Verbindung(en) nur teilweise – Details im Abruf-Protokoll."
            ));
        }
        if !problems.is_empty() {
            msg.push_str(&format!(" Probleme: {}", problems.join(" · ")));
        }
        msg
    }

    #[cfg(test)]
    mod tests {
        use super::text;

        #[test]
        fn partial_without_new_bookings_is_flagged() {
            let msg = text(1, 0, 1, &[]);
            assert!(msg.contains("Nicht alles abgerufen"), "{msg}");
            assert!(msg.contains("Abruf-Protokoll"), "{msg}");
        }

        #[test]
        fn partial_among_several_connections_is_counted() {
            let msg = text(3, 12, 2, &["Testbank: Fehler".to_string()]);
            assert!(msg.contains("2 Verbindung(en) nur teilweise"), "{msg}");
            assert!(msg.contains("Probleme: Testbank: Fehler"), "{msg}");
        }

        #[test]
        fn complete_fetch_keeps_the_normal_summary() {
            assert_eq!(
                text(2, 5, 0, &[]),
                "2 Verbindung(en) abgerufen, 5 neue Umsätze."
            );
        }
    }
}

/// Simulated sync (no network): runs the demo bank to its end.
fn sync_demo_connection(
    vault: &Arc<Vault>,
    rt: &tokio::runtime::Runtime,
    id: i64,
) -> Result<(), String> {
    let session = vault
        .clone()
        .begin_sync(id, String::new(), true)
        .map_err(|e| e.to_string())?;
    match rt.block_on(session.start()).map_err(|e| e.to_string())? {
        SyncStep::Finished { .. } => Ok(()),
        _ => {
            rt.block_on(session.cancel());
            Err("Demo-Abruf verlangt eine Eingabe, die die Windows-App noch nicht hat.".into())
        }
    }
}

fn mode_label(m: BankAccessMode) -> &'static str {
    match m {
        BankAccessMode::FinTs => "FinTS (PIN/TAN)",
        BankAccessMode::OwnApi => "Eigene Schnittstelle",
        BankAccessMode::Psd2 => "PSD2",
    }
}

/// Bank picker rows: the demo bank first, then the core's directory search.
fn search_rows(query: &str) -> (Vec<BankHit>, Vec<Option<BankSearchResult>>) {
    let mut hits = vec![];
    let mut raw = vec![];
    let q = query.trim();
    if q.is_empty() || "demo-bank musterbank".contains(&q.to_lowercase()) {
        hits.push(BankHit {
            name: "Demo-Bank (Musterbank)".into(),
            detail: "Fiktive Konten und Umsätze, kein Netzwerk".into(),
            note: Default::default(),
        });
        raw.push(None);
    }
    if !q.is_empty() {
        for r in girocrab_core::connectors::bank_directory::search_banks(q.to_string(), vec![], 12)
        {
            let blz = if r.blz.is_empty() {
                String::new()
            } else {
                format!("BLZ {} · ", r.blz)
            };
            hits.push(BankHit {
                name: r.name.clone().into(),
                detail: format!("{blz}{}", mode_label(r.mode)).into(),
                note: r.tested.as_str().into(),
            });
            raw.push(Some(r));
        }
    }
    (hits, raw)
}

mod log_trace;

/// Wie lange auf das Einrichten einer Bank gewartet wird. Der Aufruf selbst schreibt nur in den
/// Tresor (gemessen: 3 ms für einen Eintrag aus dem Verzeichnis), die Grenze greift also nur, wenn etwas
/// klemmt — und dann muss der Dialog das sagen statt „Bank wird eingerichtet …“ stehen zu lassen.
const ADD_BANK_TIMEOUT: Duration = Duration::from_secs(30);

const ADD_PANIC_MSG: &str = "Interner Fehler beim Einrichten der Bank. Bitte in der Liste nachsehen, \
ob sie angelegt wurde, und den Fehler über „Problem melden“ schicken.";

#[cfg(test)]
fn run_guarded<T, F>(timeout: Duration, work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    run_guarded_traced(timeout, work).0
}

/// Wartet höchstens `timeout` auf den Arbeitsfaden und liefert zusätzlich den Grund fürs Protokoll,
/// wenn der Wächter selbst einen Fehler meldet.
fn run_guarded_traced<T, F>(timeout: Duration, work: F) -> (Result<T, String>, Option<&'static str>)
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    use std::sync::mpsc::RecvTimeoutError;

    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
            Ok(result) => (result, None),
            Err(_) => (Err(ADD_PANIC_MSG.into()), Some("panic")),
        };
        let _ = tx.send(result);
    });
    match rx.recv_timeout(timeout) {
        Ok(result) => result,
        Err(RecvTimeoutError::Disconnected) => {
            (Err(ADD_PANIC_MSG.into()), Some("worker-disconnected"))
        }
        // Kein „unverändert“: der Faden ist abgekoppelt und kann später noch schreiben. Das
        // Ergebnis ist an dieser Stelle unbekannt, und die Meldung muss das sagen.
        Err(RecvTimeoutError::Timeout) => (
            Err(guard_timeout_msg(timeout)),
            Some("timeout still_running=true"),
        ),
    }
}

/// Meldung, wenn der Wächter die Frist überschreitet.
fn guard_timeout_msg(timeout: Duration) -> String {
    format!(
        "Zeitüberschreitung: Das Einrichten der Bank kam nach {} Sekunden nicht zurück. Der \
Vorgang kann im Hintergrund noch abschließen — bitte in der Liste nachsehen, ob die Bank \
angelegt wurde, bevor du es erneut versuchst.",
        timeout.as_secs()
    )
}

/// Adds the chosen bank (`None` = demo bank) and, for the demo bank, syncs it right away.
/// Real banks are stored; their first fetch starts with "Jetzt abrufen" (PIN/TAN or browser dialog).
/// `range`: first-fetch period chosen in the dialog (#1767), stored for the new login.
fn add_bank(
    vault: &Arc<Vault>,
    hit: Option<&BankSearchResult>,
    login: &str,
    range: girocrab_core::connectors::HistoryRange,
) -> Result<String, String> {
    let e = |e: girocrab_core::CoreError| e.to_string();
    let Some(r) = hit else {
        let id = vault
            .add_bank_connection(
                ConnectorKind::VolksbankKasselGoettingen,
                "Demo-Bank".into(),
                "demo".into(),
            )
            .map_err(e)?;
        let note = history_ui::apply(vault, id, range);
        sync_demo_connection(vault, &tokio_runtime()?, id)?;
        return Ok(format!("Demo-Bank hinzugefügt und abgerufen.{note}"));
    };
    let login = login.trim();
    if login.is_empty() {
        return Err("Bitte die Zugangskennung (Login) eingeben.".into());
    }
    // Kein eigener Dublettenschutz: der Core aktualisiert eine Verbindung mit gleichem Anbieter
    // und Login, statt eine zweite anzulegen (URL, Anzeigename, Abrufzeitraum). Ein zweiter
    // Versuch nach einer Zeitüberschreitung legt deshalb nichts doppelt an.
    let id = match (r.mode, r.connector) {
        (BankAccessMode::FinTs, _) => vault
            .add_fints_connection(
                r.blz.clone(),
                r.url.clone(),
                r.name.clone(),
                login.into(),
                String::new(),
            )
            .map_err(e)?,
        (_, Some(kind)) => {
            if kind == ConnectorKind::PayPal {
                // the logins that fetched before keep their credentials (#1846)
                let fetched: Vec<i64> = vault
                    .list_bank_connections()
                    .map_err(e)?
                    .into_iter()
                    .filter(|c| c.connector == kind && c.last_sync_unix.is_some())
                    .map(|c| c.id)
                    .collect();
                sync_flow::keep_paypal_sets_of(&fetched, &**vault)?;
            }
            vault
                .add_bank_connection(kind, r.name.clone(), login.into())
                .map_err(e)?
        }
        (_, None) => vault
            .add_enable_banking_connection(
                r.aspsp.clone(),
                r.country.clone(),
                r.name.clone(),
                login.into(),
            )
            .map_err(e)?,
    };
    let note = history_ui::apply(vault, id, range);
    let file_import = r
        .connector
        .is_some_and(|k| sync_flow::auth_for(k) == sync_flow::Auth::FileImport);
    Ok(format!(
        "{} hinzugefügt. {}{note}",
        r.name,
        sync_flow::added_hint(file_import)
    ))
}

mod rah10_ui;

fn clear_rah10_keys(win: &MainWindow) {
    win.set_rah10_keys_needed(false);
    win.set_rah10_keys_confirmed(false);
    win.set_rah10_bank_keys(ModelRc::new(VecModel::from(Vec::<Rah10BankKey>::new())));
}

/// Anonymous first-key request for the selected RAH-10 keyfile, guarded like bank add.
/// The fetched candidates are untrusted until the user confirms both fingerprints.
fn start_rah10_bank_key_fetch(
    weak: slint::Weak<MainWindow>,
    vault: Arc<Vault>,
    password: String,
    add_generation: &'static std::sync::atomic::AtomicU64,
) {
    let generation = add_generation.load(Ordering::SeqCst);
    if let Some(win) = weak.upgrade() {
        if policy::apply(VERSION).all {
            win.set_add_status("Gesperrt: Diese Version darf keine Bank hinzufügen.".into());
            return;
        }
        win.set_add_busy(true);
        win.set_add_status("Öffentliche Bankschlüssel werden abgerufen …".into());
    }
    let selected = rah10_ui::selected();
    let pick = selected.as_ref().map(|(pick, _)| *pick);
    let attempt = rah10_ui::begin_fetch();
    std::thread::spawn(move || {
        let (result, cause) = run_guarded_traced(ADD_BANK_TIMEOUT, move || {
            rah10_ui::fetch_bank_keys(vault, password, selected, attempt, || {
                // Before bank contact: the current policy, not only the one known at startup.
                if policy::refresh(VERSION).all {
                    return Err("Gesperrt: Diese Version darf keine Bank hinzufügen.".into());
                }
                Ok(())
            })
        });
        if cause.is_some() {
            rah10_ui::cancel_fetch(); // timed out: the worker may still be running
        }
        let result = match (result, cause) {
            (Err(_), Some(cause)) => Err(rah10_ui::fetch_guard_error_text(
                cause,
                ADD_BANK_TIMEOUT.as_secs(),
            )),
            (result, _) => result,
        };
        let _ = weak.upgrade_in_event_loop(move |win| {
            if add_generation.load(Ordering::SeqCst) != generation {
                return; // locked meanwhile: stale completion
            }
            win.set_add_busy(false);
            if rah10_ui::selected().map(|(pick, _)| pick) != pick {
                return; // another file meanwhile
            }
            match result {
                Ok(rows) => {
                    win.set_rah10_bank_keys(ModelRc::new(VecModel::from(
                        rows.into_iter()
                            .map(|r| Rah10BankKey {
                                title: r.title.into(),
                                fingerprint: r.fingerprint.into(),
                            })
                            .collect::<Vec<_>>(),
                    )));
                    win.set_rah10_keys_confirmed(false);
                    win.set_add_status("".into());
                }
                Err(e) => win.set_add_status(e.into()),
            }
        });
    });
}

fn tokio_runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())
}

thread_local! {
    /// Last fetch per account id, taken from its bank connection (#815): `Some(ms)` = last
    /// successful fetch (Unix ms), `None` = connected but never synced. Accounts without a
    /// connection (offline, import) get no entry. Filled by `render_header`; `apply_header`
    /// reads it without touching the vault.
    static FETCHED_MS: std::cell::RefCell<std::collections::HashMap<i64, Option<i64>>> =
        Default::default();
}

/// Remembers when each account's bank connection last fetched successfully. Accounts without a
/// connection (offline, import) get no entry; a connection that never synced maps to `None`.
fn remember_fetch_times(vault: &Vault, accounts: &[girocrab_core::Account]) {
    let synced: std::collections::HashMap<i64, Option<i64>> = vault
        .list_bank_connections()
        .map(|cs| {
            cs.into_iter()
                .map(|c| (c.id, c.last_sync_unix.map(|s| s * 1_000)))
                .collect()
        })
        .unwrap_or_default();
    let map = accounts
        .iter()
        .filter_map(|a| Some((a.id, *synced.get(&a.connection_id?)?)))
        .collect();
    FETCHED_MS.with(|f| *f.borrow_mut() = map);
}

/// Header text for one account. `entry`: `None` = no bank connection (no text),
/// `Some(None)` = connected but never fetched, `Some(Some(ms))` = last successful fetch.
/// Hidden in privacy mode (as in the reference app).
fn fetched_text(now_ms: i64, entry: Option<Option<i64>>, privacy: bool) -> String {
    if privacy {
        return String::new();
    }
    match entry {
        None => String::new(),
        Some(fetched) => daily::format_last_fetch(now_ms, fetched).map_or_else(
            || "Noch nie abgerufen".to_string(),
            |t| format!("Abgerufen {t}"),
        ),
    }
}

/// "Abgerufen vor 5 Minuten" / "Noch nie abgerufen" for the header of an account; empty for
/// accounts without a bank connection and in privacy mode.
fn fetched_label(account_id: i64, privacy: bool) -> String {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let entry = FETCHED_MS.with(|f| f.borrow().get(&account_id).copied());
    fetched_text(now_ms, entry, privacy)
}

#[cfg(test)]
mod fetched_label_tests {
    use super::fetched_text;

    const NOW: i64 = 1_700_000_000_000;

    #[test]
    fn locked_vault_hides_label() {
        let privacy = crate::daily::effective_privacy(false, false);
        assert_eq!(fetched_text(NOW, Some(None), privacy), "");
        assert_eq!(fetched_text(NOW, Some(Some(NOW - 60_000)), privacy), "");
    }

    #[test]
    fn never_synced_connection_says_so() {
        assert_eq!(fetched_text(NOW, Some(None), false), "Noch nie abgerufen");
        // A zero timestamp is not a real fetch either.
        assert_eq!(
            fetched_text(NOW, Some(Some(0)), false),
            "Noch nie abgerufen"
        );
    }

    #[test]
    fn account_without_connection_shows_nothing() {
        assert_eq!(fetched_text(NOW, None, false), "");
    }

    #[test]
    fn recent_fetch_gets_prefix() {
        assert_eq!(
            fetched_text(NOW, Some(Some(NOW - 5 * 60_000)), false),
            "Abgerufen vor 5 Minuten"
        );
    }

    #[test]
    fn privacy_hides_label() {
        for entry in [None, Some(None), Some(Some(NOW - 5 * 60_000))] {
            assert_eq!(fetched_text(NOW, entry, true), "");
        }
    }
}

/// Redraws the account list and header (balances follow privacy mode).
/// `selected`: account id, 0 = all accounts, `None` = the first account. Returns the selection.
fn render_header(
    win: &MainWindow,
    vault: &Vault,
    selected: Option<i64>,
) -> Result<Option<i64>, String> {
    let (rows, total) = account_rows(vault, win.get_privacy())?;
    let header: Vec<(i64, String, String, String)> = rows
        .iter()
        .map(|r| {
            (
                r.id as i64,
                r.name.to_string(),
                r.balance.to_string(),
                r.currency.to_string(),
            )
        })
        .collect();
    win.set_accounts(ModelRc::new(VecModel::from(rows)));
    win.set_total(total.clone().into());
    // "Verfügbar": liquid checking accounts only (EUR, counted in the total).
    if let Ok(accts) = vault.list_accounts() {
        let liquid: i64 = accts
            .iter()
            .filter(|a| {
                a.in_total
                    && a.currency == "EUR"
                    && matches!(a.kind, girocrab_core::AccountKind::Checking)
            })
            .map(|a| a.balance_cents)
            .sum();
        win.set_liquid_balance(daily::mask(&money(liquid, "EUR"), win.get_privacy()).into());
        remember_fetch_times(vault, &accts);
    }
    let sel = selected.or(Some(0));
    win.set_selected(sel.map_or(-1, |s| s as i32));
    let cur = if sel == Some(0) {
        ("Alle Konten".to_string(), total, "EUR".to_string())
    } else {
        header
            .iter()
            .find(|h| Some(h.0) == sel)
            .map(|h| (h.1.clone(), h.2.clone(), h.3.clone()))
            .unwrap_or_else(|| (String::new(), money(0, "EUR"), "EUR".into()))
    };
    win.set_selected_name(cur.0.into());
    win.set_selected_balance(cur.1.into());
    win.set_selected_currency(cur.2.into());
    // "Alle Konten" (0) has no entry, so it stays empty; privacy mode and a locked vault hide it.
    let privacy = daily::effective_privacy(win.get_privacy(), win.get_unlocked());
    win.set_selected_fetched(
        sel.map(|id| fetched_label(id, privacy))
            .unwrap_or_default()
            .into(),
    );
    Ok(sel)
}

/// Like `show` after an edit (e.g. a new offline account), but keeps private mode on: `show`
/// switches it off for the first paint after unlock. Restored and re-rendered in the same
/// event-loop callback, so no frame shows unmasked values.
fn refresh(win: &MainWindow, vault: &Arc<Vault>, selected: Option<i64>) {
    let private = win.get_privacy();
    show(win, vault, selected);
    if private {
        win.set_privacy(true);
        win.invoke_privacy_changed();
    }
}

/// Header plus the view of the selected target (bookings reload, or the depot / list view).
fn show(win: &MainWindow, vault: &Arc<Vault>, selected: Option<i64>) {
    // A worker that finished after the lock must not bring the vault back.
    if !is_current(vault) {
        return;
    }
    if with_state(|st| !std::ptr::eq(st.vault.as_ptr(), Arc::as_ptr(vault))) {
        category_edit::cancel(win);
        win.set_category_busy(false);
        // a direct switch (demo ↔ own vault) keeps the privacy toggle; only the first unlock (no
        // live vault before) starts with it off, so that paint shows real balances (CodeRabbit #1855)
        let switching = with_state(|st| st.vault.upgrade().is_some());
        with_state(|st| {
            st.vault = Arc::downgrade(vault);
            st.reveal_limit = 0;
            st.selected_booking = None;
            // nothing of the previous vault stands in for a failed read or stays actionable
            st.categories.clear();
            st.report = None;
            st.page = Default::default();
            st.budget = Default::default();
            st.marked.clear();
            st.rows.clear();
            st.shown.clear();
            st.balances = daily::Balances::default();
        });
        clear_dashboard(win);
        REFUND_SHOWN.with(|k| k.set(None));
        if !switching {
            win.set_privacy(false);
        }
        win.set_busy(false);
    }
    win.set_unlocked(true);
    // Bei jedem Anzeigen neu: Konten und Gegenparteien, die in der Sitzung dazukommen (Bank
    // angelegt, Abruf), werden ab dann im Protokoll und auf der Konsole maskiert. Nach dem
    // Sperren bleiben die Begriffe stehen: lieber zu viel maskiert als zu wenig.
    if let (Ok(accounts), Ok(counterparties)) = (
        vault.list_accounts(),
        vault.counterparty_names(bug_report_ui::MAX_COUNTERPARTY_TERMS),
    ) {
        let accounts = accounts.into_iter().map(|a| [a.name, a.owner, a.iban]);
        diag::set_known_terms(bug_report_ui::known_terms(accounts, counterparties));
    }
    refresh_dashboard(win, vault.clone());
    match render_header(win, vault, selected) {
        Ok(sel) => {
            refresh_transfer_sources(win, vault);
            // Offline accounts are marked (and masked in private mode) in the sidebar (#679).
            nav::set_offline_accounts(vault.list_offline_account_ids().unwrap_or_default());
            // Fill the sidebar and the account count now; the background refresh follows.
            views_ui::set_accounts_now(win, vault);
            let previous_target = with_state(|st| st.target);
            views_ui::sync_target(sel);
            if previous_target != with_state(|st| st.target) {
                refresh_dashboard(win, vault.clone());
            }
            if sel.is_some() {
                // First paint: load the scope's bookings synchronously (selects the first one);
                // the background reload in `apply_view` then refreshes them.
                // A pending reveal may need many more rows: that read stays in the background
                // reload (`apply_view`), never on the UI thread.
                let (target, amount) = with_state(|st| (st.target, st.amount));
                let revealing = with_state(|st| st.reveal_limit > 0);
                if !revealing
                    && let Ok(((rows, balances, page), missing)) =
                        load_reveal_rows(vault, target, ROW_LIMIT, None, amount)
                {
                    with_state(|st| {
                        st.page = page;
                        st.rows = rows;
                        st.rows_target = target;
                        st.balances = balances;
                        if missing {
                            st.reveal_limit = 0;
                            st.selected_booking = None;
                        }
                    });
                    // new rows: the refund card follows them, like after `commit_load`
                    REFUND_SHOWN.with(|k| k.set(None));
                    if missing {
                        refunds_ui::cancel_reveal();
                    }
                    apply_filter(win);
                }
                views_ui::apply_view(win, vault);
            } else {
                with_state(|st| {
                    st.report = None;
                    st.report_request += 1;
                    st.rows.clear();
                    st.shown.clear();
                    st.balances = daily::Balances::default();
                    st.selected_booking = None;
                });
                render_bookings(win);
            }
            views_ui::refresh_sidebar(win, vault);
            settings_import_ui::refresh_news(win, vault);
            win.set_unlocked(true);
            manage_ui::refocus_later(win);
        }
        Err(e) => win.set_message(e.into()),
    }
}

/// Accounts a transfer can start from: those that belong to a bank connection. A savings account
/// may only send to its reference account (`transfer_flow::recipient_rule`, #582).
fn refresh_transfer_sources(win: &MainWindow, vault: &Vault) {
    let accounts = vault.list_accounts().unwrap_or_default();
    let (sources, rules): (
        Vec<(i64, String, String)>,
        Vec<transfer_flow::RecipientRule>,
    ) = accounts
        .iter()
        .filter(|a| a.connection_id.is_some())
        .map(|a| {
            (
                (a.id, a.name.clone(), a.bank_name.clone()),
                transfer_flow::recipient_rule(a, &accounts),
            )
        })
        .unzip();
    let labels: Vec<SharedString> = sources
        .iter()
        .map(|s| SharedString::from(s.1.as_str()))
        .collect();
    win.set_transfer_accounts(ModelRc::new(VecModel::from(labels)));
    // The rule shown so far: old index under the old rules.
    let before = transfer_rule_at(win.get_tr_account_index());
    with_state(|st| {
        st.transfer_sources = sources;
        st.transfer_rules = rules;
    });
    // A shorter list must not leave the index pointing past the sender the ComboBox shows.
    let index = normalize_transfer_index(win);
    if transfer_rule_at(index) != before {
        // A shown GiroCode may carry a recipient the new rule no longer allows.
        win.set_girocode_open(false);
    }
    apply_transfer_rule(win, index);
}

/// Clamps the saved sender index to the current sender list (the range the ComboBox uses) and
/// stores it back, so the applied recipient rule always belongs to the sender shown.
fn normalize_transfer_index(win: &MainWindow) -> i32 {
    let last = (with_state(|st| st.transfer_sources.len()) as i32 - 1).max(0);
    let index = win.get_tr_account_index().clamp(0, last);
    win.set_tr_account_index(index);
    index
}

/// Recipient rule of the sender at `index` of the transfer dialog (free when out of range).
fn transfer_rule_at(index: i32) -> transfer_flow::RecipientRule {
    with_state(|st| {
        usize::try_from(index)
            .ok()
            .and_then(|i| st.transfer_rules.get(i).cloned())
            .unwrap_or_default()
    })
}

/// Locks or frees the recipient fields for the chosen sender. Shown values are masked in privacy
/// mode; the real values stay in `State` and are enforced again on submit.
fn apply_transfer_rule(win: &MainWindow, index: i32) {
    use transfer_flow::RecipientRule;
    wire_transfer_bank(win);
    let rule = transfer_rule_at(index);
    let privacy = privacy_on(win);
    let (locked, name, iban, hint) = match &rule {
        RecipientRule::Free => (false, String::new(), String::new(), ""),
        RecipientRule::Fixed(r) => (
            true,
            daily::mask(&r.name, privacy),
            daily::mask(&r.iban, privacy),
            transfer_flow::SAVINGS_HINT,
        ),
        RecipientRule::Unavailable => (
            true,
            String::new(),
            String::new(),
            transfer_flow::SAVINGS_NO_REFERENCE,
        ),
    };
    let bank = match &rule {
        RecipientRule::Fixed(r) => daily::iban_bank_line(&r.iban, privacy),
        // The IBAN field keeps its text across prefill, privacy toggle and sender switch, so
        // the line is derived from it again instead of being cleared.
        RecipientRule::Free => daily::iban_bank_line(win.get_transfer_pre_iban().as_str(), privacy),
        RecipientRule::Unavailable => String::new(),
    };
    win.set_tr_recipient_locked(locked);
    win.set_tr_recipient_blocked(rule == RecipientRule::Unavailable);
    win.set_tr_locked_name(name.into());
    win.set_tr_locked_iban(iban.into());
    win.set_tr_bank(bank.into());
    win.set_tr_recipient_hint(hint.into());
}

/// Bank line under the recipient IBAN of the transfer dialog (#1563). Re-registering replaces the
/// handler, so calling this on every open is harmless. The line is derived from the current IBAN text only
/// and masked in privacy mode; no state is kept.
fn wire_transfer_bank(win: &MainWindow) {
    let weak = win.as_weak();
    win.on_limit_lines(|text, max| daily::limit_lines(text.as_str(), max.max(0) as usize).into());
    win.on_transfer_iban_edited(move |iban| {
        if let Some(win) = weak.upgrade() {
            let line = daily::iban_bank_line(iban.as_str(), privacy_on(&win));
            win.set_tr_bank(line.into());
        }
    });
}

/// Result line of an import run.
fn import_file(
    vault: &Arc<Vault>,
    path: &std::path::Path,
    target_account: Option<i64>,
    password: Option<Zeroizing<String>>,
) -> Result<String, String> {
    let e = |e: girocrab_core::CoreError| e.to_string();
    let kind = daily::import_kind(path)
        .ok_or("Dieser Dateityp wird nicht unterstützt (.moneymoney, .csv, .xml, .sta, .mt940).")?;
    match kind {
        daily::ImportKind::Statement => {
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let r = vault
                .import_moneymoney_data(bytes, name, target_account, true, true)
                .map_err(e)?;
            Ok(format!(
                "Import: {} neu, {} bereits vorhanden, {} ergänzt.",
                r.imported, r.duplicates, r.enriched
            ))
        }
        daily::ImportKind::MoneyMoneyDb => {
            let pw = password.ok_or("Import abgebrochen.")?;
            let location = path.display().to_string();
            let preview = vault
                .preview_moneymoney_database(location.clone(), pw.to_string(), None)
                .map_err(e)?;
            let (accounts, left_out) = settings_import::db_account_choices(&preview.accounts);
            let options = girocrab_core::importers::moneymoney_db::MoneyMoneyDbImportOptions {
                accounts,
                import_categories: true,
                import_notes: true,
                create_connections: false,
                import_groups: false,
                import_statements: false,
                statements_dir: None,
                bank_choices: vec![],
                import_transfer_templates: true,
                extra_statement_files: vec![],
                category_edits: vec![],
            };
            let r = vault
                .import_moneymoney_database(location, pw.to_string(), options)
                .map_err(e)?;
            Ok(format!(
                "Datenimport: {} neue Umsätze, {} Duplikate, {} Konten neu, {} zusammengeführt.{}",
                r.bookings_new,
                r.bookings_duplicates,
                r.accounts_created,
                r.accounts_merged,
                settings_import::db_left_out_text(left_out)
            ))
        }
    }
}

/// Native file dialog (Windows). Elsewhere (development builds) there is none.
#[cfg(windows)]
fn pick_import_file() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Umsätze importieren")
        .add_filter(
            "Datenbank, CSV, CAMT",
            &["moneymoney", "csv", "xml", "sta", "mt940", "txt"],
        )
        .pick_file()
}

#[cfg(not(windows))]
fn pick_import_file() -> Option<PathBuf> {
    std::env::var_os("GIROCRAB_IMPORT_FILE").map(PathBuf::from)
}

/// The user may toggle privacy while the native file chooser is open.
/// Only dispatch the actual import after checking again on the UI thread.
fn checked_import_path(win: &MainWindow, path: Option<PathBuf>) -> Option<PathBuf> {
    let message = match path {
        Some(path) if !privacy_on(win) => return Some(path),
        Some(_) => win
            .global::<SettingsImportState>()
            .get_import_lock_message(),
        None => "Import abgebrochen.".into(),
    };
    win.set_busy(false);
    win.set_sync_status(message);
    None
}

/// Only the UI thread owns an import prompt. Retire it on reply, privacy
/// activation or session change, never from a worker in another session.
fn take_import_prompt(win: &MainWindow) -> Option<(Arc<Vault>, PathBuf)> {
    let pending = with_state(|st| st.pending_db_import.take())?;
    win.set_import_password_open(false);
    win.set_import_password_text(SharedString::new());
    Some(pending)
}

fn on_import_privacy_enabled(win: &MainWindow) {
    settings_import_ui::clear_import_names(win);
    // A worker already running has no prompt and keeps its status and busy flag.
    if take_import_prompt(win).is_some() {
        win.invoke_refocus();
        win.set_busy(false);
        win.set_sync_status(
            win.global::<SettingsImportState>()
                .get_import_lock_message(),
        );
    }
}

// File passwords have their own callback and never enter the PIN/TAN channel.
fn wire_import_password(win: &MainWindow) {
    let weak = win.as_weak();
    win.on_import_password_reply(move |password| {
        let Some(win) = weak.upgrade() else { return };
        let Some((vault, path)) = take_import_prompt(&win) else {
            return;
        };
        if !is_current(&vault) {
            return;
        }
        if password.is_empty() {
            win.set_busy(false);
            win.set_sync_status("Import abgebrochen.".into());
            return;
        }
        if let Some(path) = checked_import_path(&win, Some(path)) {
            start_file_import(
                &win,
                vault,
                path,
                None,
                Some(Zeroizing::new(password.to_string())),
            );
        }
    });
}

fn import_picked_file(
    win: &MainWindow,
    vault: Arc<Vault>,
    path: Option<PathBuf>,
    target: Option<i64>,
) {
    if !is_current(&vault) {
        return;
    }
    let Some(path) = checked_import_path(win, path) else {
        return;
    };
    if daily::import_kind(&path) == Some(daily::ImportKind::MoneyMoneyDb) {
        // Show synchronously with the session check, before starting the worker.
        with_state(|st| st.pending_db_import = Some((vault, path)));
        win.set_import_password_open(true);
        return;
    }
    start_file_import(win, vault, path, target, None);
}

fn start_file_import(
    win: &MainWindow,
    vault: Arc<Vault>,
    path: PathBuf,
    target: Option<i64>,
    password: Option<Zeroizing<String>>,
) {
    let weak = win.as_weak();
    std::thread::spawn(move || {
        let result = import_file(&vault, &path, target, password);
        let _ = weak.upgrade_in_event_loop(move |win| {
            if !is_current(&vault) {
                return;
            }
            win.set_busy(false);
            if result.is_ok() {
                views_ui::invalidate_planned_count();
                let sel = Some(win.get_selected() as i64).filter(|s| *s >= 0);
                show(&win, &vault, sel);
            }
            win.set_sync_status(result.unwrap_or_else(|e| e).into());
        });
    });
}

/// Reads the picked export. The core logs only what it is handed, so a file that cannot be
/// read is noted in the Abrufprotokoll here.
fn read_export_logged(
    vault: &Vault,
    id: i64,
    path: &std::path::Path,
    stop: &stop::Stop,
) -> Result<Vec<u8>, String> {
    sync_flow::read_export(path).inspect_err(|e| {
        if stop.locked() {
            return;
        }
        let _ = vault.log_sync(
            Some(id),
            SyncLogSource::Manual,
            SyncLogOutcome::Error,
            e.clone(),
            0,
        );
    })
}

/// File-import connection (Finpension, #975), called from the sync worker: the user picks the
/// export, the core imports it into connection `id` and logs it. `Ok(None)` = dialog cancelled (skipped).
fn import_export_file(
    vault: &Arc<Vault>,
    id: i64,
    bank: &str,
    stop: &stop::Stop,
) -> Result<Option<girocrab_core::connectors::SyncSummary>, String> {
    let Some(path) = pick_export_file(bank) else {
        return Ok(None);
    };
    // locked while the file dialog was open
    if stop.locked() {
        return Ok(None);
    }
    let bytes = match read_export_logged(vault, id, &path, stop) {
        Ok(bytes) => bytes,
        Err(_) if stop.locked() => return Ok(None),
        Err(e) => return Err(e),
    };
    // locked while the file was read: store nothing
    if stop.locked() {
        return Ok(None);
    }
    vault
        .clone()
        .import_finpension_export(id, bytes)
        .map(Some)
        .map_err(|e| sync_flow::import_error_text(&e.to_string()))
}

/// Native file dialog for a bank export (Windows). Elsewhere (development builds) there is none.
#[cfg(windows)]
fn pick_export_file(bank: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(format!("Datei importieren – {bank}"))
        .add_filter("Export (CSV, JSON)", &["csv", "json"])
        .pick_file()
}

#[cfg(not(windows))]
fn pick_export_file(_bank: &str) -> Option<PathBuf> {
    std::env::var_os("GIROCRAB_IMPORT_FILE").map(PathBuf::from)
}

/// Save dialog for the GiroCode PNG (Windows). Elsewhere `GIROCRAB_EXPORT_DIR` (development builds).
#[cfg(windows)]
fn save_png_file(name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("GiroCode als PNG speichern")
        .set_file_name(name)
        .add_filter("PNG-Bild", &["png"])
        .save_file()
}

#[cfg(not(windows))]
fn save_png_file(name: &str) -> Option<PathBuf> {
    std::env::var_os("GIROCRAB_EXPORT_DIR").map(|d| PathBuf::from(d).join(name))
}

/// Opens the clipboard for the UI thread's active window: `EmptyClipboard` on a clipboard
/// opened without an owner sets the owner to NULL, and `SetClipboardData` may then fail.
#[cfg(windows)]
fn open_clipboard() -> Result<clipboard_win::Clipboard, String> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetActiveWindow() -> *mut std::ffi::c_void;
    }
    // SAFETY: takes no arguments and only returns the calling thread's active window handle
    // (NULL if there is none); the handle is passed on, never dereferenced.
    let owner = unsafe { GetActiveWindow() };
    // A NULL owner behaves exactly like `Clipboard::new_attempts(10)`.
    clipboard_win::Clipboard::new_attempts_for(owner, 10)
        .map_err(|_| "Die Zwischenablage ist gerade belegt; bitte erneut versuchen.".to_string())
}

/// Puts the image on the clipboard as registered "PNG" and as `CF_DIB`.
/// Opening (busy) and writing fail with different status texts.
#[cfg(windows)]
fn copy_image_to_clipboard(png: &[u8], dib: &[u8]) -> Result<(), String> {
    use clipboard_win::{raw, register_format};
    const CF_DIB: u32 = 8;
    let _open = open_clipboard()?;
    let write = |_| "Das Bild konnte nicht in die Zwischenablage geschrieben werden.".to_string();
    raw::empty().map_err(write)?;
    raw::set_without_clear(CF_DIB, dib).map_err(write)?;
    if let Some(format) = register_format("PNG") {
        raw::set_without_clear(format.get(), png).map_err(write)?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn copy_image_to_clipboard(_png: &[u8], _dib: &[u8]) -> Result<(), String> {
    Err("Bilder in die Zwischenablage kopieren geht nur unter Windows.".into())
}

/// Puts plain text (the sanitized bug report, #384) on the clipboard.
#[cfg(windows)]
fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    let _open = open_clipboard()?;
    clipboard_win::raw::set_string(text)
        .map_err(|_| "Der Text konnte nicht in die Zwischenablage geschrieben werden.".to_string())
}

#[cfg(not(windows))]
fn copy_text_to_clipboard(_text: &str) -> Result<(), String> {
    Err("Text in die Zwischenablage kopieren geht nur unter Windows.".into())
}

mod tan_comparison_ui;

/// `TransferSession` driven synchronously.
struct CoreTransfer {
    session: Arc<girocrab_core::TransferSession>,
    rt: tokio::runtime::Runtime,
}

impl transfer_flow::TransferStepper for CoreTransfer {
    fn start(&self) -> Result<TransferStep, String> {
        self.rt
            .block_on(self.session.start())
            .map_err(|e| e.to_string())
    }
    fn submit_code(&self, code: String) -> Result<TransferStep, String> {
        self.rt
            .block_on(self.session.submit_code(code))
            .map_err(|e| e.to_string())
    }
    fn poll(&self) -> Result<TransferStep, String> {
        self.rt
            .block_on(self.session.poll())
            .map_err(|e| e.to_string())
    }
    fn confirm_payee(&self) -> Result<TransferStep, String> {
        self.rt
            .block_on(self.session.confirm_payee())
            .map_err(|e| e.to_string())
    }
    fn cancel(&self) -> CancelOutcome {
        self.rt.block_on(self.session.cancel())
    }
    fn awaits_order_approval(&self) -> bool {
        self.session.awaits_order_approval()
    }
}

impl transfer_flow::TransferUi for DialogBridge {
    fn confirm_payee(&self, check: &PayeeCheck) -> bool {
        self.prompt(|| {
            self.show(
                "confirm",
                "Empfänger prüfen".into(),
                transfer_flow::payee_text(check),
                None,
            )
        })
        .is_some()
    }
}

fn run_transfer(
    vault: Arc<Vault>,
    demo: bool,
    request: girocrab_core::SepaTransferRequest,
    comparison: Option<tan_comparison_ui::TanComparison>,
    bank: &str,
    ui: &DialogBridge,
    locked: &order_guard::Locked,
) -> Result<String, String> {
    let ui = &ui.for_order(locked);
    // a click left over from before must not answer this order
    ui.drain();
    let guarded = order_guard::LockAware { ui, locked };
    let block = if demo {
        policy::apply(VERSION)
    } else {
        policy::refresh(VERSION)
    };
    if block.all {
        return Err(
            "Überweisung gesperrt: Diese Version ist durch die Sicherheitssperre gesperrt.".into(),
        );
    }
    let mut secret = if demo {
        Zeroizing::new(String::new())
    } else {
        use sync_flow::Ui;
        match guarded.ask_secret(bank) {
            Some(s) if !s.trim().is_empty() => s,
            Some(_) => return Err("Bitte die PIN eingeben.".into()),
            None => return Err(transfer_flow::CANCELLED_TRANSFER.into()),
        }
    };
    // locked while the policy was checked: nothing goes to the bank
    if locked.is_set() {
        return Err(transfer_flow::CANCELLED_TRANSFER.into());
    }
    let session = vault
        .begin_transfer(request, std::mem::take(&mut *secret), demo)
        .map_err(|e| e.to_string())?;
    // #949: disarmed by the guard on every way out of this function
    let gate = session.clone();
    let _armed = tan_comparison_ui::arm(comparison, move || gate.awaits_order_approval());
    transfer_flow::drive_transfer(
        &CoreTransfer {
            session,
            rt: tokio_runtime()?,
        },
        &guarded,
    )
}

/// Pre-filled transfer fields from a `girocrab://transfer?…` URL (#431).
#[derive(Debug, Default, PartialEq, Eq, Clone)]
struct TransferPrefill {
    recipient: String,
    iban: String,
    amount: String,
    purpose: String,
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' => {
                let hex = s
                    .get(i + 1..i + 3)
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                match hex {
                    Some(b) => {
                        out.push(b);
                        i += 2;
                    }
                    None => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parses `girocrab://transfer?recipient=…&iban=…&amount=…&purpose=…`.
/// Returns `None` for other schemes/hosts. Only pre-fills; never submits.
fn parse_transfer_url(url: &str) -> Option<TransferPrefill> {
    let rest = url.trim().strip_prefix("girocrab://")?;
    let (host, query) = rest.split_once('?').unwrap_or((rest, ""));
    if !host.trim_end_matches('/').eq_ignore_ascii_case("transfer") {
        return None;
    }
    let query = query.split('#').next().unwrap_or("");
    let mut p = TransferPrefill::default();
    for pair in query.split('&').filter(|s| !s.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let v = percent_decode(v);
        match percent_decode(k).to_ascii_lowercase().as_str() {
            "recipient" | "name" => p.recipient = v,
            "iban" => p.iban = v.split_whitespace().collect(),
            "amount" => p.amount = v,
            "purpose" | "reference" => p.purpose = v,
            _ => {}
        }
    }
    Some(p)
}

/// `--transfer-url <url>`, `--transfer-url=<url>` or a bare `girocrab://transfer…` argument
/// (how Windows hands over a registered URL scheme).
fn transfer_prefill_from_args(args: impl IntoIterator<Item = String>) -> Option<TransferPrefill> {
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let url = if a == "--transfer-url" {
            it.next()?
        } else if let Some(u) = a.strip_prefix("--transfer-url=") {
            u.to_string()
        } else if a.starts_with("girocrab://") {
            a
        } else {
            continue;
        };
        return parse_transfer_url(&url);
    }
    None
}

/// Current text of the transfer dialog's fields.
fn transfer_fields(win: &MainWindow) -> girocode::Fields {
    girocode::Fields {
        name: win.get_transfer_pre_name().to_string(),
        iban: win.get_transfer_pre_iban().to_string(),
        amount: win.get_transfer_pre_amount().to_string(),
        purpose: win.get_transfer_pre_purpose().to_string(),
    }
}

/// Fields for a GiroCode export: the sender's recipient rule applied with the real (unmasked)
/// values from `State`, like on submit. Refused for a savings account without reference account.
fn girocode_fields(win: &MainWindow) -> Result<girocode::Fields, String> {
    let mut f = transfer_fields(win);
    transfer_flow::apply_recipient_fields(
        &mut f.name,
        &mut f.iban,
        &transfer_rule_at(win.get_tr_account_index()),
    )?;
    Ok(f)
}

fn set_transfer_fields(win: &MainWindow, f: &girocode::Fields) {
    win.set_transfer_pre_name(f.name.clone().into());
    win.set_transfer_pre_iban(f.iban.clone().into());
    win.set_transfer_pre_amount(f.amount.clone().into());
    win.set_transfer_pre_purpose(f.purpose.clone().into());
}

fn apply_transfer_prefill(win: &MainWindow, p: &TransferPrefill) {
    win.set_transfer_pre_name(p.recipient.clone().into());
    win.set_transfer_pre_iban(p.iban.clone().into());
    win.set_transfer_pre_amount(p.amount.clone().into());
    win.set_transfer_pre_purpose(p.purpose.clone().into());
    win.set_transfer_status(SharedString::new());
    win.set_girocode_open(false);
    let index = normalize_transfer_index(win);
    apply_transfer_rule(win, index);
    win.set_transfer_open(true);
}

/// Value of `--screenshot <path.png>` / `--screenshot=<path.png>`.
fn screenshot_path_from_args(args: impl IntoIterator<Item = String>) -> Option<String> {
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if a == "--screenshot" {
            return it.next();
        }
        if let Some(v) = a.strip_prefix("--screenshot=") {
            return Some(v.to_string());
        }
    }
    None
}

/// Captures only this process's own window (`screencapture -l <window id>`), found by PID AND the
/// exact title, so no other app, Finder or desktop background can end up in the picture. The
/// software backend renders into an isolated window texture, which `screencapture -l` reads reliably.
fn capture_own_window(path: &str, title: &str) -> bool {
    let script = "import sys,Quartz\n\
pid,title=int(sys.argv[1]),sys.argv[2]\n\
for w in Quartz.CGWindowListCopyWindowInfo(Quartz.kCGWindowListOptionOnScreenOnly,Quartz.kCGNullWindowID):\n\
    if w.get('kCGWindowOwnerPID')==pid and w.get('kCGWindowName')==title:\n\
        print(w['kCGWindowNumber']);break\n";
    let Ok(out) = std::process::Command::new("python3")
        .args(["-I", "-c", script])
        .arg(std::process::id().to_string())
        .arg(title)
        .output()
    else {
        return false;
    };
    let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if id.is_empty() {
        eprintln!("screenshot: no window with this PID and title \"{title}\"");
        return false;
    }
    std::process::Command::new("screencapture")
        .args(["-x", "-o", "-l", &id, path])
        .status()
        .is_ok_and(|s| s.success())
}

mod cashflow_view;
mod category_edit;

fn main() -> Result<(), slint::PlatformError> {
    if let Ok(code) = std::env::var("GIROCRAB_LANGUAGE") {
        girocrab_core::i18n::set_language(code);
    }
    // Protokoll neben dem Tresor: ein Fensterstart zeigt kein stderr, und ein hängender Dialog
    // hinterlässt sonst keine Spur (siehe `diag`).
    diag::init(vault_path().with_file_name("girocrab.log")).install_panic_hook();
    diag::info(
        "app",
        &format!("start v{VERSION} tresor={}", vault_path_for_log()),
    );
    views_ui::purge_stale_documents();
    // Banking policy: kept next to the vault, checked in the background at start (the
    // demo vault contacts no bank and no server).
    policy::init(&vault_path());
    if !vault_key::bypassed() {
        std::thread::spawn(|| {
            policy::refresh(VERSION);
        });
    }
    let screenshot = screenshot_path_from_args(std::env::args().skip(1));
    if screenshot.is_some() && std::env::var_os("SLINT_BACKEND").is_none() {
        // Software rendering: the isolated window texture is capturable (Metal is not).
        // SAFETY: before the window exists, no other thread has been started yet.
        unsafe { std::env::set_var("SLINT_BACKEND", "winit-software") };
    }
    let win = MainWindow::new()?;
    win.set_rf_english(refunds_ui::english());
    let demo_title = std::env::var_os("GIROCRAB_DEMO_SEED").is_some() || screenshot.is_some();
    if demo_title {
        win.set_window_title("GiroCrab Windows Demo".into());
    }
    // Menü „Ansicht“: geräte-lokale Schalter. Demo startet mit Standardwerten und lädt die
    // gespeicherten Schalter beim Wechsel in den eigenen Tresor; Screenshot fasst nichts an.
    view_prefs::install(
        &win,
        screenshot
            .is_none()
            .then(|| view_prefs::prefs_path(&vault_path())),
        demo_title,
    );
    if let Some(path) = screenshot {
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_secs(4),
            move || {
                let ok = capture_own_window(&path, "GiroCrab Windows Demo");
                let _ = slint::quit_event_loop();
                if !ok {
                    std::process::exit(1);
                }
            },
        );
        std::mem::forget(timer);
    }
    // Splash: dark at night (19:00-07:00 local); otherwise it follows the system theme.
    // No timezone database here, so local time is approximated as UTC+1 (CET).
    {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let hour = ((secs / 3600) + 1) % 24;
        if !(7..19).contains(&hour) {
            win.set_splash_dark(true);
        }
    }
    // Opened only after the vault is unlocked; the user still has to press "Senden".
    let pending_transfer: Arc<Mutex<Option<TransferPrefill>>> = Arc::new(Mutex::new(
        transfer_prefill_from_args(std::env::args().skip(1)),
    ));
    let demo_mode = vault_key::demo_seed_requested();
    let vault: Arc<Mutex<Option<Arc<Vault>>>> = Arc::new(Mutex::new(None));
    let demo_active = Arc::new(Mutex::new(demo_mode));
    let (reply_tx, reply_rx): (Sender<Option<String>>, _) = std::sync::mpsc::channel();
    let bridge = Arc::new(DialogBridge {
        win: win.as_weak(),
        replies: Arc::new(Mutex::new(reply_rx)),
        on_screen: Arc::default(),
        stop: None,
        order: None,
        sync_prompt: Arc::default(),
    });
    // Stop signals of the running manual syncs, for "Abbrechen" and the lock (#3992).
    let running_sync: Arc<Mutex<stop::Runs>> = Arc::default();
    // The payment order that is running, if any (#4048).
    let orders: Arc<Mutex<order_guard::Orders>> = Arc::default();
    {
        let tx = reply_tx.clone();
        win.on_tan_submit(move |text| {
            let _ = tx.send(Some(text.to_string()));
        });
        let (weak, running_sync, tx) = (win.as_weak(), running_sync.clone(), reply_tx.clone());
        let sync_prompt = bridge.sync_prompt.clone();
        win.on_tan_cancel(move || {
            // a running bank step ends at once
            if cancel_prompt(&sync_prompt, &running_sync, &tx)
                && let Some(win) = weak.upgrade()
            {
                close_tan_dialog(&win);
            }
        });
    }
    win.set_first_run(std::fs::metadata(vault_path()).map_or(true, |m| m.len() == 0));

    let open = {
        let (weak, vault, demo_active) = (win.as_weak(), vault.clone(), demo_active.clone());
        let pending_transfer = pending_transfer.clone();
        move |demo: bool| {
            let Some(win) = weak.upgrade() else { return };
            // End access before opening (and possibly seeding) a different vault.
            analysis_server::stop();
            analysis_ui::clear_clipboard();
            analysis_ui::clear(&win);
            policy::apply(VERSION);
            match open_vault(demo) {
                Ok(v) => {
                    *demo_active.lock().unwrap() = demo;
                    win.set_demo_active(demo);
                    // Ansichts-Schalter erst nach erfolgreichem Öffnen umstellen: Schlägt der
                    // Wechsel fehl, bleiben Modus, angezeigte Werte und Speichern wie vorher.
                    view_prefs::set_demo(&win, demo);
                    win.set_has_own_vault(
                        std::fs::metadata(vault_path()).is_ok_and(|m| m.len() > 0),
                    );
                    views_ui::invalidate_planned_count();
                    replace_session(&win, Some(&v));
                    refunds_ui::reset(&win);
                    show(&win, &v, None);
                    *vault.lock().unwrap() = Some(v.clone());
                    if demo {
                        refunds_ui::demo(&win, v);
                    }
                    win.set_message(SharedString::new());
                    if let Some(p) = pending_transfer.lock().unwrap().take() {
                        apply_transfer_prefill(&win, &p);
                    }
                }
                Err(e) => {
                    // The next unlock must still target the vault we kept.
                    vault_key::set_demo(*demo_active.lock().unwrap());
                    win.set_message(e.into());
                }
            }
            // A failed switch leaves the old session active. Recheck its grants
            // just as on a successful unlock, never those of the attempted target.
            if win.get_unlocked()
                && !win.get_demo_active()
                && let Some(v) = vault.lock().unwrap().clone().filter(is_current)
            {
                analysis_server::resume(&win, v);
            }
        }
    };
    {
        let open = open.clone();
        win.on_unlock(move || open(vault_key::demo_seed_requested()));
    }
    {
        // "Demo-Modus" button: same as GIROCRAB_DEMO_SEED=1, but without touching the key store.
        let open = open.clone();
        win.on_demo(move || {
            vault_key::set_demo(true);
            open(true)
        });
    }
    {
        // DemoBanner button: demo data <-> own vault.
        let (open, demo_active) = (open.clone(), demo_active.clone());
        win.on_demo_switch(move || {
            let to_demo = !*demo_active.lock().unwrap();
            vault_key::set_demo(to_demo);
            open(to_demo)
        });
    }
    {
        let (weak, vault) = (win.as_weak(), vault.clone());
        win.on_select_account(move |id| {
            let (Some(win), Some(v)) = (weak.upgrade(), vault.lock().unwrap().clone()) else {
                return;
            };
            views_ui::select_target(
                &win,
                &v,
                if id > 0 {
                    Target::Account(id as i64)
                } else {
                    Target::AllAccounts
                },
            );
        });
    }
    {
        // Search text, "ohne Kategorie" toggle and status filter: in memory, no vault access.
        let weak = win.as_weak();
        win.on_search_changed(move || {
            if let Some(win) = weak.upgrade() {
                refunds_ui::cancel_reveal();
                with_state(|st| st.reveal_limit = 0);
                apply_filter(&win);
            }
        });
    }
    {
        // Amount filter (#357): filtered by the core, so a change reloads on the worker thread.
        let (weak, vault) = (win.as_weak(), vault.clone());
        win.on_amount_filter_apply(move |from, to, direction| {
            let (Some(win), Some(v)) = (weak.upgrade(), vault.lock().unwrap().clone()) else {
                return;
            };
            if privacy_on(&win) {
                return;
            }
            match amount_filter::AmountFilter::parse(&from, &to, direction) {
                Ok(amount) => {
                    win.set_amount_filter_error("".into());
                    win.set_amount_filter_open(false);
                    reload_with(&win, v, amount);
                }
                Err(e) => win.set_amount_filter_error(e.into()),
            }
        });
    }
    {
        let (weak, vault) = (win.as_weak(), vault.clone());
        win.on_amount_filter_reset(move || {
            let (Some(win), Some(v)) = (weak.upgrade(), vault.lock().unwrap().clone()) else {
                return;
            };
            win.set_amount_from("".into());
            win.set_amount_to("".into());
            win.set_amount_direction(0);
            win.set_amount_filter_error("".into());
            reload_with(&win, v, Default::default());
        });
    }
    let hits: Arc<Mutex<Vec<Option<BankSearchResult>>>> = Arc::new(Mutex::new(vec![]));
    {
        let (weak, hits) = (win.as_weak(), hits.clone());
        win.on_bank_search(move |q| {
            let Some(win) = weak.upgrade() else { return };
            let (rows, raw) = search_rows(&q);
            *hits.lock().unwrap() = raw;
            win.set_bank_hits(ModelRc::new(VecModel::from(rows)));
            win.set_bank_choice(-1);
        });
    }
    {
        let (weak, vault) = (win.as_weak(), vault.clone());
        win.on_add_period_reset(move || {
            let Some(win) = weak.upgrade() else { return };
            let index = vault
                .lock()
                .unwrap()
                .as_ref()
                .map_or(history_ui::MAX_INDEX, |v| history_ui::preselect(v));
            win.set_add_period(index);
        });
    }
    // Raised on lock: an add_bank worker started before it must not touch the dialog or show the old vault.
    static ADD_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    {
        let (weak, vault, hits) = (win.as_weak(), vault.clone(), hits.clone());
        win.on_bank_add(move |choice, login, period| {
            let (Some(win), Some(v)) = (weak.upgrade(), vault.lock().unwrap().clone()) else {
                return;
            };
            let Some(hit) = hits.lock().unwrap().get(choice as usize).cloned() else {
                win.set_add_status("Bitte zuerst eine Bank auswählen.".into());
                return;
            };
            if hit.is_some() && policy::apply(VERSION).all {
                win.set_add_status("Gesperrt: Diese Version darf keine Bank hinzufügen.".into());
                return;
            }
            // Ohne Banknamen und BLZ: das Protokoll soll einen Ablauf zeigen, nicht Kontodaten
            // tragen — dieselbe Regel wie `bug_report::sanitized_log` für „Problem melden“.
            // Die Laufnummer (`bank-add#N`) verbindet alle Zeilen dieses Versuchs (#2070).
            let attempt = log_trace::Attempt::start("bank-add");
            let who = hit.as_ref().map_or_else(
                || "demo".to_string(),
                |r| {
                    format!(
                        "mode={:?} connector={:?} blz_len={}",
                        r.mode,
                        r.connector,
                        r.blz.len()
                    )
                },
            );
            attempt.info(&format!("step=choose choice={choice} {who}"));
            win.set_add_busy(true);
            win.set_add_status("Bank wird eingerichtet …".into());
            let weak = win.as_weak();
            let login = login.to_string();
            // captured at the click, not after the add (#1767)
            let range = history_ui::range_of(period);
            let generation = ADD_GENERATION.load(Ordering::SeqCst);
            let worker_vault = v.clone();
            std::thread::spawn(move || {
                let worker_attempt = attempt.clone();
                let (result, cause) = run_guarded_traced(ADD_BANK_TIMEOUT, move || {
                    // Innerhalb der Frist: ein hängendes Schreiben auf der Platte darf den
                    // Zeitauslöser nicht aussperren.
                    worker_attempt.info("step=vault-write");
                    add_bank(&worker_vault, hit.as_ref(), &login, range)
                });
                let done = log_trace::done_line(&result, cause);
                let ok = result.is_ok();
                let ui_attempt = attempt.clone();
                let queued = weak.upgrade_in_event_loop(move |win| {
                    if ADD_GENERATION.load(Ordering::SeqCst) != generation {
                        return; // locked meanwhile: stale completion
                    }
                    // Stufe info: genau diese Wegmarken braucht ein Bericht über einen Dialog,
                    // der stehen bleibt, und ohne GIROCRAB_LOG=debug fehlten sie.
                    ui_attempt.info("step=ui-closure");
                    win.set_add_busy(false);
                    match result {
                        Ok(msg) => {
                            let sel = Some(win.get_selected() as i64).filter(|s| *s >= 0);
                            views_ui::invalidate_planned_count();
                            ui_attempt.info("step=show-start");
                            show(&win, &v, sel);
                            win.set_sync_status(msg.into());
                            win.set_add_open(false);
                            ui_attempt.info("step=show-done");
                        }
                        Err(e) => win.set_add_status(e.into()),
                    }
                });
                // Erst nach dem Einreihen protokollieren: ein hängendes Schreiben auf der Platte
                // darf den Abschluss in der Oberfläche nicht aufhalten.
                match queued {
                    Ok(()) if ok => attempt.info(&format!("{done} queued")),
                    Ok(()) => attempt.warn(&format!("{done} queued")),
                    // Die Ereignisschleife läuft nicht mehr (Programm endet): es gibt kein Fenster,
                    // das die Meldung noch zeigen könnte, also wenigstens eine Warnung im Protokoll.
                    Err(err) => attempt.warn(&format!("{done} not queued: {err:?}")),
                }
            });
        });
    }
    {
        let (weak, handle) = (win.as_weak(), vault.clone());
        win.on_print_request(move || {
            let Some(win) = weak.upgrade() else { return };
            let vault = handle.lock().unwrap().clone();
            if let Some(msg) = print_ui::refusal(privacy_on(&win), win.get_unlocked()) {
                win.set_sync_status(msg.into());
                return;
            }
            let Some(vault) = vault else {
                win.set_sync_status(print_ui::LOCKED.into());
                return;
            };
            let snap = with_state(|st| {
                let shown: Vec<&Row> = st.shown.iter().map(|&i| &st.rows[i]).collect();
                // The filter the list loaded with (target + amount filter in the core, see
                // `load_rows`); the ids carry the client-side filters on top.
                let mut filter = nav::booking_filter(st.rows_target);
                st.amount.apply(&mut filter);
                print_ui::ListSnapshot {
                    filter,
                    booking_ids: shown.iter().map(|r| r.id).collect(),
                    title: print_ui::account_label(&shown),
                    from_date: st.filter.from_date.clone(),
                }
            });
            if snap.booking_ids.is_empty() {
                win.set_sync_status(print_ui::NOTHING.into());
                return;
            }
            win.set_sync_status("Druckansicht wird erstellt …".into());
            print_ui::start(win.as_weak(), vault, snap);
        });
    }
    {
        let weak = win.as_weak();
        win.on_rah10_reset(move || {
            rah10_ui::forget_selection();
            if let Some(win) = weak.upgrade() {
                win.set_rah10_mode(false);
                win.set_rah10_file_label("".into());
                clear_rah10_keys(&win);
                win.set_add_status("".into());
            }
        });
    }
    {
        let weak = win.as_weak();
        win.on_rah10_pick_file(move || {
            let (weak, generation) = (weak.clone(), rah10_ui::generation());
            std::thread::spawn(move || {
                let Some(path) = rah10_ui::pick_keyfile() else {
                    return;
                };
                let Some(pick) = rah10_ui::begin_pick(generation) else {
                    return;
                };
                // No label while the file is read: "Hinzufügen" stays disabled.
                let _ = weak.upgrade_in_event_loop(move |win| {
                    if rah10_ui::is_current(generation, pick) {
                        win.set_rah10_file_label("".into());
                        clear_rah10_keys(&win);
                    }
                });
                let Some(result) = rah10_ui::select(path, generation, pick) else {
                    return;
                };
                let _ = weak.upgrade_in_event_loop(move |win| {
                    // Reset or newer pick after `select` returned: this result is outdated.
                    if !rah10_ui::is_current(generation, pick) {
                        return;
                    }
                    match result {
                        Ok(label) => {
                            win.set_rah10_file_label(label.into());
                            win.set_add_status("".into());
                        }
                        Err(e) => {
                            win.set_rah10_file_label("".into());
                            win.set_add_status(e.into());
                        }
                    }
                });
            });
        });
    }
    win.on_rah10_cancel_fetch(rah10_ui::cancel_fetch);
    {
        let (weak, vault) = (win.as_weak(), vault.clone());
        win.on_rah10_fetch_bank_keys(move |password| {
            let Some(v) = vault.lock().unwrap().clone() else {
                return;
            };
            start_rah10_bank_key_fetch(weak.clone(), v, password.to_string(), &ADD_GENERATION);
        });
    }
    {
        let weak = win.as_weak();
        win.on_rah10_check_keys(move |sign, encrypt| {
            if let Some(win) = weak.upgrade() {
                win.set_rah10_keys_confirmed(rah10_ui::keys_confirmed(&sign, &encrypt));
            }
        });
    }
    {
        win.on_rah10_open_key_source(|| {
            if let Err(e) = sync_flow::open_in_browser(rah10_ui::key_source_url()) {
                crate::diag::warn("rah10-setup", &e);
            }
        });
    }
    {
        let (weak, vault) = (win.as_weak(), vault.clone());
        win.on_rah10_add(move |password, sign, encrypt| {
            let (Some(win), Some(v)) = (weak.upgrade(), vault.lock().unwrap().clone()) else {
                return;
            };
            if policy::apply(VERSION).all {
                win.set_add_status("Gesperrt: Diese Version darf keine Bank hinzufügen.".into());
                return;
            }
            win.set_add_busy(true);
            win.set_add_status("Schlüsseldatei wird geprüft …".into());
            let weak = win.as_weak();
            let password = password.to_string();
            let expected = vec![sign.to_string(), encrypt.to_string()];
            let needs_confirmed_keys =
                win.get_rah10_keys_needed() && win.get_rah10_keys_confirmed();
            let generation = ADD_GENERATION.load(Ordering::SeqCst);
            let worker_vault = v.clone();
            let selected = rah10_ui::selected();
            let submitted = selected.as_ref().map(|(pick, _)| *pick);
            let worker_password = password.clone();
            std::thread::spawn(move || {
                let (result, cause) = run_guarded_traced(ADD_BANK_TIMEOUT, move || {
                    if needs_confirmed_keys {
                        rah10_ui::add_with_bank_keys(
                            &worker_vault,
                            worker_password,
                            selected,
                            expected,
                        )
                    } else {
                        rah10_ui::add(&worker_vault, worker_password, selected)
                    }
                });
                let result = match (result, cause) {
                    (Err(_), Some(cause)) => Err(rah10_ui::guard_error_text(
                        cause,
                        ADD_BANK_TIMEOUT.as_secs(),
                    )),
                    (result, _) => result,
                };
                let _ = weak.upgrade_in_event_loop(move |win| {
                    if ADD_GENERATION.load(Ordering::SeqCst) != generation {
                        return; // locked meanwhile: stale completion
                    }
                    win.set_add_busy(false);
                    match result {
                        Ok(rah10_ui::AddOutcome::NeedsBankKeys) => {
                            // Cancelled or reopened meanwhile: no request to the bank.
                            if !win.get_add_open()
                                || rah10_ui::selected().map(|(pick, _)| pick) != submitted
                            {
                                return;
                            }
                            clear_rah10_keys(&win);
                            win.set_rah10_keys_needed(true);
                            win.set_add_status("".into());
                            start_rah10_bank_key_fetch(win.as_weak(), v, password, &ADD_GENERATION);
                        }
                        Ok(rah10_ui::AddOutcome::Added(msg)) => {
                            let sel = Some(win.get_selected() as i64).filter(|s| *s >= 0);
                            views_ui::invalidate_planned_count();
                            show(&win, &v, sel);
                            win.set_sync_status(msg.into());
                            win.set_add_open(false);
                        }
                        Err(e) => win.set_add_status(e.into()),
                    }
                });
            });
        });
    }
    {
        let (weak, vault, demo_active, bridge) = (
            win.as_weak(),
            vault.clone(),
            demo_active.clone(),
            bridge.clone(),
        );
        let running_sync = running_sync.clone();
        win.on_sync(move || {
            let (Some(win), Some(v)) = (weak.upgrade(), vault.lock().unwrap().clone()) else {
                return;
            };
            let demo = *demo_active.lock().unwrap();
            let stop = running_sync.lock().unwrap().add();
            let bridge = DialogBridge {
                win: bridge.win.clone(),
                replies: bridge.replies.clone(),
                on_screen: bridge.on_screen.clone(),
                stop: Some(stop.clone()),
                sync_prompt: bridge.sync_prompt.clone(),
                order: None,
            };
            let running_sync = running_sync.clone();
            win.set_busy(true);
            win.set_sync_status("Abruf läuft …".into());
            let weak = win.as_weak();
            // The core call blocks (vault mutex, network): never on the UI thread.
            std::thread::spawn(move || {
                let result = run_sync(v.clone(), demo, &bridge);
                let _ = weak.upgrade_in_event_loop(move |win| {
                    // ended by the lock: `on_lock` cleaned up, a newer run may be going
                    if stop.locked() {
                        return;
                    }
                    running_sync.lock().unwrap().done(&stop);
                    let selected = Some(win.get_selected() as i64).filter(|s| *s >= 0);
                    views_ui::invalidate_planned_count();
                    show(&win, &v, selected);
                    win.set_busy(false);
                    win.set_sync_status(result.unwrap_or_else(|e| e).into());
                });
            });
        });
    }

    {
        let (weak, vault) = (win.as_weak(), vault.clone());
        win.on_cashflow_changed(move || {
            let (Some(win), Some(v)) = (weak.upgrade(), vault.lock().unwrap().clone()) else {
                return;
            };
            refresh_dashboard(&win, v);
        });
    }
    {
        let weak = win.as_weak();
        win.on_select_booking(move |id| {
            let Some(win) = weak.upgrade() else { return };
            refunds_ui::cancel_reveal();
            with_state(|st| {
                // an explicit pick ends a finished reveal: the next reload is a normal page
                st.reveal_limit = 0;
                st.selected_booking = Some(id as i64);
            });
            // one path for the card and its key, so a later filter redraw stays in step
            render_bookings(&win);
        });
    }
    wire_batch_actions(&win, vault.clone());
    refunds_ui::wire(&win, vault.clone());
    {
        // Privacy mode: only the rendering changes; the cached rows stay as they are.
        let (weak, vault) = (win.as_weak(), vault.clone());
        win.on_privacy_changed(move || {
            let Some(win) = weak.upgrade() else {
                return;
            };
            if privacy_on(&win) {
                category_edit::cancel(&win);
                analysis_ui::clear_clipboard();
                analysis_ui::clear(&win);
                on_import_privacy_enabled(&win);
            } else {
                let gs = win.global::<SettingsImportState>();
                if win.get_sync_status() == gs.get_import_lock_message() {
                    win.set_sync_status(SharedString::new());
                }
                if gs.get_open() && gs.get_tab() == 6 {
                    analysis_ui::load(&win);
                }
            }
            let Some(v) = vault.lock().unwrap().clone() else {
                return;
            };
            refunds_ui::privacy_changed(&win, v.clone());
            let sel = Some(win.get_selected() as i64).filter(|s| *s >= 0);
            let _ = render_header(&win, &v, sel);
            render_bookings(&win);
            views_ui::rerender(&win);
            mandates_ui::render_batch(&win);
            // Diagramm synchron umstellen, nicht erst beim nächsten Laden des Dashboards.
            cashflow_view::render(&win, privacy_on(&win));
            render_budget(&win, privacy_on(&win));
            apply_transfer_rule(&win, win.get_tr_account_index());
            offline_ui::sync_mask(&win);
        });
    }
    bug_report_ui::install(
        &win,
        std::rc::Rc::new({
            let vault = vault.clone();
            move || {
                let guard = vault.lock().ok()?;
                let v = guard.as_ref()?; // gesperrt => None => Aktionen gesperrt
                let accounts = v
                    .list_accounts()
                    .ok()?
                    .into_iter()
                    .map(|a| [a.name, a.owner, a.iban]);
                // Fehler => None: lieber gesperrt als ohne Begriffe bereinigt.
                let counterparties = v
                    .counterparty_names(bug_report_ui::MAX_COUNTERPARTY_TERMS)
                    .ok()?;
                Some(bug_report_ui::ReportSource {
                    known_terms: bug_report_ui::known_terms(accounts, counterparties),
                    log_lines: Vec::new(),
                })
            }
        }),
    );
    {
        let (weak, vault) = (win.as_weak(), vault.clone());
        let orders = orders.clone();
        let running_sync = running_sync.clone();
        win.on_lock(move || {
            let Some(win) = weak.upgrade() else { return };
            // End a running fetch first (#3992) and wake it if it waits for PIN or TAN.
            let stopped = running_sync.lock().unwrap().lock();
            if stopped {
                close_tan_dialog(&win);
                win.set_sync_status(sync_flow::CANCELLED.into());
            }
            // Give a running payment order up (#4048): no PIN or TAN window stays or follows.
            // Its worker notices the lock by itself (`DialogBridge::wait_reply`).
            if orders.lock().unwrap().lock() {
                close_tan_dialog(&win);
            }
            category_edit::cancel(&win);
            win.set_category_busy(false);
            replace_session(&win, None);
            analysis_server::stop();
            analysis_ui::clear_clipboard();
            analysis_ui::clear(&win);
            win.set_busy(false);
            refunds_ui::reset(&win);
            ADD_GENERATION.fetch_add(1, Ordering::SeqCst);
            win.set_add_open(false);
            win.set_add_busy(false);
            win.invoke_rah10_reset(); // also clears the add status
            win.set_add_period(history_ui::MAX_INDEX);
            *vault.lock().unwrap() = None;
            bug_report_ui::reset(&win);
            with_state(|st| *st = State::default());
            PENDING_AMOUNT.with(|p| p.set(amount_filter::PendingAmount::NONE));
            win.set_amount_from("".into());
            win.set_amount_to("".into());
            win.set_amount_direction(0);
            win.set_amount_filter_open(false);
            win.set_amount_filter_error("".into());
            win.set_unlocked(false);
            clear_dashboard(&win);
            win.set_days(ModelRc::new(VecModel::from(Vec::<DayGroup>::new())));
            // #949: the armed order comparison (amount, IBAN) must not outlive the vault either
            tan_comparison_ui::disarm_all();
            clear_tan_comparison(&win);
            // Selection summary: no amounts may outlive the vault.
            win.set_marked_count(0);
            win.set_selection_summary_visible(false);
            win.set_selection_count_text("".into());
            win.set_selection_income("".into());
            win.set_selection_expense("".into());
            win.set_selection_balance("".into());
            win.set_selection_extra("".into());
            win.set_accounts(ModelRc::new(VecModel::from(Vec::<AccountRow>::new())));
            clear_inspector(&win);
            views_ui::on_lock(&win);
            offline_ui::reset(&win);
            win.set_first_run(false);
        });
    }
    {
        // Inspector edits: one-row updates, applied to the cache so the list needs no reload.
        let (weak, vault) = (win.as_weak(), vault.clone());
        category_edit::wire(&win);
        let edit = move |f: EditFn| {
            let (Some(win), Some(v)) = (weak.upgrade(), vault.lock().unwrap().clone()) else {
                return;
            };
            if privacy_on(&win) {
                return;
            }
            let Some(id) = with_state(|st| st.selected_booking) else {
                return;
            };
            if let Err(e) = f(&v, id) {
                win.set_sync_status(e.into());
                return;
            }
            apply_filter(&win);
        };
        let edit = Arc::new(edit);
        {
            let edit = edit.clone();
            win.on_set_checked(move |checked| {
                edit(Box::new(move |v, id_| {
                    v.set_transaction_checked(id_, checked)
                        .map_err(|e| e.to_string())?;
                    with_state(|st| {
                        if let Some(r) = st.rows.iter_mut().find(|r| r.id == id_) {
                            r.checked = checked;
                        }
                    });
                    Ok(())
                }))
            });
        }
        {
            let edit = edit.clone();
            win.on_save_note(move |text| {
                let text = text.trim().to_string();
                edit(Box::new(move |v, id_| {
                    v.update_transaction_note(id_, text.clone())
                        .map_err(|e| e.to_string())?;
                    with_state(|st| {
                        if let Some(r) = st.rows.iter_mut().find(|r| r.id == id_) {
                            r.note = text.clone();
                        }
                    });
                    Ok(())
                }))
            });
        }
    }
    {
        let (weak, vault) = (win.as_weak(), vault.clone());
        win.on_apply_rules(move || {
            let (Some(win), Some(v)) = (weak.upgrade(), vault.lock().unwrap().clone()) else {
                return;
            };
            win.set_busy(true);
            win.set_sync_status("Regeln werden angewendet …".into());
            let weak = win.as_weak();
            std::thread::spawn(move || {
                let result = v.apply_rules(true).map_err(|e| e.to_string());
                let _ = weak.upgrade_in_event_loop(move |win| {
                    if !is_current(&v) {
                        return;
                    }
                    win.set_busy(false);
                    match result {
                        Ok(n) => {
                            win.set_sync_status(
                                format!("Regeln angewendet: {n} Umsätze kategorisiert.").into(),
                            );
                            reload(&win, v);
                        }
                        Err(e) => win.set_sync_status(e.into()),
                    }
                });
            });
        });
    }
    wire_import_password(&win);
    {
        let weak = win.as_weak();
        win.on_import_file(move || {
            let Some((win, v)) = settings_import_ui::import_context(&weak) else {
                return;
            };
            let target = Some(win.get_selected() as i64).filter(|s| *s > 0);
            win.set_busy(true);
            win.set_sync_status(IMPORT_PICKER_STATUS.into());
            let weak = win.as_weak();
            std::thread::spawn(move || {
                let path = pick_import_file();
                let _ = weak.upgrade_in_event_loop(move |win| {
                    import_picked_file(&win, v, path, target);
                });
            });
        });
    }
    {
        let weak = win.as_weak();
        win.on_transfer_account_changed(move |index| {
            if let Some(win) = weak.upgrade() {
                // The sender's rule may change the recipient: a shown GiroCode would be stale.
                win.set_girocode_open(false);
                apply_transfer_rule(&win, index);
            }
        });
    }
    {
        let weak = win.as_weak();
        win.on_transfer_start(move || {
            let Some(win) = weak.upgrade() else { return };
            apply_transfer_prefill(&win, &TransferPrefill::default());
        });
    }
    {
        let weak = win.as_weak();
        win.on_transfer_paste(move |clipboard| {
            let Some(win) = weak.upgrade() else { return };
            let current = transfer_fields(&win);
            match girocode::paste_into(&current, clipboard.as_str()) {
                Ok(f) => {
                    // Normalize inserted line breaks so pasted text cannot exceed the
                    // visible line limit: recipient max 2 lines, purpose max 4 lines
                    // (#2777 review). Excess breaks become spaces.
                    let name = limit_lines(&f.name, 2);
                    let purpose = limit_lines(&f.purpose, 4);
                    let f = girocode::Fields { name, purpose, ..f };
                    set_transfer_fields(&win, &f);
                    // `transfer-iban-edited` fires for user edits only, so refresh the bank line here.
                    if !win.get_tr_recipient_locked() {
                        win.set_tr_bank(daily::iban_bank_line(&f.iban, privacy_on(&win)).into());
                    }
                    win.set_transfer_status(SharedString::new());
                    win.set_girocode_open(false);
                }
                Err(e) => win.set_transfer_status(e.into()),
            }
        });
    }
    {
        let weak = win.as_weak();
        win.on_transfer_girocode(move || {
            let Some(win) = weak.upgrade() else { return };
            // Privacy first: the fields are not read in privacy mode or while locked.
            if let Err(e) = girocode::girocode_allowed(privacy_on(&win)) {
                win.set_girocode_open(false);
                win.set_transfer_status(e.into());
                return;
            }
            match girocode_fields(&win).and_then(|f| girocode::girocode_image(&f)) {
                Ok(img) => {
                    win.set_girocode_image(img);
                    win.set_girocode_open(true);
                    win.set_transfer_status(SharedString::new());
                }
                Err(e) => {
                    win.set_girocode_open(false);
                    win.set_transfer_status(e.into());
                }
            }
        });
    }
    {
        let weak = win.as_weak();
        win.on_transfer_girocode_copy(move || {
            let Some(win) = weak.upgrade() else { return };
            // Privacy first: the fields are not read in privacy mode or while locked.
            if let Err(e) = girocode::girocode_allowed(privacy_on(&win)) {
                win.set_transfer_status(e.into());
                return;
            }
            // Status texts never contain the name, IBAN or amount.
            let status = girocode_fields(&win)
                .and_then(|f| girocode::girocode_clipboard_images(&f))
                .and_then(|(png, dib)| copy_image_to_clipboard(&png, &dib))
                .map(|()| "GiroCode als Bild in die Zwischenablage kopiert.".to_string())
                .unwrap_or_else(|e| e);
            win.set_transfer_status(status.into());
        });
    }
    {
        let weak = win.as_weak();
        win.on_transfer_girocode_save(move || {
            let Some(win) = weak.upgrade() else { return };
            // Privacy first: the fields are not read in privacy mode or while locked.
            if let Err(e) = girocode::girocode_allowed(privacy_on(&win)) {
                win.set_transfer_status(e.into());
                return;
            }
            let f = match girocode_fields(&win) {
                Ok(f) => f,
                Err(e) => {
                    win.set_transfer_status(e.into());
                    return;
                }
            };
            let png = match girocode::girocode_payload_for(&f)
                .and_then(|p| girocode::girocode_png_bytes(&p, girocode::EXPORT_MODULE_PX))
            {
                Ok(png) => png,
                Err(e) => {
                    win.set_transfer_status(e.into());
                    return;
                }
            };
            let Some(path) = save_png_file(&girocode::girocode_png_file_name(&f.name)) else {
                return;
            };
            let status = match std::fs::write(&path, png) {
                Ok(()) => "GiroCode als PNG gespeichert.".to_string(),
                Err(e) => format!("Die Datei konnte nicht gespeichert werden: {e}"),
            };
            win.set_transfer_status(status.into());
        });
    }
    {
        let (weak, vault, demo_active, bridge) = (
            win.as_weak(),
            vault.clone(),
            demo_active.clone(),
            bridge.clone(),
        );
        let orders = orders.clone();
        win.on_transfer_submit(move |index, name, iban, amount, purpose, instant, date| {
            let (Some(win), Some(v)) = (weak.upgrade(), vault.lock().unwrap().clone()) else {
                return;
            };
            let source = with_state(|st| st.transfer_sources.get(index.max(0) as usize).cloned());
            let mut input = daily::TransferInput {
                account_id: source.as_ref().map_or(0, |s| s.0),
                name: name.to_string(),
                iban: iban.to_string(),
                amount: amount.to_string(),
                purpose: purpose.to_string(),
                instant,
                date: date.to_string(),
            };
            // The form text never wins over a savings account's reference account.
            if let Err(e) =
                transfer_flow::apply_recipient_rule(&mut input, &transfer_rule_at(index))
            {
                win.set_transfer_status(e.into());
                return;
            }
            let request = match daily::validate_transfer(&input) {
                Ok(r) => r,
                Err(e) => {
                    win.set_transfer_status(e.into());
                    return;
                }
            };
            // Frozen now (#949): later form edits never change what the TAN dialog asks to compare.
            let comparison = tan_comparison_ui::TanComparison::new(
                &request.recipient_iban,
                request.amount_cents,
            );
            let bank = source.map(|s| s.2).unwrap_or_default();
            let demo = *demo_active.lock().unwrap();
            let locked = match orders.lock().unwrap().begin(demo) {
                Ok(locked) => locked,
                Err(e) => {
                    win.set_transfer_status(e.into());
                    return;
                }
            };
            win.set_transfer_open(false);
            win.set_busy(true);
            win.set_sync_status("Überweisung läuft …".into());
            let (weak, bridge, orders) = (win.as_weak(), bridge.clone(), orders.clone());
            let demo_active = demo_active.clone();
            std::thread::spawn(move || {
                let result = run_transfer(
                    v.clone(),
                    demo,
                    request,
                    comparison,
                    &bank,
                    &bridge,
                    &locked,
                );
                // after a lock the window is closed already, and a newer dialog may be open
                bridge.for_order(&locked).hide();
                let _ = weak.upgrade_in_event_loop(move |win| {
                    // the status line never carries an outcome into another vault or onto the
                    // lock screen; the next send from the sending vault then tells it
                    let shown = win.get_unlocked() && *demo_active.lock().unwrap() == demo;
                    // after a lock only the outcome is shown: `busy` may belong to a newer run
                    if !orders.lock().unwrap().end(&result, shown) {
                        let sel = Some(win.get_selected() as i64).filter(|s| *s >= 0);
                        views_ui::invalidate_planned_count();
                        show(&win, &v, sel);
                        win.set_busy(false);
                    }
                    if shown {
                        win.set_sync_status(result.unwrap_or_else(|e| e).into());
                    }
                });
            });
        });
    }

    manage_ui::wire(&win, vault.clone());
    offline_ui::wire(&win, &vault);
    views_ui::wire(&win, vault.clone());

    if demo_mode {
        open(true);
    }
    let result = win.run();
    analysis_server::stop();
    analysis_ui::clear_clipboard();
    analysis_ui::clear(&win);
    result
}

/// Drops marks of bookings that are no longer visible (account, filter or search changed).
fn prune_marked(
    marked: &mut std::collections::HashSet<i64>,
    visible: &std::collections::HashSet<i64>,
) {
    marked.retain(|id| visible.contains(id));
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod marked_tests {
    use super::prune_marked;
    use std::collections::HashSet;

    #[test]
    fn marks_outside_the_visible_rows_are_dropped() {
        let mut marked: HashSet<i64> = [1, 2, 3].into_iter().collect();
        let visible: HashSet<i64> = [2, 3, 4].into_iter().collect();
        prune_marked(&mut marked, &visible);
        assert_eq!(marked, [2, 3].into_iter().collect::<HashSet<i64>>());
        // nothing visible (e.g. empty account): no stale marks stay for batch actions
        prune_marked(&mut marked, &HashSet::new());
        assert!(marked.is_empty());
    }
}

type VaultEdit = Box<dyn Fn(&Vault, &[i64]) -> Result<(), String>>;

/// Multi-select and batch actions of the booking list.
fn wire_batch_actions(win: &MainWindow, vault: Arc<Mutex<Option<Arc<Vault>>>>) {
    {
        let weak = win.as_weak();
        win.on_toggle_booking_mark(move |id| {
            let Some(win) = weak.upgrade() else { return };
            with_state(|st| {
                if !st.marked.remove(&(id as i64)) {
                    st.marked.insert(id as i64);
                }
            });
            // Slint updates the row in place. Replacing the list would drop keyboard focus.
            render_selection_summary(&win, privacy_on(&win));
        });
    }
    {
        let weak = win.as_weak();
        win.on_batch_select_all(move || {
            let Some(win) = weak.upgrade() else { return };
            with_state(|st| {
                st.marked = st.shown.iter().map(|&i| st.rows[i].id).collect();
            });
            render_booking_rows(&win);
        });
    }
    {
        let weak = win.as_weak();
        win.on_batch_clear(move || {
            let Some(win) = weak.upgrade() else { return };
            with_state(|st| st.marked.clear());
            render_booking_rows(&win);
        });
    }
    // Runs one vault edit on the marked bookings (or on one id), then updates the cached rows.
    let run = {
        let (weak, vault) = (win.as_weak(), vault.clone());
        Arc::new(
            move |ids: Vec<i64>, f: VaultEdit, apply: Box<dyn Fn(&mut Row)>| {
                let (Some(win), Some(v)) = (weak.upgrade(), vault.lock().unwrap().clone()) else {
                    return;
                };
                if ids.is_empty() {
                    return;
                }
                if let Err(e) = f(&v, &ids) {
                    win.set_sync_status(e.into());
                    reload(&win, v);
                    return;
                }
                with_state(|st| {
                    for r in st.rows.iter_mut().filter(|r| ids.contains(&r.id)) {
                        apply(r);
                    }
                });
                apply_filter(&win);
                reload(&win, v);
            },
        )
    };
    {
        let run = run.clone();
        win.on_toggle_booking_checked(move |id| {
            let id = id as i64;
            let Some(now) =
                with_state(|st| st.rows.iter().find(|r| r.id == id).map(|r| !r.checked))
            else {
                return;
            };
            run(
                vec![id],
                Box::new(move |v, ids| {
                    v.set_transaction_checked(ids[0], now)
                        .map_err(|e| e.to_string())
                }),
                Box::new(move |r| r.checked = now),
            );
        });
    }
    {
        let run = run.clone();
        win.on_batch_checked(move |checked| {
            let ids: Vec<i64> = with_state(|st| st.marked.iter().copied().collect());
            run(
                ids,
                Box::new(move |v, ids| {
                    v.set_checked_for_ids(ids.to_vec(), checked)
                        .map_err(|e| e.to_string())
                }),
                Box::new(move |r| r.checked = checked),
            );
        });
    }
    {
        let (weak, vault) = (win.as_weak(), vault.clone());
        win.on_batch_tag(move |index, add| {
            let (Some(win), Some(v)) = (weak.upgrade(), vault.lock().unwrap().clone()) else {
                return;
            };
            if index <= 0 {
                win.set_sync_status("Bitte zuerst einen Tag wählen.".into());
                return;
            }
            if privacy_on(&win) {
                return;
            }
            let tag = with_state(|st| st.page.tags.get(index as usize - 1).cloned());
            let (Some(tag), ids) = (
                tag,
                with_state(|st| st.marked.iter().copied().collect::<Vec<i64>>()),
            ) else {
                return;
            };
            let res = if add {
                v.add_tag_to_bookings(ids, tag.id)
            } else {
                v.remove_tag_from_bookings(ids, tag.id)
            };
            match res {
                // only the bookings that changed: a split one carries its tags on its parts
                Ok(change) => {
                    let skipped = match change.skipped_split.len() {
                        0 => String::new(),
                        1 => "1 aufgeteilte Buchung übersprungen".to_string(),
                        n => format!("{n} aufgeteilte Buchungen übersprungen"),
                    };
                    if !skipped.is_empty() {
                        let text = format!("{skipped}: Ihre Teile haben eigene Tags.");
                        win.set_sync_status(text.into());
                    }
                    with_state(|st| {
                        for r in st
                            .rows
                            .iter_mut()
                            .filter(|r| change.changed.contains(&r.id))
                        {
                            r.tags.retain(|t| t.id != tag.id);
                            if add {
                                r.tags.push(tag.clone());
                            }
                        }
                    })
                }
                Err(e) => {
                    win.set_sync_status(e.to_string().into());
                    return;
                }
            }
            apply_filter(&win);
        });
    }
    {
        let handle = vault.clone();
        let weak = win.as_weak();
        win.on_batch_export(move || {
            let Some(win) = weak.upgrade() else { return };
            if privacy_on(&win) {
                win.set_sync_status("Export im Privatmodus nicht möglich".into());
                return;
            }
            let Some(vault) = handle.lock().unwrap().clone() else {
                return;
            };
            let Some((filter, marked)) = with_state(State::begin_marked_csv_export) else {
                return;
            };
            win.set_sync_status("Wird exportiert …".into());
            let weak = win.as_weak();
            std::thread::spawn(move || {
                let count = marked.len();
                let csv = vault
                    .export_booking_csv(girocrab_core::export::BookingCsvRequest {
                        filter,
                        booking_ids: Some(marked),
                        ..Default::default()
                    })
                    .map_err(|err| err.to_string())
                    .and_then(|file| {
                        if file.booking_count as usize != count {
                            return Err("Die Buchungsauswahl hat sich geändert.".to_string());
                        }
                        Ok(file.text)
                    });
                let _ = weak.upgrade_in_event_loop(move |win| {
                    if !is_current(&vault) {
                        return;
                    }
                    // A completion from before lock must leave the new session's export alone.
                    with_state(|st| st.marked_export_running = false);
                    if privacy_on(&win) {
                        win.set_sync_status("Export im Privatmodus nicht möglich".into());
                        return;
                    }
                    let csv = match csv {
                        Ok(csv) => csv,
                        Err(err) => {
                            win.set_sync_status(format!("Export fehlgeschlagen: {err}").into());
                            return;
                        }
                    };
                    let base = std::env::var_os("USERPROFILE")
                        .or_else(|| std::env::var_os("HOME"))
                        .map(std::path::PathBuf::from)
                        .unwrap_or_else(std::env::temp_dir);
                    let dir = if base.join("Downloads").is_dir() {
                        base.join("Downloads")
                    } else {
                        base
                    };
                    let path = dir.join("GiroCrab-Auswahl.csv");
                    match std::fs::write(&path, csv) {
                        Ok(()) => {
                            win.set_sync_status(format!("Exportiert: {}", path.display()).into())
                        }
                        Err(e) => win.set_sync_status(format!("Export fehlgeschlagen: {e}").into()),
                    }
                });
            });
        });
    }
    depot_export_ui::wire(win, vault.clone());
    wire_export_statements(win, vault);
}

/// Depot view: "Als CSV exportieren …" (handler and tests in its own module).
mod depot_export_ui;

/// Content and file name for the "Umsätze exportieren" card: format 0 = CSV, 1 = CAMT.053.
fn statement_file(
    v: &Vault,
    format: i32,
    account: Option<i64>,
    date_from: Option<String>,
    today: &str,
    columns: girocrab_core::export::ExportCsvColumns,
) -> Result<(String, String), String> {
    match format {
        0 => {
            let filter = girocrab_core::BookingFilter {
                account_ids: account.into_iter().collect(),
                date_from,
                ..Default::default()
            };
            v.export_booking_csv(girocrab_core::export::BookingCsvRequest {
                filter,
                columns,
                ..Default::default()
            })
            .map(|file| (file.text, file.filename))
            .map_err(|e| e.to_string())
        }
        _ => match account {
            None => Err("CAMT.053: bitte zuerst ein Konto auswählen.".to_string()),
            Some(account_id) => v
                .camt053_export(girocrab_core::export::Camt053Request {
                    account_id,
                    date_from,
                    date_to: None,
                    booking_ids: None,
                    version: girocrab_core::export::CamtVersion::V08,
                    created_at: format!("{today}T00:00:00+00:00"),
                })
                .map(|xml| (xml, "GiroCrab-Kontoauszug.xml".to_string()))
                .map_err(|e| e.to_string()),
        },
    }
}

/// "Umsätze exportieren" card: formats as in `statement_file`; range 0 = month, 1 = year, 2 = all.
fn wire_export_statements(win: &MainWindow, vault: Arc<Mutex<Option<Arc<Vault>>>>) {
    let weak = win.as_weak();
    win.on_export_statements(move |format, range, iban, tags, value_date, bank| {
        let Some(win) = weak.upgrade() else { return };
        if privacy_on(&win) {
            win.set_sync_status("Export im Privatmodus nicht möglich".into());
            return;
        }
        let Some(v) = vault.lock().unwrap().clone() else {
            return;
        };
        let today = portfolio::today_iso();
        let date_from = match range {
            0 => Some(format!("{}-01", &today[..7])),
            1 => Some(format!("{}-01-01", &today[..4])),
            _ => None,
        };
        let account = with_state(|st| match st.target {
            Target::Account(id) => Some(id),
            _ => None,
        });
        let base = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = if base.join("Downloads").is_dir() {
            base.join("Downloads")
        } else {
            base
        };
        let columns = girocrab_core::export::ExportCsvColumns {
            category: true,
            iban,
            tags,
            value_date,
            bank,
            ..Default::default()
        };
        let result = statement_file(&v, format, account, date_from, &today, columns);
        match result {
            Ok((content, name)) => {
                let path = dir.join(name);
                match std::fs::write(&path, content) {
                    Ok(()) => win.set_sync_status(format!("Exportiert: {}", path.display()).into()),
                    Err(e) => win.set_sync_status(format!("Export fehlgeschlagen: {e}").into()),
                }
            }
            Err(e) => win.set_sync_status(format!("Export fehlgeschlagen: {e}").into()),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_password_prompt_belongs_to_the_current_session() {
        let win = settings_import_ui::tests::test_window();
        wire_import_password(&win);
        let db = TempDb::new("import-prompt");
        let vault = Vault::open(db.path_string(), vec![7; 32]).unwrap();
        let pick = || {
            import_picked_file(&win, vault.clone(), Some("demo.moneymoney".into()), None);
        };
        win.set_unlocked(true);
        replace_session(&win, Some(&vault));
        win.set_busy(true);
        pick();
        assert!(win.get_import_password_open());
        assert!(!win.get_tan_open());
        win.invoke_import_password_reply(SharedString::new());
        assert!(!win.get_import_password_open() && !win.get_busy());
        assert_eq!(win.get_sync_status(), "Import abgebrochen.");

        // Enabling privacy retires the prompt even if the user never replies.
        win.set_busy(true);
        pick();
        win.set_import_password_text("demo".into());
        win.set_privacy(true);
        on_import_privacy_enabled(&win);
        assert!(!win.get_import_password_open() && !win.get_busy());
        assert!(win.get_import_password_text().is_empty());
        assert!(with_state(|st| st.pending_db_import.is_none()));
        assert!(win.get_sync_status().contains("Privatmodus"));
        win.set_privacy(false);
        win.set_busy(true);
        win.set_sync_status("Import läuft".into());
        win.invoke_import_password_reply("stale".into());
        win.set_privacy(true);
        on_import_privacy_enabled(&win);
        assert!(win.get_busy());
        assert_eq!(win.get_sync_status(), "Import läuft");
        win.set_privacy(false);

        // Also check privacy at submission if the change callback has not run yet.
        win.set_busy(true);
        pick();
        win.set_privacy(true);
        win.invoke_import_password_reply("demo".into());
        assert!(!win.get_import_password_open() && !win.get_busy());
        assert!(win.get_sync_status().contains("Privatmodus"));
        win.set_privacy(false);

        pick();
        win.set_import_password_text("demo".into());
        win.set_sync_status(IMPORT_PICKER_STATUS.into());
        replace_session(&win, None);
        assert!(win.get_sync_status().is_empty());
        assert!(!win.get_import_password_open() && win.get_import_password_text().is_empty());
        pick();
        assert!(!win.get_import_password_open());

        replace_session(&win, Some(&vault));
        pick();
        let next_db = TempDb::new("import-next");
        let next = Vault::open(next_db.path_string(), vec![8; 32]).unwrap();
        replace_session(&win, Some(&next));
        assert!(!win.get_import_password_open());
        win.set_sync_status("Neue Sitzung".into());
        win.set_tan_text("other".into());
        win.set_tan_open(true);
        pick();
        win.invoke_import_password_reply("stale".into());
        assert!(!win.get_import_password_open());
        assert!(win.get_tan_open());
        assert_eq!(win.get_tan_text(), "other");
        assert_eq!(win.get_sync_status(), "Neue Sitzung");
        replace_session(&win, None);
        assert_eq!(win.get_sync_status(), "Neue Sitzung");
    }

    #[test]
    fn the_log_names_skipped_duplicates_before_the_warnings() {
        let mut s = girocrab_core::connectors::SyncSummary {
            accounts_updated: 1,
            transactions_imported: 0,
            transactions_categorized: 0,
            transactions_skipped_archived: 0,
            new_accounts: vec![],
            revoked_accounts: vec![],
            postbox_documents: None,
            warnings: vec!["W".into()],
            hints: vec![],
            documents_imported: 0,
            documents_duplicate: 0,
            security_transactions: 0,
            holdings: 0,
            history_incomplete: false,
            history_remaining: 0,
            history_total: 0,
            documents_off: false,
            approval_skipped: false,
            documents_elsewhere: 0,
        };
        assert_eq!(sync_log_text(&s), "W");
        s.documents_duplicate = 2;
        assert_eq!(sync_log_text(&s), "2 Dubletten übersprungen / W");
    }

    #[test]
    fn partial_reload_and_target_changes_have_recovery_paths() {
        let source = include_str!("main.rs");
        let reload = source
            .split("fn reload_with(")
            .nth(1)
            .unwrap()
            .split("\nfn ")
            .next()
            .unwrap();
        assert!(!reload.contains("(Ok(rows), Ok(cats)) =>"));
        let show = source
            .split("fn show(win:")
            .nth(1)
            .unwrap()
            .split("\nfn ")
            .next()
            .unwrap();
        let after = show.split("views_ui::sync_target(sel);").nth(1).unwrap();
        assert!(after.contains("refresh_dashboard(win, vault.clone())"));
    }

    #[test]
    fn round8_row_only_redraw_preserves_refund_card() {
        let source = include_str!("main.rs");
        let redraw = source
            .split("fn render_booking_rows(")
            .nth(1)
            .unwrap()
            .split("\nfn ")
            .next()
            .unwrap();
        assert!(!redraw.contains("refunds_ui::refresh_card(win)"));
    }

    #[test]
    fn transfer_url_is_parsed() {
        let p = parse_transfer_url(
            "girocrab://transfer?recipient=Max%20Mustermann&iban=DE89%203704%200044%200532%200130%2000&amount=12,50&purpose=Rechnung+42%20%26%20Co",
        )
        .unwrap();
        assert_eq!(p.recipient, "Max Mustermann");
        assert_eq!(p.iban, "DE89370400440532013000");
        assert_eq!(p.amount, "12,50");
        assert_eq!(p.purpose, "Rechnung 42 & Co");
        assert_eq!(
            parse_transfer_url("girocrab://transfer"),
            Some(TransferPrefill::default())
        );
        assert!(parse_transfer_url("girocrab://other?iban=x").is_none());
        assert!(parse_transfer_url("https://transfer?iban=x").is_none());
        // Bad escapes and UTF-8 survive.
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%C3%A4%zz"), "ä%zz");
    }

    #[test]
    fn transfer_url_from_cli_args() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let p =
            transfer_prefill_from_args(args(&["--transfer-url", "girocrab://transfer?iban=DE1"]))
                .unwrap();
        assert_eq!(p.iban, "DE1");
        assert!(
            transfer_prefill_from_args(args(&["--transfer-url=girocrab://transfer?amount=5"]))
                .is_some()
        );
        assert!(transfer_prefill_from_args(args(&["girocrab://transfer?amount=5"])).is_some());
        assert!(transfer_prefill_from_args(args(&["--demo"])).is_none());
    }

    fn demo_vault(db: &TempDb) -> Arc<Vault> {
        let vault = Vault::open(db.path_string(), vec![7; 32]).unwrap();
        vault.seed_demo_data().unwrap();
        vault
    }

    fn demo_request(vault: &Vault) -> girocrab_core::SepaTransferRequest {
        let account = vault
            .list_accounts()
            .unwrap()
            .into_iter()
            .find(|a| a.kind == girocrab_core::AccountKind::Checking && !a.iban.is_empty())
            .unwrap();
        daily::validate_transfer(&daily::TransferInput {
            account_id: account.id,
            name: "Max Mustermann".into(),
            iban: "DE89 3704 0044 0532 0130 00".into(),
            amount: "1,00".into(),
            purpose: "Test".into(),
            instant: false,
            date: String::new(),
        })
        .unwrap()
    }

    /// A bridge without a window, as the sync worker sees it.
    fn bridge(stop: Option<stop::Stop>) -> (Sender<Option<String>>, DialogBridge) {
        let (tx, rx) = std::sync::mpsc::channel();
        let bridge = DialogBridge {
            win: Default::default(),
            replies: Arc::new(Mutex::new(rx)),
            on_screen: Arc::default(),
            stop,
            sync_prompt: Arc::default(),
            order: None,
        };
        (tx, bridge)
    }

    /// #3992: after the lock no PIN or TAN prompt, and an answer already given counts no more.
    #[test]
    fn a_stopped_sync_asks_nothing() {
        use sync_flow::Ui;
        let stop = stop::Stop::default();
        let (tx, sync) = bridge(Some(stop.clone()));
        let (payment_tx, payment) = bridge(None);
        stop.lock();
        // these would wait for an answer (and hang the test) if a dialog were opened
        assert!(sync.ask_secret("Testbank").is_none());
        assert!(sync.ask_api_signature("Testbank").is_none());
        let challenge = Challenge {
            kind: ChallengeKind::DecoupledPush,
            title: String::new(),
            message: String::new(),
            method_name: String::new(),
            redirect_url: None,
            image: None,
            expires_in_seconds: None,
            poll_interval_seconds: 1,
        };
        assert!(sync.ask_code(&challenge).is_none());
        tx.send(Some(String::new())).unwrap();
        assert!(!sync.wait_push(&challenge, Duration::from_millis(1), false));
        // payments share the window and have no stop signal
        payment_tx.send(Some(String::new())).unwrap();
        assert!(!payment.stopped());
        assert!(payment.wait_push(&challenge, Duration::from_millis(1), false));
    }

    fn booked(vault: &Vault) -> usize {
        let page = vault.list_transactions(BookingFilter::default()).unwrap();
        page.transactions.len()
    }

    /// Approves the login in the app, then presses "Abbrechen" at the order's approval.
    struct CancelsTheOrder(Arc<girocrab_core::TransferSession>);
    impl sync_flow::Ui for CancelsTheOrder {
        fn ask_secret(&self, _: &str) -> Option<Zeroizing<String>> {
            None
        }
        fn ask_code(&self, _: &Challenge) -> Option<Zeroizing<String>> {
            None
        }
        fn wait_push(&self, _: &Challenge, _: Duration, _: bool) -> bool {
            !self.0.awaits_order_approval()
        }
        fn open_url(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
    }
    impl transfer_flow::TransferUi for CancelsTheOrder {
        fn confirm_payee(&self, _: &PayeeCheck) -> bool {
            false
        }
    }

    /// Longest a test waits for another thread before it fails.
    const SOON: Duration = Duration::from_secs(10);

    /// Runs `ask` on its own thread. The first channel reports each prompt it shows, the second
    /// its result.
    fn on_thread<T: Send + 'static>(
        ask: impl FnOnce() -> T + Send + 'static,
    ) -> (Receiver<()>, Receiver<T>) {
        let (shown, prompts) = std::sync::mpsc::channel();
        let (done, result) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            PROMPT_SHOWN.set(Some(shown));
            let _ = done.send(ask());
        });
        (prompts, result)
    }

    /// #3992, #4048: a worker that ends may close its own dialog, not one shown since by another.
    #[test]
    fn a_worker_may_close_only_its_own_dialog() {
        let on_screen = OnScreen::default();
        let me = std::thread::current().id();
        assert!(may_close(&on_screen, me));
        *on_screen.lock().unwrap() = Some(me);
        assert!(may_close(&on_screen, me));
        let other = std::thread::spawn(|| std::thread::current().id());
        *on_screen.lock().unwrap() = Some(other.join().unwrap());
        assert!(!may_close(&on_screen, me));
    }

    /// #3992: two runs waiting for an answer each end with their own stop, no reply needed.
    #[test]
    fn every_stopped_run_stops_waiting() {
        use sync_flow::Ui;
        let mut runs = stop::Runs::default();
        let (_tx, first) = bridge(Some(runs.add()));
        let second = DialogBridge {
            win: Default::default(),
            replies: first.replies.clone(),
            on_screen: first.on_screen.clone(),
            sync_prompt: first.sync_prompt.clone(),
            order: None,
            stop: Some(runs.add()),
        };
        let (first_shown, first) = on_thread(move || first.ask_secret("Testbank").is_none());
        first_shown.recv_timeout(SOON).unwrap();
        let (_, second) = on_thread(move || second.ask_secret("Testbank").is_none());
        runs.cancel();
        assert!(first.recv_timeout(SOON).unwrap());
        assert!(second.recv_timeout(SOON).unwrap());
    }

    /// #3992: a second run waits its turn and never takes the first one's answer.
    #[test]
    fn an_answer_goes_to_the_run_whose_prompt_is_open() {
        use sync_flow::Ui;
        let (tx, first) = bridge(Some(stop::Stop::default()));
        let second = DialogBridge {
            win: Default::default(),
            replies: first.replies.clone(),
            on_screen: first.on_screen.clone(),
            sync_prompt: first.sync_prompt.clone(),
            order: None,
            stop: Some(stop::Stop::default()),
        };
        let pin = |b: DialogBridge| on_thread(move || b.ask_secret("Testbank"));
        let (first_shown, first) = pin(first);
        first_shown.recv_timeout(SOON).unwrap();
        let (second_shown, second) = pin(second);
        // no second prompt while the first is open
        assert!(
            second_shown
                .recv_timeout(Duration::from_millis(200))
                .is_err()
        );
        tx.send(Some("111".into())).unwrap();
        assert_eq!(first.recv_timeout(SOON).unwrap().unwrap().as_str(), "111");
        second_shown.recv_timeout(SOON).unwrap();
        tx.send(Some("222".into())).unwrap();
        assert_eq!(second.recv_timeout(SOON).unwrap().unwrap().as_str(), "222");
    }

    /// #3992: "Abbrechen" (`on_tan_cancel`) and the lock end a waiting prompt without the UI
    /// thread waiting for it, and leave no answer for the next connection.
    #[test]
    fn cancelling_an_open_prompt_returns_at_once() {
        use sync_flow::Ui;
        for lock in [false, true] {
            let runs = Arc::new(Mutex::new(stop::Runs::default()));
            let (tx, sync) = bridge(Some(runs.lock().unwrap().add()));
            let (replies, sync_prompt) = (sync.replies.clone(), sync.sync_prompt.clone());
            // without a window nothing renders: the sync's dialog is on screen
            sync_prompt.store(true, Ordering::SeqCst);
            let (shown, waiting) = on_thread(move || sync.ask_secret("Testbank").is_none());
            shown.recv_timeout(SOON).unwrap();
            // the UI thread; a blocked one fails the test instead of hanging it
            let (done, clicked) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                if lock {
                    runs.lock().unwrap().lock();
                } else {
                    assert!(cancel_prompt(&sync_prompt, &runs, &tx));
                }
                done.send(()).unwrap();
            });
            clicked.recv_timeout(SOON).unwrap();
            assert!(waiting.recv_timeout(SOON).unwrap());
            assert!(replies.lock().unwrap().try_recv().is_err());
        }
    }

    /// #3992: a payment's "Abbrechen" answers the payment and leaves a waiting sync alone.
    #[test]
    fn cancelling_a_payment_prompt_does_not_stop_a_sync() {
        use sync_flow::Ui;
        let runs = Mutex::new(stop::Runs::default());
        let run = runs.lock().unwrap().add();
        let (tx, payment) = bridge(None);
        let sync_prompt = payment.sync_prompt.clone();
        let (shown, waiting) = on_thread(move || payment.ask_secret("Testbank").is_none());
        shown.recv_timeout(SOON).unwrap();
        assert!(!cancel_prompt(&sync_prompt, &runs, &tx));
        assert!(waiting.recv_timeout(SOON).unwrap());
        assert!(!run.stopped());
    }

    /// #3992: a payment that has the turn but has not rendered yet leaves "Abbrechen" with
    /// the sync's dialog that is still on screen.
    #[test]
    fn cancel_belongs_to_the_dialog_on_screen() {
        use sync_flow::Ui;
        let runs = Mutex::new(stop::Runs::default());
        let run = runs.lock().unwrap().add();
        let (tx, payment) = bridge(None);
        let sync_prompt = payment.sync_prompt.clone();
        sync_prompt.store(true, Ordering::SeqCst);
        let (shown, waiting) = on_thread(move || payment.ask_secret("Testbank"));
        shown.recv_timeout(SOON).unwrap();
        assert!(cancel_prompt(&sync_prompt, &runs, &tx));
        assert!(run.stopped());
        // the payment was not answered and still waits
        assert!(waiting.recv_timeout(Duration::from_millis(200)).is_err());
        tx.send(None).unwrap();
        assert!(waiting.recv_timeout(SOON).unwrap().is_none());
    }

    /// #3992: locked while it waits for another prompt, a run starts nothing.
    #[test]
    fn a_drain_reports_the_stop() {
        let (_tx, payment) = bridge(None);
        let stop = stop::Stop::default();
        let sync = DialogBridge {
            win: Default::default(),
            replies: payment.replies.clone(),
            on_screen: payment.on_screen.clone(),
            sync_prompt: payment.sync_prompt.clone(),
            order: None,
            stop: Some(stop.clone()),
        };
        assert!(sync.drain());
        let _open = payment.replies.lock().unwrap();
        stop.lock();
        assert!(!sync.drain());
    }

    /// #3992: once locked, no connection of the run starts and nothing is logged.
    #[test]
    fn no_connection_starts_after_the_lock() {
        let db = TempDb::new("locked-sync");
        let vault = Vault::open(db.path_string(), vec![7; 32]).unwrap();
        vault.seed_demo_data().unwrap();
        assert!(!vault.list_bank_connections().unwrap().is_empty());
        let logged = || vault.list_sync_log(Default::default()).unwrap().len();
        let before = logged();
        let stop = stop::Stop::default();
        let (_tx, sync) = bridge(Some(stop.clone()));
        stop.lock();
        let status = run_sync(vault.clone(), true, &sync).unwrap();
        // no connection ran, not even one that reports a problem
        assert_eq!(status, "0 Verbindung(en) abgerufen, 0 neue Umsätze.");
        assert_eq!(logged(), before);
        // the next run, with its own signal, fetches again
        let (_tx, sync) = bridge(Some(stop::Stop::default()));
        let status = run_sync(vault.clone(), true, &sync).unwrap();
        assert_ne!(status, "0 Verbindung(en) abgerufen, 0 neue Umsätze.");
    }

    /// A bridge without a window, with "Abbrechen" already clicked once.
    fn bridge_with_a_click() -> (Sender<Option<String>>, DialogBridge) {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(None).unwrap();
        let bridge = DialogBridge {
            win: Default::default(),
            replies: Arc::new(Mutex::new(rx)),
            on_screen: Arc::default(),
            order: None,
            stop: None,
            sync_prompt: Arc::default(),
        };
        (tx, bridge)
    }

    /// #4048, through the real core: cancelled at the login nothing was sent; given up while
    /// the order's approval is open, it may have been given.
    #[test]
    fn a_demo_order_cancelled_during_its_approval_reads_as_unclear() {
        let db = TempDb::new("cancel-approval");
        let vault = demo_vault(&db);
        let start = || {
            let request = demo_request(&vault);
            let session = vault
                .clone()
                .begin_transfer(request, String::new(), true)
                .unwrap();
            CoreTransfer {
                session,
                rt: tokio_runtime().unwrap(),
            }
        };
        let (_tx, at_login) = bridge_with_a_click();
        let result = transfer_flow::drive_transfer(&start(), &at_login);
        assert_eq!(result.unwrap_err(), transfer_flow::CANCELLED_TRANSFER);

        let transfer = start();
        let ui = CancelsTheOrder(transfer.session.clone());
        let result = transfer_flow::drive_transfer(&transfer, &ui);
        assert_eq!(result.unwrap_err(), transfer_flow::APPROVAL_OPEN);
    }

    /// #4048: a click left over from before does not end the next order.
    #[test]
    fn an_old_click_does_not_answer_the_next_order() {
        let db = TempDb::new("old-click");
        let vault = demo_vault(&db);
        let request = demo_request(&vault);
        let (_tx, bridge) = bridge_with_a_click();
        let locked = order_guard::Locked::default();
        let result = run_transfer(vault, true, request, None, "", &bridge, &locked);
        assert!(result.unwrap().starts_with("Überweisung gesendet"));
    }

    /// #4048: the lock ends a prompt that already waits, even when its "cancel" was drained.
    #[test]
    fn a_locked_order_stops_waiting_for_an_answer() {
        use sync_flow::Ui;
        let (tx, rx) = std::sync::mpsc::channel();
        let shared = DialogBridge {
            win: Default::default(),
            replies: Arc::new(Mutex::new(rx)),
            on_screen: Arc::default(),
            order: None,
            stop: None,
            sync_prompt: Arc::default(),
        };
        let mut orders = order_guard::Orders::default();
        let bridge = shared.for_order(&orders.begin(true).unwrap());
        let (shown, waiting) = on_thread(move || bridge.ask_secret("Testbank").is_none());
        shown.recv_timeout(SOON).unwrap();
        orders.lock();
        assert!(waiting.recv_timeout(SOON).unwrap());
        // syncs have no order and keep waiting for their answer
        let (shown, answer) = on_thread(move || shared.ask_secret("Testbank"));
        shown.recv_timeout(SOON).unwrap();
        tx.send(Some("123".into())).unwrap();
        assert_eq!(answer.recv_timeout(SOON).unwrap().unwrap().as_str(), "123");
    }

    /// #4048: a payment's prompt waits while another is open and never takes its answer.
    #[test]
    fn an_answer_goes_to_the_prompt_that_is_open() {
        use sync_flow::Ui;
        let (tx, rx) = std::sync::mpsc::channel();
        let sync = DialogBridge {
            win: Default::default(),
            replies: Arc::new(Mutex::new(rx)),
            on_screen: Arc::default(),
            order: None,
            stop: None,
            sync_prompt: Arc::default(),
        };
        let payment = sync.for_order(&order_guard::Locked::default());
        let pin = |b: DialogBridge| on_thread(move || b.ask_secret("Testbank"));
        let (first_shown, first) = pin(sync);
        first_shown.recv_timeout(SOON).unwrap();
        let (second_shown, second) = pin(payment);
        // no second prompt while the first is open
        assert!(
            second_shown
                .recv_timeout(Duration::from_millis(200))
                .is_err()
        );
        tx.send(Some("111".into())).unwrap();
        assert_eq!(first.recv_timeout(SOON).unwrap().unwrap().as_str(), "111");
        second_shown.recv_timeout(SOON).unwrap();
        tx.send(Some("222".into())).unwrap();
        assert_eq!(second.recv_timeout(SOON).unwrap().unwrap().as_str(), "222");
    }

    /// #4048: once locked, the order is not sent.
    #[test]
    fn a_demo_order_locked_before_sending_is_not_sent() {
        let db = TempDb::new("locked-order");
        let vault = demo_vault(&db);
        let request = demo_request(&vault);
        let before = booked(&vault);
        let mut orders = order_guard::Orders::default();
        let locked = orders.begin(true).unwrap();
        orders.lock();
        let (_tx, bridge) = bridge_with_a_click();
        let result = run_transfer(vault.clone(), true, request, None, "", &bridge, &locked);
        assert_eq!(result.unwrap_err(), transfer_flow::CANCELLED_TRANSFER);
        assert_eq!(booked(&vault), before);
    }

    /// Unique temp database path per run; the file is removed on drop, also after a failed assert.
    /// Declare it before the vault so the vault is dropped (and unlocked) first.
    struct TempDb(std::path::PathBuf);

    impl TempDb {
        fn new(tag: &str) -> Self {
            Self(crate::test_tmp::path(&format!("{tag}.sqlite")))
        }

        fn path_string(&self) -> String {
            self.0.display().to_string()
        }
    }

    impl Drop for TempDb {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
            for suffix in ["-wal", "-shm", "-journal"] {
                let mut side = self.0.clone().into_os_string();
                side.push(suffix);
                let _ = std::fs::remove_file(std::path::PathBuf::from(side));
            }
        }
    }

    #[test]
    fn the_start_line_names_the_vault_without_the_user_name() {
        let line = vault_path_for_log();
        assert!(
            line.ends_with("vault.sqlite") || line.ends_with("demo-vault.sqlite"),
            "unerwartet: {line}"
        );
        // Kein Benutzername in einer Zeile, die mit dem Fehlerbericht reist — auch nicht als
        // Teil eines Ordnerpfads.
        for key in ["USER", "USERNAME", "HOME", "USERPROFILE"] {
            let Ok(value) = std::env::var(key) else {
                continue;
            };
            let name = value.rsplit(['/', '\\']).next().unwrap_or("");
            if name.len() > 2 {
                assert!(!line.contains(name), "{key} steht im Protokollpfad: {line}");
            }
        }
    }

    #[test]
    fn a_panic_while_adding_a_bank_ends_the_wait() {
        let result = run_guarded(Duration::from_secs(5), || -> Result<(), String> {
            panic!("kaputt")
        });
        let err = result.expect_err("ein Panic muss als Fehler zurückkommen");
        assert!(err.contains("Interner Fehler"), "unerwartet: {err}");
    }

    #[test]
    fn an_ordinary_bank_add_error_keeps_its_text_and_has_no_guard_cause() {
        let (result, cause) = run_guarded_traced(Duration::from_secs(5), || {
            Err::<(), _>(ADD_PANIC_MSG.into())
        });
        assert_eq!(result.unwrap_err(), ADD_PANIC_MSG);
        assert_eq!(cause, None);
    }

    #[test]
    fn a_wedged_worker_ends_the_wait_with_a_timeout_message() {
        let started = std::time::Instant::now();
        let (result, cause) = run_guarded_traced(Duration::from_millis(50), || {
            std::thread::sleep(Duration::from_secs(5));
            Ok(())
        });
        let err = result.expect_err("eine Zeitüberschreitung muss als Fehler zurückkommen");
        assert!(err.contains("Zeitüberschreitung"), "unerwartet: {err}");
        assert_eq!(cause, Some("timeout still_running=true"));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn bank_picker_keeps_the_paypal_note_with_the_psd2_option() {
        let (rows, raw) = search_rows("PayPal");
        let row = |mode| {
            let index = raw
                .iter()
                .position(|r| r.as_ref().is_some_and(|bank| bank.mode == mode))
                .unwrap();
            &rows[index]
        };
        assert!(row(BankAccessMode::Psd2).note.contains("Aufladungen"));
        assert!(row(BankAccessMode::OwnApi).note.is_empty());
    }

    #[test]
    fn bank_picker_uses_directory_notes_and_leaves_the_demo_without_one() {
        let (rows, _) = search_rows("C24");
        assert!(rows.iter().any(|r| r.note.contains("Pocket")));
        let (demo, _) = search_rows("");
        assert!(demo[0].note.is_empty());
    }

    #[test]
    fn adding_a_bank_from_the_directory_only_writes_to_the_vault() {
        // Kein Netz, keine Dialoge: „Hinzufügen“ legt die Verbindung nur im Tresor ab. Wer an
        // dieser Stelle steht, steht in der Oberfläche — nicht bei der Bank. Bewusst mit dem
        // ersten Treffer des Verzeichnisses statt mit einer bestimmten Bank.
        let db = TempDb::new("fints-add");
        let vault = Vault::open(db.path_string(), vec![7; 32]).unwrap();
        let (_, raw) = search_rows("Sparkasse");
        let hit = raw
            .first()
            .and_then(|h| h.clone())
            .expect("FinTS-Verzeichnis liefert keine Sparkasse");
        let msg = add_bank(
            &vault,
            Some(&hit),
            "meinlogin",
            history_ui::range_of(history_ui::MAX_INDEX),
        )
        .expect("Einrichten muss durchlaufen");
        assert!(msg.contains(&hit.name), "unerwartet: {msg}");
        let conns = vault.list_bank_connections().unwrap();
        assert_eq!(conns.len(), 1);
        assert_eq!(conns[0].bank_code, hit.blz);
    }

    #[test]
    fn an_unreadable_export_is_logged() {
        let db = TempDb::new("unreadable-export");
        let vault = Vault::open(db.path_string(), vec![5; 32]).unwrap();
        let missing = db.0.with_extension("missing");
        let stop = stop::Stop::default();
        let error = read_export_logged(&vault, 1, &missing, &stop).unwrap_err();
        let log = vault.list_sync_log(Default::default()).unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].outcome, SyncLogOutcome::Error);
        assert_eq!(log[0].message, error);
        // locked: not even the log is written (#3992)
        stop.lock();
        read_export_logged(&vault, 1, &missing, &stop).unwrap_err();
        assert_eq!(vault.list_sync_log(Default::default()).unwrap().len(), 1);
    }

    #[test]
    fn statement_export_preselects_a_working_format() {
        let win = settings_import_ui::tests::test_window();
        let db = TempDb::new("statement-export");
        let vault = Vault::open(db.path_string(), vec![7; 32]).unwrap();
        vault.seed_demo_data().unwrap();
        let export = |format, account| {
            statement_file(
                &vault,
                format,
                account,
                None,
                "2026-01-31",
                Default::default(),
            )
        };

        // The preselected format works without choosing an account first.
        let (_, name) = export(win.get_export_format(), None).unwrap();
        assert!(name.ends_with(".csv"), "{name}");
        // CAMT.053 needs an account; loans and depots have none, so take the first that does.
        let accounts = account_rows(&vault, false).unwrap().0;
        let (xml, name) = accounts
            .iter()
            .find_map(|a| export(1, Some(a.id as i64)).ok())
            .unwrap();
        assert!(name.ends_with(".xml") && xml.contains("camt.053"), "{name}");
        assert!(export(1, None).is_err());
    }

    #[test]
    fn split_rows_show_filtered_share_and_keep_full_amount_private() {
        let db = TempDb::new("split-rows");
        let vault = Vault::open(db.path_string(), vec![7; 32]).unwrap();
        vault.seed_demo_data().unwrap();
        let load = |target| {
            load_rows(&vault, target, ROW_LIMIT, Default::default())
                .unwrap()
                .0
        };
        let rows = load(Target::AllAccounts);
        let full = rows
            .iter()
            .find(|r| r.parts.len() == 2 && r.amount_cents == -8240)
            .unwrap();
        let state = State::default();
        let row = booking_row(&state, full, false);
        assert!(row.split);
        assert_eq!(row.category, "2 Teile");
        assert_eq!(row.amount, "-82,40 €");
        assert!(row.full_amount.is_empty());
        assert!(row.expand_detail.contains("-58,90 € · Supermarkt"));
        assert!(split_lines(full, true).contains("Drogerieartikel"));
        let filtered = load(Target::Category(full.parts[0].category_id.unwrap()));
        let b = filtered.iter().find(|r| r.id == full.id).unwrap();
        let row = booking_row(&state, b, false);
        assert_eq!(row.amount, "-58,90 €");
        assert_eq!(row.full_amount, "von -82,40 €");
        assert_eq!(cockpit::group_by_day(&[b])[0].sum_cents, -5890);
        assert_eq!(daily::inspect(b, false, money).amount, "-82,40 €");
        let hidden = booking_row(&state, b, true);
        assert!(!hidden.split && hidden.expand_detail.is_empty() && hidden.full_amount.is_empty());
        assert_eq!(hidden.amount, daily::MASK);
        assert_eq!(hidden.category, daily::MASK);
    }

    #[test]
    fn demo_vault_has_accounts_and_bookings() {
        let db = TempDb::new("demo");
        let vault = Vault::open(db.path_string(), vec![7; 32]).unwrap();
        vault.seed_demo_data().unwrap();
        let (rows, _) = account_rows(&vault, false).unwrap();
        assert!(!rows.is_empty());
        let first = Target::Account(rows[0].id as i64);
        let none = amount_filter::AmountFilter::default();
        assert!(
            !load_rows(&vault, first, ROW_LIMIT, none)
                .unwrap()
                .0
                .is_empty()
        );
        // All accounts (scope 0) holds at least as many rows as one account.
        let (all, all_balances, _) =
            load_rows(&vault, Target::AllAccounts, ROW_LIMIT, none).unwrap();
        assert!(all.len() >= load_rows(&vault, first, ROW_LIMIT, none).unwrap().0.len());
        // Several accounts never get a balance column (#569).
        assert_eq!(all_balances, daily::Balances::default());
        // Privacy hides balances and the IBAN tail.
        let (hidden, total) = account_rows(&vault, true).unwrap();
        assert!(
            hidden
                .iter()
                .all(|r| r.balance == daily::MASK && r.iban != "•••• 3000")
        );
        assert_eq!(total, daily::MASK);
    }

    #[test]
    fn commit_load_takes_filter_and_drops_marks_of_hidden_rows() {
        let path = crate::test_tmp::path("commit.sqlite");
        let vault = Vault::open(path.display().to_string(), vec![7; 32]).unwrap();
        vault.seed_demo_data().unwrap();
        let none = amount_filter::AmountFilter::default();
        let (rows, balances, _) = load_rows(&vault, Target::AllAccounts, ROW_LIMIT, none).unwrap();
        let kept = rows[0].id;
        let mut st = State::default();
        st.marked.extend([kept, i64::MIN]);
        let income = amount_filter::AmountFilter::parse("", "", 1).unwrap();
        commit_load(&mut st, rows, balances, vec![], Target::AllAccounts, income);
        assert_eq!(st.amount, income);
        assert_eq!(st.marked, std::collections::HashSet::from([kept]));
        // A sidebar change sets the target before the replacement rows arrive.
        st.target = Target::Category(42);
        let (filter, marked) = st.begin_marked_csv_export().unwrap();
        assert_eq!(filter.category_id, None);
        assert_eq!(marked, vec![kept]);
        assert!(st.begin_marked_csv_export().is_none());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn amounts_use_euro_sign_and_german_separators() {
        assert_eq!(money(428050, "EUR"), "4.280,50 €");
        assert_eq!(money(-3999, "EUR"), "-39,99 €");
        assert_eq!(money(-64280, "EUR"), "-642,80 €");
        assert_eq!(money(5, "EUR"), "0,05 €");
        assert_eq!(money(-123456789, "EUR"), "-1.234.567,89 €");
        assert_eq!(money(100, "CHF"), "1,00 CHF");
    }

    #[test]
    fn dates_are_german() {
        assert_eq!(german_date("2026-11-13"), "13.11.2026");
        assert_eq!(german_date("2026-11-13T10:00:00"), "13.11.2026");
        assert_eq!(german_date("13.11.2026"), "13.11.2026");
        assert_eq!(german_date(""), "");
    }

    #[test]
    fn monograms() {
        assert_eq!(monogram("Musterbank Girokonto"), "MG");
        assert_eq!(monogram("Einzeltitel-Depot"), "ED");
        assert_eq!(monogram("Bargeld"), "BA");
        assert_eq!(monogram(""), "•");
    }

    #[test]
    fn iban_is_masked() {
        assert_eq!(mask_iban("DE89 3704 0044 0532 0130 00", ""), "•••• 3000");
        assert_eq!(mask_iban("", ""), "");
    }
}
