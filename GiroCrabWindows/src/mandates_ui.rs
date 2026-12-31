//! Slint wiring of the "Lastschriften & Mandate" dialog (`ui/mandates_dialog.slint`): creditor ID,
//! mandates (form, CSV and pain.008 import, CSV export), the collection run (pain.008 files,
//! "collected" marker), returns and the batch-transfer CSV preview. The pure texts live in
//! `mandates_view.rs`. Every vault call, file dialog and file access runs on a worker thread;
//! results come back through `upgrade_in_event_loop`.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use girocrab_core::Vault;
use girocrab_core::batch_csv::parse_batch_csv;
use girocrab_core::mandates::{
    DebitFile, Mandate, MandateBooking, MandateCsvRow, parse_mandate_csv,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::mandates_view::{self as view, Form, Line, Pick};
use crate::{MainWindow, MandatesState, MdRow, german_date, money, privacy_on};

type VaultSlot = Arc<Mutex<Option<Arc<Vault>>>>;

#[derive(Default)]
struct Ui {
    /// Creditor accounts in the order of the account menu.
    accounts: Vec<i64>,
    mandates: Vec<Mandate>,
    picks: Vec<Pick>,
    csv: Vec<MandateCsvRow>,
    returns: Vec<MandateBooking>,
    /// Files of the last run and its due date, waiting for "als eingezogen markieren".
    files: Vec<DebitFile>,
    due: String,
    armed_delete: Option<i64>,
}

thread_local! {
    static UI: RefCell<Ui> = RefCell::new(Ui::default());
    static SLOT: RefCell<Option<VaultSlot>> = const { RefCell::new(None) };
    /// Counts vault locks. Lives outside `Ui` (which `on_lock` resets) and is never reset, so a
    /// worker result that started before a lock is recognised even after a later unlock.
    static LOCK_EPOCH: Cell<u64> = const { Cell::new(0) };
    /// Workers still running. Outside `Ui` too: a lock does not end them.
    static PENDING: Cell<usize> = const { Cell::new(0) };
}

fn lock_epoch() -> u64 {
    LOCK_EPOCH.with(Cell::get)
}

fn bump_lock_epoch() {
    LOCK_EPOCH.with(|c| c.set(c.get().wrapping_add(1)));
}

fn with_ui<R>(f: impl FnOnce(&mut Ui) -> R) -> R {
    UI.with(|u| f(&mut u.borrow_mut()))
}

fn vault_now() -> Option<Arc<Vault>> {
    SLOT.with(|s| s.borrow().as_ref().and_then(|s| s.lock().unwrap().clone()))
}

mod batch_review;

fn eur(c: i64) -> String {
    money(c, "EUR")
}

fn model(lines: Vec<Line>) -> ModelRc<MdRow> {
    ModelRc::new(VecModel::from(
        lines
            .into_iter()
            .map(|l| MdRow {
                title: l.title.into(),
                detail: l.detail.into(),
                amount: l.amount.into(),
                checked: l.checked,
                negative: l.negative,
                hint: l.hint.into(),
            })
            .collect::<Vec<_>>(),
    ))
}

fn names(items: Vec<String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

/// Closes the dialog and forgets its state when the vault locks.
pub fn on_lock(win: &MainWindow) {
    bump_lock_epoch();
    batch_review::clear();
    let gs = win.global::<MandatesState>();
    gs.set_batch_summary(SharedString::new());
    gs.set_batch_rows(model(Vec::new()));
    win.global::<MandatesState>().set_open(false);
    with_ui(|u| *u = Ui::default());
}

fn account_id(win: &MainWindow) -> Option<i64> {
    let i = usize::try_from(win.global::<MandatesState>().get_acc()).ok()?;
    with_ui(|u| u.accounts.get(i).copied())
}

fn set_status(win: &MainWindow, text: impl Into<SharedString>) {
    win.global::<MandatesState>().set_status(text.into());
}

fn begin_work(win: &MainWindow) {
    PENDING.with(|p| p.set(p.get() + 1));
    win.global::<MandatesState>().set_busy(true);
}

/// Only the last worker frees the buttons: a reload that ends first must not offer "Speichern"
/// while an edit is still running.
fn end_work(win: &MainWindow) {
    let left = PENDING.with(|p| {
        p.set(p.get().saturating_sub(1));
        p.get()
    });
    win.global::<MandatesState>().set_busy(left > 0);
}

/// Runs `work` on a worker thread; `done` and errors are shown on the UI thread.
fn spawn<T: Send + 'static>(
    win: &MainWindow,
    busy_text: &str,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
    done: impl FnOnce(&MainWindow, T) + Send + 'static,
) {
    begin_work(win);
    set_status(win, busy_text);
    let weak = win.as_weak();
    std::thread::spawn(move || {
        let result = work();
        let _ = weak.upgrade_in_event_loop(move |win| {
            end_work(&win);
            match result {
                Ok(v) => done(&win, v),
                Err(e) => set_status(&win, e),
            }
        });
    });
}

// ---- files -------------------------------------------------------------------------------------

#[cfg(windows)]
fn pick_file(title: &str, filter: &str, exts: &[&str]) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(title)
        .add_filter(filter, exts)
        .pick_file()
}

#[cfg(not(windows))]
fn pick_file(_title: &str, _filter: &str, _exts: &[&str]) -> Option<PathBuf> {
    std::env::var_os("GIROCRAB_IMPORT_FILE").map(PathBuf::from)
}

