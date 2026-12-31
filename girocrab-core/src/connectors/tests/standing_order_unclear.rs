//! A new standing order whose outcome is unknown: the vault remembers it before it is sent (#4314).

use std::sync::Arc;

use super::direct_debit_unclear::{Bank, account, after_a_kill, cut, vault};
use super::*;
use crate::models::StandingOrderAction as Action;
use crate::vault::Vault;

const PURPOSE: &str = "Miete, Größe 60 m², „Süd“, \"Haus 5\", {ab}";

pub(super) fn session(
    v: &Arc<Vault>,
    action: Action,
    bank: impl BankConnector + 'static,
) -> TransferSession {
    let ctx = ConnectContext {
        connection_id: 1,
        since: "2020-01-01".into(),
        ..Default::default()
    };
    let job = StandingOrderJob {
        action,
        source_iban: "DE02120300000000202051".into(),
        source_owner: "A".into(),
        order_id: "A1".into(),
        recipient_name: "Jörg Müller".into(),
        recipient_iban: "DE89370400440532013000".into(),
        recipient_bic: None,
        amount_cents: 85_000,
        purpose: PURPOSE.into(),
        first_date: "2099-01-01".into(),
        last_date: Some("2099-12-01".into()),
        time_unit: "M".into(),
        interval: 1,
        exec_day: 1,
    };
    let order = OrderKind::Standing(job);
    TransferSession::new(Arc::clone(v), Box::new(bank), ctx, order, account(v))
}

/// The notes as they are stored. Read from the settings, so this file compiles without them and the
/// tests fail there for their reason (fix-proof).
pub(super) fn notes(v: &Vault) -> Vec<serde_json::Value> {
    v.db()
        .unwrap()
        .prepare("SELECT value FROM settings WHERE key LIKE 'standing_order.%'")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|value| serde_json::from_str(&value.unwrap()).unwrap())
        .collect()
}

/// The orders among them that are unclear.
fn unclear(v: &Vault) -> Vec<serde_json::Value> {
    let open = notes(v).into_iter().filter(|n| n["state"] == "open");
    open.map(|n| n["order"].clone()).collect()
}

/// Every point of a dialog at which the app or the user can end it.
#[tokio::test(start_paused = true)]
async fn an_order_is_unclear_exactly_if_the_bank_may_have_it() {
    for (point, bank, steps, sent, open) in [
        ("not started", Bank::AsksPush, 0, false, false),
        ("login approval", Bank::LoginPush, 1, false, false),
        ("order on its way", Bank::HangsOnOrder, 1, true, true),
        ("TAN asked", Bank::AsksTan, 1, true, false),
        ("TAN on its way", Bank::HangsOnTan, 2, true, true),
        ("app approval", Bank::AsksPush, 1, true, true),
    ] {
        for end in ["killed", "dropped", "cancelled"] {
            let case = format!("{point}, {end}");
            let (v, _dir) = vault();
            let s = session(&v, Action::Create, bank);
            if steps > 0 {
                cut(s.start()).await;
            }
            if steps > 1 {
                cut(s.submit_code("123456".into())).await;
            }
            assert_eq!(unclear(&v).len(), 0, "{case}: still running");
            match (end, open) {
                ("cancelled", true) => {
                    let CancelOutcome::CancellationUnknown { reason } = s.cancel().await else {
                        panic!("{case}: not unclear")
                    };
                    assert!(reason.contains("Dauerauftrag"), "{case}: {reason}");
                }
                ("cancelled", false) => {
                    assert_eq!(s.cancel().await, CancelOutcome::Cancelled, "{case}");
                }
                ("dropped", _) => drop(s),
                _ => {}
            }
            // only an app that was killed learns of it at its next start
            let known = open && end != "killed";
            assert_eq!(unclear(&v).len(), usize::from(known), "{case}: at once");
            let (next, _dir) = after_a_kill(&v);
            assert_eq!(unclear(&next).len(), usize::from(open), "{case}");
            if !sent {
                assert_eq!(notes(&next).len(), 0, "{case}: no trace");
            }
        }
    }
}

#[tokio::test]
async fn an_unclear_answer_is_remembered_after_a_restart_and_counts_nowhere() {
    for bank in [Bank::AnswersUnclear, Bank::Drops] {
        let (v, _dir) = vault();
        let counted = |v: &Vault| {
            let planned = v.list_planned_payments(None, Some("2099-12-31".into()), vec![]);
            let orders = v.list_standing_orders(vec![]).unwrap();
            format!("{orders:?} {:?}", planned.unwrap())
        };
        let before = counted(&v);
        let step = session(&v, Action::Create, bank).start().await.unwrap();
        assert!(matches!(step, TransferStep::OutcomeUnknown { .. }));
        let (next, _dir) = after_a_kill(&v);
        let mut orders = unclear(&next);
        assert_eq!(orders.len(), 1);
        assert!(orders[0]["sent_ms"].take().as_i64() > Some(0));
        assert_eq!(
            orders[0],
            serde_json::json!({
                "sent_ms": null, "recipient_name": "Jörg Müller",
                "recipient_iban": "DE89370400440532013000", "amount_cents": 85_000,
                "purpose": PURPOSE, "first_date": "2099-01-01", "last_date": "2099-12-01",
                "time_unit": "M", "interval": 1, "exec_day": 1,
            })
        );
        assert_eq!(counted(&next), before);
    }
}

