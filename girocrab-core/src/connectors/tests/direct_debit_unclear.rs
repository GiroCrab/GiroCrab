//! A direct debit whose outcome is unknown: the mandates remember it until it is settled.

use std::sync::Arc;

use async_trait::async_trait;

use super::*;
use crate::mandates::{CollectionItem, Mandate, MandateInput, MandateScheme};
use crate::test_support::TempDir;
use crate::vault::Vault;

/// What the bank does with the collection, or another noted order (`standing_order_unclear`).
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Bank {
    Accepts,
    /// Its answer leaves the result open.
    AnswersUnclear,
    /// The connection drops after the order was sent.
    Drops,
    Refuses,
    /// Asks for a TAN to type: without it the bank executes nothing.
    AsksTan,
    /// Waits for the approval in its app, which only the bank sees.
    AsksPush,
    /// The same, and it never answers the end of the dialog.
    HangsAtTheEnd,
    /// Wants the login approved in its app, then a typed TAN for the order.
    LoginPush,
    /// Never answers the order.
    HangsOnOrder,
    /// Asks for a TAN to type and never answers it.
    HangsOnTan,
    /// Asks for a TAN to type and says it is wrong.
    RefusesTan,
    /// Never answers a question that comes before the order.
    HangsBeforeOrder,
    /// Never answers what is asked to prepare the order.
    HangsWhilePreparing,
    /// The connection drops before the order left.
    DropsBeforeOrder,
    /// Its answer leaves the result open, and it never answers the end of the dialog.
    AnswersUnclearAndHangs,
    /// The connection drops after the order was sent, and the end of the dialog waits for it.
    DropsAndHangs,
}

fn challenge(kind: ChallengeKind) -> Phase {
    Phase::Challenge(Challenge {
        kind,
        title: String::new(),
        message: "TAN".into(),
        method_name: String::new(),
        redirect_url: None,
        image: None,
        expires_in_seconds: None,
        poll_interval_seconds: 0,
    })
}

#[async_trait]
impl BankConnector for Bank {
    async fn begin(&mut self, _: &ConnectContext) -> CoreResult<Phase> {
        match self {
            Bank::LoginPush => Ok(challenge(ChallengeKind::DecoupledPush)),
            _ => Ok(Phase::Ready),
        }
    }
    async fn respond(&mut self, _: &ConnectContext, r: ChallengeResponse) -> CoreResult<Phase> {
        match self {
            Bank::HangsOnTan => std::future::pending().await,
            Bank::RefusesTan => Err(CoreError::Authentication {
                message: "wrong TAN".into(),
            }),
            Bank::AsksPush if matches!(r, ChallengeResponse::Poll) => {
                match challenge(ChallengeKind::DecoupledPush) {
                    Phase::Challenge(c) => Ok(Phase::Pending(c)),
                    other => Ok(other),
                }
            }
            _ => Ok(Phase::Ready),
        }
    }
    async fn fetch(&mut self, _: &ConnectContext) -> CoreResult<FetchResult> {
        Ok(FetchResult::default())
    }
    async fn prepare_direct_debit(&mut self, _: &ConnectContext, _: &DebitJob) -> CoreResult<()> {
        match self {
            Bank::HangsWhilePreparing => std::future::pending().await,
            _ => Ok(()),
        }
    }
    async fn send_direct_debit(&mut self, _: &ConnectContext, _: &DebitJob) -> CoreResult<Phase> {
        self.answer().await
    }
    async fn send_standing_order(
        &mut self,
        _: &ConnectContext,
        _: &StandingOrderJob,
    ) -> CoreResult<Phase> {
        self.answer().await
    }
    async fn finish(&mut self, _: &ConnectContext) {
        if matches!(
            self,
            Bank::HangsAtTheEnd | Bank::AnswersUnclearAndHangs | Bank::DropsAndHangs
        ) {
            std::future::pending().await
        }
    }
    fn transfer_result(&self) -> TransferResult {
        match self {
            Bank::AnswersUnclear | Bank::AnswersUnclearAndHangs => {
                TransferResult::Unknown { reason: "x".into() }
            }
            _ => TransferResult::Executed { instant: false },
        }
    }
    fn order_submitted(&self) -> bool {
        !matches!(
            self,
            Bank::Refuses
                | Bank::DropsBeforeOrder
                | Bank::HangsBeforeOrder
                | Bank::HangsWhilePreparing
        )
    }
}

impl Bank {
    /// To the order itself.
    async fn answer(&self) -> CoreResult<Phase> {
        match self {
            Bank::Drops | Bank::DropsAndHangs | Bank::DropsBeforeOrder => Err(CoreError::Network {
                message: "connection lost".into(),
            }),
            Bank::Refuses => Err(CoreError::Bank {
                code: "9010".into(),
                message: "refused".into(),
            }),
            Bank::HangsOnOrder | Bank::HangsBeforeOrder => std::future::pending().await,
            Bank::AsksTan | Bank::LoginPush | Bank::HangsOnTan | Bank::RefusesTan => {
                Ok(challenge(ChallengeKind::Code))
            }
            Bank::AsksPush | Bank::HangsAtTheEnd => Ok(challenge(ChallengeKind::DecoupledPush)),
            _ => Ok(Phase::Ready),
        }
    }
}

pub(in crate::connectors) fn day(offset: i64) -> String {
    (crate::dates::today() + crate::dates::days(offset)).to_string()
}

pub(super) fn account(v: &Vault) -> i64 {
    v.list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.name == "Musterbank Girokonto")
        .unwrap()
        .id
}

/// A vault with the mandates M-1, M-2 and the one-off M-ONCE.
pub(in crate::connectors) fn vault() -> (Arc<Vault>, TempDir) {
    let dir = TempDir::new("girocrab-debit-unclear");
    let path = dir.join("v.db").to_string_lossy().to_string();
    let v = Vault::open(path, vec![6u8; 32]).unwrap();
    v.seed_demo_data().unwrap();
    for m in v.list_mandates(None).unwrap() {
        v.delete_mandate(m.id).unwrap();
    }
    for reference in ["M-1", "M-2", "M-ONCE"] {
        let input = MandateInput {
            account_id: account(&v),
            debtor_name: "Mia Beispiel".into(),
            debtor_iban: "DE89370400440532013000".into(),
            debtor_bic: String::new(),
            reference: reference.into(),
            signed_date: "2025-01-15".into(),
            scheme: MandateScheme::Core,
            one_off: reference == "M-ONCE",
            default_amount_cents: 1500,
            default_purpose: "Beitrag".into(),
            note: String::new(),
            active: true,
        };
        v.save_mandate(None, input).unwrap();
    }
    (v, dir)
}

