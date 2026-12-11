//! TEMPLATE: how to add a new bank to GiroCrab.
//!
//! Copy this file (e.g. `ing.rs`), rename `TemplateConnector`, then:
//!   1. implement `begin` / `respond` / `fetch` against the bank's API
//!   2. add a `ConnectorKind` variant in `models.rs` + a `BankDescriptor` in
//!      `connectors/catalog.rs::descriptor()`
//!   3. wire it into `make_connector()` and add a test (see below).
//!   4. say in `connectors/history.rs::max_days()` how far back it can reach:
//!      whether a start date the bank refuses is tried again (`retry_since`).
//!
//! Rules: money is always `i64` cents (never floats); never log secrets;
//! `external_id` must be stable so re-syncs de-duplicate (no bank id: leave it
//! empty and the vault derives one from the content); talk only to the bank,
//! never to a third party. Documents (PDF statements, receipts) follow
//! `ctx.documents`: nothing while it is `Off`. During `fetch`, check
//! `ctx.cancelled` before each order to the bank and ask for a TAN or an app
//! approval only through `ctx.prompt` (ADR 0002, #1730). This file is not wired in and
//! uses only fake data, so it is safe to run: `cargo test -p girocrab-core template`.

use async_trait::async_trait;

use super::{
    BankConnector, Challenge, ChallengeKind, ChallengeResponse, ConnectContext, FetchResult, Phase,
    PromptAnswer, RemoteAccount, RemoteTransaction,
};
use crate::error::{CoreError, CoreResult};
use crate::models::AccountKind;

#[derive(Default)]
pub struct TemplateConnector {
    logged_in: bool,
    /// Fake bank behaviour: it wants a TAN for the bookings (like flatex, ADR 0002).
    tan_for_bookings: bool,
}

impl TemplateConnector {
    /// The bank wants a TAN for one order during `fetch`. Only a sync the user
    /// started has `ctx.prompt`; an automatic one leaves the order out instead.
    /// `false`: the user skipped it, so the sync goes on without this order.
    async fn approve(&self, ctx: &ConnectContext) -> CoreResult<bool> {
        let Some(prompt) = &ctx.prompt else {
            return Ok(false);
        };
        let question = Phase::Challenge(Challenge {
            kind: ChallengeKind::Code,
            title: "TAN".into(),
            message: "Die Bank verlangt eine TAN für die Umsätze.".into(),
            method_name: String::new(),
            redirect_url: None,
            image: None,
            expires_in_seconds: None,
            poll_interval_seconds: 0,
        });
        // `SessionClosed` once the user cancelled: `?` ends the fetch.
        let answer = prompt.ask(question).await?;
        // check again after each answer: a cancel may have come while the user typed
        if ctx.cancelled.is_set() {
            return Err(CoreError::SessionClosed);
        }
        // Real connector: send the TAN with the order. For an app approval ask
        // `Phase::Pending` instead and check the bank again on every `Poll`.
        Ok(matches!(answer, PromptAnswer::Code(_)))
    }
}

