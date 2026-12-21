//! Einstellungen › Analyse. Only the core stores permissions and verifies keys.
use crate::settings_import_ui::{spawn, vault_now};
use crate::{
    AnalysisAccount, AnalysisAction as Action, AnalysisState, MainWindow, SettingsImportState,
};
use girocrab_core::Vault;
use girocrab_core::local_api::ShareScope;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use zeroize::Zeroizing;

thread_local! {
    static KEY: RefCell<Option<Zeroizing<String>>> = const { RefCell::new(None) };
    static PAGE: Cell<u64> = const { Cell::new(0) };
    static PENDING: Cell<bool> = const { Cell::new(false) };
    #[cfg(windows)]
    static COPIED: Cell<Option<std::num::NonZeroU32>> = const { Cell::new(None) };
}

pub fn clear(win: &MainWindow) {
    PAGE.set(PAGE.get().wrapping_add(1));
    KEY.take();
    let ui = win.global::<AnalysisState>();
    ui.set_ready(false);
    ui.set_running(false);
    ui.set_active(false);
    ui.set_counterparty(false);
    ui.set_purpose(false);
    ui.set_numbers(false);
    ui.set_notes(false);
    ui.set_edits(false);
    ui.set_splits(false);
    ui.set_rules(false);
    ui.set_has_key(false);
    ui.set_fresh(false);
    ui.set_accounts(Default::default());
    ui.set_status(Default::default());
    ui.set_result(Default::default());
}

fn visible(win: &MainWindow, page: u64) -> bool {
    let dialog = win.global::<SettingsImportState>();
    page == PAGE.get()
        && dialog.get_open()
        && dialog.get_tab() == 6
        && !crate::privacy_on(win)
        && !win.get_demo_active()
}

fn change(scope: &mut ShareScope, action: Action, on: bool, id: &str) -> Option<()> {
    match action {
        Action::Access => {
            scope.enabled = on;
            // A backup may have replaced accounts while access was off. Reconfirm
            // accounts and write permissions before issuing a key for a new grant.
            if on {
                scope.account_ids.clear();
                scope.allow_edits = false;
                scope.allow_split_edits = false;
                scope.allow_rule_edits = false;
            }
        }
        Action::Account => {
            let id = id.parse().ok()?;
            scope.account_ids.retain(|i| *i != id);
            if on {
                scope.account_ids.push(id);
            }
        }
        Action::Counterparty => scope.share_counterparty = on,
        Action::Purpose => scope.share_purpose = on,
        Action::Numbers => {
            scope.share_account_numbers = on;
            scope.allow_rule_edits &= on;
        }
        Action::Notes => scope.share_notes = on,
        Action::Edits => scope.allow_edits = on,
        Action::Splits => scope.allow_split_edits = on,
        Action::Rules => scope.allow_rule_edits = on && scope.share_account_numbers,
        _ => return None,
    }
    Some(())
}

struct Snapshot {
    scope: ShareScope,
    accounts: Vec<(i64, String)>,
    key: Option<Zeroizing<String>>,
}