fn mandate(v: &Vault, reference: &str) -> Mandate {
    v.list_mandates(None)
        .unwrap()
        .into_iter()
        .find(|m| m.reference == reference)
        .unwrap()
}

/// The unclear due date a front end gets. Read from the printed record, so this file compiles
/// without the field and the tests fail there for their reason (fix-proof).
pub(in crate::connectors) fn unclear(v: &Vault, reference: &str) -> Option<String> {
    let text = format!("{:?}", mandate(v, reference));
    let (_, rest) = text.split_once("unclear_due: Some(\"")?;
    Some(rest[..10].to_string())
}

/// A session that hands one mandate to `bank`.
fn session(v: &Arc<Vault>, reference: &str, due: &str, bank: Bank) -> TransferSession {
    let ctx = ConnectContext {
        connection_id: 1,
        since: "2020-01-01".into(),
        ..Default::default()
    };
    session_with(v, reference, due, Box::new(bank), ctx)
}

pub(in crate::connectors) fn session_with(
    v: &Arc<Vault>,
    reference: &str,
    due: &str,
    bank: Box<dyn BankConnector>,
    ctx: ConnectContext,
) -> TransferSession {
    let account_id = account(v);
    let item = CollectionItem {
        mandate_id: mandate(v, reference).id,
        amount_cents: 1500,
        purpose: String::new(),
        last_collection: false,
    };
    let known = v.collection_status([item.mandate_id]).unwrap();
    let plan = v.plan_collection(account_id, &[item], due).unwrap();
    let group = plan.groups.into_iter().next().unwrap();
    let (mandate_ids, collections) = group.rows.into_iter().unzip();
    let job = DebitJob {
        source_iban: "DE02120300000000202051".into(),
        creditor_name: "A".into(),
        creditor_id: plan.creditor_id,
        scheme: group.scheme.debit(),
        sequence: group.sequence,
        collection_date: due.into(),
        collections,
        batch_booking: true,
    };
    let order = OrderKind::Debit(DebitSubmission {
        job,
        mandate_ids,
        known,
    });
    TransferSession::new(Arc::clone(v), bank, ctx, order, account_id)
}

async fn submit(
    v: &Arc<Vault>,
    reference: &str,
    due: &str,
    bank: Bank,
) -> CoreResult<TransferStep> {
    session(v, reference, due, bank).start().await
}

#[tokio::test]
async fn an_unknown_outcome_is_remembered_across_a_restart() {
    for bank in [Bank::AnswersUnclear, Bank::Drops] {
        let (v, _dir) = vault();
        let step = submit(&v, "M-1", &day(5), bank).await.unwrap();
        assert!(matches!(step, TransferStep::OutcomeUnknown { .. }));
        let path = v.file_path();
        drop(v);
        let v = Vault::open(path, vec![6u8; 32]).unwrap();
        assert_eq!(unclear(&v, "M-1"), Some(day(5)));
        assert_eq!(unclear(&v, "M-2"), None, "not part of that file");
    }
}

#[tokio::test]
async fn an_unknown_outcome_does_not_count_as_a_collection() {
    let (v, _dir) = vault();
    for reference in ["M-1", "M-ONCE"] {
        let before = mandate(&v, reference);
        submit(&v, reference, &day(5), Bank::Drops).await.unwrap();
        let after = mandate(&v, reference);
        assert_eq!(unclear(&v, reference), Some(day(5)));
        assert_eq!(after.last_collected, None);
        assert_eq!(after.next_sequence, before.next_sequence);
        assert!(after.active);
        // and the user can submit it again on purpose, a one-off mandate too
        submit(&v, reference, &day(6), Bank::Accepts).await.unwrap();
        assert_eq!(mandate(&v, reference).last_collected, Some(day(6)));
    }
}

#[tokio::test]
async fn a_refused_or_cancelled_collection_is_not_unclear() {
    let (v, _dir) = vault();
    // control: the same mandate, unclear
    submit(&v, "M-2", &day(5), Bank::Drops).await.unwrap();
    assert!(submit(&v, "M-1", &day(5), Bank::Refuses).await.is_err());
    let s = session(&v, "M-1", &day(5), Bank::Accepts);
    assert_eq!(s.cancel().await, CancelOutcome::Cancelled);
    let s = session(&v, "M-1", &day(5), Bank::AsksTan);
    let step = s.start().await.unwrap();
    assert!(matches!(step, TransferStep::NeedsChallenge { .. }));
    assert_eq!(s.cancel().await, CancelOutcome::Cancelled);
    assert_eq!(unclear(&v, "M-1"), None);
    assert_eq!(unclear(&v, "M-2"), Some(day(5)));
}

pub(super) fn unclear_cancel(outcome: CancelOutcome) -> String {
    match outcome {
        CancelOutcome::CancellationUnknown { reason } => reason,
        other => panic!("not unclear: {other:?}"),
    }
}

/// The user may have approved it in the bank's app before cancelling here.
#[tokio::test]
async fn a_collection_cancelled_while_the_app_approval_is_open_is_unclear() {
    let (v, _dir) = vault();
    let s = session(&v, "M-1", &day(5), Bank::AsksPush);
    s.start().await.unwrap();
    assert_eq!(unclear(&v, "M-1"), None, "control: not before the cancel");
    let reason = unclear_cancel(s.cancel().await);
    assert!(reason.contains("Einzug") && !reason.contains("Überweisung"));
    assert_eq!(unclear(&v, "M-1"), Some(day(5)));
    assert_eq!(unclear(&v, "M-2"), None, "not part of that file");
    assert_eq!(mandate(&v, "M-1").last_collected, None);
    assert_eq!(unclear_cancel(s.cancel().await), reason, "asked again");
    assert!(matches!(s.poll().await, Err(CoreError::SessionClosed)));
    let s = session(&v, "M-2", &day(5), Bank::Drops);
    s.start().await.unwrap();
    assert_eq!(unclear_cancel(s.cancel().await), reason, "no answer");
}

