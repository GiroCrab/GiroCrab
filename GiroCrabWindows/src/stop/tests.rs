//! #3992: a fake bank whose running step the user cancels or locks out.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use girocrab_core::connectors::SyncSummary;
use girocrab_core::{Challenge, ChallengeKind, ConnectorKind};
use zeroize::Zeroizing;

use super::*;
use crate::sync_flow::{CANCELLED, Ui, sync_connection};

#[derive(Clone, Copy, Default, PartialEq)]
enum Press {
    #[default]
    Nothing,
    Cancel,
    Lock,
}

/// What reached the bank and the vault.
type Log = Arc<Mutex<Vec<&'static str>>>;

#[derive(Default)]
struct Bank {
    log: Log,
    stop: Stop,
    /// Pressed while the fetch waits for the bank's answer.
    during_fetch: Press,
    /// Pressed while the login waits for the bank's answer.
    during_login: Press,
    /// Pressed just as the login's answer arrives, before the app asks for the TAN.
    after_login: Press,
    fetching: AtomicBool,
}

impl Bank {
    fn note(&self, what: &'static str) {
        self.log.lock().unwrap().push(what);
    }

    fn press(&self, press: Press) {
        match press {
            Press::Nothing => {}
            Press::Cancel => self.stop.cancel(),
            Press::Lock => self.stop.lock(),
        }
    }
}

fn challenge() -> Challenge {
    Challenge {
        kind: ChallengeKind::DecoupledPush,
        title: "Freigabe".into(),
        message: String::new(),
        method_name: String::new(),
        redirect_url: None,
        image: None,
        expires_in_seconds: None,
        poll_interval_seconds: 1,
    }
}

fn summary() -> SyncSummary {
    SyncSummary {
        accounts_updated: 1,
        transactions_imported: 3,
        transactions_categorized: 0,
        transactions_skipped_archived: 0,
        new_accounts: vec![],
        revoked_accounts: vec![],
        postbox_documents: None,
        warnings: vec![],
        hints: vec![],
        documents_imported: 0,
        security_transactions: 0,
        holdings: 0,
        history_incomplete: false,
        history_remaining: 0,
        history_total: 0,
        documents_off: false,
        approval_skipped: false,
        documents_duplicate: 0,
        documents_elsewhere: 0,
    }
}

impl AsyncSession for Bank {
    async fn start(&self) -> Result<SyncStep, CoreError> {
        self.note("login");
        if self.during_login != Press::Nothing {
            self.press(self.during_login);
            tokio::task::yield_now().await;
        }
        self.press(self.after_login);
        Ok(SyncStep::StillWaiting {
            challenge: challenge(),
        })
    }
    async fn submit_code(&self, _code: String) -> Result<SyncStep, CoreError> {
        unreachable!("app approval only")
    }
    async fn poll(&self) -> Result<SyncStep, CoreError> {
        self.fetching.store(true, Ordering::SeqCst);
        self.note("fetch");
        self.press(self.during_fetch);
        // the bank answers; what follows is the next order and the storing
        tokio::task::yield_now().await;
        self.note("next order");
        self.note("stored");
        Ok(SyncStep::Finished { summary: summary() })
    }
    async fn cancel(&self) {
        self.note("cancel");
    }
    fn is_fetching(&self) -> bool {
        self.fetching.load(Ordering::SeqCst)
    }
}

struct App {
    stop: Stop,
    /// Dialogs and PIN prompts shown.
    shown: RefCell<Vec<&'static str>>,
}

