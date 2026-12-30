//! A scheduled transfer (or batch) of unclear outcome stays visible as unclear, with its
//! execution date, until the bank books it or 14 days after that date.

use std::sync::Arc;

use async_trait::async_trait;

use super::*;
use crate::connectors::fints::sepa::BatchPayment;
use crate::vault::Vault;

const RECIPIENT: &str = "DE89370400440532013000";
const KIND: ConnectorKind = ConnectorKind::FinTsGeneric;

/// Takes every order, but the reply leaves the result open.
struct Unclear;

#[async_trait]
impl BankConnector for Unclear {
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
    fn transfer_result(&self) -> TransferResult {
        TransferResult::Unknown { reason: "r".into() }
    }
}

/// The day `n` days from the start of the tests: the same day in one test, also around midnight.
fn day(n: i64) -> String {
    static TODAY: std::sync::LazyLock<jiff::civil::Date> =
        std::sync::LazyLock::new(crate::dates::today);
    (*TODAY + crate::dates::days(n)).to_string()
}

struct Case {
    v: Arc<Vault>,
    conn: i64,
    account_id: i64,
    _dir: crate::test_support::TempDir,
}

impl Case {
    fn new() -> Self {
        let dir = crate::test_support::TempDir::new("girocrab-unclear-scheduled");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().into_owned(),
            vec![7u8; 32],
        )
        .unwrap();
        let conn = v
            .add_bank_connection(KIND, String::new(), "login".into())
            .unwrap();
        let mut case = Case {
            v,
            conn,
            account_id: 0,
            _dir: dir,
        };
        case.fetch(vec![], vec![]);
        case.account_id = case.v.list_accounts().unwrap()[0].id;
        case
    }

    fn fetch(
        &self,
        transactions: Vec<RemoteTransaction>,
        scheduled_transfers: Vec<RemoteScheduledTransfer>,
    ) {
        let data = FetchResult {
            accounts: vec![RemoteAccount {
                external_ref: "x".into(),
                name: "Giro".into(),
                owner: String::new(),
                iban: "DE02120300000000202051".into(),
                account_number: String::new(),
                currency: "EUR".into(),
                kind: AccountKind::Checking,
                balance_cents: 0,
                balance_date: day(0),
            }],
            transactions,
            scheduled_transfers,
            scheduled_transfers_fetched: vec!["x".into()],
            ..Default::default()
        };
        store_fetch(&self.v, KIND, self.conn, data).unwrap();
    }

    async fn send(&self, order: OrderKind) {
        let ctx = ConnectContext {
            connection_id: self.conn,
            since: "2020-01-01".into(),
            ..Default::default()
        };
        let s = TransferSession::new(
            self.v.clone(),
            Box::new(Unclear),
            ctx,
            order,
            self.account_id,
        );
        assert!(matches!(
            s.start().await.unwrap(),
            TransferStep::OutcomeUnknown { .. }
        ));
    }

    /// `days` go by: the stored rows move into the past.
    fn pass(&self, days: i64) {
        self.v
            .db()
            .unwrap()
            .execute(
                "UPDATE transactions SET imported_unix = imported_unix - ?1 * 86400 - 60,
                        booking_date = date(booking_date, -?1 || ' days')",
                [days],
            )
            .unwrap();
    }

    /// Day, amount and external id of the bookings shown as unclear.
    fn unclear(&self) -> Vec<(String, i64, String)> {
        let page = self
            .v
            .list_transactions(BookingFilter {
                limit: 50,
                ..Default::default()
            })
            .unwrap();
        let mut rows: Vec<_> = page
            .transactions
            .into_iter()
            .filter(|b| b.is_pending && b.booking_text.contains("Status unklar"))
            .map(|b| (b.booking_date, b.amount_cents, b.external_id))
            .collect();
        rows.sort();
        rows
    }
}

fn single(date: Option<String>) -> OrderKind {
    OrderKind::Single(job(50_000, date, "GC1"))
}

