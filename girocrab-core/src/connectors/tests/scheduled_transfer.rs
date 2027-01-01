//! Scheduled transfer changes (HKCSA / HKCSL): the connector gets the job, and once the bank
//! accepted it the vault mirrors it until the next fetch matches the order again.

use std::sync::Arc;

use async_trait::async_trait;

use super::*;
use crate::models::ScheduledTransferAction as Action;
use crate::vault::Vault;

struct Accepting;

#[async_trait]
impl BankConnector for Accepting {
    async fn begin(&mut self, _: &ConnectContext) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }
    async fn respond(&mut self, _: &ConnectContext, _: ChallengeResponse) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }
    async fn fetch(&mut self, _: &ConnectContext) -> CoreResult<FetchResult> {
        Ok(FetchResult::default())
    }
    async fn send_scheduled_transfer(
        &mut self,
        _: &ConnectContext,
        job: &ScheduledTransferJob,
    ) -> CoreResult<Phase> {
        assert!(!job.order_id.is_empty());
        Ok(Phase::Ready)
    }
    fn transfer_result(&self) -> TransferResult {
        TransferResult::Executed { instant: false }
    }
}

/// An account with two numbered scheduled transfers, as a fetch leaves them.
pub(super) fn vault_with_orders() -> (Arc<Vault>, i64, Vec<i64>) {
    let vault = Vault::open(
        crate::test_support::thread_temp_path("scheduled-transfer")
            .to_string_lossy()
            .into(),
        vec![8u8; 32],
    )
    .unwrap();
    let account_id = {
        let db = vault.db().unwrap();
        db.execute(
            "INSERT INTO account_groups(name, sf_symbol, sort_order) VALUES ('G', 'tray', 1)",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, kind)
             VALUES ((SELECT min(id) FROM account_groups), 'a', 'a', 'checking')",
            [],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    let order = |id: &str, cents: i64, date: &str| RemoteScheduledTransfer {
        account_ref: "a".into(),
        order_id: id.into(),
        recipient_name: "Vermieter".into(),
        recipient_iban: "DE89370400440532013000".into(),
        amount_cents: cents,
        purpose: "Miete".into(),
        execution_date: date.into(),
        can_change: true,
        can_delete: true,
        ..Default::default()
    };
    let (a, b) = (
        order("A1", 85_000, "2999-01-15"),
        order("B2", 2_500, "2999-02-01"),
    );
    crate::planned::reconcile_scheduled(&vault.db().unwrap(), account_id, &[&a, &b]).unwrap();
    let ids = vault
        .list_scheduled_transfers(vec![account_id])
        .unwrap()
        .iter()
        .map(|o| o.id)
        .collect();
    (vault, account_id, ids)
}

pub(super) fn job(action: Action, row_id: i64, order_id: &str) -> ScheduledTransferJob {
    ScheduledTransferJob {
        action,
        row_id,
        source_iban: "DE02120300000000202051".into(),
        source_owner: "A".into(),
        order_id: order_id.into(),
        end_to_end_id: String::new(),
        recipient_name: "Neuer Vermieter".into(),
        recipient_iban: "DE89370400440532013000".into(),
        recipient_bic: None,
        amount_cents: 90_000,
        purpose: "Miete neu".into(),
        execution_date: "2999-03-01".into(),
    }
}

async fn run(vault: &Arc<Vault>, account_id: i64, order: ScheduledTransferJob) {
    let ctx = ConnectContext {
        connection_id: 1,
        since: "2020-01-01".into(),
        ..Default::default()
    };
    let s = TransferSession::new(
        Arc::clone(vault),
        Box::new(Accepting),
        ctx,
        OrderKind::Scheduled(order),
        account_id,
    );
    assert!(matches!(
        s.start().await.unwrap(),
        TransferStep::Finished { .. }
    ));
}

#[test]
fn only_numbered_open_orders_are_listed() {
    let (v, acc, ids) = vault_with_orders();
    assert_eq!(ids.len(), 2);
    let all = v.list_scheduled_transfers(vec![]).unwrap();
    assert_eq!(all[0].order_id, "A1");
    assert!(all[0].can_change && all[0].can_delete);
    assert!(
        v.list_scheduled_transfers(vec![acc + 1])
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn deleting_removes_only_that_order() {
    let (v, acc, ids) = vault_with_orders();
    run(&v, acc, job(Action::Delete, ids[0], "A1")).await;
    let left = v.list_scheduled_transfers(vec![acc]).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].order_id, "B2");
    // it is gone from the planned list too, and a later fetch cannot bring it back
    assert_eq!(v.count_planned_payments().unwrap(), 1);
}

#[tokio::test]
async fn changing_rewrites_the_order_and_waits_for_its_new_number() {
    let (v, acc, ids) = vault_with_orders();
    run(&v, acc, job(Action::Change, ids[0], "A1")).await;
    let rows = v.list_planned_payments(None, None, vec![acc]).unwrap();
    assert_eq!(rows.len(), 2);
    let changed = rows.iter().find(|p| p.amount_cents == -90_000).unwrap();
    assert_eq!(
        (changed.counterparty.as_str(), changed.date.as_str()),
        ("Neuer Vermieter", "2999-03-01")
    );
    // the bank numbers it anew: only the untouched order stays listed for a change
    let listed = v.list_scheduled_transfers(vec![acc]).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].order_id, "B2");
    // the next fetch matches the changed row by its content and numbers it again
    let again = RemoteScheduledTransfer {
        account_ref: "a".into(),
        order_id: "A2".into(),
        recipient_name: "Neuer Vermieter".into(),
        recipient_iban: "DE89370400440532013000".into(),
        amount_cents: 90_000,
        purpose: "Miete neu".into(),
        execution_date: "2999-03-01".into(),
        ..Default::default()
    };
    let b = RemoteScheduledTransfer {
        order_id: "B2".into(),
        amount_cents: 2_500,
        purpose: "Miete".into(),
        execution_date: "2999-02-01".into(),
        recipient_name: "Vermieter".into(),
        ..again.clone()
    };
    crate::planned::reconcile_scheduled(&v.db().unwrap(), acc, &[&again, &b]).unwrap();
    let listed = v.list_scheduled_transfers(vec![acc]).unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|o| o.order_id.as_str())
            .collect::<Vec<_>>(),
        ["B2", "A2"]
    );
    assert_eq!(v.count_planned_payments().unwrap(), 2);
}

