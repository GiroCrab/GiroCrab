//! The UI thread owns the pipe. A worker or an in-flight request may outlive the session.
use crate::{MainWindow, is_current};
use girocrab_core::Vault;
use girocrab_core::local_api::ShareScope;
#[cfg(windows)]
use girocrab_core::local_api::server::{LocalApiListener, LocalApiServer};
use slint::ComponentHandle;
use std::sync::Arc;

thread_local! {
    // A settings change can supersede the scope read started on unlock.
    static RESUMING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    #[cfg(windows)]
    static SERVER: std::cell::RefCell<Option<Arc<LocalApiServer>>> = const { std::cell::RefCell::new(None) };
}

pub fn stop() {
    RESUMING.set(false);
    #[cfg(windows)]
    if let Some(server) = SERVER.take() {
        server.stop();
    }
}

pub fn resume(win: &MainWindow, vault: Arc<Vault>) {
    if !cfg!(windows) {
        return;
    }
    RESUMING.set(true);
    let weak = win.as_weak();
    std::thread::spawn(move || {
        let scope = vault.local_api_scope();
        let _ = weak.upgrade_in_event_loop(move |win| {
            if RESUMING.get()
                && let Ok(scope) = scope
            {
                reconcile(&win, &vault, &scope);
            }
        });
    });
}

fn should_serve(scope: &ShareScope, unlocked: bool, demo: bool) -> bool {
    unlocked && !demo && scope.enabled && !scope.token_sha256.is_empty()
}

/// Use only the scope returned by the core. It rechecks permissions on each request.
pub fn reconcile(win: &MainWindow, vault: &Arc<Vault>, scope: &ShareScope) -> bool {
    if !is_current(vault) {
        return false;
    }
    RESUMING.set(false);
    if !should_serve(scope, win.get_unlocked(), win.get_demo_active()) {
        stop();
        return false;
    }
    #[cfg(not(windows))]
    {
        false
    }
    #[cfg(windows)]
    SERVER.with_borrow_mut(|server| {
        if server.is_none() {
            let listener = Changes {
                window: win.as_weak(),
                vault: Arc::downgrade(vault),
                pending: Default::default(),
            };
            *server = LocalApiServer::start(vault.clone(), Some(Arc::new(listener))).ok();
        }
        server.is_some()
    })
}

#[cfg(windows)]
struct Changes {
    window: slint::Weak<MainWindow>,
    vault: std::sync::Weak<Vault>,
    pending: Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(windows)]
impl LocalApiListener for Changes {
    fn bookings_changed(&self) {
        use std::sync::atomic::Ordering;

        // As on macOS, one background refresh covers a burst of edits.
        if self.pending.swap(true, Ordering::Relaxed) {
            return;
        }
        let (vault, pending) = (self.vault.clone(), self.pending.clone());
        let _ = self.window.upgrade_in_event_loop(move |win| {
            slint::Timer::single_shot(std::time::Duration::from_millis(300), move || {
                pending.store(false, Ordering::Relaxed);
                if let Some(vault) = vault.upgrade()
                    && is_current(&vault)
                {
                    crate::views_ui::apply_view(&win, &vault);
                }
            });
        });
    }
}

#[test]
fn only_serve_an_unlocked_personal_vault_with_consent_and_a_key() {
    let mut scope = ShareScope::default();
    assert!(!should_serve(&scope, true, false));
    scope.enabled = true;
    assert!(!should_serve(&scope, true, false));
    scope.token_sha256 = "synthetic".into();
    assert!(should_serve(&scope, true, false));
    assert!(!should_serve(&scope, true, true));
    assert!(!should_serve(&scope, false, false));
    scope.enabled = false;
    assert!(!should_serve(&scope, true, false));
}