#[cfg(windows)]
fn save_file(title: &str, name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(title)
        .set_file_name(name)
        .save_file()
}

#[cfg(not(windows))]
fn save_file(_title: &str, name: &str) -> Option<PathBuf> {
    std::env::var_os("GIROCRAB_EXPORT_DIR").map(|d| PathBuf::from(d).join(name))
}

#[cfg(windows)]
fn pick_dir(title: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).pick_folder()
}

#[cfg(not(windows))]
fn pick_dir(_title: &str) -> Option<PathBuf> {
    std::env::var_os("GIROCRAB_EXPORT_DIR").map(PathBuf::from)
}

fn read_text(path: &PathBuf) -> Result<String, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("Die Datei konnte nicht gelesen werden: {e}"))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

// ---- rendering (UI thread) -----------------------------------------------------------------------

fn render_mandates(win: &MainWindow) {
    let gs = win.global::<MandatesState>();
    let (lines, summary) = with_ui(|u| {
        (
            u.mandates
                .iter()
                .map(|m| view::mandate_line(m, &eur, &german_date))
                .collect::<Vec<_>>(),
            view::mandates_summary(&u.mandates),
        )
    });
    gs.set_mandates(model(lines));
    gs.set_mandates_summary(summary.into());
}

fn render_picks(win: &MainWindow) {
    let gs = win.global::<MandatesState>();
    let (lines, summary) = with_ui(|u| {
        (
            u.mandates
                .iter()
                .zip(&u.picks)
                .map(|(m, p)| view::pick_line(m, p, &eur, &german_date))
                .collect::<Vec<_>>(),
            view::picks_summary(&u.picks, &eur),
        )
    });
    gs.set_coll_rows(model(lines));
    gs.set_coll_summary(summary.into());
}

fn render_returns(win: &MainWindow) {
    let gs = win.global::<MandatesState>();
    let (lines, summary) = with_ui(|u| {
        (
            u.returns
                .iter()
                .map(|b| {
                    let name = u
                        .mandates
                        .iter()
                        .find(|m| m.id == b.mandate_id)
                        .map_or("", |m| m.debtor_name.as_str());
                    view::booking_line(b, name, &eur, &german_date)
                })
                .collect::<Vec<_>>(),
            view::returns_summary(u.returns.len()),
        )
    });
    gs.set_returns(model(lines));
    gs.set_returns_summary(summary.into());
    gs.set_sel_return(-1);
    gs.set_history(model(Vec::new()));
}

fn render_files(win: &MainWindow) {
    let gs = win.global::<MandatesState>();
    let (lines, ready, summary) = with_ui(|u| {
        let total: i64 = u.files.iter().map(|f| f.total_cents).sum();
        let count: u32 = u.files.iter().map(|f| f.count).sum();
        (
            u.files
                .iter()
                .map(|f| view::file_line(f, &eur))
                .collect::<Vec<_>>(),
            !u.files.is_empty(),
            if u.files.is_empty() {
                String::new()
            } else {
                format!(
                    "{} Dateien gespeichert ({count} Einzüge, {}). Nach dem Einreichen bei der Bank als eingezogen markieren.",
                    u.files.len(),
                    eur(total)
                )
            },
        )
    });
    gs.set_files(model(lines));
    gs.set_files_ready(ready);
    gs.set_files_summary(summary.into());
}

fn set_form(win: &MainWindow, f: &Form, next: String) {
    let gs = win.global::<MandatesState>();
    gs.set_f_name(f.name.clone().into());
    gs.set_f_iban(f.iban.clone().into());
    gs.set_f_bic(f.bic.clone().into());
    gs.set_f_ref(f.reference.clone().into());
    gs.set_f_date(f.date.clone().into());
    gs.set_f_scheme(f.scheme);
    gs.set_f_oneoff(f.one_off);
    gs.set_f_amount(f.amount.clone().into());
    gs.set_f_purpose(f.purpose.clone().into());
    gs.set_f_note(f.note.clone().into());
    gs.set_f_active(f.active);
    gs.set_f_next(next.into());
}

fn blank_form() -> Form {
    Form {
        active: true,
        ..Form::default()
    }
}

fn read_form(win: &MainWindow) -> Form {
    let gs = win.global::<MandatesState>();
    Form {
        name: gs.get_f_name().into(),
        iban: gs.get_f_iban().into(),
        bic: gs.get_f_bic().into(),
        reference: gs.get_f_ref().into(),
        date: gs.get_f_date().into(),
        scheme: gs.get_f_scheme(),
        one_off: gs.get_f_oneoff(),
        amount: gs.get_f_amount().into(),
        purpose: gs.get_f_purpose().into(),
        note: gs.get_f_note().into(),
        active: gs.get_f_active(),
    }
}

fn clear_selection(win: &MainWindow) {
    let gs = win.global::<MandatesState>();
    gs.set_sel_mandate(-1);
    gs.set_delete_armed(false);
    with_ui(|u| u.armed_delete = None);
    set_form(win, &blank_form(), view::sequence_text(false, None));
}

// ---- loading -----------------------------------------------------------------------------------

struct Snap {
    account: i64,
    mandates: Vec<Mandate>,
    creditor: String,
    returns: Vec<MandateBooking>,
}

fn gather(v: &Vault, account: i64) -> Result<Snap, String> {
    let e = |e: girocrab_core::CoreError| e.to_string();
    Ok(Snap {
        account,
        mandates: v.list_mandates(Some(account)).map_err(e)?,
        creditor: v.creditor_id(account).map_err(e)?,
        returns: v.open_mandate_returns(Some(account)).map_err(e)?,
    })
}

