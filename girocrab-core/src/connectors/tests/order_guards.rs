//! What a `TransferSession` lets go out, and what it says and keeps when an order is given up at each
//! point of its dialog.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use super::direct_debit_unclear::{
    after_a_kill, day, session_with, unclear, unclear_cancel, vault,
};
use super::*;
use crate::vault::Vault;

/// One answer of the bank, in the order the session asks.
enum Says {
    Ready,
    Asks(ChallengeKind),
    /// "Not approved yet."
    Waits,
    /// The name does not match.
    OtherName,
    Nothing,
}
use Says::*;

const PUSH: Says = Asks(ChallengeKind::DecoupledPush);
const TAN: Says = Asks(ChallengeKind::Code);

struct Bank {
    says: VecDeque<Says>,
    asked: Arc<Mutex<Vec<&'static str>>>,
    submitted: bool,
    cancel_hangs: bool,
}

impl Bank {
    async fn answer(&mut self, question: &'static str) -> CoreResult<Phase> {
        self.asked.lock().unwrap().push(question);
        let challenge = |kind| Challenge {
            kind,
            title: String::new(),
            message: String::new(),
            method_name: String::new(),
            redirect_url: None,
            image: None,
            expires_in_seconds: None,
            poll_interval_seconds: 0,
        };
        match self.says.pop_front().expect("nothing more is asked") {
            Ready => Ok(Phase::Ready),
            Asks(kind) => Ok(Phase::Challenge(challenge(kind))),
            Waits => Ok(Phase::Pending(challenge(ChallengeKind::DecoupledPush))),
            OtherName => Ok(Phase::ConfirmPayee(PayeeCheck {
                result: PayeeMatch::NoMatch,
                entered_name: "B".into(),
                iban: String::new(),
                bank_name: None,
                reason: None,
                notice: None,
            })),
            Nothing => std::future::pending().await,
        }
    }
    async fn order(&mut self) -> CoreResult<Phase> {
        self.submitted = true;
        self.answer("order").await
    }
}

#[async_trait]
impl BankConnector for Bank {
    async fn begin(&mut self, _: &ConnectContext) -> CoreResult<Phase> {
        self.answer("login").await
    }
    async fn respond(&mut self, _: &ConnectContext, r: ChallengeResponse) -> CoreResult<Phase> {
        self.answer(match r {
            ChallengeResponse::Code(_) => "TAN",
            ChallengeResponse::Poll => "poll",
            ChallengeResponse::ConfirmPayee => "confirm",
        })
        .await
    }
    async fn fetch(&mut self, _: &ConnectContext) -> CoreResult<FetchResult> {
        Ok(FetchResult::default())
    }
    async fn finish(&mut self, _: &ConnectContext) {
        self.asked.lock().unwrap().push("end");
    }
    async fn cancel_transfer(&mut self, ctx: &ConnectContext) -> CancelOutcome {
        self.asked.lock().unwrap().push("cancel");
        if self.cancel_hangs {
            std::future::pending::<()>().await;
        }
        self.finish(ctx).await;
        CancelOutcome::Cancelled
    }
    async fn send_transfer(&mut self, _: &ConnectContext, _: &TransferJob) -> CoreResult<Phase> {
        self.order().await
    }
    async fn send_batch_transfer(
        &mut self,
        _: &ConnectContext,
        _: &BatchTransferJob,
    ) -> CoreResult<Phase> {
        self.order().await
    }
    async fn send_standing_order(
        &mut self,
        _: &ConnectContext,
        _: &StandingOrderJob,
    ) -> CoreResult<Phase> {
        self.order().await
    }
    async fn send_direct_debit(&mut self, _: &ConnectContext, _: &DebitJob) -> CoreResult<Phase> {
        self.order().await
    }
    fn order_submitted(&self) -> bool {
        self.submitted
    }
    fn transfer_result(&self) -> TransferResult {
        TransferResult::Executed { instant: false }
    }
}

type Asked = Arc<Mutex<Vec<&'static str>>>;

fn bank(says: impl IntoIterator<Item = Says>) -> Bank {
    Bank {
        says: says.into_iter().collect(),
        asked: Asked::default(),
        submitted: false,
        cancel_hangs: false,
    }
}

