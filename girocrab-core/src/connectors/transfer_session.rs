//! `TransferSession`: the two-phase SEPA transfer state machine exposed via FFI.

use std::sync::Arc;

use tokio::sync::Mutex as AsyncMutex;

use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;
use crate::models::StandingOrderAction;
use crate::secret::SecretString;
use crate::standing_orders::unclear::State;
use crate::vault::Vault;

use super::*;

/// Marks the optimistic booking of an order whose outcome is unknown; a bank hold
/// never replaces such a booking (`persist::settle_by_new_holds`, #3056).
pub(crate) const UNCLEAR_STATUS: &str = "(Status unklar)";

/// A direct debit collection handed to the bank by this session.
pub(crate) struct DebitSubmission {
    pub job: DebitJob,
    pub mandate_ids: Vec<i64>,
    /// What was known of these mandates when the order was started.
    pub known: std::collections::HashMap<i64, crate::mandates::CollectionStatus>,
}

/// What the session sends to the bank.
pub(crate) enum OrderKind {
    Single(TransferJob),
    /// `summary` is the whole batch as one transfer (sum, shared date and
    /// reference), recorded when the bank books it as one line.
    Batch {
        batch: BatchTransferJob,
        summary: TransferJob,
    },
    Debit(DebitSubmission),
    Standing(StandingOrderJob),
    /// Change or delete a scheduled transfer (HKCSA / HKCSL).
    Scheduled(ScheduledTransferJob),
}

impl OrderKind {
    /// The EndToEndId the outcome reports. Collections and standing orders
    /// have no single one for the whole order, so they get a fresh id that is
    /// never sent to the bank.
    fn end_to_end_id(&self) -> String {
        match self {
            OrderKind::Single(job) | OrderKind::Batch { summary: job, .. } => {
                job.end_to_end_id.clone()
            }
            OrderKind::Debit(_) | OrderKind::Standing(_) | OrderKind::Scheduled(_) => {
                new_end_to_end_id()
            }
        }
    }

    /// Whether the vault notes the order before it is sent: a second one could collect the money
    /// twice, or run every month next to the first. Changed and deleted orders are not noted yet (#4314).
    fn is_noted(&self) -> bool {
        match self {
            OrderKind::Debit(_) => true,
            OrderKind::Standing(o) => o.action == StandingOrderAction::Create,
            _ => false,
        }
    }
}

/// What the vault notes about an order on its way ([`OrderKind::is_noted`]).
#[derive(Clone, Copy)]
enum Note {
    /// It, or its TAN, is about to leave.
    Sending,
    /// The bank executes nothing before the next step from here.
    Waiting,
    /// The bank certainly does not have it, and will not get it.
    NotTaken,
    /// Nobody knows whether the bank has it.
    Unclear,
}

/// Where the session stands. Every stage after `Submitted` closes the dialog
/// for further steps; that says nothing about whether the bank still holds an
/// open order (see `cancel` and `BankConnector::has_open_order`).
#[derive(PartialEq, Eq)]
enum Stage {
    /// Nothing was asked of the bank yet.
    New,
    LoggingIn,
    /// The order was sent; waiting for its TAN.
    Submitted,
    /// The bank executed the order: it can no longer be cancelled.
    Executed,
    /// The order reached the bank, but whether it was executed is unclear.
    OutcomeUnknown,
    /// The bank confirmed the order is not payable any more.
    Cancelled,
    /// Failed, declined or cancellation not (yet) confirmed.
    Closed,
}

struct TransferState {
    connector: Box<dyn BankConnector>,
    ctx: ConnectContext,
    order: OrderKind,
    account_id: i64,
    /// Names the note of a new standing order: the bank has given it no number yet.
    note_id: String,
    stage: Stage,
    /// The order, or its TAN, may be at the bank and no answer told what became of it. Also true
    /// after a step the caller dropped. The vault holds a note as long ([`OrderKind::is_noted`]).
    in_flight: bool,
    /// The outcome the vault could not note: the end of the session tries it again.
    owed: Option<Note>,
    /// The name check the user has not answered yet.
    payee_check: Option<PayeeCheck>,
}