/// The end of the dialog waits for the network, and the caller may give up meanwhile.
#[tokio::test(start_paused = true)]
async fn a_cancel_dropped_while_the_dialog_ends_is_remembered_all_the_same() {
    let (v, _dir) = vault();
    let s = session(&v, "M-1", &day(5), Bank::HangsAtTheEnd);
    s.start().await.unwrap();
    let limit = std::time::Duration::from_secs(1);
    let ended = tokio::time::timeout(limit, s.cancel()).await;
    assert!(ended.is_err(), "control: dropped");
    assert_eq!(unclear(&v, "M-1"), Some(day(5)));
    unclear_cancel(s.cancel().await);
}

/// The app ends while the dialog does: the bank has already accepted the collection.
#[tokio::test(start_paused = true)]
async fn an_accepted_collection_is_stored_before_the_dialog_ends() {
    let (v, _dir) = vault();
    let s = session(&v, "M-1", &day(5), Bank::HangsAtTheEnd);
    s.start().await.unwrap();
    cut(s.poll()).await;
    let (next, _dir) = after_a_kill(&v);
    assert_eq!(mandate(&next, "M-1").last_collected, Some(day(5)));
    assert_eq!(unclear(&next, "M-1"), None, "certain");
}

/// The bank executed it before the cancel got there.
#[tokio::test]
async fn a_collection_executed_before_the_cancel_is_named_as_one() {
    let (v, _dir) = vault();
    let s = session(&v, "M-1", &day(5), Bank::Accepts);
    s.start().await.unwrap();
    let CancelOutcome::CancellationFailed { reason } = s.cancel().await else {
        panic!("not executed")
    };
    assert!(
        reason.contains("Einzug") && !reason.contains("Überweisung"),
        "{reason}"
    );
    assert_eq!(mandate(&v, "M-1").last_collected, Some(day(5)));
    assert_eq!(unclear(&v, "M-1"), None, "certain");
}

/// The approval of the login says nothing about the order.
#[tokio::test]
async fn an_app_approval_of_the_login_does_not_make_a_cancelled_collection_unclear() {
    let (v, _dir) = vault();
    for approved in [false, true] {
        let s = session(&v, "M-1", &day(5), Bank::LoginPush);
        s.start().await.unwrap();
        if approved {
            s.poll().await.unwrap();
        }
        assert_eq!(s.awaits_order_approval(), approved, "control");
        assert_eq!(s.cancel().await, CancelOutcome::Cancelled);
        assert_eq!(unclear(&v, "M-1"), None);
    }
}

#[tokio::test]
async fn a_certain_collection_settles_it() {
    let (v, _dir) = vault();
    for reference in ["M-1", "M-2"] {
        submit(&v, reference, &day(5), Bank::Drops).await.unwrap();
        assert_eq!(unclear(&v, reference), Some(day(5)));
    }
    // an earlier due date than the unclear one settles it, too
    submit(&v, "M-1", &day(3), Bank::Accepts).await.unwrap();
    assert_eq!(unclear(&v, "M-1"), None);
    let id = mandate(&v, "M-2").id;
    v.mark_collected(vec![id], day(5)).unwrap();
    assert_eq!(unclear(&v, "M-2"), None);
}

#[tokio::test]
async fn it_ends_when_the_due_date_has_passed() {
    let (v, _dir) = vault();
    submit(&v, "M-1", &day(0), Bank::Drops).await.unwrap();
    submit(&v, "M-2", &day(-1), Bank::Drops).await.unwrap();
    assert_eq!(unclear(&v, "M-1"), Some(day(0)), "due today is still open");
    assert_eq!(unclear(&v, "M-2"), None);
}

#[tokio::test]
async fn an_executed_collection_that_could_not_be_stored_is_unclear() {
    let (v, _dir) = vault();
    v.db()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER full BEFORE INSERT ON planned_transfers
             BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
        )
        .unwrap();
    let Ok(TransferStep::Finished { outcome }) = submit(&v, "M-1", &day(5), Bank::Accepts).await
    else {
        panic!("an executed order must finish");
    };
    assert!(outcome.record_error.is_some());
    assert_eq!(mandate(&v, "M-1").last_collected, None);
    assert_eq!(unclear(&v, "M-1"), Some(day(5)));
}

#[tokio::test]
async fn of_two_unclear_collections_the_later_due_date_counts() {
    for dues in [[5, 20], [20, 5]] {
        let (v, _dir) = vault();
        for due in dues {
            submit(&v, "M-1", &day(due), Bank::Drops).await.unwrap();
        }
        assert_eq!(unclear(&v, "M-1"), Some(day(20)), "{dues:?}");
    }
}

#[tokio::test]
async fn the_user_hears_that_it_could_not_be_remembered() {
    let (v, _dir) = vault();
    let reason = |step| match step {
        TransferStep::OutcomeUnknown { reason, .. } => reason,
        _ => panic!("unclear"),
    };
    let step = submit(&v, "M-1", &day(5), Bank::AnswersUnclear).await;
    assert_eq!(reason(step.unwrap()), "x");
    v.db()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER full BEFORE INSERT ON settings WHEN NEW.key LIKE 'mandate.unclear.%'
             BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
        )
        .unwrap();
    let step = submit(&v, "M-2", &day(5), Bank::AnswersUnclear).await;
    assert!(reason(step.unwrap()).contains("nicht merken"));
    assert_eq!(unclear(&v, "M-2"), None);
}

fn merge(into: &Vault, from: &Vault) {
    into.merge_other_vault(from.file_path(), vec![6u8; 32])
        .unwrap();
    // stamps are milliseconds: the next change is strictly newer
    std::thread::sleep(std::time::Duration::from_millis(3));
}

