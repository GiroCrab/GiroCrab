//! What the bank accepted is stored before the dialog ends: that waits for the network, and the app may
//! end meanwhile. For collections and standing orders see `direct_debit_unclear`, `standing_order_unclear`.

use std::sync::Arc;

use async_trait::async_trait;

use super::direct_debit_unclear::cut;
use super::scheduled_transfer::{job as scheduled, vault_with_orders};
use super::*;
use crate::connectors::fints::sepa::BatchPayment;
use crate::models::ScheduledTransferAction as Action;

/// Accepts every order and never answers the end of the dialog.
struct NeverEnds;

#[async_trait]
impl BankConnector for NeverEnds {
    async fn begin(&mut self, _: &ConnectContext) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }
    async fn respond(&mut self, _: &ConnectContext, _: ChallengeResponse) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }
    async fn fetch(&mut self, _: &ConnectContext) -> CoreResult<FetchResult> {
        Ok(FetchResult::default())
    }
    async fn send_transfer(&mut self, _: &ConnectContext, _: &TransferJob) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }
    async fn send_batch_transfer(
        &mut self,
        _: &ConnectContext,
        _: &BatchTransferJob,
    ) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }
    async fn send_scheduled_transfer(
        &mut self,
        _: &ConnectContext,
        _: &ScheduledTransferJob,
    ) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }
    fn transfer_result(&self) -> TransferResult {
        TransferResult::Executed { instant: false }
    }
    async fn finish(&mut self, _: &ConnectContext) {
        std::future::pending().await
    }
}

#[tokio::test(start_paused = true)]
async fn an_accepted_transfer_is_stored_before_the_dialog_ends() {
    let single = TransferJob {
        source_iban: "DE02120300000000202051".into(),
        source_owner: "A".into(),
        recipient_name: "B".into(),
        recipient_iban: "DE89370400440532013000".into(),
        recipient_bic: None,
        amount_cents: 100,
        purpose: "x".into(),
        instant: false,
        execution_date: None,
        end_to_end_id: "GC1".into(),
    };
    let batch = BatchTransferJob {
        source_iban: single.source_iban.clone(),
        source_owner: "A".into(),
        payments: vec![BatchPayment {
            name: "B".into(),
            iban: single.recipient_iban.clone(),
            bic: None,
            amount_cents: 100,
            purpose: "x".into(),
            end_to_end_id: "GCB1".into(),
        }],
        batch_booking: true,
        execution_date: None,
    };
    for kind in ["single", "batch", "deleted scheduled"] {
        let (v, account_id, ids) = vault_with_orders();
        // new bookings, scheduled transfers left
        let (order, stored) = match kind {
            "single" => (OrderKind::Single(single.clone()), (1, 2)),
            "batch" => {
                let (batch, summary) = (batch.clone(), single.clone());
                (OrderKind::Batch { batch, summary }, (1, 2))
            }
            _ => {
                let job = scheduled(Action::Delete, ids[0], "A1");
                (OrderKind::Scheduled(job), (0, 1))
            }
        };
        let ctx = ConnectContext::default();
        let s = TransferSession::new(Arc::clone(&v), Box::new(NeverEnds), ctx, order, account_id);
        cut(s.start()).await;
        let pending = "SELECT count(*) FROM transactions WHERE external_id LIKE 'pending-%'";
        let booked: i64 = v
            .db()
            .unwrap()
            .query_row(pending, [], |r| r.get(0))
            .unwrap();
        let left = v.list_scheduled_transfers(vec![account_id]).unwrap().len();
        assert_eq!((booked, left), stored, "{kind}");
        let cancelled = s.cancel().await;
        assert!(
            matches!(cancelled, CancelOutcome::CancellationFailed { .. }),
            "{kind}: {cancelled:?}"
        );
    }
}
