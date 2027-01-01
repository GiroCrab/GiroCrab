//! A connector that sends an order but never says what became of it: the app must not call the
//! order executed.

use async_trait::async_trait;

use super::*;
use crate::connectors::fints::sepa::BatchPayment;
use crate::models::{ScheduledTransferAction, StandingOrderAction};
use crate::vault::Vault;

const SOURCE: &str = "DE02120300000000202051";
const RECIPIENT: &str = "DE89370400440532013000";
const DAY: &str = "2099-01-15";

/// Takes every order. `transfer_result` is left out on purpose.
struct Silent;

#[async_trait]
impl BankConnector for Silent {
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
    async fn send_standing_order(
        &mut self,
        _: &ConnectContext,
        _: &StandingOrderJob,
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
}

fn transfer(instant: bool) -> TransferJob {
    TransferJob {
        source_iban: SOURCE.into(),
        source_owner: "A".into(),
        recipient_name: "B".into(),
        recipient_iban: RECIPIENT.into(),
        recipient_bic: None,
        amount_cents: 1_000,
        purpose: "x".into(),
        instant,
        execution_date: None,
        end_to_end_id: "GC1".into(),
    }
}

fn orders() -> Vec<(&'static str, OrderKind)> {
    let batch = BatchTransferJob {
        source_iban: SOURCE.into(),
        source_owner: "A".into(),
        payments: vec![BatchPayment {
            name: "B".into(),
            iban: RECIPIENT.into(),
            bic: None,
            amount_cents: 1_000,
            purpose: String::new(),
            end_to_end_id: "GCB1".into(),
        }],
        batch_booking: true,
        execution_date: None,
    };
    let standing = StandingOrderJob {
        action: StandingOrderAction::Create,
        source_iban: SOURCE.into(),
        source_owner: "A".into(),
        order_id: String::new(),
        recipient_name: "B".into(),
        recipient_iban: RECIPIENT.into(),
        recipient_bic: None,
        amount_cents: 1_000,
        purpose: "x".into(),
        first_date: DAY.into(),
        last_date: None,
        time_unit: "M".into(),
        interval: 1,
        exec_day: 15,
    };
    let scheduled = ScheduledTransferJob {
        action: ScheduledTransferAction::Delete,
        row_id: 1,
        source_iban: SOURCE.into(),
        source_owner: "A".into(),
        order_id: "7".into(),
        end_to_end_id: String::new(),
        recipient_name: "B".into(),
        recipient_iban: RECIPIENT.into(),
        recipient_bic: None,
        amount_cents: 1_000,
        purpose: "x".into(),
        execution_date: DAY.into(),
    };
    vec![
        ("transfer", OrderKind::Single(transfer(false))),
        ("instant transfer", OrderKind::Single(transfer(true))),
        (
            "batch",
            OrderKind::Batch {
                batch,
                summary: transfer(false),
            },
        ),
        ("standing order", OrderKind::Standing(standing)),
        ("scheduled transfer", OrderKind::Scheduled(scheduled)),
    ]
}

#[tokio::test]
async fn an_order_nobody_called_executed_ends_as_unclear() {
    for (name, order) in orders() {
        let dir = crate::test_support::TempDir::new("girocrab-silent-connector");
        let path = dir.join("v.db").to_string_lossy().into_owned();
        let vault = Vault::open(path, vec![7u8; 32]).unwrap();
        let ctx = ConnectContext {
            connection_id: 1,
            since: "2020-01-01".into(),
            ..Default::default()
        };
        let session = TransferSession::new(vault, Box::new(Silent), ctx, order, 1);
        let step = session.start().await.unwrap();
        assert!(
            matches!(&step, TransferStep::OutcomeUnknown { reason, .. } if !reason.is_empty()),
            "{name}: {step:?}"
        );
    }
}