/// The vault of a device whose clock ran ten minutes ahead when it last wrote a marker.
fn clock_was_ahead(v: &Vault) {
    let db = v.db().unwrap();
    let rows: Vec<(String, String)> = db
        .prepare("SELECT key, value FROM settings WHERE key LIKE 'mandate.unclear.%'")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(!rows.is_empty());
    for (key, value) in rows {
        let ahead = value.split(' ').map(|p| match p.parse::<i64>() {
            Ok(ms) => (ms + 600_000).to_string(),
            _ => p.to_string(),
        });
        let value = ahead.collect::<Vec<_>>().join(" ");
        db.execute(
            "UPDATE settings SET value = ?2 WHERE key = ?1",
            [key, value],
        )
        .unwrap();
    }
}

#[tokio::test]
async fn a_clock_that_ran_ahead_does_not_undo_later_changes() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    submit(&a, "M-1", &day(5), Bank::Drops).await.unwrap();
    submit(&a, "M-2", &day(5), Bank::Drops).await.unwrap();
    submit(&a, "M-2", &day(6), Bank::Accepts).await.unwrap();
    clock_was_ahead(&a);
    merge(&b, &a);
    assert_eq!(unclear(&b, "M-1"), Some(day(5)));
    // on b, later: M-1 settled, M-2 unclear again
    submit(&b, "M-1", &day(5), Bank::Accepts).await.unwrap();
    submit(&b, "M-2", &day(9), Bank::Drops).await.unwrap();
    merge(&b, &a);
    merge(&a, &b);
    for v in [&a, &b] {
        assert_eq!(unclear(v, "M-1"), None);
        assert_eq!(unclear(v, "M-2"), Some(day(9)));
    }
}

#[tokio::test]
async fn two_devices_agree_on_their_unclear_collections() {
    for a_first in [true, false] {
        let (a, _da) = vault();
        let (b, _db) = vault();
        // M-1 unclear on both, the later due date in the older marker;
        // M-2 unclear on both, then settled on b
        submit(&a, "M-1", &day(20), Bank::Drops).await.unwrap();
        submit(&a, "M-2", &day(20), Bank::Drops).await.unwrap();
        assert_eq!(unclear(&a, "M-2"), Some(day(20)));
        std::thread::sleep(std::time::Duration::from_millis(3));
        submit(&b, "M-1", &day(5), Bank::Drops).await.unwrap();
        submit(&b, "M-2", &day(20), Bank::Drops).await.unwrap();
        submit(&b, "M-2", &day(3), Bank::Accepts).await.unwrap();
        let (first, second) = if a_first { (&a, &b) } else { (&b, &a) };
        merge(first, second);
        merge(second, first);
        for v in [&a, &b] {
            assert_eq!(unclear(v, "M-1"), Some(day(20)));
            assert_eq!(unclear(v, "M-2"), None);
        }
    }
}

#[tokio::test]
async fn another_device_learns_of_it_and_of_its_end() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    submit(&a, "M-2", &day(5), Bank::Drops).await.unwrap();
    merge(&b, &a);
    assert_eq!(unclear(&b, "M-2"), Some(day(5)));
    assert_eq!(unclear(&b, "M-1"), None);
    // settled with an earlier date: the older open state does not come back from either side
    submit(&b, "M-2", &day(3), Bank::Accepts).await.unwrap();
    merge(&b, &a);
    assert_eq!(unclear(&b, "M-2"), None);
    merge(&a, &b);
    assert_eq!(unclear(&a, "M-2"), None);
}

/// What the app finds at its next start if it is killed right now: a copy of the files on disk.
pub(in crate::connectors) fn after_a_kill(v: &Vault) -> (Arc<Vault>, TempDir) {
    let dir = TempDir::new("girocrab-debit-killed");
    let path = dir.join("v.db").to_string_lossy().to_string();
    for part in ["", "-wal"] {
        let _ = std::fs::copy(v.file_path() + part, path.clone() + part);
    }
    (Vault::open(path, vec![6u8; 32]).unwrap(), dir)
}

/// Gives up on `step` once it waits for a bank that does not answer.
pub(super) async fn cut(step: impl Future<Output = CoreResult<TransferStep>>) {
    let limit = std::time::Duration::from_secs(1);
    let _ = tokio::time::timeout(limit, step).await;
}

/// Every point of a dialog at which the app can end, and whether the bank may have the collection.
async fn at_each_point(check: impl Fn(&str, Arc<Vault>, TransferSession, bool)) {
    for (point, bank, steps, open) in [
        ("not started", Bank::AsksPush, 0, false),
        ("login approval", Bank::LoginPush, 1, false),
        ("order being prepared", Bank::HangsWhilePreparing, 1, false),
        ("order on its way", Bank::HangsOnOrder, 1, true),
        ("TAN asked", Bank::AsksTan, 1, false),
        ("TAN on its way", Bank::HangsOnTan, 2, true),
        ("app approval", Bank::AsksPush, 1, true),
        ("app approval, asked again", Bank::AsksPush, 2, true),
    ] {
        let (v, _dir) = vault();
        let s = session(&v, "M-1", &day(5), bank);
        if steps > 0 {
            cut(s.start()).await;
        }
        if steps > 1 && bank == Bank::AsksPush {
            cut(s.poll()).await;
        } else if steps > 1 {
            cut(s.submit_code("123456".into())).await;
        }
        check(point, v, s, open);
    }
}

