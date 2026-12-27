//! A direct debit whose outcome is unknown: the mandates remember it until it is settled.

use std::sync::Arc;

use async_trait::async_trait;

use super::*;
use crate::mandates::{CollectionItem, Mandate, MandateInput, MandateScheme};
use crate::test_support::TempDir;
use crate::vault::Vault;

/// What the bank does with the collection.
#[derive(Clone, Copy, PartialEq)]
enum Bank {
    Accepts,
    /// Its answer leaves the result open.
    AnswersUnclear,
    /// The connection drops after the order was sent.
    Drops,
    Refuses,
    /// Asks for a TAN.
    AsksTan,
}

#[async_trait]
impl BankConnector for Bank {
    async fn begin(&mut self, _: &ConnectContext) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }
    async fn respond(&mut self, _: &ConnectContext, _: ChallengeResponse) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }
    async fn fetch(&mut self, _: &ConnectContext) -> CoreResult<FetchResult> {
        Ok(FetchResult::default())
    }
    async fn send_direct_debit(&mut self, _: &ConnectContext, _: &DebitJob) -> CoreResult<Phase> {
        match self {
            Bank::Drops => Err(CoreError::Network {
                message: "connection lost".into(),
            }),
            Bank::Refuses => Err(CoreError::Bank {
                code: "9010".into(),
                message: "refused".into(),
            }),
            Bank::AsksTan => Ok(Phase::Challenge(Challenge {
                kind: ChallengeKind::DecoupledPush,
                title: String::new(),
                message: "TAN".into(),
                method_name: String::new(),
                redirect_url: None,
                image: None,
                expires_in_seconds: None,
                poll_interval_seconds: 0,
            })),
            _ => Ok(Phase::Ready),
        }
    }
    fn transfer_result(&self) -> TransferResult {
        match self {
            Bank::AnswersUnclear => TransferResult::Unknown { reason: "x".into() },
            _ => TransferResult::default(),
        }
    }
    fn order_submitted(&self) -> bool {
        *self != Bank::Refuses
    }
}

fn day(offset: i64) -> String {
    (crate::dates::today() + crate::dates::days(offset)).to_string()
}

fn account(v: &Vault) -> i64 {
    v.list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.name == "Musterbank Girokonto")
        .unwrap()
        .id
}

/// A vault with the mandates M-1, M-2 and the one-off M-ONCE.
fn vault() -> (Arc<Vault>, TempDir) {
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
fn unclear(v: &Vault, reference: &str) -> Option<String> {
    let text = format!("{:?}", mandate(v, reference));
    let (_, rest) = text.split_once("unclear_due: Some(\"")?;
    Some(rest[..10].to_string())
}

/// A session that hands one mandate to `bank`.
fn session(v: &Arc<Vault>, reference: &str, due: &str, bank: Bank) -> TransferSession {
    let account_id = account(v);
    let item = CollectionItem {
        mandate_id: mandate(v, reference).id,
        amount_cents: 1500,
        purpose: String::new(),
        last_collection: false,
    };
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
    let ctx = ConnectContext {
        connection_id: 1,
        since: "2020-01-01".into(),
        ..Default::default()
    };
    let order = OrderKind::Debit(DebitSubmission { job, mandate_ids });
    TransferSession::new(Arc::clone(v), Box::new(bank), ctx, order, account_id)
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
async fn another_device_learns_of_it_and_of_its_end() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    let merge = |into: &Vault, from: &Vault| {
        into.merge_other_vault(from.file_path(), vec![6u8; 32])
            .unwrap();
        // stamps are milliseconds: the next change is strictly newer
        std::thread::sleep(std::time::Duration::from_millis(3));
    };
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