impl TransferState {
    /// Why `cancel()` cannot tell what became of the order.
    fn unclear_reason(&self) -> String {
        match self.order {
            OrderKind::Debit(_) => tr("Der Einzug kann bei der Bank schon freigegeben sein."),
            OrderKind::Standing(_) if self.order.is_noted() => {
                tr("Ob der Dauerauftrag angelegt wurde, ist unklar.")
            }
            _ => tr("Ob die Überweisung ausgeführt wurde, ist unklar."),
        }
        .into()
    }

    fn note(&self, vault: &Vault, note: Note) -> CoreResult<()> {
        match (&self.order, note) {
            (OrderKind::Debit(d), Note::Sending) => vault.record_sending_debit(d),
            (OrderKind::Debit(d), Note::Waiting) => vault.withdraw_sending_debit(d),
            (OrderKind::Debit(d), Note::Unclear) => vault.record_unclear_debit(d),
            (OrderKind::Standing(o), note) if self.order.is_noted() => {
                let state = match note {
                    Note::Waiting => return vault.withdraw_standing_order(&self.note_id),
                    Note::Sending => State::Sending,
                    Note::NotTaken => State::Settled,
                    Note::Unclear => State::Open,
                };
                vault.note_standing_order(self.account_id, &self.note_id, o, state)
            }
            _ => Ok(()),
        }
    }

    /// Notes what became of the order.
    fn note_outcome(&mut self, vault: &Vault, note: Note) -> CoreResult<()> {
        self.in_flight = false;
        let noted = self.note(vault, note);
        self.owed = noted.is_err().then_some(note);
        noted
    }

    /// The bank executes nothing before the next step from here.
    fn withdraw_in_flight(&mut self, vault: &Vault) {
        if std::mem::take(&mut self.in_flight)
            && let Err(e) = self.note(vault, Note::Waiting)
        {
            eprintln!("transfer: order not sent, still recorded: {e}");
        }
    }

    /// The bank certainly does not have the order, and will not get it. Only a standing order owes that: the
    /// note of a collection names just mandate and due date, and may later be that of the next attempt.
    fn not_taken(&mut self, vault: &Vault) {
        self.withdraw_in_flight(vault);
        if self.stage == Stage::Submitted
            && let Err(e) = self.note_outcome(vault, Note::NotTaken)
        {
            eprintln!("transfer: order not taken, not recorded: {e}");
        }
    }
}

/// After the order was handed to the bank, only errors that prove it was
/// refused (wrong credentials, invalid input) mean "not executed". Anything
/// else (network, garbled reply, ...) leaves the result unknown.
pub(super) fn error_leaves_outcome_unknown(e: &CoreError) -> bool {
    !matches!(
        e,
        CoreError::Authentication { .. } | CoreError::InvalidInput { .. }
    )
}

/// One SEPA transfer. Created by `Vault::begin_transfer`; same two-phase
/// challenge handling as `SyncSession` (login SCA, then transfer SCA).
#[derive(uniffi::Object)]
pub struct TransferSession {
    vault: Arc<Vault>,
    state: AsyncMutex<TransferState>,
}

/// `reason` plus the hint that the unclear collection could not be stored.
fn not_remembered(reason: &str) -> String {
    let hint = tr(
        "GiroCrab konnte sich diesen Einzug nicht merken: „Einzug vorbereiten“ warnt vor diesen Mandaten nicht.",
    );
    format!("{}. {hint}", reason.trim_end_matches('.'))
}

#[uniffi::export]
impl TransferSession {
    /// True while the session waits for the TAN of the order itself (it was sent), false during the
    /// login SCA and after the end. The app shows its order comparison (#949) only then.
    pub fn awaits_order_approval(&self) -> bool {
        // a step in flight holds the lock: then no challenge is on screen either, so `false`
        self.state
            .try_lock()
            .map(|st| st.stage == Stage::Submitted)
            .unwrap_or(false)
    }
}