#[tokio::test]
async fn a_clear_answer_settles_the_order_at_once() {
    for (bank, accepted) in [
        (Bank::Accepts, true),
        (Bank::AsksTan, true),
        (Bank::Refuses, false),
        (Bank::RefusesTan, false),
        (Bank::DropsBeforeOrder, false),
    ] {
        let (v, _dir) = vault();
        let before = v.list_standing_orders(vec![]).unwrap().len();
        let s = session(&v, Action::Create, bank);
        let mut step = s.start().await;
        if matches!(step, Ok(TransferStep::NeedsChallenge { .. })) {
            step = s.submit_code("123456".into()).await;
        }
        assert_eq!(matches!(step, Ok(TransferStep::Finished { .. })), accepted);
        assert_eq!(step.is_err(), !accepted);
        drop(s);
        let (next, _dir) = after_a_kill(&v);
        // a mark without the order: a copy of the vault may still call it unclear
        assert_eq!(notes(&next), [serde_json::json!({"state": "settled"})]);
        let listed = next.list_standing_orders(vec![]).unwrap().len();
        assert_eq!(listed, before + usize::from(accepted));
    }
}

/// Ending the dialog waits for the network, and the app may end meanwhile.
#[tokio::test(start_paused = true)]
async fn an_accepted_order_is_stored_before_the_dialog_ends() {
    let (v, _dir) = vault();
    let before = v.list_standing_orders(vec![]).unwrap().len();
    let s = session(&v, Action::Create, Bank::HangsAtTheEnd);
    s.start().await.unwrap();
    cut(s.poll()).await;
    let (next, _dir) = after_a_kill(&v);
    assert_eq!(unclear(&next).len(), 0);
    assert_eq!(next.list_standing_orders(vec![]).unwrap().len(), before + 1);
}

#[tokio::test(start_paused = true)]
async fn an_unclear_answer_is_remembered_before_the_dialog_ends() {
    for bank in [Bank::AnswersUnclearAndHangs, Bank::DropsAndHangs] {
        let (v, _dir) = vault();
        let s = session(&v, Action::Create, bank);
        cut(s.start()).await;
        assert_eq!(unclear(&v).len(), 1, "still running");
        let limit = std::time::Duration::from_secs(1);
        let outcome = tokio::time::timeout(limit, s.cancel()).await;
        let outcome = outcome.expect("answers without the bank");
        assert!(matches!(outcome, CancelOutcome::CancellationUnknown { .. }));
        drop(s);
        assert_eq!(unclear(&v).len(), 1);
    }
}

/// From now on nothing can be written to `table`.
fn fill(v: &Vault, table: &str) {
    let full = format!(
        "CREATE TRIGGER full BEFORE INSERT ON {table} BEGIN SELECT RAISE(ABORT, 'disk full'); END;"
    );
    v.db().unwrap().execute_batch(&full).unwrap();
}

#[tokio::test]
async fn an_accepted_order_that_cannot_be_listed_is_unclear() {
    let (v, _dir) = vault();
    fill(&v, "standing_orders");
    let step = session(&v, Action::Create, Bank::Accepts).start().await;
    let Ok(TransferStep::Finished { outcome }) = step else {
        panic!("an accepted order must finish")
    };
    assert!(outcome.record_error.is_some());
    assert_eq!(unclear(&v).len(), 1);
}

/// Otherwise an order the bank certainly does not have is unclear after the next start.
#[tokio::test]
async fn a_refusal_that_could_not_be_noted_is_noted_when_the_session_ends() {
    let full = "CREATE TRIGGER full BEFORE INSERT ON settings WHEN NEW.value LIKE '%settled%'
         BEGIN SELECT RAISE(ABORT, 'disk full'); END;
         CREATE TRIGGER full_too BEFORE DELETE ON settings
         BEGIN SELECT RAISE(ABORT, 'disk full'); END;";
    for bank in [Bank::Refuses, Bank::RefusesTan, Bank::AsksTan] {
        let (v, _dir) = vault();
        let run = |sql: &str| v.db().unwrap().execute_batch(sql).unwrap();
        run(full);
        let s = session(&v, Action::Create, bank);
        let step = s.start().await;
        match bank {
            Bank::Refuses => assert!(step.is_err()),
            Bank::RefusesTan => assert!(s.submit_code("123456".into()).await.is_err()),
            _ => assert_eq!(s.cancel().await, CancelOutcome::Cancelled),
        }
        run("DROP TRIGGER full; DROP TRIGGER full_too;");
        assert_eq!(unclear(&after_a_kill(&v).0).len(), 1, "control");
        drop(s);
        let settled = [serde_json::json!({"state": "settled"})];
        assert_eq!(notes(&v), settled);
        assert_eq!(notes(&after_a_kill(&v).0), settled);
    }
}

/// Not noted yet, also not while their approval is open.
#[tokio::test]
async fn a_changed_or_deleted_order_gets_no_note() {
    for action in [Action::Change, Action::Delete] {
        let (v, _dir) = vault();
        let step = session(&v, action, Bank::Drops).start().await.unwrap();
        assert!(matches!(step, TransferStep::OutcomeUnknown { .. }));
        let s = session(&v, action, Bank::AsksPush);
        s.start().await.unwrap();
        s.cancel().await;
        assert_eq!(notes(&v).len(), 0);
    }
}