#[tokio::test(start_paused = true)]
async fn a_collection_open_when_the_app_is_killed_is_unclear_at_the_next_start() {
    at_each_point(|point, v, session, open| {
        let due = open.then(|| day(5));
        let (next, _dir) = after_a_kill(&v);
        assert_eq!(unclear(&next, "M-1"), due, "{point}");
        assert_eq!(unclear(&next, "M-2"), None, "{point}: not in that file");
        assert_eq!(mandate(&next, "M-1").last_collected, None, "{point}");
        // while the dialog runs, neither this device nor another one calls it unclear
        assert_eq!(unclear(&v, "M-1"), None, "{point}: too early");
        let (other, _dir) = vault();
        merge(&other, &v);
        assert_eq!(unclear(&other, "M-1"), None, "{point}: other device");
        // but the other one learns of it after the next start
        merge(&other, &next);
        assert_eq!(unclear(&other, "M-1"), due, "{point}: other device later");
        drop(session);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_collection_open_when_its_session_is_dropped_is_unclear() {
    at_each_point(|point, v, session, open| {
        drop(session);
        assert_eq!(unclear(&v, "M-1"), open.then(|| day(5)), "{point}");
    })
    .await;
}

/// The caller gave up while the TAN was on its way; it may have arrived.
#[tokio::test(start_paused = true)]
async fn a_cancel_after_a_tan_without_an_answer_is_unclear() {
    let (v, _dir) = vault();
    let s = session(&v, "M-1", &day(5), Bank::HangsOnTan);
    s.start().await.unwrap();
    cut(s.submit_code("123456".into())).await;
    unclear_cancel(s.cancel().await);
    assert_eq!(unclear(&v, "M-1"), Some(day(5)));
}

/// The end of the dialog waits for the network, and the caller may give up meanwhile.
#[tokio::test(start_paused = true)]
async fn an_unclear_answer_is_remembered_before_the_dialog_ends() {
    for (bank, cancelled) in [
        (Bank::AnswersUnclearAndHangs, false),
        (Bank::AnswersUnclearAndHangs, true),
        (Bank::DropsAndHangs, false),
        (Bank::DropsAndHangs, true),
    ] {
        let (v, _dir) = vault();
        let s = session(&v, "M-1", &day(5), bank);
        cut(s.start()).await;
        assert_eq!(unclear(&v, "M-1"), Some(day(5)), "still running");
        if cancelled {
            let limit = std::time::Duration::from_secs(1);
            let outcome = tokio::time::timeout(limit, s.cancel()).await;
            unclear_cancel(outcome.expect("answers without the bank"));
        }
        drop(s);
        assert_eq!(unclear(&v, "M-1"), Some(day(5)), "cancelled: {cancelled}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_session_given_up_before_the_order_left_leaves_no_trace() {
    for (bank, cancelled) in [
        (Bank::HangsBeforeOrder, false),
        (Bank::HangsBeforeOrder, true),
        (Bank::HangsWhilePreparing, false),
        (Bank::HangsWhilePreparing, true),
    ] {
        let (v, _dir) = vault();
        let s = session(&v, "M-1", &day(5), bank);
        cut(s.start()).await;
        if cancelled {
            assert_eq!(s.cancel().await, CancelOutcome::Cancelled);
            assert_eq!(stored(&v), []);
        }
        drop(s);
        assert_eq!(stored(&v), []);
    }
}

/// Everything the vault keeps about open collections.
fn stored(v: &Vault) -> Vec<(String, String)> {
    v.db()
        .unwrap()
        .prepare("SELECT key, value FROM settings WHERE key LIKE 'mandate.%' ORDER BY key")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[tokio::test]
async fn a_collection_the_bank_did_not_take_leaves_no_trace() {
    for older in [None, Some(3), Some(9)] {
        for bank in [
            Bank::Refuses,
            Bank::DropsBeforeOrder,
            Bank::RefusesTan,
            Bank::AsksTan,
        ] {
            let (v, _dir) = vault();
            if let Some(due) = older {
                submit(&v, "M-1", &day(due), Bank::Drops).await.unwrap();
            }
            let before = stored(&v);
            let s = session(&v, "M-1", &day(5), bank);
            let step = s.start().await;
            assert_eq!(
                step.is_err(),
                matches!(bank, Bank::Refuses | Bank::DropsBeforeOrder)
            );
            if bank == Bank::RefusesTan {
                assert!(s.submit_code("123456".into()).await.is_err());
            }
            assert_eq!(s.cancel().await, CancelOutcome::Cancelled);
            drop(s);
            assert_eq!(stored(&v), before);
            assert_eq!(unclear(&after_a_kill(&v).0, "M-1"), older.map(day));
        }
    }
}

#[tokio::test]
async fn an_accepted_collection_is_not_unclear_at_the_next_start() {
    for older in [None, Some(9)] {
        let (v, _dir) = vault();
        if let Some(due) = older {
            submit(&v, "M-1", &day(due), Bank::Drops).await.unwrap();
        }
        let s = session(&v, "M-1", &day(5), Bank::AsksTan);
        s.start().await.unwrap();
        s.submit_code("123456".into()).await.unwrap();
        drop(s);
        let (next, _dir) = after_a_kill(&v);
        assert_eq!(unclear(&next, "M-1"), None);
        assert_eq!(mandate(&next, "M-1").last_collected, Some(day(5)));
    }
}

/// b collected for certain before it heard of the unclear collection on a.
#[tokio::test]
async fn a_collection_settles_nothing_its_device_did_not_know() {
    for (certain, left) in [
        // the same day: that is known now
        (20, None),
        // another day: that is another collection, on whichever side of it
        (5, Some(day(20))),
        (0, Some(day(20))),
        (25, Some(day(20))),
    ] {
        for (by_hand, a_first) in [(false, true), (false, false), (true, true), (true, false)] {
            let (a, _da) = vault();
            let (b, _db) = vault();
            let due = day(20);
            let submit_on_a = submit(&a, "M-1", &due, Bank::Drops);
            if a_first {
                submit_on_a.await.unwrap();
                collect(&b, certain, by_hand).await;
            } else {
                collect(&b, certain, by_hand).await;
                submit_on_a.await.unwrap();
            }
            merge(&b, &a);
            merge(&a, &b);
            for v in [&a, &b] {
                let what = format!("{certain}, by hand: {by_hand}, a first: {a_first}");
                assert_eq!(unclear(v, "M-1"), left, "{what}");
                assert_eq!(mandate(v, "M-1").last_collected, Some(day(certain)));
            }
            // now b knows
            b.mark_collected(vec![mandate(&b, "M-1").id], due.clone())
                .unwrap();
            merge(&a, &b);
            merge(&b, &a);
            assert_eq!([unclear(&a, "M-1"), unclear(&b, "M-1")], [None, None]);
        }
    }
}

async fn collect(v: &Arc<Vault>, due: i64, by_hand: bool) {
    if by_hand {
        v.mark_collected(vec![mandate(v, "M-1").id], day(due))
            .unwrap();
    } else {
        submit(v, "M-1", &day(due), Bank::Accepts).await.unwrap();
    }
    std::thread::sleep(std::time::Duration::from_millis(3));
}

#[tokio::test]
async fn a_certain_collection_settles_every_open_due_date_one_marked_by_hand_only_its_own() {
    for by_hand in [false, true] {
        let (v, _dir) = vault();
        for due in [5, 20] {
            submit(&v, "M-1", &day(due), Bank::Drops).await.unwrap();
        }
        assert_eq!(unclear(&v, "M-1"), Some(day(20)));
        collect(&v, 3, by_hand).await;
        let left = |due| by_hand.then(|| day(due));
        assert_eq!(unclear(&v, "M-1"), left(20), "by hand: {by_hand}");
        collect(&v, 20, by_hand).await;
        assert_eq!(unclear(&v, "M-1"), left(5), "by hand: {by_hand}");
    }
}

/// a's unclear collection arrives while b waits for the TAN of another one.
#[tokio::test]
async fn an_unclear_collection_learned_of_during_an_order_stays_open() {
    for (what, left) in [
        ("known before", None),
        ("new", Some(day(20))),
        // known before, and submitted once more since
        ("noted anew", Some(day(20))),
        ("marked by hand", Some(day(20))),
    ] {
        let (a, _da) = vault();
        let (b, _db) = vault();
        submit(&a, "M-1", &day(20), Bank::Drops).await.unwrap();
        if ["known before", "noted anew"].contains(&what) {
            merge(&b, &a);
        }
        let s = session(&b, "M-1", &day(5), Bank::AsksTan);
        s.start().await.unwrap();
        if what == "noted anew" {
            submit(&a, "M-1", &day(20), Bank::Drops).await.unwrap();
        }
        merge(&b, &a);
        assert_eq!(unclear(&b, "M-1"), Some(day(20)), "control: {what}");
        if what == "marked by hand" {
            collect(&b, 5, true).await;
        } else {
            let step = s.submit_code("123456".into()).await.unwrap();
            assert!(matches!(step, TransferStep::Finished { .. }));
        }
        merge(&a, &b);
        merge(&b, &a);
        for v in [&a, &b] {
            assert_eq!(unclear(v, "M-1"), left, "{what}");
            assert_eq!(mandate(v, "M-1").last_collected, Some(day(5)));
        }
    }
}

/// The due date of the order itself is settled even if it was noted as unclear only after the start.
#[tokio::test]
async fn an_order_settles_its_own_due_date_whenever_it_was_noted() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    let s = session(&a, "M-1", &day(5), Bank::AsksTan);
    s.start().await.unwrap();
    submit(&a, "M-1", &day(5), Bank::Drops).await.unwrap();
    assert_eq!(unclear(&a, "M-1"), Some(day(5)));
    s.submit_code("123456".into()).await.unwrap();
    // a later collection that did not know the entry: `last_collected` no longer hides it
    collect(&b, 9, true).await;
    merge(&a, &b);
    assert_eq!(mandate(&a, "M-1").last_collected, Some(day(9)));
    assert_eq!(unclear(&a, "M-1"), None);
}

/// Settled on b, then unclear again with another due date: the settled one stays settled,
/// whichever device merges first. The same due date once more is open again.
#[tokio::test]
async fn a_settled_due_date_does_not_come_back_with_a_new_unclear_collection() {
    for (again, a_first) in [(5, true), (5, false), (20, true), (20, false)] {
        let (a, _da) = vault();
        let (b, _db) = vault();
        submit(&a, "M-1", &day(20), Bank::Drops).await.unwrap();
        merge(&b, &a);
        submit(&b, "M-1", &day(9), Bank::Accepts).await.unwrap();
        assert_eq!(unclear(&b, "M-1"), None);
        submit(&b, "M-1", &day(again), Bank::Drops).await.unwrap();
        let (first, second) = if a_first { (&a, &b) } else { (&b, &a) };
        merge(first, second);
        merge(second, first);
        merge(first, second);
        for v in [&a, &b] {
            assert_eq!(unclear(v, "M-1"), Some(day(again)), "a first: {a_first}");
        }
    }
}

/// Both noted at the same moment: the warning stays.
#[tokio::test]
async fn on_an_equal_stamp_the_open_collection_counts() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    let key = |v: &Vault| format!("mandate.unclear.{}", mandate(v, "M-1").id);
    for (v, state) in [(&a, "open"), (&b, "settled")] {
        v.set_setting(key(v), format!("{} 1 {state}", day(5)))
            .unwrap();
    }
    merge(&b, &a);
    merge(&a, &b);
    assert_eq!(
        [unclear(&a, "M-1"), unclear(&b, "M-1")],
        [Some(day(5)), Some(day(5))]
    );
}

/// The clock of the device that noted the unclear collection ran ahead: another device that knows of
/// it still settles it.
#[tokio::test]
async fn a_known_unclear_collection_is_settled_even_if_its_stamp_lies_ahead() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    submit(&a, "M-1", &day(20), Bank::Drops).await.unwrap();
    clock_was_ahead(&a);
    merge(&b, &a);
    assert_eq!(unclear(&b, "M-1"), Some(day(20)));
    submit(&b, "M-1", &day(5), Bank::Accepts).await.unwrap();
    merge(&a, &b);
    merge(&b, &a);
    assert_eq!([unclear(&a, "M-1"), unclear(&b, "M-1")], [None, None]);
}

/// b submitted the due date once more, and a did not know when it settled the entry both had.
#[tokio::test]
async fn a_resubmission_the_settling_device_did_not_know_stays_open() {
    let now = crate::dates::now_ms();
    // the entry is old, or from a clock ten minutes ahead
    for noted in [1, now + 600_000] {
        for (resubmitted, a_first) in [(false, true), (false, false), (true, true), (true, false)] {
            let (a, _da) = vault();
            let (b, _db) = vault();
            let note = |v: &Vault, stamp: i64| {
                let key = format!("mandate.unclear.{}", mandate(v, "M-1").id);
                v.set_setting(key, format!("{} {stamp} open", day(20)))
                    .unwrap();
            };
            note(&a, noted);
            note(&b, noted);
            if resubmitted {
                // the lowest stamp a later note can get
                note(&b, noted + 1);
            } else {
                // both settle the same entry
                submit(&b, "M-1", &day(5), Bank::Accepts).await.unwrap();
            }
            submit(&a, "M-1", &day(5), Bank::Accepts).await.unwrap();
            assert_eq!(unclear(&a, "M-1"), None, "control: a settled what it knew");
            let (first, second) = if a_first { (&a, &b) } else { (&b, &a) };
            for (into, from) in [(first, second), (second, first)] {
                into.merge_other_vault(from.file_path(), vec![6u8; 32])
                    .unwrap();
            }
            let left = resubmitted.then(|| day(20));
            let what = format!("noted: {noted}, again: {resubmitted}, a first: {a_first}");
            assert_eq!(unclear(&a, "M-1"), left, "{what}");
            assert_eq!(unclear(&b, "M-1"), left, "{what}");
        }
    }
}

/// The next unclear collection drops what is long over, but not what only a clock a few days ahead
/// takes for over.
#[tokio::test]
async fn an_unclear_collection_is_kept_for_a_month_after_its_due_date() {
    let (v, _dir) = vault();
    let key = format!("mandate.unclear.{}", mandate(&v, "M-1").id);
    let entries = [-31, -30, -1].map(|n| format!("{} 1 open", day(n)));
    v.set_setting(key.clone(), entries.join(",")).unwrap();
    assert_eq!(unclear(&v, "M-1"), None, "not shown once past");
    submit(&v, "M-1", &day(9), Bank::Drops).await.unwrap();
    assert_eq!(unclear(&v, "M-1"), Some(day(9)));
    let stored: String = v
        .db()
        .unwrap()
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
            r.get(0)
        })
        .unwrap();
    let dues: Vec<&str> = stored.split(',').map(|entry| &entry[..10]).collect();
    assert_eq!(dues, [day(-30), day(-1), day(9)]);
}

/// A file with the mandate M-1, as another device or program wrote it.
fn import(v: &Vault, due: i64) {
    let acc = v.list_accounts().unwrap()[0].clone();
    let file = format!(
        "<Document><CstmrDrctDbtInitn><PmtInf><PmtTpInf><LclInstrm><Cd>CORE</Cd></LclInstrm><SeqTp>RCUR</SeqTp></PmtTpInf>\
<ReqdColltnDt>{}</ReqdColltnDt><CdtrAcct><Id><IBAN>{}</IBAN></Id></CdtrAcct>\
<DrctDbtTxInf><PmtId><EndToEndId>E1</EndToEndId></PmtId><InstdAmt Ccy=\"EUR\">12.50</InstdAmt>\
<DrctDbtTx><MndtRltdInf><MndtId>M-1</MndtId><DtOfSgntr>2024-03-01</DtOfSgntr></MndtRltdInf></DrctDbtTx>\
<Dbtr><Nm>Mia Beispiel</Nm></Dbtr><DbtrAcct><Id><IBAN>DE89370400440532013000</IBAN></Id></DbtrAcct>\
</DrctDbtTxInf></PmtInf></CstmrDrctDbtInitn></Document>",
        day(due),
        acc.iban
    );
    let result = v.import_pain008(acc.id, file).unwrap();
    assert_eq!((result.updated, result.failed), (1, vec![]));
}

#[tokio::test]
async fn an_imported_file_collected_for_certain_on_another_device_is_not_unclear() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    submit(&b, "M-1", &day(5), Bank::Accepts).await.unwrap();
    import(&a, 5);
    assert_eq!(unclear(&a, "M-1"), Some(day(5)));
    merge(&a, &b);
    merge(&b, &a);
    for v in [&a, &b] {
        assert_eq!(unclear(v, "M-1"), None);
        assert_eq!(mandate(v, "M-1").last_collected, Some(day(5)));
    }
}