fn ctx() -> ConnectContext {
    ConnectContext {
        connection_id: 1,
        since: "2020-01-01".into(),
        ..Default::default()
    }
}

/// The collection of M-1, due in 5 days.
fn debit(v: &Arc<Vault>, bank: Bank) -> (TransferSession, Asked) {
    let asked = bank.asked.clone();
    let s = session_with(v, "M-1", &day(5), Box::new(bank), ctx());
    (s, asked)
}

fn transfer(v: &Arc<Vault>, bank: Bank) -> (TransferSession, Asked) {
    let asked = bank.asked.clone();
    (ordered(v, bank, OrderKind::Single(job())), asked)
}

fn ordered(
    v: &Arc<Vault>,
    bank: impl BankConnector + 'static,
    order: OrderKind,
) -> TransferSession {
    let account = v.list_accounts().unwrap().remove(0).id;
    TransferSession::new(Arc::clone(v), Box::new(bank), ctx(), order, account)
}

fn job() -> TransferJob {
    TransferJob {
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
    }
}

/// Gives up on `step` once it waits for a bank that does not answer.
async fn cut<T>(step: impl Future<Output = T>) -> Option<T> {
    let limit = std::time::Duration::from_secs(1);
    tokio::time::timeout(limit, step).await.ok()
}

fn asked(asked: &Asked) -> Vec<&'static str> {
    std::mem::take(&mut *asked.lock().unwrap())
}

fn disk(v: &Vault, full: bool) {
    let sql = if full {
        "CREATE TRIGGER full BEFORE INSERT ON settings
         WHEN NEW.key LIKE 'mandate.sending.%' OR NEW.key LIKE 'standing_order.%'
         BEGIN SELECT RAISE(ABORT, 'disk full'); END;"
    } else {
        "DROP TRIGGER full"
    };
    v.db().unwrap().execute_batch(sql).unwrap();
}