/// Fills the dialog, unless another account was chosen meanwhile: that one loads its own data,
/// and "Speichern" would move the mandates of this one to it.
fn apply(win: &MainWindow, snap: Snap) {
    if account_id(win) != Some(snap.account) {
        return;
    }
    with_ui(|u| {
        u.picks = view::picks_of(&snap.mandates);
        u.mandates = snap.mandates;
        u.returns = snap.returns;
        u.files.clear();
        u.csv.clear();
    });
    let gs = win.global::<MandatesState>();
    gs.set_creditor_id(snap.creditor.into());
    gs.set_csv_rows(model(Vec::new()));
    gs.set_csv_summary(SharedString::new());
    gs.set_csv_ready(false);
    gs.set_sel_coll(-1);
    clear_selection(win);
    render_mandates(win);
    render_picks(win);
    render_returns(win);
    render_files(win);
}

const LOADING: &str = "Wird geladen …";

/// Shows loaded data. Only its own text goes: an edit may have ended meanwhile and said something.
fn show_loaded(win: &MainWindow, snap: Snap) {
    apply(win, snap);
    if win.global::<MandatesState>().get_status() == LOADING {
        set_status(win, SharedString::new());
    }
}

fn load(win: &MainWindow, v: &Arc<Vault>) {
    let Some(account) = account_id(win) else {
        set_status(win, "Kein Konto vorhanden.");
        return;
    };
    let v = v.clone();
    spawn(win, LOADING, move || gather(&v, account), show_loaded);
}

/// Runs an edit on a worker thread, then reloads the dialog and what shows mandates behind it.
fn job(
    win: &MainWindow,
    v: &Arc<Vault>,
    busy: &str,
    f: impl FnOnce(&Vault) -> Result<String, String> + Send + 'static,
) {
    let Some(account) = account_id(win) else {
        return;
    };
    let (v, shown) = (v.clone(), v.clone());
    spawn(
        win,
        busy,
        move || Ok(f(&v).map(|status| (status, gather(&v, account)))),
        move |win, edited| show_edit(win, &shown, edited),
    );
}

/// Shows how an edit ended: its status with the reloaded dialog, or its error.
fn show_edit(
    win: &MainWindow,
    v: &Arc<Vault>,
    edited: Result<(String, Result<Snap, String>), String>,
) {
    // Locked meanwhile: nothing of that vault may come back, error texts included.
    if !crate::is_current(v) {
        return;
    }
    let (status, snap) = match edited {
        Ok(stored) => stored,
        Err(e) => return set_status(win, e),
    };
    match snap {
        Ok(snap) => {
            apply(win, snap);
            set_status(win, status);
        }
        // The edit is stored: what it has to say must not get lost.
        Err(e) => set_status(win, format!("{status} {e}")),
    }
    crate::views_ui::mandates_changed(win, v);
}

fn blocked(win: &MainWindow) -> bool {
    win.global::<MandatesState>().get_busy()
}

/// Marks the mandates of `files` as collected. The core also switches off those whose final
/// collection (`FNAL`) this was, and stores all of it or nothing: after an error the files stay in
/// the dialog and can be marked again.
fn mark_collected(v: &Vault, files: Vec<DebitFile>, due: String) -> Result<String, String> {
    let n: usize = files.iter().map(|f| f.mandate_ids.len()).sum();
    v.mark_files_collected(files, due)
        .map_err(|e| e.to_string())?;
    Ok(format!("{n} Mandate als eingezogen markiert."))
}

// ---- wiring ------------------------------------------------------------------------------------

pub fn wire(win: &MainWindow, slot: VaultSlot) {
    SLOT.with(|s| *s.borrow_mut() = Some(slot));
    win.global::<MandatesState>().set_scheme_names(names(
        view::SCHEME_NAMES.iter().map(|s| s.to_string()).collect(),
    ));
    wire_open(win);
    wire_mandates(win);
    wire_import_export(win);
    wire_collection(win);
    wire_returns(win);
    wire_batch(win);
}