impl TransferSession {
    pub(crate) fn new(
        vault: Arc<Vault>,
        connector: Box<dyn BankConnector>,
        ctx: ConnectContext,
        order: OrderKind,
        account_id: i64,
    ) -> Self {
        Self {
            vault,
            state: AsyncMutex::new(TransferState {
                connector,
                ctx,
                order,
                account_id,
                note_id: uuid::Uuid::new_v4().to_string(),
                stage: Stage::New,
                in_flight: false,
                owed: None,
                payee_check: None,
            }),
        }
    }

    /// Before an order, or its TAN, leaves for the bank. A noted one is stored, because the app may end before
    /// the answer. An error means that it must not leave. Once the bank may act on its own, a failed write stops nothing:
    /// the next step tries again.
    fn mark_in_flight(&self, st: &mut TransferState) -> CoreResult<()> {
        if st.order.is_noted() {
            match st.note(&self.vault, Note::Sending) {
                Err(e) if !st.in_flight => return Err(e),
                Err(e) => eprintln!("transfer: order on its way, not recorded: {e}"),
                Ok(()) => st.in_flight = true,
            }
        } else {
            st.in_flight = true;
        }
        Ok(())
    }

    /// Ends the dialog instead of sending what could not be noted: the bank executes nothing.
    /// `collection` is what a collection says to it.
    async fn not_sent(
        &self,
        st: &mut TransferState,
        collection: &str,
        e: CoreError,
    ) -> CoreResult<TransferStep> {
        let text = match st.order {
            OrderKind::Debit(_) => collection,
            _ => tr(
                "Der Dauerauftrag wurde nicht angelegt, weil GiroCrab ihn vorher nicht speichern konnte.",
            ),
        };
        st.not_taken(&self.vault);
        st.stage = Stage::Closed;
        st.connector.finish(&st.ctx).await;
        // not `BankingBlocked`: nothing about the order changed, the form keeps its files
        let cause = match e {
            CoreError::Database { message } => message,
            e => e.to_string(),
        };
        Err(CoreError::Database {
            message: format!("{text} {cause}"),
        })
    }

    /// Only an approval in the bank's app can complete the order without another step from here.
    fn asked(&self, st: &mut TransferState, c: &Challenge) {
        if c.kind != ChallengeKind::DecoupledPush {
            st.withdraw_in_flight(&self.vault);
        }
    }

    /// Runs one dialog step, `None` starts the dialog; `SessionClosed` once it is over, for a second
    /// start and for an answer nobody asked for. An open name check is only answered by `ConfirmPayee`.
    async fn step(&self, response: Option<ChallengeResponse>) -> CoreResult<TransferStep> {
        let mut st = self.state.lock().await;
        let confirms = matches!(response, Some(ChallengeResponse::ConfirmPayee));
        let expected = match st.stage {
            Stage::New => response.is_none(),
            Stage::LoggingIn | Stage::Submitted => response.is_some(),
            _ => false,
        };
        if !expected || confirms && st.payee_check.is_none() {
            return Err(CoreError::SessionClosed);
        }
        if !confirms && let Some(check) = st.payee_check.clone() {
            return Ok(TransferStep::NeedsPayeeConfirmation { check });
        }
        if st.stage == Stage::Submitted
            && let Err(e) = self.mark_in_flight(&mut st)
        {
            let text = tr(
                "Die TAN wurde nicht an die Bank gesendet, ohne sie führt die Bank den Einzug nicht aus. GiroCrab konnte ihn nicht vormerken.",
            );
            return self.not_sent(&mut st, text, e).await;
        }
        if st.stage == Stage::New {
            st.stage = Stage::LoggingIn;
        }
        st.payee_check = None;
        let TransferState { connector, ctx, .. } = &mut *st;
        let phase = match response {
            None => connector.begin(ctx).await,
            Some(response) => connector.respond(ctx, response).await,
        };
        self.advance(phase, &mut st).await
    }

