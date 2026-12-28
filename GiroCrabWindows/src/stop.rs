//! Stops a manual fetch (#3992): "Abbrechen" ends the running connection, locking the vault ends
//! the whole run. The UI thread raises the signal, the worker's running bank step is dropped at
//! once, so it sends and stores nothing more.

use std::cell::Cell;
use std::future::Future;
use std::sync::Arc;

use girocrab_core::{ConnectorKind, CoreError, SyncStep};
use tokio::sync::watch;

use crate::sync_flow::Stepper;

#[derive(Clone, Copy, Default)]
struct Signal {
    cancelled: bool,
    locked: bool,
}

/// One per manual sync run, shared by the UI thread and the worker.
#[derive(Clone)]
pub struct Stop(Arc<watch::Sender<Signal>>);

impl Default for Stop {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(Signal::default())))
    }
}

impl Stop {
    /// "Abbrechen": the running connection ends, the next one still starts.
    pub fn cancel(&self) {
        self.0.send_modify(|s| s.cancelled = true);
    }

    /// The vault was locked: nothing of this run goes on.
    pub fn lock(&self) {
        self.0.send_modify(|s| {
            s.cancelled = true;
            s.locked = true;
        });
    }

    pub fn stopped(&self) -> bool {
        self.0.borrow().cancelled
    }

    pub fn locked(&self) -> bool {
        self.0.borrow().locked
    }

    /// Before each connection: forgets a cancel of the one before. `false` once locked.
    pub fn next_connection(&self) -> bool {
        let mut go = false;
        self.0.send_modify(|s| {
            go = !s.locked;
            s.cancelled = s.locked;
        });
        go
    }

    /// Runs `call` until it ends or the signal is raised. `None` = stopped: `call` is dropped, or
    /// was never started.
    async fn run<T>(&self, call: impl Future<Output = T>) -> Option<T> {
        let mut signal = self.0.subscribe();
        tokio::select! {
            biased;
            _ = signal.wait_for(|s| s.cancelled) => None,
            out = call => Some(out),
        }
    }
}

/// The manual syncs still running, for "Abbrechen" and the lock. Usually one; a second can start
/// while the first still ends, after a switch to another vault.
#[derive(Default)]
pub struct Runs(Vec<Stop>);

impl Runs {
    /// The stop signal of a new run.
    pub fn add(&mut self) -> Stop {
        let run = Stop::default();
        self.0.push(run.clone());
        run
    }

    /// `run` ended by itself; the others stay reachable.
    pub fn done(&mut self, run: &Stop) {
        self.0.retain(|r| !Arc::ptr_eq(&r.0, &run.0));
    }

    /// "Abbrechen". `false` = no sync was running.
    pub fn cancel(&self) -> bool {
        self.0.iter().for_each(Stop::cancel);
        !self.0.is_empty()
    }

    /// The vault was locked: ends every run. `false` = no sync was running.
    pub fn lock(&mut self) -> bool {
        let runs = std::mem::take(&mut self.0);
        runs.iter().for_each(Stop::lock);
        !runs.is_empty()
    }
}

/// The async side of `SyncSession` (a fake in tests).
pub trait AsyncSession {
    async fn start(&self) -> Result<SyncStep, CoreError>;
    async fn submit_code(&self, code: String) -> Result<SyncStep, CoreError>;
    async fn poll(&self) -> Result<SyncStep, CoreError>;
    async fn cancel(&self);
    fn is_fetching(&self) -> bool;
}

impl AsyncSession for Arc<girocrab_core::SyncSession> {
    async fn start(&self) -> Result<SyncStep, CoreError> {
        girocrab_core::SyncSession::start(self).await
    }
    async fn submit_code(&self, code: String) -> Result<SyncStep, CoreError> {
        girocrab_core::SyncSession::submit_code(self, code).await
    }
    async fn poll(&self) -> Result<SyncStep, CoreError> {
        girocrab_core::SyncSession::poll(self).await
    }
    async fn cancel(&self) {
        girocrab_core::SyncSession::cancel(self).await
    }
    fn is_fetching(&self) -> bool {
        girocrab_core::SyncSession::is_fetching(self)
    }
}

/// `SyncSession::cancel` lets the fetch run to its end with the core's flag set. A FinTS fetch
/// that waits at a question then only ends the dialog; other connectors (e.g. comdirect, PSD2)
/// would go on asking the bank, so their fetch is dropped instead.
pub fn ends_dialog_on_cancel(kind: ConnectorKind) -> bool {
    matches!(
        kind,
        ConnectorKind::FinTsGeneric
            | ConnectorKind::VolksbankKasselGoettingen
            | ConnectorKind::Direkt1822
    )
}

/// `SyncSession` driven synchronously (the worker thread owns a small tokio runtime). Field
/// order: the session, and with it a dropped fetch, goes before the runtime.
pub struct BlockingSession<S> {
    pub session: S,
    pub rt: tokio::runtime::Runtime,
    pub stop: Stop,
    pub ends_dialog: bool,
    /// A step was dropped while it ran.
    pub interrupted: Cell<bool>,
}

impl<S> BlockingSession<S> {
    fn step(
        &self,
        call: impl Future<Output = Result<SyncStep, CoreError>>,
    ) -> Result<SyncStep, CoreError> {
        let mut started = false;
        let call = async {
            started = true;
            call.await
        };
        let out = self.rt.block_on(self.stop.run(call));
        if out.is_none() && started {
            self.interrupted.set(true);
        }
        out.unwrap_or(Err(CoreError::SessionClosed))
    }
}

impl<S: AsyncSession> Stepper for BlockingSession<S> {
    fn start(&self) -> Result<SyncStep, CoreError> {
        self.step(self.session.start())
    }
    fn submit_code(&self, code: String) -> Result<SyncStep, CoreError> {
        self.step(self.session.submit_code(code))
    }
    fn poll(&self) -> Result<SyncStep, CoreError> {
        self.step(self.session.poll())
    }
    fn is_fetching(&self) -> bool {
        self.session.is_fetching()
    }
    fn cancel(&self) {
        // After an interrupted step nothing more is sent: no end of the dialog, and a fetch
        // is never driven on (the web sign-in for the documents, #3947, would send the rest
        // of its requests). Waiting at a question, cancel ends a FinTS dialog. Other banks
        // only clean up a login (comdirect revokes its token), which the lock does not allow.
        let login_cleanup = !self.session.is_fetching() && !self.stop.locked();
        if !self.interrupted.get() && (self.ends_dialog || login_cleanup) {
            self.rt.block_on(self.session.cancel());
        }
    }
}

#[cfg(test)]
mod tests;