fn wire_open(win: &MainWindow) {
    let gs = win.global::<MandatesState>();

    let weak = win.as_weak();
    gs.on_request(move || {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_now()) else {
            return;
        };
        if privacy_on(&win) {
            return;
        }
        let gs = win.global::<MandatesState>();
        gs.set_status(SharedString::new());
        gs.set_tab(0);
        gs.set_open(true);
        begin_work(&win);
        let weak = win.as_weak();
        std::thread::spawn(move || {
            let accounts = v.list_accounts().map_err(|e| e.to_string());
            let _ = weak.upgrade_in_event_loop(move |win| {
                end_work(&win);
                match accounts {
                    Ok(list) if !list.is_empty() => {
                        let labels = list
                            .iter()
                            .map(|a| {
                                if a.iban.is_empty() {
                                    a.name.clone()
                                } else {
                                    format!("{} ({})", a.name, a.iban)
                                }
                            })
                            .collect();
                        with_ui(|u| u.accounts = list.iter().map(|a| a.id).collect());
                        let gs = win.global::<MandatesState>();
                        gs.set_acc_names(names(labels));
                        gs.set_acc(0);
                        if let Some(v) = vault_now() {
                            load(&win, &v);
                        }
                    }
                    Ok(_) => set_status(&win, "Kein Konto vorhanden."),
                    Err(e) => set_status(&win, e),
                }
            });
        });
    });

    let weak = win.as_weak();
    gs.on_account_changed(move |_| {
        if let (Some(win), Some(v)) = (weak.upgrade(), vault_now()) {
            load(&win, &v);
        }
    });

    let weak = win.as_weak();
    gs.on_tab_changed(move |_| {
        if let Some(win) = weak.upgrade() {
            set_status(&win, SharedString::new());
        }
    });

    let weak = win.as_weak();
    gs.on_creditor_save(move || {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_now()) else {
            return;
        };
        let Some(account) = account_id(&win) else {
            return;
        };
        if blocked(&win) {
            return;
        }
        let id = win.global::<MandatesState>().get_creditor_id().to_string();
        spawn(
            &win,
            "Wird gespeichert …",
            move || {
                v.set_creditor_id(account, id).map_err(|e| e.to_string())?;
                v.creditor_id(account).map_err(|e| e.to_string())
            },
            |win, stored| {
                let gs = win.global::<MandatesState>();
                gs.set_creditor_id(stored.into());
                gs.set_status("Gläubiger-ID gespeichert.".into());
            },
        );
    });

    let weak = win.as_weak();
    gs.on_creditor_suggest(move || {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_now()) else {
            return;
        };
        if blocked(&win) {
            return;
        }
        spawn(
            &win,
            "Wird ermittelt …",
            move || v.suggested_creditor_id().map_err(|e| e.to_string()),
            |win, id| {
                let gs = win.global::<MandatesState>();
                if id.is_empty() {
                    gs.set_status("Kein Vorschlag vorhanden.".into());
                } else {
                    gs.set_creditor_id(id.into());
                    gs.set_status("Vorschlag eingetragen – mit „Speichern“ übernehmen.".into());
                }
            },
        );
    });
}

fn wire_mandates(win: &MainWindow) {
    let gs = win.global::<MandatesState>();

    let weak = win.as_weak();
    gs.on_mandate_select(move |i| {
        let Some(win) = weak.upgrade() else { return };
        let Some(m) = usize::try_from(i)
            .ok()
            .and_then(|i| with_ui(|u| u.mandates.get(i).cloned()))
        else {
            return;
        };
        let gs = win.global::<MandatesState>();
        gs.set_sel_mandate(i);
        gs.set_delete_armed(false);
        with_ui(|u| u.armed_delete = None);
        set_form(
            &win,
            &view::form_of(&m, &german_date),
            view::sequence_text(m.one_off, m.last_collected.as_deref()),
        );
    });

    let weak = win.as_weak();
    gs.on_mandate_new(move || {
        if let Some(win) = weak.upgrade() {
            clear_selection(&win);
        }
    });

    let weak = win.as_weak();
    gs.on_form_changed(move || {
        let Some(win) = weak.upgrade() else { return };
        let gs = win.global::<MandatesState>();
        let last = usize::try_from(gs.get_sel_mandate())
            .ok()
            .and_then(|i| with_ui(|u| u.mandates.get(i).and_then(|m| m.last_collected.clone())));
        gs.set_f_next(view::sequence_text(gs.get_f_oneoff(), last.as_deref()).into());
    });

    let weak = win.as_weak();
    gs.on_mandate_save(move || {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_now()) else {
            return;
        };
        let Some(account) = account_id(&win) else {
            return;
        };
        if blocked(&win) {
            return;
        }
        let input = match view::form_input(account, &read_form(&win)) {
            Ok(i) => i,
            Err(e) => return set_status(&win, e),
        };
        let id = usize::try_from(win.global::<MandatesState>().get_sel_mandate())
            .ok()
            .and_then(|i| with_ui(|u| u.mandates.get(i).map(|m| m.id)));
        job(&win, &v, "Wird gespeichert …", move |v| {
            let m = v.save_mandate(id, input).map_err(|e| e.to_string())?;
            Ok(format!("Mandat „{}“ gespeichert.", m.reference))
        });
    });

    let weak = win.as_weak();
    gs.on_mandate_delete(move || {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_now()) else {
            return;
        };
        if blocked(&win) {
            return;
        }
        let Some(id) = usize::try_from(win.global::<MandatesState>().get_sel_mandate())
            .ok()
            .and_then(|i| with_ui(|u| u.mandates.get(i).map(|m| m.id)))
        else {
            return;
        };
        if with_ui(|u| u.armed_delete) != Some(id) {
            with_ui(|u| u.armed_delete = Some(id));
            win.global::<MandatesState>().set_delete_armed(true);
            set_status(
                &win,
                "Zum Löschen erneut klicken. Bereits eingereichte Einzüge bleiben in den Umsätzen.",
            );
            return;
        }
        job(&win, &v, "Wird gelöscht …", move |v| {
            v.delete_mandate(id).map_err(|e| e.to_string())?;
            Ok("Mandat gelöscht.".to_string())
        });
    });
}