    async fn advance(
        &self,
        mut phase: CoreResult<Phase>,
        st: &mut TransferState,
    ) -> CoreResult<TransferStep> {
        loop {
            match phase {
                Err(e) => {
                    // A dropped connection after the order reached the bank:
                    // it may have been executed, so never report "failed".
                    let unknown = st.stage == Stage::Submitted
                        && st.connector.order_submitted()
                        && error_leaves_outcome_unknown(&e);
                    if !unknown {
                        st.not_taken(&self.vault);
                    } else if st.order.is_noted() {
                        // stored before the dialog ends, as below
                        let step = self.outcome_unknown(st, e.to_string());
                        st.connector.finish(&st.ctx).await;
                        return Ok(step);
                    }
                    st.connector.finish(&st.ctx).await;
                    if unknown {
                        return Ok(self.outcome_unknown(st, e.to_string()));
                    }
                    st.stage = Stage::Closed;
                    return Err(e);
                }
                Ok(Phase::Challenge(c)) => {
                    self.asked(st, &c);
                    return Ok(TransferStep::NeedsChallenge { challenge: c });
                }
                Ok(Phase::Pending(c)) => {
                    self.asked(st, &c);
                    return Ok(TransferStep::StillWaiting { challenge: c });
                }
                Ok(Phase::ConfirmPayee(check)) => {
                    // held until the user answers, unless the bank's app asks for the approval already
                    if !st.connector.approval_open_in_app() {
                        st.withdraw_in_flight(&self.vault);
                    }
                    st.payee_check = Some(check.clone());
                    return Ok(TransferStep::NeedsPayeeConfirmation { check });
                }
                Ok(Phase::Ready) if st.stage == Stage::LoggingIn => {
                    // The login or the account list may have waited for minutes: another device may
                    // have collected since. Nothing is asked between this check and the order.
                    if let OrderKind::Debit(d) = &st.order
                        && let Err(e) = st
                            .connector
                            .prepare_direct_debit(&st.ctx, &d.job)
                            .await
                            .and_then(|()| self.vault.ensure_collections_unchanged(d))
                    {
                        phase = Err(e);
                        continue;
                    }
                    if let Err(e) = self.mark_in_flight(st) {
                        let text = tr(
                            "Der Einzug wurde nicht an die Bank gesendet: GiroCrab konnte ihn nicht vormerken.",
                        );
                        return self.not_sent(st, text, e).await;
                    }
                    st.stage = Stage::Submitted;
                    phase = match &st.order {
                        OrderKind::Single(job) => st.connector.send_transfer(&st.ctx, job).await,
                        OrderKind::Batch { batch, .. } => {
                            st.connector.send_batch_transfer(&st.ctx, batch).await
                        }
                        OrderKind::Debit(d) => {
                            st.connector.send_direct_debit(&st.ctx, &d.job).await
                        }
                        OrderKind::Standing(o) => {
                            st.connector.send_standing_order(&st.ctx, o).await
                        }
                        OrderKind::Scheduled(o) => {
                            st.connector.send_scheduled_transfer(&st.ctx, o).await
                        }
                    };
                }
                Ok(Phase::Ready) => {
                    // What the vault notes or books is stored before the dialog ends: that waits for the network.
                    // Any other result is read after it: bunq may only then find the transfer approved.
                    if st.order.is_noted()
                        && let TransferResult::Unknown { reason } = st.connector.transfer_result()
                    {
                        let step = self.outcome_unknown(st, reason);
                        st.connector.finish(&st.ctx).await;
                        return Ok(step);
                    }
                    let accepted = match st.connector.transfer_result() {
                        TransferResult::Executed { .. } => true,
                        TransferResult::InstantDeclined { .. } => {
                            st.withdraw_in_flight(&self.vault);
                            false
                        }
                        TransferResult::Unknown { .. } => false,
                    };
                    if !accepted {
                        st.connector.finish(&st.ctx).await;
                    }
                    return match st.connector.transfer_result() {
                        TransferResult::Executed { instant } => {
                            st.stage = Stage::Executed;
                            // The money is gone either way: a failed write is
                            // reported with the outcome, never as an error the
                            // app would answer by offering to send it again.
                            let recorded = self.record_executed(st, instant);
                            st.in_flight = false;
                            let record_error = recorded.err().map(|e| {
                                // at least remember that there may be one
                                let _ = st.note_outcome(&self.vault, Note::Unclear);
                                e.to_string()
                            });
                            if accepted {
                                st.connector.finish(&st.ctx).await;
                            }
                            Ok(TransferStep::Finished {
                                outcome: TransferOutcome {
                                    instant,
                                    end_to_end_id: st.order.end_to_end_id(),
                                    record_error,
                                },
                            })
                        }
                        TransferResult::InstantDeclined { reason } => {
                            st.stage = Stage::Closed;
                            Ok(TransferStep::InstantDeclined { reason })
                        }
                        TransferResult::Unknown { reason } => Ok(self.outcome_unknown(st, reason)),
                    };
                }
            }
        }
    }