fn job(cents: i64, date: Option<String>, e2e: &str) -> TransferJob {
    TransferJob {
        source_iban: "DE02120300000000202051".into(),
        source_owner: "A".into(),
        recipient_name: "Vermieter".into(),
        recipient_iban: RECIPIENT.into(),
        recipient_bic: None,
        amount_cents: cents,
        purpose: "Miete".into(),
        instant: false,
        execution_date: date,
        end_to_end_id: e2e.into(),
    }
}

fn batch(batch_booking: bool, date: String) -> OrderKind {
    let payment = |n: i64| BatchPayment {
        name: format!("Empfänger {n}"),
        iban: RECIPIENT.into(),
        bic: None,
        amount_cents: n * 1_000,
        purpose: String::new(),
        end_to_end_id: format!("GCB{n}"),
    };
    OrderKind::Batch {
        batch: BatchTransferJob {
            source_iban: "DE02120300000000202051".into(),
            source_owner: "A".into(),
            payments: vec![payment(1), payment(2)],
            batch_booking,
            execution_date: Some(date.clone()),
        },
        summary: TransferJob {
            recipient_name: "Sammelüberweisung (2 Zahlungen)".into(),
            recipient_iban: String::new(),
            ..job(3_000, Some(date), "GCSUM")
        },
    }
}

/// 500 € to the payee of [`single`].
fn booked(id: &str, date: String, e2e: &str) -> RemoteTransaction {
    RemoteTransaction {
        account_ref: "x".into(),
        external_id: id.into(),
        booking_date: date.clone(),
        value_date: date,
        amount_cents: -50_000,
        currency: "EUR".into(),
        counterparty: "Vermieter".into(),
        counterparty_iban: RECIPIENT.into(),
        end_to_end_id: e2e.into(),
        ..Default::default()
    }
}

/// The order of [`single`] in the bank's list.
fn listed(e2e: &str, date: String) -> RemoteScheduledTransfer {
    RemoteScheduledTransfer {
        account_ref: "x".into(),
        order_id: "4711".into(),
        end_to_end_id: e2e.into(),
        recipient_name: "Vermieter".into(),
        recipient_iban: RECIPIENT.into(),
        amount_cents: 50_000,
        purpose: "Miete".into(),
        execution_date: date,
        can_change: true,
        can_delete: true,
    }
}

#[tokio::test]
async fn an_unclear_scheduled_transfer_stays_until_14_days_after_its_execution_date() {
    let c = Case::new();
    c.send(single(Some(day(30)))).await;
    assert_eq!(c.unclear(), [(day(30), -50_000, "pending-GC1".to_string())]);
    // never listed as an order the bank certainly has
    assert_eq!(c.v.count_planned_payments().unwrap(), 0);
    c.pass(20);
    c.fetch(vec![], vec![]);
    assert_eq!(c.unclear().len(), 1, "before the execution date");
    c.pass(23);
    c.fetch(vec![], vec![]);
    assert_eq!(c.unclear().len(), 1, "13 days after it");
    c.pass(1);
    c.fetch(vec![], vec![]);
    assert!(c.unclear().is_empty(), "14 days after it");
}

#[tokio::test]
async fn an_unclear_scheduled_batch_stays_until_its_execution_date() {
    for (batch_booking, rows) in [(true, 1), (false, 2)] {
        let c = Case::new();
        c.send(batch(batch_booking, day(30))).await;
        c.pass(20);
        c.fetch(vec![], vec![]);
        let open = c.unclear();
        assert_eq!(open.len(), rows);
        assert!(open.iter().all(|r| r.0 == day(10)), "{open:?}");
        assert_eq!(open.iter().map(|r| r.1).sum::<i64>(), -3_000);
        assert_eq!(c.v.count_planned_payments().unwrap(), 0);
    }
}

#[tokio::test]
async fn an_unclear_transfer_without_a_date_still_goes_after_14_days() {
    let c = Case::new();
    c.send(single(None)).await;
    assert_eq!(c.unclear()[0].0, day(0));
    c.pass(13);
    c.fetch(vec![], vec![]);
    assert_eq!(c.unclear().len(), 1);
    c.pass(1);
    c.fetch(vec![], vec![]);
    assert!(c.unclear().is_empty());
}