#[async_trait]
impl BankConnector for TemplateConnector {
    /// Phase 1: log in. Return `Phase::Challenge(..)` if the bank wants a TAN /
    /// push approval / redirect (see `ChallengeKind`), otherwise `Phase::Ready`.
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        if ctx.login_name.is_empty() || ctx.secret.expose().is_empty() {
            return Err(CoreError::Authentication {
                message: "Login name and PIN required".into(),
            });
        }
        // Real connector: `let http = super::http_client()?;` then POST the login.
        self.logged_in = true;
        Ok(Phase::Ready)
    }

    /// Phase 2: answer (or poll) the challenge returned by `begin`.
    async fn respond(
        &mut self,
        _ctx: &ConnectContext,
        _response: ChallengeResponse,
    ) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }

    /// Download accounts and their bookings, each account from
    /// `ctx.since_for(account)` (YYYY-MM-DD) on. Read a paged booking list
    /// with `super::paginate`.
    async fn fetch(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        let today = super::today();
        let account = "template-1"; // stable id at the bank
        let mut out = FetchResult::default();
        out.accounts.push(RemoteAccount {
            external_ref: account.into(),
            name: "Template Girokonto".into(),
            owner: "Erika Mustermann".into(),
            iban: "DE89370400440532013000".into(), // public example IBAN
            account_number: String::new(),
            currency: "EUR".into(),
            kind: AccountKind::Checking,
            balance_cents: 1_234_56,
            balance_date: today.clone(),
        });
        let booking = RemoteTransaction {
            account_ref: account.into(),
            external_id: "template-0001".into(), // the bank's id
            booking_date: today.clone(),
            value_date: today,
            amount_cents: -9_99, // debit = negative
            currency: "EUR".into(),
            counterparty: "Beispiel Shop GmbH".into(),
            counterparty_iban: String::new(),
            purpose: "Kartenzahlung".into(),
            booking_text: "KARTENZAHLUNG".into(),
            ..Default::default()
        };
        // Before each order to the bank: after a cancel nothing more goes out.
        if ctx.cancelled.is_set() {
            return Err(CoreError::SessionClosed);
        }
        if self.tan_for_bookings && !self.approve(ctx).await? {
            // keep what was fetched, report the order that was left out
            out.warnings.push("Umsätze ohne TAN nicht abgerufen".into());
            out.approval_skipped = true;
            return Ok(out);
        }
        // Real connector: ask the bank for the bookings from this date on.
        if booking.booking_date.as_str() >= ctx.since_for(account) {
            out.transactions.push(booking);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connectors::FetchPrompt;
    use crate::secret::SecretString;

    fn context() -> ConnectContext {
        ConnectContext {
            connection_id: 1,
            login_name: "demo".into(),
            secret: SecretString::new("1234".into()),
            since: "2026-01-01".into(),
            ..Default::default()
        }
    }

    fn asking_bank() -> TemplateConnector {
        TemplateConnector {
            tan_for_bookings: true,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn a_tan_typed_during_the_fetch_brings_the_bookings() {
        let (prompt, mut questions) = FetchPrompt::channel();
        let ctx = ConnectContext {
            prompt: Some(prompt),
            ..context()
        };
        let mut c = asking_bank();
        let user = async {
            let (question, answer) = questions.recv().await.unwrap();
            assert!(matches!(question, Phase::Challenge(_)));
            let _ = answer.send(PromptAnswer::Code(SecretString::new("123456".into())));
        };
        let (r, ()) = tokio::join!(c.fetch(&ctx), user);
        assert_eq!(r.unwrap().transactions.len(), 1);
    }

    #[tokio::test]
    async fn a_cancel_while_the_tan_is_asked_sends_no_order() {
        let (prompt, mut questions) = FetchPrompt::channel();
        let ctx = ConnectContext {
            prompt: Some(prompt),
            ..context()
        };
        let mut c = asking_bank();
        let user = async {
            let (_, answer) = questions.recv().await.unwrap();
            ctx.cancelled.set();
            let _ = answer.send(PromptAnswer::Code(SecretString::new("123456".into())));
        };
        let (r, ()) = tokio::join!(c.fetch(&ctx), user);
        assert!(matches!(r, Err(CoreError::SessionClosed)));
    }

    #[tokio::test]
    async fn a_skipped_tan_keeps_the_accounts_without_the_bookings() {
        let (prompt, mut questions) = FetchPrompt::channel();
        let ctx = ConnectContext {
            prompt: Some(prompt),
            ..context()
        };
        let mut c = asking_bank();
        let user = async {
            let (_, answer) = questions.recv().await.unwrap();
            let _ = answer.send(PromptAnswer::Skip);
        };
        let (r, ()) = tokio::join!(c.fetch(&ctx), user);
        let r = r.unwrap();
        assert_eq!((r.accounts.len(), r.transactions.len()), (1, 0));
        assert!(r.approval_skipped);
    }

    #[tokio::test]
    async fn an_automatic_sync_does_not_ask_and_keeps_the_accounts() {
        let r = asking_bank().fetch(&context()).await.unwrap();
        assert_eq!((r.accounts.len(), r.transactions.len()), (1, 0));
        assert!(r.approval_skipped);
    }

    #[tokio::test]
    async fn after_a_cancel_no_order_goes_out() {
        let ctx = context();
        ctx.cancelled.set();
        let r = asking_bank().fetch(&ctx).await;
        assert!(matches!(r, Err(CoreError::SessionClosed)));
    }

    #[tokio::test]
    async fn template_flow_returns_one_account_and_booking() {
        let ctx = context();
        let mut c = TemplateConnector::default();
        assert!(matches!(c.begin(&ctx).await.unwrap(), Phase::Ready));
        let r = c.fetch(&ctx).await.unwrap();
        assert_eq!((r.accounts.len(), r.transactions.len()), (1, 1));
    }
}
