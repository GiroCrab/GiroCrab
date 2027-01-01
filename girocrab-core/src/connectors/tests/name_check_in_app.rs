//! The bank can ask for the approval in its app while the name check is on screen here.

use async_trait::async_trait;

use super::direct_debit_unclear::{unclear_cancel, vault};
use super::*;

/// Asks for the name; `in_app`: and already for the approval in its app. Or declines instant
/// and does not answer the end of the dialog.
struct Bank {
    in_app: bool,
    declines: bool,
    submitted: bool,
}

#[async_trait]
impl BankConnector for Bank {
    async fn begin(&mut self, _: &ConnectContext) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }
    async fn respond(&mut self, _: &ConnectContext, _: ChallengeResponse) -> CoreResult<Phase> {
        Err(CoreError::SessionClosed)
    }
    async fn fetch(&mut self, _: &ConnectContext) -> CoreResult<FetchResult> {
        Ok(FetchResult::default())
    }
    async fn finish(&mut self, _: &ConnectContext) {
        if std::mem::take(&mut self.declines) {
            std::future::pending::<()>().await;
        }
    }
    async fn send_transfer(&mut self, _: &ConnectContext, _: &TransferJob) -> CoreResult<Phase> {
        self.submitted = true;
        if self.declines {
            return Ok(Phase::Ready);
        }
        Ok(Phase::ConfirmPayee(PayeeCheck {
            result: PayeeMatch::NoMatch,
            entered_name: "B".into(),
            iban: String::new(),
            bank_name: None,
            reason: None,
            notice: None,
        }))
    }
    fn transfer_result(&self) -> TransferResult {
        TransferResult::InstantDeclined { reason: "r".into() }
    }
    fn order_submitted(&self) -> bool {
        self.submitted
    }
    fn approval_open_in_app(&self) -> bool {
        self.in_app
    }
}

fn session(
    v: &std::sync::Arc<crate::vault::Vault>,
    in_app: bool,
    declines: bool,
) -> TransferSession {
    let bank = Bank {
        in_app,
        declines,
        submitted: false,
    };
    let job = TransferJob {
        source_iban: "DE02120300000000202051".into(),
        source_owner: "A".into(),
        recipient_name: "B".into(),
        recipient_iban: "DE89370400440532013000".into(),
        recipient_bic: None,
        amount_cents: 100,
        purpose: "x".into(),
        instant: true,
        execution_date: None,
        end_to_end_id: "GC1".into(),
    };
    let ctx = ConnectContext {
        connection_id: 1,
        since: "2020-01-01".into(),
        ..Default::default()
    };
    let account = v.list_accounts().unwrap().remove(0).id;
    let order = OrderKind::Single(job);
    TransferSession::new(
        std::sync::Arc::clone(v),
        Box::new(bank),
        ctx,
        order,
        account,
    )
}

#[tokio::test]
async fn a_name_check_is_only_unclear_next_to_an_open_app_approval() {
    for in_app in [false, true] {
        let (v, _dir) = vault();
        let s = session(&v, in_app, false);
        let step = s.start().await;
        assert!(matches!(
            step,
            Ok(TransferStep::NeedsPayeeConfirmation { .. })
        ));
        let outcome = s.cancel().await;
        if in_app {
            unclear_cancel(outcome);
        } else {
            assert_eq!(outcome, CancelOutcome::Cancelled);
        }
    }
}

/// A clear answer: nothing went out, also when the caller gives up while the dialog ends.
#[tokio::test(start_paused = true)]
async fn a_declined_instant_transfer_is_not_unclear() {
    let (v, _dir) = vault();
    let s = session(&v, false, true);
    let limit = std::time::Duration::from_secs(1);
    let ended = tokio::time::timeout(limit, s.start()).await;
    assert!(ended.is_err(), "control: dropped");
    assert_eq!(s.cancel().await, CancelOutcome::Cancelled);
}
