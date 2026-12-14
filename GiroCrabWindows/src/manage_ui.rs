//! Slint wiring for account / category management, About and the keyboard shortcuts.
//! The decisions live in `manage.rs` (unit-tested); this file only moves values between the
//! window and the vault. The core calls are single SQL statements, so they run on the UI thread;
//! only the category reorder (a transaction over all siblings) runs on a worker thread.

use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use girocrab_core::{Category, CategoryRoleChoice, Vault};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::manage::{self, Command, Context, DeleteGate, Modal, Modals};
use crate::{CategoryRow, MainWindow, VERSION, hex_color, nav, show};

type VaultSlot = Arc<Mutex<Option<Arc<Vault>>>>;

#[derive(Default)]
struct Ui {
    palette: Vec<String>,
    categories: Vec<Category>,
    /// The role list shown for the selected category (#931), as the core built it.
    role_choices: Vec<CategoryRoleChoice>,
    account_gate: DeleteGate,
    category_gate: DeleteGate,
    /// A reorder is being written; further ▲/▼ clicks are ignored until it is back.
    moving: bool,
}

/// `(id, parent_id)` in tree order, the input of `nav::move_category`.
fn sibling_order(cats: &[Category]) -> Vec<(i64, Option<i64>)> {
    cats.iter().map(|c| (c.id, c.parent_id)).collect()
}

/// Enables ▲/▼ only when the selected category has a sibling in that direction.
fn set_move_buttons(win: &MainWindow, order: &[(i64, Option<i64>)], selected: Option<i64>) {
    let can = |delta| selected.is_some_and(|id| nav::move_category(order, id, delta).is_some());
    win.set_cat_can_up(can(-1));
    win.set_cat_can_down(can(1));
}

mod category_copy;

thread_local! {
    static UI: RefCell<Ui> = RefCell::new(Ui::default());
}

fn with_ui<R>(f: impl FnOnce(&mut Ui) -> R) -> R {
    UI.with(|u| f(&mut u.borrow_mut()))
}

/// Gives the shortcut scope the keyboard focus again (a closed dialog or the unlock button took
/// it with them). Deferred one tick: the element that held the focus is destroyed after the call.
/// Checked again when the timer fires: a refresh from an older offline save must not pull the
/// focus out of a dialog that was opened meanwhile.
pub fn refocus_later(win: &MainWindow) {
    let weak = win.as_weak();
    slint::Timer::single_shot(Duration::from_millis(50), move || {
        if let Some(win) = weak.upgrade()
            && may_refocus(win.get_offline_open() || win.get_cat_open())
        {
            win.invoke_refocus();
        }
    });
}

/// Whether a deferred refocus may take the focus: not while a dialog that stays open after a
/// save holds the focus (offline booking draft, category editor).
pub(crate) fn may_refocus(dialog_open: bool) -> bool {
    !dialog_open
}

fn vault_of(slot: &VaultSlot) -> Option<Arc<Vault>> {
    slot.lock().unwrap().clone()
}

fn selected_account(win: &MainWindow) -> Option<i64> {
    Some(win.get_selected() as i64).filter(|s| *s > 0)
}

fn reload_all(win: &MainWindow, v: &Arc<Vault>) {
    let sel = Some(win.get_selected() as i64).filter(|s| *s >= 0);
    show(win, v, sel);
}

fn account_by_id(v: &Vault, id: i64) -> Option<girocrab_core::Account> {
    v.list_accounts().ok()?.into_iter().find(|a| a.id == id)
}

fn modals(win: &MainWindow) -> Modals {
    Modals {
        tan: win.get_tan_open(),
        transfer: win.get_transfer_open(),
        refunds: win.get_refunds_open(),
        replace_split: !win.get_replace_category().is_empty(),
        add_bank: win.get_add_open(),
        account: win.get_acct_open(),
        offline: win.get_offline_open(),
        categories: win.get_cat_open(),
        rules: win.get_rules_open(),
        link: win.get_link_open(),
        report: win.get_report_open(),
        about: win.get_about_open(),
        history: crate::position_history_ui::is_open(win),
    }
}