fn wire_import_export(win: &MainWindow) {
    let gs = win.global::<MandatesState>();

    let weak = win.as_weak();
    gs.on_csv_import(move || {
        let Some(win) = weak.upgrade() else { return };
        if blocked(&win) {
            return;
        }
        spawn(
            &win,
            "Datei wird gelesen …",
            || {
                let path = pick_file("Mandate importieren", "CSV", &["csv", "txt"])
                    .ok_or("Kein Import gewählt.")?;
                Ok(parse_mandate_csv(read_text(&path)?))
            },
            |win, imp| {
                let summary = view::csv_summary(&imp.rows, &imp.problems);
                let lines: Vec<Line> = imp.rows.iter().map(|r| view::csv_line(r, &eur)).collect();
                let ready = imp.rows.iter().any(|r| r.errors.is_empty());
                with_ui(|u| u.csv = imp.rows);
                let gs = win.global::<MandatesState>();
                gs.set_csv_rows(model(lines));
                gs.set_csv_summary(summary.into());
                gs.set_csv_ready(ready);
                gs.set_status(SharedString::new());
            },
        );
    });

    let weak = win.as_weak();
    gs.on_csv_apply(move || {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_now()) else {
            return;
        };
        let Some(account) = account_id(&win) else {
            return;
        };
        if blocked(&win) {
            return;
        }
        let rows = with_ui(|u| u.csv.clone());
        job(&win, &v, "Mandate werden importiert …", move |v| {
            let r = v
                .import_mandate_rows(account, rows)
                .map_err(|e| e.to_string())?;
            Ok(view::import_summary(&r))
        });
    });

    let weak = win.as_weak();
    gs.on_csv_edit(move |i| {
        let Some(win) = weak.upgrade() else { return };
        let Some(row) = usize::try_from(i)
            .ok()
            .and_then(|i| with_ui(|u| u.csv.get(i).cloned()))
        else {
            return;
        };
        let gs = win.global::<MandatesState>();
        gs.set_sel_mandate(-1);
        set_form(
            &win,
            &view::form_of_csv(&row, &german_date),
            view::sequence_text(row.one_off, None),
        );
        gs.set_status("Zeile in das Formular geladen – korrigieren und speichern.".into());
    });

    let weak = win.as_weak();
    gs.on_csv_export(move || {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_now()) else {
            return;
        };
        let Some(account) = account_id(&win) else {
            return;
        };
        if blocked(&win) {
            return;
        }
        spawn(
            &win,
            "Wird exportiert …",
            move || {
                let text = v.export_mandates_csv(account).map_err(|e| e.to_string())?;
                let path = save_file("Mandate exportieren", "mandate.csv")
                    .ok_or("Kein Export gewählt.")?;
                std::fs::write(&path, text)
                    .map_err(|e| format!("Die Datei konnte nicht geschrieben werden: {e}"))?;
                Ok(path)
            },
            |win, path| set_status(win, format!("Mandate exportiert: {}", path.display())),
        );
    });

    let weak = win.as_weak();
    gs.on_pain_import(move || {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_now()) else {
            return;
        };
        let Some(account) = account_id(&win) else {
            return;
        };
        if blocked(&win) {
            return;
        }
        job(&win, &v, "Datei wird importiert …", move |v| {
            let path = pick_file("pain.008 importieren", "pain.008", &["xml"])
                .ok_or("Kein Import gewählt.")?;
            let r = v
                .import_pain008(account, read_text(&path)?)
                .map_err(|e| e.to_string())?;
            Ok(view::import_summary(&r))
        });
    });
}

/// Writes the editor fields (amount, purpose, last) of the selected mandate into
/// its collection pick and redraws the list. Nothing selected: nothing to commit.
fn commit_coll_edit(win: &MainWindow) -> Result<(), SharedString> {
    let gs = win.global::<MandatesState>();
    let Ok(i) = usize::try_from(gs.get_sel_coll()) else {
        return Ok(());
    };
    let cents = view::parse_amount(gs.get_c_amount().as_str())?;
    let purpose = gs.get_c_purpose().to_string();
    let last = gs.get_c_last();
    with_ui(|u| {
        if let Some(p) = u.picks.get_mut(i) {
            p.amount_cents = cents;
            p.purpose = purpose;
            p.last = last;
        }
    });
    render_picks(win);
    Ok(())
}

fn wire_collection(win: &MainWindow) {
    let gs = win.global::<MandatesState>();

    let weak = win.as_weak();
    gs.on_coll_toggle(move |i| {
        let Some(win) = weak.upgrade() else { return };
        if let Ok(i) = usize::try_from(i) {
            with_ui(|u| {
                if let Some(p) = u.picks.get_mut(i) {
                    p.checked = !p.checked;
                }
            });
        }
        render_picks(&win);
    });

    let weak = win.as_weak();
    gs.on_coll_select(move |i| {
        let Some(win) = weak.upgrade() else { return };
        let Some(p) = usize::try_from(i)
            .ok()
            .and_then(|i| with_ui(|u| u.picks.get(i).cloned()))
        else {
            return;
        };
        let gs = win.global::<MandatesState>();
        gs.set_sel_coll(i);
        gs.set_c_amount(if p.amount_cents > 0 {
            format!("{:.2}", p.amount_cents as f64 / 100.0)
                .replace('.', ",")
                .into()
        } else {
            SharedString::new()
        });
        gs.set_c_purpose(p.purpose.into());
        gs.set_c_last(p.last);
    });

    let weak = win.as_weak();
    gs.on_coll_edit_apply(move || {
        let Some(win) = weak.upgrade() else { return };
        match commit_coll_edit(&win) {
            Ok(()) => set_status(&win, SharedString::new()),
            Err(e) => set_status(&win, e),
        }
    });

    let weak = win.as_weak();
    gs.on_coll_all(move |on| {
        let Some(win) = weak.upgrade() else { return };
        with_ui(|u| view::check_all(&mut u.picks, &u.mandates, on));
        render_picks(&win);
    });

    let weak = win.as_weak();
    gs.on_coll_build(move || {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_now()) else {
            return;
        };
        let Some(account) = account_id(&win) else {
            return;
        };
        if blocked(&win) {
            return;
        }
        // The amount, purpose and "last" box of the selected mandate may still hold
        // typed values that "Übernehmen" has not committed: the file must contain
        // what the editor shows, not the previous amount.
        if let Err(e) = commit_coll_edit(&win) {
            return set_status(&win, e);
        }
        let due = match view::parse_date(win.global::<MandatesState>().get_c_date().as_str()) {
            Ok(d) => d,
            Err(e) => return set_status(&win, e),
        };
        let items = match view::collection_items(&with_ui(|u| u.picks.clone())) {
            Ok(i) => i,
            Err(e) => return set_status(&win, e),
        };
        let due_saved = due.clone();
        spawn(
            &win,
            "Dateien werden erzeugt …",
            move || {
                let files = v
                    .build_collection_files(account, items, due)
                    .map_err(|e| e.to_string())?;
                let dir =
                    pick_dir("Ordner für die Lastschrift-Dateien").ok_or("Kein Ordner gewählt.")?;
                for f in &files {
                    let path = dir.join(view::safe_file_name(&f.file_name));
                    std::fs::write(&path, &f.xml)
                        .map_err(|e| format!("Die Datei konnte nicht geschrieben werden: {e}"))?;
                }
                Ok(files)
            },
            move |win, files| {
                with_ui(|u| {
                    u.files = files;
                    u.due = due_saved;
                });
                render_files(win);
                set_status(win, SharedString::new());
            },
        );
    });

    let weak = win.as_weak();
    gs.on_coll_mark(move || {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_now()) else {
            return;
        };
        if blocked(&win) {
            return;
        }
        let (files, due) = with_ui(|u| (u.files.clone(), u.due.clone()));
        if files.is_empty() {
            return;
        }
        job(&win, &v, "Wird gespeichert …", move |v| {
            mark_collected(v, files, due)
        });
    });
}