/// The app ends while a collection waits for its answer and a file with the same mandate was imported.
#[tokio::test]
async fn an_import_does_not_forget_the_collection_that_is_at_the_bank() {
    let (v, _dir) = vault();
    let id = mandate(&v, "M-1").id;
    v.set_setting(format!("mandate.sending.{id}"), day(9))
        .unwrap();
    import(&v, 2);
    assert_eq!(unclear(&v, "M-1"), Some(day(2)));
    assert_eq!(unclear(&after_a_kill(&v).0, "M-1"), Some(day(9)));
}

/// The app ends while a collection waits for its answer and a file with another due date was marked
/// as collected by hand.
#[tokio::test]
async fn marking_a_file_does_not_forget_the_collection_that_is_at_the_bank() {
    for (marked, left) in [(2, Some(day(9))), (9, None)] {
        let (v, _dir) = vault();
        let id = mandate(&v, "M-1").id;
        v.set_setting(format!("mandate.sending.{id}"), day(9))
            .unwrap();
        v.mark_collected(vec![id], day(marked)).unwrap();
        assert_eq!(unclear(&after_a_kill(&v).0, "M-1"), left);
    }
}

/// What the user reads; nothing was entered wrongly, so no "Ungültige Eingabe".
const STATUS_CHANGED: &str =
    "Der Status eines Mandats hat sich geändert. Bitte die Auswahl prüfen.";