fn close_modal(win: &MainWindow, m: Modal) {
    match m {
        Modal::Tan => {
            win.set_tan_text(SharedString::new());
            win.invoke_tan_cancel();
        }
        Modal::Transfer => win.set_transfer_open(false),
        Modal::Refunds => win.invoke_refund_close(),
        Modal::ReplaceSplit => win.invoke_replace_answer(false),
        Modal::AddBank => win.set_add_open(false),
        Modal::Account => {
            with_ui(|u| u.account_gate.reset());
            win.set_acct_open(false);
        }
        Modal::Offline => crate::offline_ui::reset(win),
        Modal::Categories => {
            with_ui(|u| u.category_gate.reset());
            win.set_cat_open(false);
        }
        Modal::Rules => crate::views_ui::close_rules(win),
        Modal::Link => win.set_link_open(false),
        // Schließt den Dialog und verwirft eine laufende Bereinigung.
        Modal::Report => crate::bug_report_ui::reset(win),
        Modal::About => win.set_about_open(false),
        Modal::History => crate::position_history_ui::dismiss(win),
    }
}

fn run_command(win: &MainWindow, cmd: Command) {
    match cmd {
        Command::FocusSearch => {
            win.set_search_focus_tick(win.get_search_focus_tick().wrapping_add(1))
        }
        Command::Lock => win.invoke_lock(),
        Command::Refresh => win.invoke_sync(),
        Command::Import => win.invoke_import_file(),
        Command::NewTransfer => win.invoke_transfer_start(),
        Command::CloseModal(m) => {
            close_modal(win, m);
            win.invoke_refocus();
        }
    }
}

fn set_account_dialog(win: &MainWindow, archived: bool) {
    win.set_acct_archived(archived);
    win.set_acct_armed(false);
}

fn render_categories(win: &MainWindow, cats: Vec<Category>, select: Option<i64>) {
    let rows: Vec<CategoryRow> = cats
        .iter()
        .map(|c| CategoryRow {
            id: c.id as i32,
            name: c.name.clone().into(),
            depth: c.depth as i32,
            color: hex_color(&c.color_hex).unwrap_or(slint::Color::from_rgb_u8(142, 142, 147)),
        })
        .collect();
    let index = select.and_then(|id| cats.iter().position(|c| c.id == id));
    win.set_cat_rows(ModelRc::new(VecModel::from(rows)));
    win.set_cat_selected(index.map_or(-1, |i| i as i32));
    let palette = with_ui(|u| u.palette.clone());
    match index.map(|i| &cats[i]) {
        Some(c) => {
            win.set_cat_name(c.edit_name.clone().into());
            win.set_cat_color(
                manage::palette_index(&palette, &c.color_hex).map_or(-1, |i| i as i32),
            );
        }
        None => {
            win.set_cat_name(SharedString::new());
            win.set_cat_color(-1);
        }
    }
    win.set_cat_armed(false);
    show_role(win, index.map(|i| &cats[i]));
    set_move_buttons(win, &sibling_order(&cats), index.map(|i| cats[i].id));
    with_ui(|u| {
        u.categories = cats;
        u.category_gate.reset();
    });
}

/// "Rolle in Auswertungen" (#931) of `cat`: the core's list as it is, "inherit" first.
fn show_role(win: &MainWindow, cat: Option<&Category>) {
    let choices = cat.map_or_else(Vec::new, |c| {
        girocrab_core::category_role_choices(c.role, c.inherited_role, c.parent_id.is_some())
    });
    let mut labels: Vec<SharedString> = choices.iter().map(|c| c.label.as_str().into()).collect();
    let mut index = choices
        .iter()
        .position(|c| c.selected)
        .map_or(-1, |i| i as i32);
    if cat.is_none() {
        // The field is disabled then; fluent greys this text, an empty field does not look
        // disabled. `role_choices` stays empty, so no pick can write a role.
        labels.push("Keine Kategorie markiert".into());
        index = 0;
    }
    win.set_cat_role_labels(ModelRc::new(VecModel::from(labels)));
    win.set_cat_role_index(index);
    with_ui(|u| u.role_choices = choices);
}