fn apply(vault: &Vault, action: Action, on: bool, id: &str) -> Option<Snapshot> {
    let mut scope = vault.local_api_scope().ok()?;
    // Never make revocation wait for an account list or balance refresh.
    let accounts = if (action == Action::Load && scope.enabled) || (action == Action::Access && on)
    {
        vault
            .list_accounts()
            .ok()?
            .into_iter()
            .map(|a| {
                let suffix = crate::mask_iban(&a.iban, &a.account_number);
                let label = [a.name, a.bank_name, suffix]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                (a.id, label)
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut key = None;
    match action {
        Action::Load => {}
        Action::Generate if scope.enabled => {
            key = Some(Zeroizing::new(vault.create_local_api_token().ok()?))
        }
        Action::Revoke => vault.revoke_local_api_token().ok()?,
        _ => {
            change(&mut scope, action, on, id)?;
            vault.set_local_api_scope(scope).ok()?;
        }
    }
    Some(Snapshot {
        scope: vault.local_api_scope().ok()?,
        accounts,
        key,
    })
}

fn present(win: &MainWindow, snapshot: Snapshot, running: bool) {
    let ui = win.global::<AnalysisState>();
    let s = snapshot.scope;
    let has_key = !s.token_sha256.is_empty();
    if snapshot.key.is_some() || !has_key {
        KEY.set(snapshot.key);
    }
    ui.set_has_key(has_key);
    ui.set_running(running);
    ui.set_fresh(KEY.with_borrow(Option::is_some));
    ui.set_active(s.enabled);
    ui.set_counterparty(s.share_counterparty);
    ui.set_purpose(s.share_purpose);
    ui.set_numbers(s.share_account_numbers);
    ui.set_notes(s.share_notes);
    ui.set_edits(s.allow_edits);
    ui.set_splits(s.allow_split_edits);
    ui.set_rules(s.allow_rule_edits);
    if !s.enabled || !snapshot.accounts.is_empty() {
        ui.set_accounts(ModelRc::new(VecModel::from(
            snapshot
                .accounts
                .into_iter()
                .map(|(id, name)| AnalysisAccount {
                    id: id.to_string().into(),
                    name: name.into(),
                    shared: s.account_ids.contains(&id),
                })
                .collect::<Vec<_>>(),
        )));
    }
    let status = match s.account_ids.len() {
        _ if !s.enabled => "Zugriff ausgeschaltet".into(),
        _ if !has_key => "Noch kein Zugangsschlüssel".into(),
        _ if !running => {
            "Zugriff konnte nicht starten. Läuft GiroCrab bereits in einer anderen Instanz?".into()
        }
        0 => "Zugriff aktiv · Keine Konten freigegeben".into(),
        1 => "Zugriff aktiv · 1 Konto freigegeben".into(),
        n => format!("Zugriff aktiv · {n} Konten freigegeben"),
    };
    ui.set_status(status.into());
    ui.set_ready(true);
}

pub fn load(win: &MainWindow) {
    if win.get_demo_active() || !cfg!(windows) {
        win.global::<AnalysisState>().set_status(
            "Die externe Analyse ist nur im eigenen, entsperrten Tresor unter Windows verfügbar."
                .into(),
        );
    } else {
        update(win, Action::Load, false, String::new());
    }
}

fn update(win: &MainWindow, action: Action, on: bool, id: String) {
    let page = PAGE.get();
    let Some(v) = vault_now().filter(|v| crate::is_current(v) && visible(win, page)) else {
        return;
    };
    if action != Action::Load && win.global::<SettingsImportState>().get_busy() {
        return;
    }
    // Reopening the tab waits for the previous write, then reads its committed state.
    if PENDING.replace(true) {
        return;
    }
    win.global::<AnalysisState>().set_result(Default::default());
    let vault = v.clone();
    spawn(
        win,
        "Freigabe wird aktualisiert …",
        move || {
            Ok(if crate::is_current(&v) {
                apply(&v, action, on, &id)
            } else {
                None
            })
        },
        move |win, result| {
            PENDING.set(false);
            if !visible(win, page) && visible(win, PAGE.get()) {
                load(win);
            }
            if !crate::is_current(&vault) {
                return;
            }
            let Some(snapshot) = result else {
                if visible(win, page) {
                    clear(win);
                    win.global::<AnalysisState>().set_status(
                        "Freigabe nicht verfügbar. Öffnen Sie den Reiter erneut.".into(),
                    );
                }
                return;
            };
            // A completed change still affects the server after leaving the tab.
            if action == Action::Load && !visible(win, page) {
                return;
            }
            let running = crate::analysis_server::reconcile(win, &vault, &snapshot.scope);
            if visible(win, page) {
                present(win, snapshot, running);
            }
        },
    );
}

pub fn wire(win: &MainWindow) {
    let ui = win.global::<AnalysisState>();
    let weak = win.as_weak();
    ui.on_forget(move || {
        if let Some(win) = weak.upgrade() {
            clear(&win);
        }
    });
    let weak = win.as_weak();
    ui.on_update(move |action, on, id| {
        if let Some(win) = weak.upgrade() {
            update(&win, action, on, id.to_string());
        }
    });
    let weak = win.as_weak();
    ui.on_copy(move |config| {
        let Some(win) = weak.upgrade().filter(can_use_key) else {
            return;
        };
        let text = KEY.with_borrow(|key| copy(config, key.as_ref().map(|s| s.as_str())));
        win.global::<AnalysisState>().set_result(text.into());
    });
    let weak = win.as_weak();
    ui.on_test_connection(move || {
        let Some(win) = weak.upgrade().filter(can_use_key) else {
            return;
        };
        if !win.global::<AnalysisState>().get_running() {
            return;
        }
        let page = PAGE.get();
        let key = KEY.with_borrow(Clone::clone);
        spawn(
            &win,
            "Verbindung wird geprüft …",
            move || Ok(check(key)),
            move |win, result| {
                if visible(win, page) {
                    win.global::<AnalysisState>().set_result(result.into());
                }
            },
        );
    });
}

fn can_use_key(win: &MainWindow) -> bool {
    let ui = win.global::<AnalysisState>();
    visible(win, PAGE.get())
        && ui.get_ready()
        && ui.get_active()
        && ui.get_has_key()
        && !win.global::<SettingsImportState>().get_busy()
        && vault_now().as_ref().is_some_and(crate::is_current)
}

#[cfg(windows)]
fn check(key: Option<Zeroizing<String>>) -> &'static str {
    use girocrab_mcp::{Adapter, Config, Problem};
    let Ok(name) = girocrab_pipe::name() else {
        return "Lokale Schnittstelle nicht verfügbar.";
    };
    let mut adapter = Adapter::new(Config {
        socket: name.into(),
        token: key
            .map(|k| k.to_string())
            .ok_or_else(girocrab_mcp::no_token),
    });
    match adapter.check() {
        Ok(_) => "Verbindung erfolgreich. Der Schlüssel ist gültig.",
        Err(e) if e.problem == Problem::NoKey => {
            "GiroCrab ist erreichbar. Der gespeicherte Schlüssel wurde nicht geprüft."
        }
        Err(e) if e.problem == Problem::KeyRejected => "Der Schlüssel wurde abgelehnt.",
        Err(_) => "Keine Verbindung. Prüfen Sie den Zugriff und den Tresor.",
    }
}

#[cfg(not(windows))]
fn check(_: Option<Zeroizing<String>>) -> &'static str {
    "Nur unter Windows verfügbar."
}

fn config_json(path: &str, key: Option<&str>) -> Zeroizing<String> {
    Zeroizing::new(
        serde_json::json!({"mcpServers": {"girocrab": {
            "command": path, "env": {"GIROCRAB_API_TOKEN": key.unwrap_or("gcapi_…")}
        }}})
        .to_string(),
    )
}

fn copy(config: bool, key: Option<&str>) -> &'static str {
    let text = if config {
        let Ok(exe) = std::env::current_exe() else {
            return "Programmpfad unbekannt.";
        };
        let helper = exe.with_file_name("girocrab-mcp.exe");
        let Some(path) = helper.to_str().filter(|_| helper.is_file()) else {
            return "girocrab-mcp.exe fehlt im Programmordner.";
        };
        config_json(path, key)
    } else if let Some(key) = key {
        Zeroizing::new(key.to_owned())
    } else {
        return "Kein neuer Schlüssel verfügbar.";
    };
    if !copy_protected(&text) {
        return "Kopieren fehlgeschlagen. Bitte erneut versuchen.";
    }
    if key.is_some() {
        "Kopiert. GiroCrab versucht, den Eintrag nach 60 Sekunden zu löschen."
    } else {
        "Konfiguration kopiert. Ersetzen Sie den Platzhalter gcapi_… durch Ihren Schlüssel."
    }
}

