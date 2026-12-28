//! One payment order at a time (#4048). Locking the vault gives the running order up; what became
//! of it is told before the next one is sent.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use girocrab_core::Challenge;
use girocrab_core::connectors::PayeeCheck;
use zeroize::Zeroizing;

use crate::sync_flow::Ui;
use crate::transfer_flow::{CANCELLED_TRANSFER, TransferUi};

pub const STILL_RUNNING: &str =
    "Der vorige Auftrag wird noch beendet. Bitte warten; dieser Auftrag wurde nicht gesendet.";

/// Set once the vault was locked while the order ran.
#[derive(Clone, Debug, Default)]
pub struct Locked(Arc<AtomicBool>);

impl Locked {
    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    fn set(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[derive(Default)]
pub struct Orders {
    /// With the vault it was sent from (`true` = demo).
    running: Option<(Locked, bool)>,
    /// Outcome of an order from the own vault that ended after a lock or unseen, for the next
    /// send from it. The demo vault is thrown away and made anew, so it keeps none.
    notice: Option<String>,
}

impl Orders {
    /// Before an order is sent. `Err`: it is not sent, the text says why.
    pub fn begin(&mut self, demo: bool) -> Result<Locked, String> {
        if self.running.is_some() {
            return Err(STILL_RUNNING.into());
        }
        // told once: the user has to confirm again to send this order
        if !demo && let Some(previous) = self.notice.take() {
            return Err(format!(
                "Noch nicht gesendet. Zum vorigen Auftrag: {previous}\nZum Senden erneut bestätigen."
            ));
        }
        let locked = Locked::default();
        self.running = Some((locked.clone(), demo));
        Ok(locked)
    }

    /// The vault was locked. `true` if an order is running.
    pub fn lock(&mut self) -> bool {
        self.running.as_ref().map(|(l, _)| l.set()).is_some()
    }

    /// The running order ended. `true` if the vault was locked meanwhile.
    pub fn end(&mut self, result: &Result<String, String>, shown: bool) -> bool {
        let Some((locked, demo)) = self.running.take() else {
            return false;
        };
        let text = result.as_ref().unwrap_or_else(|e| e);
        if !demo && (locked.is_set() || !shown) && text != CANCELLED_TRANSFER {
            self.notice = Some(text.clone());
        }
        locked.is_set()
    }
}

/// The dialogs of an order: once locked, nothing is shown or asked and every answer is "cancel".
pub struct LockAware<'a, U> {
    pub ui: &'a U,
    pub locked: &'a Locked,
}

impl<U> LockAware<'_, U> {
    /// Asks only while unlocked, and drops an answer that arrives with the lock.
    fn ask<T>(&self, ask: impl FnOnce() -> Option<T>) -> Option<T> {
        if self.locked.is_set() {
            return None;
        }
        ask().filter(|_| !self.locked.is_set())
    }
}

impl<U: Ui> Ui for LockAware<'_, U> {
    fn ask_secret(&self, bank: &str) -> Option<Zeroizing<String>> {
        self.ask(|| self.ui.ask_secret(bank))
    }
    fn ask_code(&self, challenge: &Challenge) -> Option<Zeroizing<String>> {
        self.ask(|| self.ui.ask_code(challenge))
    }
    fn wait_push(&self, challenge: &Challenge, interval: Duration, retrying: bool) -> bool {
        self.ask(|| {
            self.ui
                .wait_push(challenge, interval, retrying)
                .then_some(())
        })
        .is_some()
    }
    fn open_url(&self, url: &str) -> Result<(), String> {
        if self.locked.is_set() {
            return Err("Der Tresor ist gesperrt.".into());
        }
        self.ui.open_url(url)
    }
}

impl<U: TransferUi> TransferUi for LockAware<'_, U> {
    fn confirm_payee(&self, check: &PayeeCheck) -> bool {
        self.ask(|| self.ui.confirm_payee(check).then_some(()))
            .is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_order_is_not_sent_while_one_runs() {
        let mut orders = Orders::default();
        let locked = orders.begin(false).unwrap();
        assert_eq!(orders.begin(false).err().unwrap(), STILL_RUNNING);
        assert!(orders.lock());
        assert!(locked.is_set());
        // still running after the lock: the bank has not answered yet
        assert_eq!(orders.begin(false).err().unwrap(), STILL_RUNNING);
    }

    #[test]
    fn the_outcome_after_a_lock_is_told_before_the_next_send() {
        for result in [
            Ok("Überweisung gesendet (SEPA). Referenz: GC1".to_string()),
            Err("Ergebnis unklar: NICHT erneut senden.".to_string()),
        ] {
            let mut orders = Orders::default();
            orders.begin(false).unwrap();
            orders.lock();
            assert!(orders.end(&result, false));
            let text = result.unwrap_or_else(|e| e);
            let told = orders.begin(false).err().unwrap();
            assert!(told.starts_with("Noch nicht gesendet."), "{told}");
            assert!(told.contains(&text), "{told}");
            // the next confirmation sends, and the next order starts clean
            assert!(!orders.begin(false).unwrap().is_set());
        }
    }

    #[test]
    fn the_outcome_stays_with_the_own_vault() {
        let mut orders = Orders::default();
        orders.begin(false).unwrap();
        orders.lock();
        orders.end(&Ok("Referenz: GC1".into()), false);
        // the demo is told nothing and does not use the notice up
        orders.begin(true).unwrap();
        orders.lock();
        orders.end(&Ok("Demo".into()), false);
        // a demo made anew hears nothing of the one before
        orders.begin(true).unwrap();
        orders.end(&Ok("Demo".into()), true);
        assert!(orders.begin(false).unwrap_err().contains("GC1"));
    }

    #[test]
    fn an_outcome_not_shown_after_a_vault_switch_is_told_later() {
        let mut orders = Orders::default();
        orders.begin(false).unwrap();
        assert!(!orders.end(&Ok("Referenz: GC2".into()), false));
        assert!(orders.begin(false).unwrap_err().contains("GC2"));
    }

    #[test]
    fn nothing_to_tell_without_a_lock_or_after_a_safe_cancel() {
        let mut orders = Orders::default();
        orders.begin(false).unwrap();
        assert!(!orders.end(&Err("Ergebnis unklar.".into()), true));
        orders.begin(false).unwrap();
        orders.lock();
        assert!(orders.end(&Err(CANCELLED_TRANSFER.into()), false));
        orders.begin(false).unwrap();
        assert!(!Orders::default().lock(), "no order, nothing to stop");
    }

    #[test]
    fn a_locked_order_is_asked_nothing_more() {
        struct Never;
        impl Ui for Never {
            fn ask_secret(&self, _: &str) -> Option<Zeroizing<String>> {
                panic!("PIN window after the lock")
            }
            fn ask_code(&self, _: &Challenge) -> Option<Zeroizing<String>> {
                panic!("TAN window after the lock")
            }
            fn wait_push(&self, _: &Challenge, _: Duration, _: bool) -> bool {
                panic!("approval window after the lock")
            }
            fn open_url(&self, _: &str) -> Result<(), String> {
                panic!("browser after the lock")
            }
        }
        let locked = Locked::default();
        locked.set();
        let ui = LockAware {
            ui: &Never,
            locked: &locked,
        };
        assert!(ui.ask_secret("Testbank").is_none());
        assert!(ui.open_url("https://bank.example/auth").is_err());
    }
}