/// Writes a saved role into the cached tree (`Ui::categories`), which a re-selection reads its
/// role list from: a failed reload after the save must not bring back the old role. The
/// "(aktuell: …)" labels of inheriting sub-categories follow with the next successful reload.
fn remember_role(
    cats: &mut [Category],
    id: i64,
    role: Option<girocrab_core::CategoryRole>,
) -> Option<Category> {
    let c = cats.iter_mut().find(|c| c.id == id)?;
    c.role = role;
    c.effective_role = role.unwrap_or(c.inherited_role);
    Some(c.clone())
}

/// Lock (`views_ui::on_lock`): the category dialog closes and forgets the tree, the form and
/// the role list.
pub fn on_lock(win: &MainWindow) {
    win.set_cat_open(false);
    win.set_cat_rows(ModelRc::default());
    win.set_cat_selected(-1);
    win.set_cat_name(SharedString::new());
    win.set_cat_color(-1);
    win.set_cat_sub(false);
    win.set_cat_armed(false);
    win.set_cat_status(SharedString::new());
    show_role(win, None);
    with_ui(|u| {
        u.categories.clear();
        u.category_gate.reset();
    });
}

fn refresh_categories(win: &MainWindow, v: &Arc<Vault>, select: Option<i64>) {
    match v.list_categories(None, None) {
        Ok(cats) => render_categories(win, cats, select),
        Err(e) => win.set_cat_status(e.to_string().into()),
    }
}

pub fn wire(win: &MainWindow, vault: VaultSlot) {
    let palette = girocrab_core::user_groups::account_color_palette();
    let colors: Vec<slint::Color> = palette.iter().filter_map(|c| hex_color(c)).collect();
    win.set_palette(ModelRc::new(VecModel::from(colors)));
    win.set_app_version(VERSION.into());
    with_ui(|u| u.palette = palette);

    wire_accounts(win, &vault);
    wire_categories(win, &vault);

    let weak = win.as_weak();
    win.on_shortcut(move |text, ctrl| {
        let Some(win) = weak.upgrade() else {
            return false;
        };
        let ctx = Context {
            unlocked: win.get_unlocked(),
            busy: win.get_busy(),
            can_transfer: win.get_transfer_accounts().row_count() > 0,
            modals: modals(&win),
        };
        match manage::route(&text, ctrl, &ctx) {
            Some(cmd) => {
                run_command(&win, cmd);
                true
            }
            None => false,
        }
    });
}