fn notes(v: &Vault) -> i64 {
    let sql = "SELECT count(*) FROM settings WHERE key LIKE 'mandate.sending.%'";
    v.db().unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn collected(v: &Vault) -> Option<String> {
    let all = v.list_mandates(None).unwrap();
    let m = all.into_iter().find(|m| m.reference == "M-1").unwrap();
    m.last_collected
}

#[tokio::test]
async fn a_collection_whose_note_cannot_be_stored_is_not_sent() {
    let (v, _dir) = vault();
    disk(&v, true);
    let (s, log) = debit(&v, bank([Ready]));
    let e = s.start().await.unwrap_err();
    // not `BankingBlocked`: the app drops the prepared files on that one
    assert!(matches!(e, CoreError::Database { .. }), "{e:?}");
    let text = e.to_string();
    assert!(text.contains("nicht an die Bank gesendet"), "{text}");
    assert!(text.contains("disk full"), "{text}");
    assert_eq!(asked(&log), ["login", "end"]);
    assert!(!s.awaits_order_approval());
    assert!(matches!(s.poll().await, Err(CoreError::SessionClosed)));
    assert_eq!(s.cancel().await, CancelOutcome::Cancelled);
    drop(s);
    assert_eq!(
        (notes(&v), unclear(&v, "M-1"), collected(&v)),
        (0, None, None)
    );
    // and again, once there is room
    disk(&v, false);
    let (s, _) = debit(&v, bank([Ready, Ready]));
    assert!(matches!(s.start().await, Ok(TransferStep::Finished { .. })));
    assert_eq!(collected(&v), Some(day(5)));
}

/// The bank has the order, but executes nothing without the TAN.
#[tokio::test]
async fn a_tan_whose_note_cannot_be_stored_is_not_sent() {
    let (v, _dir) = vault();
    let (s, log) = debit(&v, bank([Ready, TAN]));
    s.start().await.unwrap();
    disk(&v, true);
    let text = s
        .submit_code("123456".into())
        .await
        .unwrap_err()
        .to_string();
    assert!(
        text.contains("TAN wurde nicht an die Bank gesendet"),
        "{text}"
    );
    assert_eq!(asked(&log), ["login", "order", "end"]);
    assert_eq!(s.cancel().await, CancelOutcome::Cancelled);
    drop(s);
    assert_eq!(
        (notes(&v), unclear(&v, "M-1"), collected(&v)),
        (0, None, None)
    );
    assert_eq!(unclear(&after_a_kill(&v).0, "M-1"), None);
}

/// The approval may already be given: the question goes on, and so does the attempt to note it.
#[tokio::test]
async fn a_note_that_cannot_be_stored_does_not_stop_the_questions_about_an_approval() {
    for cancelled in [false, true] {
        let (v, _dir) = vault();
        let (s, log) = debit(&v, bank([Ready, PUSH, Waits, Waits, Waits, Ready]));
        s.start().await.unwrap();
        v.db()
            .unwrap()
            .execute(
                "DELETE FROM settings WHERE key LIKE 'mandate.sending.%'",
                [],
            )
            .unwrap();
        disk(&v, true);
        for _ in 0..2 {
            let step = s.poll().await;
            assert!(matches!(step, Ok(TransferStep::StillWaiting { .. })));
        }
        assert_eq!(asked(&log), ["login", "order", "poll", "poll"]);
        assert_eq!(notes(&v), 0, "control");
        if cancelled {
            assert!(matches!(
                s.cancel().await,
                CancelOutcome::CancellationUnknown { .. }
            ));
            assert_eq!(unclear(&v, "M-1"), Some(day(5)));
            continue;
        }
        disk(&v, false);
        s.poll().await.unwrap();
        assert_eq!(notes(&v), 1, "stored as soon as it can be");
        assert!(matches!(s.poll().await, Ok(TransferStep::Finished { .. })));
        assert_eq!((notes(&v), collected(&v)), (0, Some(day(5))));
    }
}

/// The states of the notes on new standing orders, here and after the app ended.
fn standing_notes(v: &Vault) -> [Vec<serde_json::Value>; 2] {
    [v, &*after_a_kill(v).0].map(|v| {
        let notes = super::standing_order_unclear::notes(v).into_iter();
        notes.map(|n| n["state"].clone()).collect()
    })
}

fn standing_order(v: &Arc<Vault>, bank: impl BankConnector + 'static) -> TransferSession {
    super::standing_order_unclear::session(v, crate::models::StandingOrderAction::Create, bank)
}

/// Neither a new standing order nor its TAN.
#[tokio::test]
async fn nothing_of_a_standing_order_is_sent_whose_note_cannot_be_stored() {
    for (says, sent) in [
        (vec![Ready], vec!["login", "end"]),
        (vec![Ready, TAN], vec!["login", "order", "end"]),
    ] {
        let (v, _dir) = vault();
        let before = v.list_standing_orders(vec![]).unwrap().len();
        let bank = bank(says);
        let log = bank.asked.clone();
        let s = standing_order(&v, bank);
        if sent.len() > 2 {
            s.start().await.unwrap();
        }
        disk(&v, true);
        let e = match sent.len() {
            2 => s.start().await,
            _ => s.submit_code("123456".into()).await,
        }
        .unwrap_err();
        assert!(matches!(e, CoreError::Database { .. }), "{e:?}");
        let text = e.to_string();
        assert!(text.contains("nicht angelegt"), "{text}");
        assert!(text.contains("disk full"), "{text}");
        assert_eq!(asked(&log), sent);
        assert!(!s.awaits_order_approval());
        assert!(matches!(s.poll().await, Err(CoreError::SessionClosed)));
        assert_eq!(s.cancel().await, CancelOutcome::Cancelled);
        drop(s);
        assert_eq!(standing_notes(&v).concat().len(), 0);
        // and again, once there is room
        disk(&v, false);
        let s = standing_order(&v, self::bank([Ready, Ready]));
        assert!(matches!(s.start().await, Ok(TransferStep::Finished { .. })));
        let listed = v.list_standing_orders(vec![]).unwrap().len();
        assert_eq!(listed, before + 1);
    }
}

/// As for a collection: the approval may already be given. A restored backup can take the note away.
#[tokio::test]
async fn the_lost_note_of_a_standing_order_is_stored_again_while_its_approval_is_open() {
    for cancelled in [false, true] {
        let (v, _dir) = vault();
        let bank = bank([Ready, PUSH, Waits, Waits, Waits, Ready]);
        let log = bank.asked.clone();
        let s = standing_order(&v, bank);
        s.start().await.unwrap();
        assert_eq!(standing_notes(&v), [["sending"], ["open"]]);
        let lost = "DELETE FROM settings WHERE key LIKE 'standing_order.%'";
        v.db().unwrap().execute(lost, []).unwrap();
        disk(&v, true);
        for _ in 0..2 {
            let step = s.poll().await;
            assert!(matches!(step, Ok(TransferStep::StillWaiting { .. })));
        }
        assert_eq!(asked(&log), ["login", "order", "poll", "poll"]);
        assert_eq!(standing_notes(&v)[0].len(), 0, "control");
        disk(&v, false);
        if cancelled {
            assert!(matches!(
                s.cancel().await,
                CancelOutcome::CancellationUnknown { .. }
            ));
            assert_eq!(standing_notes(&v), [["open"], ["open"]]);
            continue;
        }
        s.poll().await.unwrap();
        assert_eq!(standing_notes(&v), [["sending"], ["open"]]);
        assert!(matches!(s.poll().await, Ok(TransferStep::Finished { .. })));
        assert_eq!(standing_notes(&v), [["settled"], ["settled"]]);
    }
}

/// Otherwise no other device learns of it before this vault is opened again.
#[tokio::test]
async fn what_could_not_be_noted_as_unclear_is_noted_when_the_session_ends() {
    let full = "CREATE TRIGGER full BEFORE INSERT ON settings BEGIN SELECT RAISE(ABORT, 'disk full'); END;
         CREATE TRIGGER full_too BEFORE UPDATE ON mandates BEGIN SELECT RAISE(ABORT, 'disk full'); END;";
    for accepted in [false, true] {
        let (v, _dir) = vault();
        let run = |sql: &str| v.db().unwrap().execute_batch(sql).unwrap();
        let bank = || bank([Ready, PUSH, Ready]);
        let sessions = [standing_order(&v, bank()), debit(&v, bank()).0];
        for s in &sessions {
            s.start().await.unwrap();
        }
        run(full);
        for s in &sessions {
            if accepted {
                let Ok(TransferStep::Finished { outcome }) = s.poll().await else {
                    panic!("an accepted order must finish");
                };
                assert!(outcome.record_error.is_some());
            } else {
                let outcome = s.cancel().await;
                assert!(matches!(outcome, CancelOutcome::CancellationUnknown { .. }));
            }
        }
        run("DROP TRIGGER full; DROP TRIGGER full_too;");
        assert_eq!(standing_notes(&v)[0], ["sending"], "control");
        assert_eq!(unclear(&v, "M-1"), None, "control");
        drop(sessions);
        assert_eq!(standing_notes(&v)[0], ["open"], "accepted: {accepted}");
        assert_eq!(unclear(&v, "M-1"), Some(day(5)), "accepted: {accepted}");
    }
}

/// An order on its way that the connector does not count as sent yet.
#[tokio::test(start_paused = true)]
async fn the_note_of_a_collection_stays_until_its_cancel_is_confirmed() {
    for (hangs, left) in [(false, None), (true, Some(day(5)))] {
        let (v, _dir) = vault();
        let mut bank = bank([Ready, Nothing]);
        bank.cancel_hangs = hangs;
        let s = NeverSubmitted(bank);
        let s = session_with(&v, "M-1", &day(5), Box::new(s), ctx());
        assert!(cut(s.start()).await.is_none(), "control: on its way");
        cut(s.cancel()).await;
        assert_eq!(unclear(&after_a_kill(&v).0, "M-1"), left);
    }
}

#[tokio::test(start_paused = true)]
async fn the_note_of_a_standing_order_stays_until_its_cancel_is_confirmed() {
    for (hangs, left) in [(false, "settled"), (true, "open")] {
        let (v, _dir) = vault();
        let mut bank = bank([Ready, Nothing]);
        bank.cancel_hangs = hangs;
        let s = standing_order(&v, NeverSubmitted(bank));
        assert!(cut(s.start()).await.is_none(), "control: on its way");
        cut(s.cancel()).await;
        assert_eq!(standing_notes(&v)[1], [left]);
    }
}

/// The note of an earlier collection of the mandate gives way to that of the one being sent.
#[tokio::test]
async fn the_note_names_the_due_date_of_the_collection_being_sent() {
    let (v, _dir) = vault();
    let mandates = v.list_mandates(None).unwrap();
    let id = mandates.iter().find(|m| m.reference == "M-1").unwrap().id;
    v.set_setting(format!("mandate.sending.{id}"), day(9))
        .unwrap();
    let (s, _) = debit(&v, bank([Ready, PUSH]));
    s.start().await.unwrap();
    assert_eq!(unclear(&after_a_kill(&v).0, "M-1"), Some(day(5)));
}

/// `Bank`, but it never counts the order as sent.
struct NeverSubmitted(Bank);

#[async_trait]
impl BankConnector for NeverSubmitted {
    async fn begin(&mut self, c: &ConnectContext) -> CoreResult<Phase> {
        self.0.begin(c).await
    }
    async fn respond(&mut self, c: &ConnectContext, r: ChallengeResponse) -> CoreResult<Phase> {
        self.0.respond(c, r).await
    }
    async fn fetch(&mut self, c: &ConnectContext) -> CoreResult<FetchResult> {
        self.0.fetch(c).await
    }
    async fn cancel_transfer(&mut self, c: &ConnectContext) -> CancelOutcome {
        self.0.cancel_transfer(c).await
    }
    async fn send_standing_order(
        &mut self,
        c: &ConnectContext,
        j: &StandingOrderJob,
    ) -> CoreResult<Phase> {
        self.0.send_standing_order(c, j).await
    }
    async fn send_direct_debit(&mut self, c: &ConnectContext, j: &DebitJob) -> CoreResult<Phase> {
        self.0.send_direct_debit(c, j).await
    }
    async fn send_transfer(&mut self, c: &ConnectContext, j: &TransferJob) -> CoreResult<Phase> {
        self.0.send_transfer(c, j).await
    }
    fn transfer_result(&self) -> TransferResult {
        self.0.transfer_result()
    }
}

#[tokio::test]
async fn an_order_starts_once() {
    let (v, _dir) = vault();
    let (s, log) = transfer(&v, bank([Ready, PUSH, Ready]));
    assert!(matches!(s.poll().await, Err(CoreError::SessionClosed)));
    s.start().await.unwrap();
    assert!(matches!(s.start().await, Err(CoreError::SessionClosed)));
    assert_eq!(
        asked(&log),
        ["login", "order"],
        "nothing for the second start"
    );
    // the order itself goes on
    assert!(matches!(s.poll().await, Ok(TransferStep::Finished { .. })));
}

#[tokio::test]
async fn nothing_but_the_users_answer_gets_past_the_name_check() {
    let (v, _dir) = vault();
    let (s, log) = transfer(&v, bank([Ready, OtherName, PUSH, Ready]));
    s.start().await.unwrap();
    for step in [s.poll().await, s.submit_code("123456".into()).await] {
        let Ok(TransferStep::NeedsPayeeConfirmation { check }) = step else {
            panic!("the question is still open: {step:?}");
        };
        assert_eq!(check.result, PayeeMatch::NoMatch);
    }
    assert_eq!(asked(&log), ["login", "order"]);
    let step = s.confirm_payee().await;
    assert!(matches!(step, Ok(TransferStep::NeedsChallenge { .. })));
    // answered once: a second click does not reach the bank and does not end the order
    assert!(matches!(
        s.confirm_payee().await,
        Err(CoreError::SessionClosed)
    ));
    assert_eq!(asked(&log), ["confirm"]);
    assert!(matches!(s.poll().await, Ok(TransferStep::Finished { .. })));
}

/// The bookings a transfer left, by their text.
fn booked(v: &Vault) -> Vec<String> {
    let db = v.db().unwrap();
    let mut q = db
        .prepare(
            "SELECT booking_text FROM transactions WHERE counterparty = 'B' AND deleted_ms IS NULL",
        )
        .unwrap();
    let rows = q.query_map([], |r| r.get(0)).unwrap();
    rows.collect::<Result<_, _>>().unwrap()
}

/// The user may have approved it in the bank's app before cancelling here: never "nothing was
/// sent", or the same form goes out a second time.
#[tokio::test]
async fn a_transfer_cancelled_while_the_app_approval_is_open_is_unclear() {
    for (says, polls, confirms) in [
        (vec![Ready, PUSH], 0, false),
        (vec![PUSH, Ready, PUSH, Waits], 2, false),
        (vec![Ready, OtherName, PUSH], 0, true),
    ] {
        let (v, _dir) = vault();
        let (s, log) = transfer(&v, bank(says));
        s.start().await.unwrap();
        for _ in 0..polls {
            s.poll().await.unwrap();
        }
        if confirms {
            s.confirm_payee().await.unwrap();
        }
        assert!(booked(&v).is_empty(), "control: not before the cancel");
        asked(&log);
        for _ in 0..2 {
            unclear_cancel(s.cancel().await);
        }
        assert_eq!(booked(&v), ["Überweisung (Status unklar)"]);
        assert_eq!(asked(&log), ["end"], "the bank is not asked again");
        assert!(matches!(s.poll().await, Err(CoreError::SessionClosed)));
    }
}

#[tokio::test]
async fn every_kind_of_order_cancelled_while_the_app_approval_is_open_is_unclear() {
    let payment = |n: u32| crate::connectors::fints::sepa::BatchPayment {
        name: "B".into(),
        iban: "DE89370400440532013000".into(),
        bic: None,
        amount_cents: 100,
        purpose: format!("Zweck {n}"),
        end_to_end_id: format!("GCB{n}"),
    };
    let batch = BatchTransferJob {
        source_iban: "DE02120300000000202051".into(),
        source_owner: "A".into(),
        payments: vec![payment(1), payment(2)],
        batch_booking: false,
        execution_date: None,
    };
    let standing = StandingOrderJob {
        action: crate::models::StandingOrderAction::Create,
        source_iban: "DE02120300000000202051".into(),
        source_owner: "A".into(),
        order_id: String::new(),
        recipient_name: "B".into(),
        recipient_iban: "DE89370400440532013000".into(),
        recipient_bic: None,
        amount_cents: 100,
        purpose: "x".into(),
        first_date: day(9),
        last_date: None,
        time_unit: "M".into(),
        interval: 1,
        exec_day: 1,
    };
    // one booking per payment; a standing order is no booking
    for (order, bookings) in [
        (
            OrderKind::Batch {
                batch,
                summary: job(),
            },
            2,
        ),
        (OrderKind::Standing(standing), 0),
    ] {
        let (v, _dir) = vault();
        let standing = || v.list_standing_orders(vec![]).unwrap().len();
        let before = standing();
        let s = ordered(&v, bank([Ready, PUSH]), order);
        s.start().await.unwrap();
        unclear_cancel(s.cancel().await);
        assert_eq!(booked(&v).len(), bookings);
        assert_eq!(standing(), before);
    }
}

/// The caller gave up while the TAN was on its way; it may have arrived.
#[tokio::test(start_paused = true)]
async fn a_transfer_cancelled_after_a_tan_without_an_answer_is_unclear() {
    let (v, _dir) = vault();
    let (s, _) = transfer(&v, bank([Ready, TAN, Nothing]));
    s.start().await.unwrap();
    assert!(cut(s.submit_code("123456".into())).await.is_none());
    unclear_cancel(s.cancel().await);
    assert_eq!(booked(&v), ["Überweisung (Status unklar)"]);
}

/// Without the TAN, before the order left, or with the name check open the bank executes nothing.
#[tokio::test(start_paused = true)]
async fn a_transfer_the_bank_cannot_execute_yet_is_cancelled() {
    for says in [vec![PUSH], vec![Ready, TAN], vec![Ready, OtherName]] {
        let (v, _dir) = vault();
        let (s, _) = transfer(&v, bank(says));
        s.start().await.unwrap();
        assert_eq!(s.cancel().await, CancelOutcome::Cancelled);
        assert!(booked(&v).is_empty());
    }
    // given up while the connector still prepares the order
    let (v, _dir) = vault();
    let order = OrderKind::Single(job());
    let s = ordered(&v, NeverSubmitted(bank([Ready, Nothing])), order);
    assert!(cut(s.start()).await.is_none());
    assert_eq!(s.cancel().await, CancelOutcome::Cancelled);
    assert!(booked(&v).is_empty());
}