#[tokio::test]
async fn a_mandate_names_all_its_unclear_due_dates() {
    let (v, _dir) = vault();
    assert!(mandate(&v, "M-1").unclear_dues.is_empty());
    for due in [20, -1, 5] {
        submit(&v, "M-1", &day(due), Bank::Drops).await.unwrap();
    }
    assert_eq!(mandate(&v, "M-1").unclear_dues, [day(5), day(20)]);
    submit(&v, "M-1", &day(3), Bank::Accepts).await.unwrap();
    assert!(mandate(&v, "M-1").unclear_dues.is_empty());
}

/// The same from `begin_direct_debit` on: the order itself takes down what is known.
#[tokio::test(start_paused = true)]
async fn an_order_started_by_the_app_notices_an_earlier_unclear_collection() {
    for arrives in [false, true] {
        let (v, _dir) = vault();
        let m = mandate(&v, "M-1");
        let key = format!("mandate.unclear.{}", m.id);
        v.set_setting(key.clone(), format!("{} 1 open", day(20)))
            .unwrap();
        let request = crate::mandates::DirectDebitRequest {
            account_id: m.account_id,
            items: vec![CollectionItem {
                mandate_id: m.id,
                amount_cents: 1500,
                purpose: String::new(),
                last_collection: false,
            }],
            collection_date: day(9),
            sequence: m.next_sequence,
            b2b_confirmed: false,
            batch_booking: true,
        };
        let s = v
            .clone()
            .begin_direct_debit(request, "pin".into(), true)
            .unwrap();
        let mut step = s.start().await;
        assert!(step.is_ok(), "control: the login waits for its approval");
        if arrives {
            v.set_setting(key, format!("{} 1 open,{} 1 open", day(5), day(20)))
                .unwrap();
        }
        while let Ok(TransferStep::NeedsChallenge { .. } | TransferStep::StillWaiting { .. }) = step
        {
            step = s.poll().await;
        }
        // the demo bank takes no direct debits, but the order got as far as that
        let text = step.unwrap_err().to_string();
        assert_eq!(text == STATUS_CHANGED, arrives, "{text}");
    }
}