fn wire_returns(win: &MainWindow) {
    let gs = win.global::<MandatesState>();

    let weak = win.as_weak();
    gs.on_return_select(move |i| {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_now()) else {
            return;
        };
        let Some(id) = usize::try_from(i)
            .ok()
            .and_then(|i| with_ui(|u| u.returns.get(i).map(|b| b.mandate_id)))
        else {
            return;
        };
        win.global::<MandatesState>().set_sel_return(i);
        let name = with_ui(|u| {
            u.mandates
                .iter()
                .find(|m| m.id == id)
                .map(|m| m.debtor_name.clone())
                .unwrap_or_default()
        });
        spawn(
            &win,
            "Wird geladen …",
            move || v.mandate_bookings(id).map_err(|e| e.to_string()),
            move |win, list| {
                let lines = list
                    .iter()
                    .map(|b| view::booking_line(b, &name, &eur, &german_date))
                    .collect();
                let gs = win.global::<MandatesState>();
                gs.set_history(model(lines));
                gs.set_status(SharedString::new());
            },
        );
    });

    let weak = win.as_weak();
    gs.on_return_ack(move || {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_now()) else {
            return;
        };
        if blocked(&win) {
            return;
        }
        let Some(id) = usize::try_from(win.global::<MandatesState>().get_sel_return())
            .ok()
            .and_then(|i| with_ui(|u| u.returns.get(i).map(|b| b.mandate_id)))
        else {
            return;
        };
        job(&win, &v, "Wird gespeichert …", move |v| {
            v.acknowledge_mandate_returns(id)
                .map_err(|e| e.to_string())?;
            Ok("Rücklastschriften als gesehen markiert.".to_string())
        });
    });

    let weak = win.as_weak();
    gs.on_returns_refresh(move || {
        if let (Some(win), Some(v)) = (weak.upgrade(), vault_now())
            && !blocked(&win)
        {
            load(&win, &v);
        }
    });
}

/// Statustext, wenn Import oder Zeilenauswahl der Sammelüberweisung im Privatmodus gesperrt sind.
const BATCH_PRIVACY_BLOCKED: &str =
    "Im Privatmodus gesperrt – Privatmodus beenden, um die Sammelüberweisung zu prüfen.";

fn wire_batch(win: &MainWindow) {
    let weak = win.as_weak();
    win.global::<MandatesState>().on_batch_import(move || {
        let Some(win) = weak.upgrade() else { return };
        if blocked(&win) {
            return;
        }
        if privacy_on(&win) {
            return set_status(&win, BATCH_PRIVACY_BLOCKED);
        }
        let epoch = lock_epoch();
        spawn(
            &win,
            "Datei wird gelesen …",
            || {
                let path = pick_file("Sammelüberweisung (CSV)", "CSV", &["csv", "txt"])
                    .ok_or("Keine Datei gewählt.")?;
                Ok(parse_batch_csv(read_text(&path)?))
            },
            move |win, imp| {
                // The vault was locked while the file was read: drop the result.
                if epoch != lock_epoch() {
                    return;
                }
                batch_review::start(imp);
                render_batch(win);
                win.global::<MandatesState>()
                    .set_status(SharedString::new());
            },
        );
    });
    let weak = win.as_weak();
    win.global::<MandatesState>().on_batch_toggle(move |i| {
        let Some(win) = weak.upgrade() else { return };
        if privacy_on(&win) {
            set_status(&win, BATCH_PRIVACY_BLOCKED);
        } else if !blocked(&win)
            && let Ok(i) = usize::try_from(i)
        {
            batch_review::toggle(i);
        }
        // Immer neu zeichnen, auch wenn der Klick gesperrt war: das CheckBox-Element
        // hat sich beim Klick selbst umgeschaltet und muss auf das Modell zurück.
        render_batch(&win);
    });
}