#[cfg(windows)]
fn copy_protected(text: &str) -> bool {
    use clipboard_win::{options::NoClear, raw};
    let Ok(_open) = crate::open_clipboard() else {
        return false;
    };
    let Some(format) = raw::register_format("ExcludeClipboardContentFromMonitorProcessing") else {
        return false;
    };
    if raw::set(format.get(), &[1]).is_err() || raw::set_string_with(text, NoClear).is_err() {
        return false;
    }
    let Some(seq) = raw::seq_num() else {
        let _ = raw::empty();
        return false;
    };
    COPIED.set(Some(seq));
    slint::Timer::single_shot(std::time::Duration::from_secs(60), move || {
        if COPIED.get() == Some(seq) {
            clear_clipboard();
        }
    });
    true
}

pub fn clear_clipboard() {
    #[cfg(windows)]
    if let Some(seq) = COPIED.get()
        && let Ok(_open) = crate::open_clipboard()
        && (clipboard_win::seq_num() != Some(seq) || clipboard_win::empty().is_ok())
    {
        COPIED.set(None);
    }
}

#[cfg(not(windows))]
fn copy_protected(_: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_import_ui::tests::test_window;

    #[test]
    fn account_and_write_grants_never_return_with_a_new_key_after_disable() {
        let v = Vault::open(":memory:".into(), vec![7; 32]).unwrap();
        v.seed_demo_data().unwrap();
        assert!(apply(&v, Action::Generate, true, "").is_none());
        let loaded = apply(&v, Action::Access, true, "").unwrap();
        let id = loaded.accounts[0].0;
        let shared = apply(&v, Action::Account, true, &id.to_string())
            .unwrap()
            .scope;
        assert_eq!(shared.account_ids, [id]);
        assert!(!shared.allow_edits && !shared.allow_split_edits && !shared.allow_rule_edits);
        for action in [
            Action::Numbers,
            Action::Rules,
            Action::Edits,
            Action::Splits,
        ] {
            apply(&v, action, true, "").unwrap();
        }
        let saved = apply(&v, Action::Generate, true, "").unwrap().scope;
        assert!(saved.allow_edits && saved.allow_split_edits && saved.allow_rule_edits);
        assert!(!saved.token_sha256.is_empty());
        assert!(
            !apply(&v, Action::Numbers, false, "")
                .unwrap()
                .scope
                .allow_rule_edits
        );
        let off = apply(&v, Action::Access, false, "").unwrap().scope;
        assert!(off.token_sha256.is_empty());
        let next = apply(&v, Action::Access, true, "").unwrap().scope;
        assert!(next.account_ids.is_empty());
        assert!(!next.allow_edits && !next.allow_split_edits && !next.allow_rule_edits);
    }

    #[test]
    fn leaving_analysis_forgets_the_key_and_invalidates_late_results() {
        use slint::Model;
        let win = test_window();
        win.set_unlocked(true);
        let dialog = win.global::<SettingsImportState>();
        dialog.set_open(true);
        dialog.set_tab(6);
        let page = PAGE.get();
        wire(&win);
        present(
            &win,
            Snapshot {
                scope: ShareScope {
                    enabled: true,
                    share_counterparty: true,
                    share_purpose: true,
                    share_account_numbers: true,
                    share_notes: true,
                    allow_edits: true,
                    allow_split_edits: true,
                    allow_rule_edits: true,
                    token_sha256: "synthetic".into(),
                    ..Default::default()
                },
                accounts: vec![(42, "Musterkonto".into())],
                key: Some(Zeroizing::new("gcapi_test".into())),
            },
            true,
        );
        let ui = win.global::<AnalysisState>();
        assert!(visible(&win, page) && ui.get_fresh());
        assert!(ui.get_counterparty() && ui.get_purpose() && ui.get_numbers() && ui.get_notes());
        assert!(ui.get_edits() && ui.get_splits() && ui.get_rules());
        assert_eq!(ui.get_accounts().row_count(), 1);
        win.set_privacy(true);
        assert!(!visible(&win, page));
        PENDING.set(true);
        ui.invoke_forget();
        assert!(PENDING.replace(false));
        win.set_privacy(false);
        assert!(!visible(&win, page) && KEY.with_borrow(Option::is_none));
        assert!(
            !ui.get_counterparty() && !ui.get_purpose() && !ui.get_numbers() && !ui.get_notes()
        );
        assert!(!ui.get_edits() && !ui.get_splits() && !ui.get_rules());
        assert_eq!(ui.get_accounts().row_count(), 0);
        win.set_demo_active(true);
        assert!(!visible(&win, PAGE.get()));
        win.set_demo_active(false);
        win.set_unlocked(false);
        assert!(!visible(&win, PAGE.get()));
    }

    #[test]
    fn config_quotes_the_absolute_helper_path_and_only_includes_a_fresh_key() {
        let path = r"C:\Eigene Programme\GiroCrab\girocrab-mcp.exe";
        for key in [Some("gcapi_test"), None] {
            let config: serde_json::Value = serde_json::from_str(&config_json(path, key)).unwrap();
            let entry = &config["mcpServers"]["girocrab"];
            assert_eq!(entry["command"], path);
            assert_eq!(
                entry["env"],
                serde_json::json!({"GIROCRAB_API_TOKEN": key.unwrap_or("gcapi_…")})
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn connection_test_distinguishes_reachability_valid_key_and_revocation() {
        let v = Vault::open(":memory:".into(), vec![7; 32]).unwrap();
        apply(&v, Action::Access, true, "").unwrap();
        let key = apply(&v, Action::Generate, true, "").unwrap().key;
        let server =
            girocrab_core::local_api::server::LocalApiServer::start(v.clone(), None).unwrap();
        assert!(check(None).contains("nicht geprüft"));
        assert!(check(key.clone()).contains("erfolgreich"));
        assert!(
            apply(&v, Action::Revoke, false, "")
                .unwrap()
                .scope
                .token_sha256
                .is_empty()
        );
        assert!(check(key).contains("abgelehnt"));
        server.stop();
    }
}