    /// Stores the optimistic booking (or standing order, collection) for an
    /// executed order.
    fn record_executed(&self, st: &TransferState, instant: bool) -> CoreResult<()> {
        match &st.order {
            OrderKind::Standing(o) => {
                self.vault
                    .record_standing_order(st.account_id, o, &st.note_id)
            }
            OrderKind::Scheduled(o) => self.vault.record_scheduled_order(
                st.account_id,
                o,
                st.connector.new_order_id().as_deref(),
            ),
            OrderKind::Debit(d) => self.vault.record_direct_debit(st.account_id, d),
            OrderKind::Batch { batch, summary } => {
                self.vault
                    .record_batch_transfer(st.account_id, batch, summary)
            }
            // scheduled: shown under "Geplant" until the bank books it, not
            // as a booking dated today
            OrderKind::Single(job) if job.execution_date.is_some() => {
                self.vault.record_planned_transfer(st.account_id, job)
            }
            OrderKind::Single(job) => self.vault.record_pending_transfer(
                st.account_id,
                job,
                if instant {
                    "Echtzeitüberweisung (vorgemerkt)"
                } else {
                    "Überweisung (vorgemerkt)"
                },
            ),
        }
    }

    /// Stores a booking marked "Status unklar" so the possibly executed order
    /// stays visible (until the bank's booking arrives or 14 days pass, counted from the
    /// execution date of a scheduled one). Never under "Geplant": those are certain.
    fn outcome_unknown(&self, st: &mut TransferState, mut reason: String) -> TransferStep {
        st.stage = Stage::OutcomeUnknown;
        st.in_flight = false;
        let recorded = match &st.order {
            // No optimistic booking: a collection is incoming money, and its mandates do
            // not count as collected. A standing order is no booking, and an unclear one
            // must not count in the forecast. What is not noted yet appears with the
            // next fetch (or does not).
            OrderKind::Debit(_) | OrderKind::Standing(_) | OrderKind::Scheduled(_) => {
                st.note_outcome(&self.vault, Note::Unclear)
            }
            OrderKind::Batch { batch, summary } => {
                self.vault
                    .record_batch_pending(st.account_id, batch, summary, UNCLEAR_STATUS)
            }
            OrderKind::Single(job) => self.vault.record_pending_transfer(
                st.account_id,
                job,
                &if job.instant {
                    format!("Echtzeitüberweisung {UNCLEAR_STATUS}")
                } else {
                    format!("Überweisung {UNCLEAR_STATUS}")
                },
            ),
        };
        // Only the marker is lost (nothing else is recorded for an unclear
        // order): the user checks the account either way.
        if let Err(e) = recorded {
            eprintln!("transfer: outcome unknown, not recorded: {e}");
            if matches!(st.order, OrderKind::Debit(_)) {
                reason = not_remembered(&reason);
            }
        }
        TransferStep::OutcomeUnknown {
            reason,
            end_to_end_id: st.order.end_to_end_id(),
        }
    }
}