impl Ui for App {
    fn ask_secret(&self, _bank: &str) -> Option<Zeroizing<String>> {
        self.shown.borrow_mut().push("pin");
        Some(Zeroizing::new("12345".into()))
    }
    fn ask_code(&self, _challenge: &Challenge) -> Option<Zeroizing<String>> {
        self.shown.borrow_mut().push("tan");
        None
    }
    fn wait_push(&self, _challenge: &Challenge, _interval: Duration, _retrying: bool) -> bool {
        self.shown.borrow_mut().push("push");
        true
    }
    fn open_url(&self, _url: &str) -> Result<(), String> {
        unreachable!("app approval only")
    }
    fn stopped(&self) -> bool {
        self.stop.stopped()
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
}

/// Runs one connection like `run_sync` does.
fn fetch(
    kind: ConnectorKind,
    bank: Bank,
) -> (
    Result<SyncSummary, String>,
    Vec<&'static str>,
    Vec<&'static str>,
) {
    let app = App {
        stop: bank.stop.clone(),
        shown: RefCell::default(),
    };
    let log = bank.log.clone();
    let result = sync_connection(kind, "Testbank", &app, |_pin| {
        Ok(BlockingSession {
            stop: bank.stop.clone(),
            session: bank,
            rt: runtime(),
            ends_dialog: ends_dialog_on_cancel(kind),
            interrupted: Default::default(),
        })
    });
    let log = log.lock().unwrap().clone();
    (result, log, app.shown.into_inner())
}

fn pressed(during_fetch: Press) -> Bank {
    Bank {
        during_fetch,
        ..Bank::default()
    }
}

#[test]
fn cancel_during_a_step_stops_the_fetch_and_stores_nothing() {
    for press in [Press::Cancel, Press::Lock] {
        let (result, log, shown) = fetch(ConnectorKind::Comdirect, pressed(press));
        assert_eq!(result.unwrap_err(), CANCELLED);
        // no next order, nothing stored; driving the fetch to its end would do both
        assert_eq!(log, ["login", "fetch"]);
        assert_eq!(shown, ["pin", "push"], "no dialog after the stop");
    }
}

#[test]
fn an_interrupted_fints_fetch_is_not_driven_on() {
    for press in [Press::Cancel, Press::Lock] {
        let (result, log, _) = fetch(ConnectorKind::FinTsGeneric, pressed(press));
        assert_eq!(result.unwrap_err(), CANCELLED);
        assert_eq!(log, ["login", "fetch"]);
    }
}

#[test]
fn only_a_fints_fetch_waiting_at_a_question_is_ended_by_the_core() {
    for (kind, ends) in [
        (ConnectorKind::FinTsGeneric, true),
        (ConnectorKind::Comdirect, false),
    ] {
        let session = BlockingSession {
            session: Bank::default(),
            rt: runtime(),
            stop: Stop::default(),
            ends_dialog: ends_dialog_on_cancel(kind),
            interrupted: Default::default(),
        };
        session.session.fetching.store(true, Ordering::SeqCst);
        // stopped before the next step starts: the fetch still waits where it asked
        session.stop.lock();
        session.poll().unwrap_err();
        session.cancel();
        let log = session.session.log.lock().unwrap().clone();
        assert_eq!(log == ["cancel"], ends, "{log:?}");
        assert!(log.is_empty() || ends);
    }
}

#[test]
fn an_answer_that_arrives_with_the_stop_asks_nothing_more() {
    for (kind, press, sent) in [
        // FinTS ends its dialog, also for the lock
        (
            ConnectorKind::FinTsGeneric,
            Press::Lock,
            &["login", "cancel"][..],
        ),
        (
            ConnectorKind::Comdirect,
            Press::Cancel,
            &["login", "cancel"][..],
        ),
        // no token revocation once locked
        (ConnectorKind::Comdirect, Press::Lock, &["login"][..]),
    ] {
        let bank = Bank {
            after_login: press,
            ..Bank::default()
        };
        let (result, log, shown) = fetch(kind, bank);
        assert_eq!(result.unwrap_err(), CANCELLED);
        assert_eq!(shown, ["pin"]);
        assert_eq!(log, sent);
    }
}

#[test]
fn an_interrupted_login_sends_nothing_more() {
    for press in [Press::Cancel, Press::Lock] {
        let bank = Bank {
            during_login: press,
            ..Bank::default()
        };
        let (result, log, shown) = fetch(ConnectorKind::FinTsGeneric, bank);
        assert_eq!(result.unwrap_err(), CANCELLED);
        assert_eq!(shown, ["pin"]);
        // ending the dialog would be another request
        assert_eq!(log, ["login"]);
    }
}

#[test]
fn the_lock_reaches_every_run_still_going() {
    let mut runs = Runs::default();
    assert!(!runs.cancel());
    let (first, second) = (runs.add(), runs.add());
    assert!(runs.cancel());
    assert!(first.stopped() && second.stopped());
    // the second ends on its own: the first stays reachable
    runs.done(&second);
    assert!(runs.lock());
    assert!(first.locked());
    assert!(!second.locked());
}

#[test]
fn nothing_starts_once_stopped() {
    let bank = Bank::default();
    bank.stop.lock();
    let (result, log, shown) = fetch(ConnectorKind::Comdirect, bank);
    assert_eq!(result.unwrap_err(), CANCELLED);
    assert!(log.is_empty());
    assert_eq!(shown, ["pin"]);

    let session = BlockingSession {
        session: Bank::default(),
        rt: runtime(),
        stop: Stop::default(),
        ends_dialog: false,
        interrupted: Default::default(),
    };
    session.stop.cancel();
    assert!(matches!(session.start(), Err(CoreError::SessionClosed)));
    assert!(session.session.log.lock().unwrap().is_empty());
}

#[test]
fn a_fetch_started_afterwards_works() {
    fetch(ConnectorKind::Comdirect, pressed(Press::Lock))
        .0
        .unwrap_err();
    let (result, log, _) = fetch(ConnectorKind::Comdirect, Bank::default());
    assert_eq!(result.unwrap().transactions_imported, 3);
    assert_eq!(log, ["login", "fetch", "next order", "stored"]);
}

#[test]
fn cancel_ends_one_connection_and_the_lock_the_run() {
    let stop = Stop::default();
    assert!(stop.next_connection());
    stop.cancel();
    assert!(stop.stopped());
    assert!(stop.next_connection(), "the next connection still starts");
    assert!(!stop.stopped());
    stop.lock();
    assert!(!stop.next_connection());
    assert!(stop.stopped());
}

#[test]
fn the_ui_thread_ends_a_step_that_never_answers() {
    let stop = Stop::default();
    let ui_thread = stop.clone();
    let click = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        ui_thread.cancel();
    });
    let out = runtime().block_on(stop.run(std::future::pending::<()>()));
    assert!(out.is_none());
    click.join().unwrap();
}
