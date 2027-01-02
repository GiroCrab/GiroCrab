//! Bank dialogs (SyncSession / TransferSession) for QML. The Swift app keeps
//! the session object in `AppModel.activeSession`; here it lives in a registry
//! and QML holds its numeric handle. Every step runs on a worker thread
//! (`Core.callAsync`) and blocks on one shared Tokio runtime.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};

use base64::Engine as _;
use girocrab_core::connectors::CancelOutcome;
use girocrab_core::{SyncSession, TransferSession};
use serde_json::Value;

pub static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime")
});

#[derive(Clone)]
pub enum Session {
    Sync(Arc<SyncSession>),
    Transfer(Arc<TransferSession>),
}

static SESSIONS: LazyLock<Mutex<HashMap<u64, Session>>> = LazyLock::new(Default::default);
static NEXT: Mutex<u64> = Mutex::new(0);

/// An order that left the registry while its cancellation may still be on the way.
#[derive(Clone)]
enum Left {
    /// By a lock: `cancel_all` waits for the bank.
    Running(Arc<TransferSession>),
    /// Its result, without the session, which would keep the vault file open.
    Ended(CancelOutcome),
}
/// So a `session_cancel` that comes late still tells what became of the order (#4048).
/// Emptied by the next order: only one runs at a time. Locked after `SESSIONS`.
static LEFT: LazyLock<Mutex<HashMap<u64, Left>>> = LazyLock::new(Default::default);
/// Orders given up while registered: `cancel` decides when they leave, not the answer of a step
/// that was still running. Emptied like `LEFT`. Locked after `SESSIONS`.
static GIVEN_UP: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(Default::default);

/// `AppModel.endOrder`: cancels the session. For an order, what became of it; `None` for a
/// sync, or an order that ended without reaching the bank. Anything but `Cancelled` keeps
/// the order registered, so "Status erneut prüfen" can ask again (the core re-checks the
/// bank before it resends anything).
pub async fn cancel(id: u64) -> Option<CancelOutcome> {
    let found = {
        let sessions = SESSIONS.lock().unwrap();
        match sessions.get(&id).cloned() {
            Some(s) => {
                give_up(id);
                s
            }
            None => match LEFT.lock().unwrap().get(&id).cloned()? {
                Left::Running(t) => Session::Transfer(t),
                Left::Ended(outcome) => return Some(outcome),
            },
        }
    };
    let outcome = match found {
        Session::Sync(s) => {
            s.cancel().await;
            None
        }
        Session::Transfer(t) => Some(t.cancel().await),
    };
    if matches!(outcome, None | Some(CancelOutcome::Cancelled)) {
        remove(id);
    }
    outcome
}

/// From now on `cancel` decides when the order leaves the registry.
pub fn give_up(id: u64) {
    GIVEN_UP.lock().unwrap().insert(id);
}

/// A step ended the session: it leaves the registry. `outcome`: what a cancellation that comes
/// later still has to tell about an order.
pub fn ended(id: u64, outcome: Option<CancelOutcome>) {
    let mut sessions = SESSIONS.lock().unwrap();
    if GIVEN_UP.lock().unwrap().contains(&id) {
        return;
    }
    if let Some(outcome) = outcome {
        // what a lock left there is its own cancellation's to tell
        let mut left = LEFT.lock().unwrap();
        left.entry(id).or_insert(Left::Ended(outcome));
    }
    sessions.remove(&id);
}

pub fn register(s: Session) -> u64 {
    if matches!(s, Session::Transfer(_)) {
        LEFT.lock().unwrap().clear();
        GIVEN_UP.lock().unwrap().clear();
    }
    let mut n = NEXT.lock().unwrap();
    *n += 1;
    SESSIONS.lock().unwrap().insert(*n, s);
    *n
}

pub fn get(id: u64) -> Result<Session, String> {
    SESSIONS
        .lock()
        .unwrap()
        .get(&id)
        .cloned()
        .ok_or_else(|| crate::i18n::tr("Der Bankdialog ist bereits beendet."))
}

pub fn remove(id: u64) {
    SESSIONS.lock().unwrap().remove(&id);
}

/// Lock (`AppModel.endBankDialogsForLock`): every bank dialog leaves the
/// registry at once, so no later step can reach it, and is cancelled. The
/// cancel waits for a step still talking to the bank, so it runs on its own
/// thread (Swift: `Task { await session?.cancel() }`) and never blocks the GUI.
pub fn cancel_all() {
    let drained: Vec<(u64, Session)> = {
        let mut sessions = SESSIONS.lock().unwrap();
        let drained: Vec<_> = sessions.drain().collect();
        let mut left = LEFT.lock().unwrap();
        for (id, s) in &drained {
            if let Session::Transfer(t) = s {
                left.insert(*id, Left::Running(t.clone()));
            }
        }
        drained
    };
    if drained.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        RUNTIME.block_on(async {
            for (id, s) in drained {
                match s {
                    Session::Sync(s) => s.cancel().await,
                    Session::Transfer(t) => {
                        let outcome = t.cancel().await;
                        LEFT.lock().unwrap().insert(id, Left::Ended(outcome));
                    }
                }
            }
        })
    });
}

/// The challenge image (photoTAN / QR) as a data URL QML can show directly.
pub fn with_image_url(mut step: Value) -> Value {
    let images = ["NeedsChallenge", "StillWaiting"];
    for k in images {
        if let Some(ch) = step.get_mut(k).and_then(|s| s.get_mut("challenge")) {
            if let Some(bytes) = ch.get("image").and_then(|i| i.as_array()) {
                let raw: Vec<u8> = bytes
                    .iter()
                    .filter_map(|b| b.as_u64().map(|b| b as u8))
                    .collect();
                let mime = if raw.starts_with(b"\x89PNG") {
                    "image/png"
                } else if raw.starts_with(b"GIF") {
                    "image/gif"
                } else {
                    "image/jpeg"
                };
                ch["image_url"] = Value::String(format!(
                    "data:{mime};base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(&raw)
                ));
            }
            if let Some(o) = ch.as_object_mut() {
                o.remove("image");
            }
        }
    }
    step
}