fn wire_accounts(win: &MainWindow, vault: &VaultSlot) {
    let weak = win.as_weak();
    win.on_account_new(move || {
        let Some(win) = weak.upgrade() else { return };
        with_ui(|u| u.account_gate.reset());
        win.set_acct_edit(false);
        win.set_acct_name(SharedString::new());
        win.set_acct_color(-1);
        win.set_acct_status(SharedString::new());
        set_account_dialog(&win, false);
        win.set_acct_open(true);
    });

    let (weak, slot) = (win.as_weak(), vault.clone());
    win.on_account_edit(move || {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_of(&slot)) else {
            return;
        };
        let Some(account) = selected_account(&win).and_then(|id| account_by_id(&v, id)) else {
            return;
        };
        let palette = with_ui(|u| {
            u.account_gate.reset();
            u.palette.clone()
        });
        win.set_acct_edit(true);
        win.set_acct_name(account.name.clone().into());
        win.set_acct_color(
            manage::palette_index(&palette, &account.color_hex).map_or(-1, |i| i as i32),
        );
        win.set_acct_status(SharedString::new());
        set_account_dialog(&win, account.archived_unix.is_some());
        win.set_acct_open(true);
    });

    let (weak, slot) = (win.as_weak(), vault.clone());
    win.on_account_save(move |name, choice| {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_of(&slot)) else {
            return;
        };
        let palette = with_ui(|u| u.palette.clone());
        let form = match manage::validate_account(&name, &palette, choice) {
            Ok(f) => f,
            Err(e) => {
                win.set_acct_status(e.into());
                return;
            }
        };
        let result = (|| {
            let id = if win.get_acct_edit() {
                let id = selected_account(&win).ok_or("Kein Konto ausgewählt.".to_string())?;
                v.rename_account(id, form.name.clone())
                    .map_err(|e| e.to_string())?;
                id
            } else {
                v.create_tangible_account(form.name.clone())
                    .map_err(|e| e.to_string())?
            };
            if let Some(color) = form.color.clone() {
                v.set_account_color(id, Some(color))
                    .map_err(|e| e.to_string())?;
            }
            Ok::<i64, String>(id)
        })();
        match result {
            Ok(id) => {
                let created = !win.get_acct_edit();
                win.set_acct_open(false);
                show(&win, &v, Some(id));
                win.set_sync_status(
                    if created {
                        format!("Konto „{}“ angelegt.", form.name)
                    } else {
                        format!("Konto „{}“ gespeichert.", form.name)
                    }
                    .into(),
                );
                win.invoke_refocus();
            }
            Err(e) => win.set_acct_status(e.into()),
        }
    });

    let (weak, slot) = (win.as_weak(), vault.clone());
    win.on_account_archive(move || {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_of(&slot)) else {
            return;
        };
        let Some(account) = selected_account(&win).and_then(|id| account_by_id(&v, id)) else {
            return;
        };
        let archive = account.archived_unix.is_none();
        match v.set_account_archived(account.id, archive) {
            Ok(()) => {
                win.set_acct_status(SharedString::new());
                set_account_dialog(&win, archive);
                with_ui(|u| u.account_gate.reset());
                show(&win, &v, Some(account.id));
            }
            Err(e) => win.set_acct_status(e.to_string().into()),
        }
    });

    let (weak, slot) = (win.as_weak(), vault.clone());
    win.on_account_delete(move || {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_of(&slot)) else {
            return;
        };
        let Some(account) = selected_account(&win).and_then(|id| account_by_id(&v, id)) else {
            return;
        };
        if !manage::can_delete_account(account.archived_unix.is_some()) {
            win.set_acct_status("Nur archivierte Konten können gelöscht werden.".into());
            return;
        }
        if !with_ui(|u| u.account_gate.press(account.id)) {
            win.set_acct_armed(true);
            win.set_acct_status(
                format!(
                    "„{}“ mit allen Umsätzen endgültig löschen? Zum Bestätigen noch einmal klicken.",
                    account.name
                )
                .into(),
            );
            return;
        }
        match v.delete_account(account.id) {
            Ok(()) => {
                win.set_acct_open(false);
                show(&win, &v, Some(0));
                win.set_sync_status(format!("Konto „{}“ gelöscht.", account.name).into());
                win.invoke_refocus();
            }
            Err(e) => {
                win.set_acct_armed(false);
                win.set_acct_status(e.to_string().into());
            }
        }
    });
}