/// This month's rent does not settle the one scheduled for next month.
#[tokio::test]
async fn an_equal_payment_before_the_execution_date_leaves_it_unclear() {
    let c = Case::new();
    c.send(single(Some(day(30)))).await;
    c.fetch(vec![booked("t1", day(1), "OTHER")], vec![]);
    assert_eq!(c.unclear().len(), 1);
    c.fetch(vec![booked("t2", day(31), "")], vec![]);
    assert!(c.unclear().is_empty(), "the bank's booking replaces it");
}

#[tokio::test]
async fn a_booking_with_its_reference_settles_it_even_when_early() {
    let c = Case::new();
    c.send(single(Some(day(30)))).await;
    c.fetch(vec![booked("t1", day(28), "GC1")], vec![]);
    assert!(c.unclear().is_empty());
}

/// Once the bank lists the order itself, it is certain: planned, not unclear as well.
#[tokio::test]
async fn the_bank_s_list_of_scheduled_transfers_clears_it_up() {
    let c = Case::new();
    c.send(single(Some(day(30)))).await;
    // an equal order with another reference may be a second one
    c.fetch(vec![], vec![listed("OTHER", day(30))]);
    assert_eq!(c.unclear().len(), 1);
    let c = Case::new();
    c.send(single(Some(day(30)))).await;
    c.fetch(vec![], vec![listed("GC1", day(30))]);
    assert!(c.unclear().is_empty());
    assert_eq!(c.v.count_planned_payments().unwrap(), 1);
}

/// The bank may list the order without its reference first and name it only later.
#[tokio::test]
async fn a_reference_the_bank_lists_later_clears_it_up() {
    let c = Case::new();
    c.send(single(Some(day(30)))).await;
    c.fetch(vec![], vec![listed("", day(30))]);
    assert_eq!(c.unclear().len(), 1, "it may be another order");
    c.fetch(vec![], vec![listed("GC1", day(30))]);
    assert!(c.unclear().is_empty());
    assert_eq!(c.v.count_planned_payments().unwrap(), 1);
}

/// "Geplant" does not show an order whose day is over: the warning is all the user sees.
#[tokio::test]
async fn an_order_listed_after_its_execution_date_leaves_it_unclear() {
    let c = Case::new();
    c.send(single(Some(day(1)))).await;
    c.pass(3);
    c.fetch(vec![], vec![listed("GC1", day(-2))]);
    assert_eq!(c.unclear().len(), 1);
    assert_eq!(c.v.count_planned_payments().unwrap(), 0);
}

/// An order that left the bank's list without a booking is settled, not shown as planned.
#[tokio::test]
async fn an_order_gone_from_the_bank_s_list_does_not_clear_it_up() {
    let c = Case::new();
    c.fetch(vec![], vec![listed("GC1", day(30))]);
    c.send(single(Some(day(30)))).await;
    c.fetch(vec![], vec![]);
    assert_eq!(c.v.count_planned_payments().unwrap(), 0);
    assert_eq!(c.unclear().len(), 1);
}

/// An equal open order does not stand in for a settled one the bank lists again.
#[tokio::test]
async fn an_equal_order_does_not_clear_up_another_one() {
    let other = || RemoteScheduledTransfer {
        order_id: "4712".into(),
        ..listed("OTHER", day(30))
    };
    let c = Case::new();
    c.fetch(vec![], vec![listed("GC1", day(30)), other()]);
    c.fetch(vec![], vec![other()]); // 4711 left the list: settled
    c.send(single(Some(day(30)))).await;
    c.fetch(vec![], vec![listed("GC1", day(30)), other()]);
    assert_eq!(
        c.v.count_planned_payments().unwrap(),
        1,
        "only the other one"
    );
    assert_eq!(c.unclear().len(), 1);
}