/// Another device's collection arrives while the login waits for its approval.
#[tokio::test]
async fn a_collection_learned_of_during_the_login_stops_the_order() {
    for (what, stops) in [
        ("nothing", false),
        ("the date passed", false),
        ("collected", true),
        ("collected, due yesterday", true),
        ("unclear", true),
        ("unclear, due before the known one", true),
        ("deleted", true),
    ] {
        let (a, _da) = vault();
        let (b, _db) = vault();
        let id = mandate(&a, "M-1").id;
        let key = format!("mandate.unclear.{id}");
        // the user knows of this one and submits all the same
        a.set_setting(key.clone(), format!("{} 1 open", day(20)))
            .unwrap();
        let s = session(&a, "M-1", &day(9), Bank::LoginPush);
        s.start().await.unwrap();
        match what {
            "the date passed" => a.set_setting(key, String::new()).unwrap(),
            "collected" => b
                .mark_collected(vec![mandate(&b, "M-1").id], day(5))
                .unwrap(),
            "collected, due yesterday" => b
                .mark_collected(vec![mandate(&b, "M-1").id], day(-1))
                .unwrap(),
            "unclear" => {
                submit(&b, "M-1", &day(25), Bank::Drops).await.unwrap();
            }
            "unclear, due before the known one" => {
                submit(&b, "M-1", &day(5), Bank::Drops).await.unwrap();
            }
            "deleted" => a.delete_mandate(id).unwrap(),
            _ => {}
        }
        merge(&a, &b);
        let step = s.poll().await;
        assert_eq!(s.awaits_order_approval(), !stops, "{what}");
        assert_eq!(step.is_err(), stops, "{what}");
        if let Err(e) = step {
            assert_eq!(e.to_string(), STATUS_CHANGED);
            assert_eq!(s.cancel().await, CancelOutcome::Cancelled, "{what}");
        }
    }
}

/// The mandate was edited while the login waited for its approval: what would go out is not what the
/// mandate says any more.
#[tokio::test]
async fn a_mandate_changed_during_the_login_stops_the_order() {
    type Change = fn(&mut MandateInput);
    let changes: [(&str, Change, bool); 11] = [
        ("nothing", |_| {}, false),
        ("the note", |m| m.note = "x".into(), false),
        // the user saw amount and purpose in the form
        ("the usual amount", |m| m.default_amount_cents = 1, false),
        (
            "the usual purpose",
            |m| m.default_purpose = "x".into(),
            false,
        ),
        (
            "the name",
            |m| m.debtor_name = "Erika Beispiel".into(),
            true,
        ),
        (
            "the IBAN",
            |m| m.debtor_iban = "DE02120300000000202051".into(),
            true,
        ),
        ("the BIC", |m| m.debtor_bic = "BYLADEM1001".into(), true),
        (
            "the signature",
            |m| m.signed_date = "2025-01-16".into(),
            true,
        ),
        ("the scheme", |m| m.scheme = MandateScheme::B2b, true),
        ("one-off", |m| m.one_off = true, true),
        ("not active", |m| m.active = false, true),
    ];
    for (what, change, stops) in changes {
        let (v, _dir) = vault();
        let s = session(&v, "M-1", &day(9), Bank::LoginPush);
        s.start().await.unwrap();
        let m = mandate(&v, "M-1");
        let mut input = MandateInput {
            account_id: m.account_id,
            debtor_name: m.debtor_name,
            debtor_iban: m.debtor_iban,
            debtor_bic: m.debtor_bic,
            reference: m.reference,
            signed_date: m.signed_date,
            scheme: m.scheme,
            one_off: m.one_off,
            default_amount_cents: m.default_amount_cents,
            default_purpose: m.default_purpose,
            note: m.note,
            active: m.active,
        };
        change(&mut input);
        v.save_mandate(Some(m.id), input).unwrap();
        let step = s.poll().await;
        assert_eq!(s.awaits_order_approval(), !stops, "{what}");
        if !stops {
            step.unwrap();
            continue;
        }
        let Err(CoreError::BankingBlocked { message }) = step else {
            panic!("{what}: {step:?}")
        };
        assert!(message.contains("Dateien neu erzeugen"), "{message}");
        assert_eq!(s.cancel().await, CancelOutcome::Cancelled, "{what}");
        assert_eq!(stored(&v), [], "{what}");
    }
}

/// The same for the creditor ID, which belongs to the account and not to the mandate.
#[tokio::test]
async fn a_creditor_id_changed_during_the_login_stops_the_order() {
    let (v, _dir) = vault();
    let s = session(&v, "M-1", &day(9), Bank::LoginPush);
    s.start().await.unwrap();
    // the three characters after the check digits are free to choose
    v.set_creditor_id(account(&v), "DE98ABC09999999999".into())
        .unwrap();
    let step = s.poll().await;
    let Err(CoreError::BankingBlocked { message }) = step else {
        panic!("{step:?}")
    };
    assert!(message.contains("Dateien neu erzeugen"), "{message}");
    assert!(!s.awaits_order_approval());
    assert_eq!(stored(&v), []);
}