/// Zeigt Zusammenfassung und Zeilen; im Privatmodus verdeckt. Ohne geladene Prüfung wirkungslos.
pub(crate) fn render_batch(win: &MainWindow) {
    let private = privacy_on(win);
    let shown = batch_review::with(|r| {
        (
            batch_review::summary(r, private, &money),
            batch_review::lines(r, private, &money),
        )
    });
    if let Some((summary, rows)) = shown {
        let gs = win.global::<MandatesState>();
        gs.set_batch_summary(summary.into());
        gs.set_batch_rows(model(rows));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_invalidates_captured_epoch() {
        let captured = lock_epoch();
        assert_eq!(captured, lock_epoch());
        bump_lock_epoch();
        assert_ne!(captured, lock_epoch());
    }

    #[test]
    fn lock_then_unlock_does_not_restore_epoch() {
        let captured = lock_epoch();
        bump_lock_epoch();
        bump_lock_epoch();
        assert_ne!(captured, lock_epoch());
    }

    #[test]
    fn epoch_survives_ui_reset() {
        let captured = lock_epoch();
        bump_lock_epoch();
        with_ui(|u| *u = Ui::default());
        assert_ne!(captured, lock_epoch());
    }

    /// Four mandates of one account and the files of a run in which every one is ticked as its last
    /// collection, except "M-RCUR". Collected before: "M-FNAL" and "M-RCUR".
    fn run_due(days_from_today: i64) -> (Arc<Vault>, Vec<DebitFile>, String) {
        use girocrab_core::mandates::{CollectionItem, MandateInput, MandateScheme};
        let path = crate::test_tmp::path("mandates.sqlite");
        let v = Vault::open(path.display().to_string(), vec![7; 32]).unwrap();
        v.seed_demo_data().unwrap();
        for m in v.list_mandates(None).unwrap() {
            v.delete_mandate(m.id).unwrap();
        }
        let account_id = v.list_accounts().unwrap()[0].id;
        v.set_creditor_id(account_id, "DE98ZZZ09999999999".into())
            .unwrap();
        let mut items = Vec::new();
        for reference in ["M-FNAL", "M-RCUR", "M-FRST", "M-OOFF"] {
            let input = MandateInput {
                account_id,
                debtor_name: format!("Zahler {reference}"),
                debtor_iban: "DE02120300000000202051".into(),
                debtor_bic: String::new(),
                reference: reference.into(),
                signed_date: "2026-01-02".into(),
                scheme: MandateScheme::Core,
                one_off: reference == "M-OOFF",
                default_amount_cents: 1500,
                default_purpose: "Beitrag".into(),
                note: "Notiz".into(),
                active: true,
            };
            let mut item = CollectionItem {
                mandate_id: v.save_mandate(None, input).unwrap().id,
                amount_cents: 1500,
                purpose: String::new(),
                last_collection: false,
            };
            if matches!(reference, "M-FNAL" | "M-RCUR") {
                let day = || "2026-01-05".to_string();
                let earlier = v.build_collection_files(account_id, vec![item.clone()], day());
                v.mark_files_collected(earlier.unwrap(), day()).unwrap();
            }
            item.last_collection = reference != "M-RCUR";
            items.push(item);
        }
        let today = jiff::Timestamp::now().to_zoned_datetime(jiff::tz::TimeZone::system());
        let due = today
            .date()
            .saturating_add(jiff::Span::new().days(days_from_today))
            .to_string();
        let files = v
            .build_collection_files(account_id, items, due.clone())
            .unwrap();
        assert_eq!(files.len(), 4);
        (v, files, due)
    }

    /// Reference, active, ticked by itself: what the "Mandate" and "Einzug" tabs show after the
    /// reload that follows every edit.
    fn shown(v: &Vault) -> Vec<(String, bool, bool)> {
        let account = v.list_accounts().unwrap()[0].id;
        let mandates = gather(v, account).unwrap().mandates;
        let picks = view::picks_of(&mandates);
        let mut rows: Vec<_> = mandates
            .iter()
            .zip(&picks)
            .map(|(m, p)| (m.reference.clone(), m.active, p.checked))
            .collect();
        rows.sort();
        rows
    }

    fn row(reference: &str, active: bool, ticked: bool) -> (String, bool, bool) {
        (reference.into(), active, ticked)
    }

    #[test]
    fn only_a_final_collection_ends_the_mandate() {
        // due yesterday: the date alone no longer keeps a mandate from being ticked
        let (v, files, due) = run_due(-1);
        let status = mark_collected(&v, files, due).unwrap();
        assert_eq!(status, "4 Mandate als eingezogen markiert.");
        assert_eq!(
            shown(&v),
            [
                row("M-FNAL", false, false),
                row("M-FRST", true, true),
                // used up: the core refuses another collection
                row("M-OOFF", true, false),
                row("M-RCUR", true, true),
            ]
        );
        // switching off changes nothing else
        let all = v.list_mandates(None).unwrap();
        let ended = all.iter().find(|m| m.reference == "M-FNAL").unwrap();
        assert_eq!(ended.debtor_name, "Zahler M-FNAL");
        assert_eq!(ended.default_amount_cents, 1500);
        assert_eq!(ended.note, "Notiz");
    }

    /// Date of the last collection and active, by reference: what marking stores.
    fn stored(v: &Vault) -> Vec<(String, Option<String>, bool)> {
        let mut all = v.list_mandates(None).unwrap();
        all.sort_by(|a, b| a.reference.cmp(&b.reference));
        let state = |m: Mandate| (m.reference, m.last_collected, m.active);
        all.into_iter().map(state).collect()
    }

    #[test]
    fn nothing_is_saved_when_a_mandate_is_gone() {
        let (v, files, due) = run_due(-1);
        // written and switched off before the core gets to the missing one
        assert_eq!(files[0].sequence, "FNAL");
        v.delete_mandate(files[3].mandate_ids[0]).unwrap();
        let before = stored(&v);
        assert_eq!(before.len(), 3);
        let e = mark_collected(&v, files, due).unwrap_err();
        assert!(e.contains("Das Mandat gibt es nicht mehr."), "{e}");
        assert_eq!(stored(&v), before);
    }

    /// The session is one per process: tests that set it take turns.
    static SESSION_TURN: Mutex<()> = Mutex::new(());

    #[test]
    fn after_a_failed_save_the_same_files_can_be_marked_again() {
        use std::sync::atomic::Ordering;
        let _turn = SESSION_TURN.lock().unwrap();
        let win = crate::settings_import_ui::tests::test_window();
        let gs = win.global::<MandatesState>();
        let (v, files, due) = run_due(-1);
        let account = v.list_accounts().unwrap()[0].id;
        with_ui(|u| u.accounts = vec![account]);
        gs.set_acc(0);
        apply(&win, gather(&v, account).unwrap());
        with_ui(|u| u.files = files);
        render_files(&win);
        crate::SESSION.store(crate::session_id(&v), Ordering::SeqCst);
        // what "Als eingezogen markieren" does, without its thread
        let mark = |due: &str| {
            let edited = mark_collected(&v, with_ui(|u| u.files.clone()), due.into());
            let edited = edited.map(|status| (status, gather(&v, account)));
            show_edit(&win, &v, edited);
        };
        let before = stored(&v);

        mark("kein Datum");
        let status = gs.get_status();
        assert!(status.contains("Fälligkeitsdatum ist ungültig"), "{status}");
        assert_eq!(stored(&v), before);
        assert!(gs.get_files_ready());
        assert_eq!(with_ui(|u| u.files.len()), 4);

        mark(&due);
        assert_eq!(gs.get_status(), "4 Mandate als eingezogen markiert.");
        assert!(!gs.get_files_ready());
        let ended = with_ui(|u| u.mandates.iter().filter(|m| !m.active).count());
        assert_eq!(ended, 1);
        crate::SESSION.store(0, Ordering::SeqCst);
    }

    #[test]
    fn only_the_last_worker_frees_the_buttons() {
        let win = crate::settings_import_ui::tests::test_window();
        let busy = || win.global::<MandatesState>().get_busy();
        begin_work(&win); // an edit
        begin_work(&win); // another account is chosen and loads
        end_work(&win);
        assert!(busy());
        end_work(&win);
        assert!(!busy());
    }

    #[test]
    fn a_result_is_shown_only_for_the_chosen_account() {
        let win = crate::settings_import_ui::tests::test_window();
        let (v, ..) = run_due(-1);
        let gs = win.global::<MandatesState>();
        let account = v.list_accounts().unwrap()[0].id;
        with_ui(|u| u.accounts = vec![account, account + 1]);
        let shown = || with_ui(|u| u.mandates.len());
        gs.set_acc(1);
        set_status(&win, "Achtung");
        show_loaded(&win, gather(&v, account).unwrap());
        assert_eq!(shown(), 0);
        gs.set_acc(0);
        show_loaded(&win, gather(&v, account).unwrap());
        assert_eq!(shown(), 4);
        // loading takes away its own text, not that of an edit
        assert_eq!(gs.get_status(), "Achtung");
        set_status(&win, LOADING);
        show_loaded(&win, gather(&v, account).unwrap());
        assert_eq!(gs.get_status(), "");
    }

    #[test]
    fn an_edit_keeps_its_status_without_a_reload_and_is_silent_after_a_lock() {
        use std::sync::atomic::Ordering;
        let _turn = SESSION_TURN.lock().unwrap();
        let win = crate::settings_import_ui::tests::test_window();
        let (v, ..) = run_due(-1);
        let status = || win.global::<MandatesState>().get_status();
        let stored = || Ok(("Gespeichert.".into(), Err("Lesefehler.".into())));
        show_edit(&win, &v, stored());
        show_edit(&win, &v, Err("Fehler.".into()));
        assert_eq!(status(), "");
        crate::SESSION.store(crate::session_id(&v), Ordering::SeqCst);
        show_edit(&win, &v, stored());
        assert_eq!(status(), "Gespeichert. Lesefehler.");
        show_edit(&win, &v, Err("Fehler.".into()));
        assert_eq!(status(), "Fehler.");
        crate::SESSION.store(0, Ordering::SeqCst);
    }

    #[test]
    fn duplicates_count_only_repeats() {
        let k = |s: &str| s.to_string();
        assert_eq!(batch_review::repeats([k("a"), k("b")]), 0);
        assert_eq!(batch_review::repeats([k("a"), k("a")]), 1);
        assert_eq!(batch_review::repeats([k("a"), k("b"), k("a"), k("a")]), 2);
        assert_eq!(batch_review::repeats([k("a"), k("b"), k("b"), k("a")]), 2);
    }

    #[test]
    fn duplicates_empty_input() {
        assert_eq!(batch_review::repeats(Vec::<String>::new()), 0);
    }
}