#[test]
fn begin_checks_the_stored_order_and_the_new_data_before_the_tan() {
    use crate::models::ScheduledTransferRequest;
    let (v, path) = demo_vault();
    let acc = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.name == "Musterbank Girokonto" && a.connection_id.is_some())
        .unwrap();
    let order = RemoteScheduledTransfer {
        account_ref: "x".into(),
        order_id: "A1".into(),
        recipient_name: "Vermieter".into(),
        recipient_iban: "DE89370400440532013000".into(),
        amount_cents: 85_000,
        purpose: "Miete".into(),
        execution_date: "2999-01-15".into(),
        can_change: true,
        can_delete: true,
        ..Default::default()
    };
    crate::planned::reconcile_scheduled(&v.db().unwrap(), acc.id, &[&order]).unwrap();
    let row = v.list_scheduled_transfers(vec![acc.id]).unwrap()[0].id;
    let request = |action, row_id, iban: &str, cents, date: &str| ScheduledTransferRequest {
        account_id: acc.id,
        action,
        order_row_id: row_id,
        recipient_name: "Vermieter".into(),
        recipient_iban: iban.into(),
        recipient_bic: None,
        amount_cents: cents,
        purpose: "Miete".into(),
        execution_date: date.into(),
    };
    let good = "DE89370400440532013000";
    let invalid = |r: ScheduledTransferRequest| {
        matches!(
            v.clone().begin_scheduled_transfer(r, "pin".into(), true),
            Err(CoreError::InvalidInput { .. })
        )
    };
    // the order must exist for this account
    assert!(invalid(request(
        Action::Delete,
        9_999,
        good,
        100,
        "2999-01-15"
    )));
    let mut other = request(Action::Delete, row, good, 100, "2999-01-15");
    other.account_id = acc.id + 1000;
    assert!(
        v.clone()
            .begin_scheduled_transfer(other, "pin".into(), true)
            .is_err()
    );
    // a change is checked like a new transfer
    assert!(invalid(request(
        Action::Change,
        row,
        "DE00",
        100,
        "2999-01-15"
    )));
    assert!(invalid(request(Action::Change, row, good, 0, "2999-01-15")));
    assert!(invalid(request(
        Action::Change,
        row,
        good,
        100,
        "2000-01-15"
    )));
    assert!(invalid(request(Action::Change, row, good, 100, "morgen")));
    // valid ones go through to the TAN step
    assert!(
        v.clone()
            .begin_scheduled_transfer(
                request(Action::Change, row, good, 100, "2999-01-15"),
                "pin".into(),
                true
            )
            .is_ok()
    );
    assert!(
        v.clone()
            .begin_scheduled_transfer(
                request(Action::Delete, row, good, 100, "2999-01-15"),
                "pin".into(),
                true
            )
            .is_ok()
    );
    // what the bank forbids stays refused
    v.db()
        .unwrap()
        .execute(
            "UPDATE planned_transfers SET can_delete = 0 WHERE id = ?1",
            [row],
        )
        .unwrap();
    assert!(invalid(request(
        Action::Delete,
        row,
        good,
        100,
        "2999-01-15"
    )));
    assert!(
        v.clone()
            .begin_scheduled_transfer(
                request(Action::Change, row, good, 100, "2999-01-15"),
                "pin".into(),
                true
            )
            .is_ok()
    );
    v.db()
        .unwrap()
        .execute(
            "UPDATE planned_transfers SET can_change = 0 WHERE id = ?1",
            [row],
        )
        .unwrap();
    assert!(invalid(request(
        Action::Change,
        row,
        good,
        100,
        "2999-01-15"
    )));
    // an order the bank has not numbered cannot be addressed
    v.db()
        .unwrap()
        .execute(
            "UPDATE planned_transfers SET bank_order_id = '' WHERE id = ?1",
            [row],
        )
        .unwrap();
    assert!(invalid(request(
        Action::Delete,
        row,
        good,
        100,
        "2999-01-15"
    )));
    let _ = std::fs::remove_file(path);
}