/// Given up without `cancel()`: the bank may have the order.
impl Drop for TransferSession {
    fn drop(&mut self) {
        let st = self.state.get_mut();
        let note = match st.owed {
            _ if st.in_flight && st.connector.order_submitted() => Note::Unclear,
            Some(owed) => owed,
            None => return st.not_taken(&self.vault),
        };
        if let Err(e) = st.note(&self.vault, note) {
            eprintln!("transfer: session over, outcome not recorded: {e}");
        }
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl TransferSession {
    pub async fn start(&self) -> Result<TransferStep, CoreError> {
        self.step(None).await
    }

    pub async fn submit_code(&self, code: String) -> Result<TransferStep, CoreError> {
        let code = ChallengeResponse::Code(SecretString::new(code));
        self.step(Some(code)).await
    }

    pub async fn poll(&self) -> Result<TransferStep, CoreError> {
        self.step(Some(ChallengeResponse::Poll)).await
    }

    /// Send the transfer although the name check did not confirm the
    /// recipient (after `NeedsPayeeConfirmation`).
    pub async fn confirm_payee(&self) -> Result<TransferStep, CoreError> {
        self.step(Some(ChallengeResponse::ConfirmPayee)).await
    }

    /// Cancels the transfer. The result says whether the bank confirmed it:
    /// only `Cancelled` is final. For `CancellationPending`, `-Unknown` and
    /// `-Failed` the order stays tracked and `cancel()` can simply be called
    /// again; it re-checks the bank's status and never resends the order.
    /// Calling it again after `Cancelled` is a no-op. An order the bank turns
    /// out to have accepted counts as executed from then on: every later
    /// call answers `CancellationFailed`. After `OutcomeUnknown`
    /// with no order left to withdraw, it always answers `CancellationUnknown`:
    /// only the account shows whether the order went through. The same for an
    /// order that waits for its approval in the bank's app and that the bank
    /// cannot withdraw: it is not asked again, since the question itself might
    /// complete the order.
    pub async fn cancel(&self) -> CancelOutcome {
        let mut st = self.state.lock().await;
        match st.stage {
            Stage::Cancelled => return CancelOutcome::Cancelled,
            Stage::Executed => {
                let reason = match st.order {
                    OrderKind::Debit(_) => tr("Die Bank hat den Einzug bereits angenommen."),
                    _ => tr("Die Überweisung wurde bereits ausgeführt."),
                };
                return CancelOutcome::CancellationFailed {
                    reason: reason.into(),
                };
            }
            Stage::OutcomeUnknown if !st.connector.has_open_order() => {
                return CancelOutcome::CancellationUnknown {
                    reason: st.unclear_reason(),
                };
            }
            // A closed session only needs another round if the bank may still
            // hold an open order from an earlier, unconfirmed cancellation.
            Stage::Closed if !st.connector.has_open_order() => return CancelOutcome::Cancelled,
            _ => {}
        }
        // The user may already have approved this order in the bank's app. Without a TAN that is typed here,
        // in contrast, the bank executes nothing. An open order (bunq) can be withdrawn below.
        if st.stage == Stage::Submitted
            && st.connector.order_submitted()
            && st.in_flight
            && !st.connector.has_open_order()
        {
            // stored before the dialog ends: that waits for the network
            let reason = st.unclear_reason();
            let TransferStep::OutcomeUnknown { reason, .. } = self.outcome_unknown(&mut st, reason)
            else {
                unreachable!("outcome_unknown says so")
            };
            let TransferState { connector, ctx, .. } = &mut *st;
            connector.finish(ctx).await;
            return CancelOutcome::CancellationUnknown { reason };
        }
        let TransferState { connector, ctx, .. } = &mut *st;
        let outcome = connector.cancel_transfer(ctx).await;
        // Refused, and nothing left to withdraw: the bank had already accepted the order.
        let executed = matches!(outcome, CancelOutcome::CancellationFailed { .. })
            && !connector.has_open_order();
        if outcome == CancelOutcome::Cancelled {
            st.not_taken(&self.vault);
            st.stage = Stage::Cancelled;
        } else if executed {
            st.stage = Stage::Executed;
        } else if matches!(st.stage, Stage::New | Stage::LoggingIn | Stage::Submitted) {
            st.stage = Stage::Closed;
        }
        outcome
    }
}

/// "GC" + 30 hex digits: unique, within the 35-char SEPA limit and the
/// restricted character set.
pub(super) fn new_end_to_end_id() -> String {
    format!(
        "GC{}",
        &uuid::Uuid::new_v4().simple().to_string().to_uppercase()[..30]
    )
}

/// ISO 13616 Mod-97 IBAN check (whitespace and case ignored).
pub fn validate_iban(iban: String) -> bool {
    crate::iban::validate_iban(&iban)
}