fn wire_categories(win: &MainWindow, vault: &VaultSlot) {
    category_copy::wire(win, vault);

    let (weak, slot) = (win.as_weak(), vault.clone());
    win.on_categories_open(move || {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_of(&slot)) else {
            return;
        };
        win.set_cat_status(SharedString::new());
        win.set_cat_sub(false);
        refresh_categories(&win, &v, None);
        win.set_cat_open(true);
    });

    let weak = win.as_weak();
    win.on_category_select(move |index| {
        let Some(win) = weak.upgrade() else { return };
        let (cat, palette) = with_ui(|u| {
            u.category_gate.reset();
            (
                u.categories.get(index.max(0) as usize).cloned(),
                u.palette.clone(),
            )
        });
        let Some(cat) = cat else { return };
        win.set_cat_selected(index);
        win.set_cat_name(cat.edit_name.clone().into());
        win.set_cat_color(manage::palette_index(&palette, &cat.color_hex).map_or(-1, |i| i as i32));
        win.set_cat_armed(false);
        win.set_cat_status(SharedString::new());
        show_role(&win, Some(&cat));
        let order = with_ui(|u| sibling_order(&u.categories));
        set_move_buttons(&win, &order, Some(cat.id));
    });

    // The role decides how the bookings of the category and of the sub-categories that inherit
    // it count, so every figure reloads (as after a rename).
    let (weak, slot) = (win.as_weak(), vault.clone());
    win.on_category_role(move |index| {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_of(&slot)) else {
            return;
        };
        let (change, current) = with_ui(|u| {
            (
                manage::role_change(&u.role_choices, index),
                usize::try_from(win.get_cat_selected())
                    .ok()
                    .and_then(|i| u.categories.get(i).cloned()),
            )
        });
        let (Some(role), Some(current)) = (change, current) else {
            return;
        };
        match v.set_category_role(current.id, role) {
            Ok(()) => {
                win.set_cat_status(SharedString::new());
                // The reload refills name and colour from the vault: keep what was typed
                // but not saved yet, the role touches neither.
                let (name, color) = (win.get_cat_name(), win.get_cat_color());
                // The cached tree learns the saved role first: if the reload fails, the list
                // and a later re-selection still show what the vault holds.
                let saved = with_ui(|u| remember_role(&mut u.categories, current.id, role));
                show_role(&win, saved.as_ref());
                refresh_categories(&win, &v, Some(current.id));
                win.set_cat_name(name);
                win.set_cat_color(color);
                reload_all(&win, &v);
            }
            Err(e) => {
                win.set_cat_status(e.to_string().into());
                show_role(&win, Some(&current));
            }
        }
    });

    let (weak, slot) = (win.as_weak(), vault.clone());
    win.on_category_add(move |name, choice, sub| {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_of(&slot)) else {
            return;
        };
        let (palette, parent) = with_ui(|u| {
            let parent = usize::try_from(win.get_cat_selected())
                .ok()
                .and_then(|i| u.categories.get(i))
                .filter(|_| sub)
                .map(|c| c.id);
            (u.palette.clone(), parent)
        });
        let form = match manage::validate_category(&name, &palette, choice) {
            Ok(f) => f,
            Err(e) => {
                win.set_cat_status(e.into());
                return;
            }
        };
        let color = manage::new_category_color(&form, &palette);
        match v.create_category(form.name.clone(), parent, String::new(), color) {
            Ok(id) => {
                win.set_cat_status(SharedString::new());
                refresh_categories(&win, &v, Some(id));
                reload_all(&win, &v);
            }
            Err(e) => win.set_cat_status(e.to_string().into()),
        }
    });

    let (weak, slot) = (win.as_weak(), vault.clone());
    win.on_category_save(move |name, choice| {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_of(&slot)) else {
            return;
        };
        let (palette, current) = with_ui(|u| {
            (
                u.palette.clone(),
                usize::try_from(win.get_cat_selected())
                    .ok()
                    .and_then(|i| u.categories.get(i).cloned()),
            )
        });
        let Some(current) = current else { return };
        let form = match manage::validate_category(&name, &palette, choice) {
            Ok(f) => f,
            Err(e) => {
                win.set_cat_status(e.into());
                return;
            }
        };
        let color = form.color.unwrap_or_else(|| current.color_hex.clone());
        match v.update_category(
            current.id,
            form.name,
            current.parent_id,
            current.sf_symbol.clone(),
            color,
        ) {
            Ok(()) => {
                win.set_cat_status(SharedString::new());
                refresh_categories(&win, &v, Some(current.id));
                reload_all(&win, &v);
            }
            Err(e) => win.set_cat_status(e.to_string().into()),
        }
    });

    let (weak, slot) = (win.as_weak(), vault.clone());
    win.on_category_move(move |delta| {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_of(&slot)) else {
            return;
        };
        let plan = with_ui(|u| {
            if u.moving {
                return None;
            }
            let id = usize::try_from(win.get_cat_selected())
                .ok()
                .and_then(|i| u.categories.get(i))?
                .id;
            let (parent, ids) = nav::move_category(&sibling_order(&u.categories), id, delta)?;
            u.moving = true;
            u.category_gate.reset();
            Some((id, parent, ids))
        });
        let Some((id, parent, ids)) = plan else {
            return;
        };
        win.set_cat_armed(false);
        win.set_cat_busy(true);
        win.set_cat_status("Wird gespeichert …".into());
        let (weak, slot) = (win.as_weak(), slot.clone());
        std::thread::spawn(move || {
            let result = v.reorder_categories(parent, ids).map_err(|e| e.to_string());
            let _ = weak.upgrade_in_event_loop(move |win| {
                with_ui(|u| u.moving = false);
                win.set_cat_busy(false);
                // Locked or swapped meanwhile: the dialog no longer shows this vault.
                let Some(v) = vault_of(&slot).filter(|cur| Arc::ptr_eq(cur, &v)) else {
                    return;
                };
                match result {
                    Ok(()) => {
                        win.set_cat_status(SharedString::new());
                        refresh_categories(&win, &v, Some(id));
                        reload_all(&win, &v);
                    }
                    Err(e) => win.set_cat_status(e.into()),
                }
            });
        });
    });

    let (weak, slot) = (win.as_weak(), vault.clone());
    win.on_category_delete(move || {
        let (Some(win), Some(v)) = (weak.upgrade(), vault_of(&slot)) else {
            return;
        };
        let current = with_ui(|u| {
            usize::try_from(win.get_cat_selected())
                .ok()
                .and_then(|i| u.categories.get(i).cloned())
        });
        let Some(current) = current else { return };
        if !with_ui(|u| u.category_gate.press(current.id)) {
            win.set_cat_armed(true);
            win.set_cat_status(
                format!(
                    "„{}“ samt Unterkategorien löschen? Zum Bestätigen noch einmal klicken.",
                    current.name
                )
                .into(),
            );
            return;
        }
        match v.delete_category(current.id) {
            Ok(()) => {
                win.set_cat_status(SharedString::new());
                refresh_categories(&win, &v, None);
                reload_all(&win, &v);
            }
            Err(e) => {
                win.set_cat_armed(false);
                win.set_cat_status(e.to_string().into());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo_vault(tag: &str) -> (Arc<Vault>, std::path::PathBuf) {
        let path = crate::test_tmp::path(&format!("manage-{tag}.sqlite"));
        let _ = std::fs::remove_file(&path);
        let vault = Vault::open(path.display().to_string(), vec![9; 32]).unwrap();
        (vault, path)
    }

    #[test]
    fn account_lifecycle_create_edit_archive_delete() {
        let (v, path) = demo_vault("acct");
        let palette = girocrab_core::user_groups::account_color_palette();
        let form = manage::validate_account("Bargeld", &palette, 2).unwrap();
        let id = v.create_tangible_account(form.name.clone()).unwrap();
        v.set_account_color(id, form.color.clone()).unwrap();
        v.rename_account(id, "Kasse".into()).unwrap();
        let a = account_by_id(&v, id).unwrap();
        assert_eq!(a.name, "Kasse");
        assert!(a.color_hex.eq_ignore_ascii_case(&palette[2]));
        // Delete is gated on archiving: the form logic and the core agree.
        assert!(!manage::can_delete_account(a.archived_unix.is_some()));
        assert!(v.delete_account(id).is_err());
        v.set_account_archived(id, true).unwrap();
        let a = account_by_id(&v, id).unwrap();
        assert!(manage::can_delete_account(a.archived_unix.is_some()));
        v.delete_account(id).unwrap();
        assert!(account_by_id(&v, id).is_none());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn category_lifecycle_create_sub_rename_delete() {
        let (v, path) = demo_vault("cat");
        let palette = girocrab_core::user_groups::account_color_palette();
        let form = manage::validate_category("Reisen", &palette, -1).unwrap();
        let color = manage::new_category_color(&form, &palette);
        let parent = v
            .create_category(form.name, None, String::new(), color)
            .unwrap();
        let sub = v
            .create_category(
                "Bahn".into(),
                Some(parent),
                String::new(),
                palette[1].clone(),
            )
            .unwrap();
        let cats = v.list_categories(None, None).unwrap();
        let sub_cat = cats.iter().find(|c| c.id == sub).unwrap();
        assert_eq!(sub_cat.depth, 1);
        v.update_category(
            sub,
            "Fernverkehr".into(),
            sub_cat.parent_id,
            sub_cat.sf_symbol.clone(),
            palette[3].clone(),
        )
        .unwrap();
        let cats = v.list_categories(None, None).unwrap();
        let renamed = cats.iter().find(|c| c.id == sub).unwrap();
        assert_eq!(renamed.name, "Fernverkehr");
        assert!(renamed.color_hex.eq_ignore_ascii_case(&palette[3]));
        // Deleting the parent takes the sub-category with it.
        v.delete_category(parent).unwrap();
        let cats = v.list_categories(None, None).unwrap();
        assert!(cats.iter().all(|c| c.id != parent && c.id != sub));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn category_duplicate_copies_tree_at_end_of_siblings() {
        let (v, path) = demo_vault("dup");
        let palette = girocrab_core::user_groups::account_color_palette();
        let orig = v
            .create_category(
                "Testreise".into(),
                None,
                "airplane".into(),
                palette[2].clone(),
            )
            .unwrap();
        let sub = v
            .create_category("Bahn".into(), Some(orig), "tram".into(), palette[3].clone())
            .unwrap();
        v.set_category_role(orig, Some(girocrab_core::CategoryRole::Neutral))
            .unwrap();
        let later = v
            .create_category(
                "Testreise Später".into(),
                None,
                String::new(),
                palette[0].clone(),
            )
            .unwrap();
        let copy = super::category_copy::duplicate_in(&v, orig).unwrap();
        let cats = v.list_categories(None, None).unwrap();
        let c = cats.iter().find(|c| c.id == copy).unwrap();
        // Same as macOS: always „<Name> Kopie“ (the core's unique name index rejects a clash).
        assert_eq!(c.name, "Testreise Kopie");
        assert_eq!(c.sf_symbol, "airplane");
        assert!(c.color_hex.eq_ignore_ascii_case(&palette[2]));
        assert_eq!(c.parent_id, None);
        assert_eq!(c.budget_cents, None);
        assert_eq!(c.role, Some(girocrab_core::CategoryRole::Neutral));
        let top: Vec<i64> = cats
            .iter()
            .filter(|c| c.parent_id.is_none())
            .map(|c| c.id)
            .collect();
        let pos = |id| top.iter().position(|&i| i == id).unwrap();
        // No reorder: the copy is appended after every existing top-level category.
        assert_eq!(pos(copy), top.len() - 1);
        assert!(pos(later) > pos(orig));
        let child = cats.iter().find(|c| c.parent_id == Some(copy)).unwrap();
        assert_eq!(child.name, "Bahn");
        assert_eq!(child.sf_symbol, "tram");
        assert_ne!(child.id, sub);
        assert_eq!(child.role, None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn saved_role_survives_a_failed_reload() {
        use girocrab_core::{CategoryRole, category_role_choices};
        let (v, path) = demo_vault("role");
        let parent = v
            .create_category("Reisen".into(), None, String::new(), "#112233".into())
            .unwrap();
        let child = v
            .create_category("Bahn".into(), Some(parent), String::new(), "#112233".into())
            .unwrap();
        let mut cats = v.list_categories(None, None).unwrap();
        let sub = cats.iter().find(|c| c.id == child).unwrap().clone();
        assert_eq!(sub.role, None);
        v.set_category_role(sub.id, Some(CategoryRole::Neutral))
            .unwrap();
        // The reload after the save failed: only the cache can know the new role.
        let saved = super::remember_role(&mut cats, sub.id, Some(CategoryRole::Neutral)).unwrap();
        assert_eq!(saved.effective_role, CategoryRole::Neutral);
        let again = cats.iter().find(|c| c.id == sub.id).unwrap();
        let choices = category_role_choices(again.role, again.inherited_role, true);
        let neutral = choices
            .iter()
            .position(|c| c.role == Some(CategoryRole::Neutral))
            .unwrap() as i32;
        // Re-selected, Neutral is checked (nothing to write) and "inherit" writes again.
        assert_eq!(manage::role_change(&choices, neutral), None);
        assert_eq!(manage::role_change(&choices, 0), Some(None));
        // The cached row is what the vault holds, for a role and for "inherit" again.
        let stored = |id| {
            let c = v
                .list_categories(None, None)
                .unwrap()
                .into_iter()
                .find(|c| c.id == id)
                .unwrap();
            (c.role, c.effective_role, c.inherited_role)
        };
        assert_eq!(
            stored(child),
            (saved.role, saved.effective_role, saved.inherited_role)
        );
        v.set_category_role(child, None).unwrap();
        let back = super::remember_role(&mut cats, child, None).unwrap();
        assert_eq!(back.effective_role, CategoryRole::Consumption);
        assert_eq!(
            stored(child),
            (back.role, back.effective_role, back.inherited_role)
        );
        assert!(super::remember_role(&mut cats, -1, None).is_none());
        let _ = std::fs::remove_file(&path);
    }
}
