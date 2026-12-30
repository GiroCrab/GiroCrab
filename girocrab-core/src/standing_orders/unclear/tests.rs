use std::sync::Arc;

use async_trait::async_trait;

use super::*;
use crate::connectors::*;
use crate::models::{AccountKind, ConnectorKind, StandingOrderAction};
use crate::test_support::TempDir;

const KEY: [u8; 32] = [7; 32];

fn job() -> StandingOrderJob {
    StandingOrderJob {
        action: StandingOrderAction::Create,
        source_iban: "DE02120300000000202051".into(),
        source_owner: "A".into(),
        order_id: String::new(),
        recipient_name: "Jörg Müller".into(),
        recipient_iban: "DE89370400440532013000".into(),
        recipient_bic: None,
        amount_cents: 85_000,
        purpose: "Miete, „Süd“, \"Haus 5\"".into(),
        first_date: "2099-01-01".into(),
        last_date: None,
        time_unit: "M".into(),
        interval: 1,
        exec_day: 1,
    }
}

/// A device whose bank login has the account DE1, under the id `account_id`.
fn device(dir: &TempDir, name: &str, account_id: i64) -> Arc<Vault> {
    let v = Vault::open(dir.join(name).to_string_lossy().into(), KEY.to_vec()).unwrap();
    v.add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    let sql = format!(
        "INSERT OR IGNORE INTO account_groups(id, name) VALUES (1, 'G');
         INSERT INTO accounts(id, connection_id, group_id, external_ref, name, kind, iban)
         SELECT {account_id}, id, 1, 'DE1', 'Giro', 'checking', '{}' FROM bank_connections;",
        job().source_iban
    );
    v.db().unwrap().execute_batch(&sql).unwrap();
    v
}

fn merge(into: &Vault, from: &Vault) {
    into.merge_other_vault(from.file_path(), KEY.to_vec())
        .unwrap();
}

/// Account and id of the unclear orders.
fn unclear(v: &Vault) -> Vec<(i64, String)> {
    let open = v.list_unclear_standing_orders(vec![]).unwrap();
    open.into_iter().map(|o| (o.account_id, o.id)).collect()
}

#[test]
fn every_device_learns_of_an_unclear_order_and_of_its_end() {
    for (settled_on_a, a_first) in [(true, true), (true, false), (false, true), (false, false)] {
        let dir = TempDir::new("standing-unclear-sync");
        let (a, b) = (device(&dir, "a", 5), device(&dir, "b", 9));
        // while the order is on its way, only its own device knows
        a.note_standing_order(5, "x", &job(), State::Sending)
            .unwrap();
        merge(&b, &a);
        assert_eq!([unclear(&a), unclear(&b)], [vec![], vec![]]);
        a.note_standing_order(5, "x", &job(), State::Open).unwrap();
        merge(&b, &a);
        merge(&a, &b);
        assert_eq!(unclear(&a), [(5, "x".into())]);
        assert_eq!(unclear(&b), [(9, "x".into())], "its own account id");
        let order = |v: &Vault| v.list_unclear_standing_orders(vec![]).unwrap()[0].clone();
        assert_eq!(order(&a).order, order(&b).order);
        assert_eq!(order(&b).order.purpose, job().purpose);
        assert_eq!(b.list_unclear_standing_orders(vec![5]).unwrap(), []);

        let settler = if settled_on_a { &a } else { &b };
        settler.settle_unclear_standing_order("x".into()).unwrap();
        // not even if its session is given up only now
        settler
            .note_standing_order(5, "x", &job(), State::Open)
            .unwrap();
        let (first, second) = if a_first { (&a, &b) } else { (&b, &a) };
        for _ in 0..2 {
            merge(first, second);
            merge(second, first);
            assert_eq!(unclear(settler), [], "it does not come back");
        }
        assert_eq!([unclear(&a), unclear(&b)], [vec![], vec![]]);
        // nor to a device that hears of the end first
        let c = device(&dir, "c", 1);
        merge(&c, &a);
        assert_eq!(unclear(&c), []);
    }
}

#[test]
fn it_stays_with_its_account_when_two_logins_become_one() {
    let dir = TempDir::new("standing-unclear-logins");
    let (a, b) = (device(&dir, "a", 5), device(&dir, "b", 9));
    let duplicate = "INSERT INTO bank_connections(connector, display_name, login_name)
         SELECT connector, display_name, login_name FROM bank_connections;
         INSERT INTO accounts(id, connection_id, group_id, external_ref, name, kind, iban)
         SELECT 6, max(id), 1, 'DE1', 'Giro', 'checking', 'DE02120300000000202051' FROM bank_connections;";
    a.db().unwrap().execute_batch(duplicate).unwrap();
    for (account_id, id) in [(5, "kept"), (6, "moved"), (6, "settled")] {
        a.note_standing_order(account_id, id, &job(), State::Open)
            .unwrap();
    }
    a.settle_unclear_standing_order("settled".into()).unwrap();
    // the order goes on: its session still knows the old account
    a.note_standing_order(6, "running", &job(), State::Sending)
        .unwrap();
    assert_eq!(a.deduplicate_bank_connections().unwrap(), 1);
    // one with its note, the other while the bank waits for the TAN
    for id in ["running", "asked"] {
        a.note_standing_order(6, id, &job(), State::Open).unwrap();
    }
    let all = ["asked", "kept", "moved", "running"];
    let ids = |account: i64| all.map(|id| (account, id.to_string()));
    let sorted = |v: &Vault| {
        let mut all = unclear(v);
        all.sort();
        all
    };
    assert_eq!(sorted(&a), ids(5));
    merge(&b, &a);
    merge(&a, &b);
    assert_eq!(sorted(&b), ids(9));
    assert_eq!(sorted(&a), ids(5));
}

/// The same order existed before: that the bank lists it says nothing about the new one.
#[test]
fn an_identical_older_order_does_not_settle_it() {
    let dir = TempDir::new("standing-unclear-identical");
    let v = device(&dir, "a", 5);
    let older = RemoteStandingOrder {
        account_ref: "DE1".into(),
        order_id: "A1".into(),
        recipient_name: job().recipient_name,
        recipient_iban: job().recipient_iban,
        amount_cents: job().amount_cents,
        purpose: job().purpose,
        first_date: job().first_date,
        time_unit: job().time_unit,
        interval: 1,
        exec_day: 1,
        ..Default::default()
    };
    let fetch = || {
        let data = FetchResult {
            accounts: vec![RemoteAccount {
                external_ref: "DE1".into(),
                name: "Giro".into(),
                owner: String::new(),
                iban: "DE02120300000000202051".into(),
                account_number: String::new(),
                currency: "EUR".into(),
                kind: AccountKind::Checking,
                balance_cents: 0,
                balance_date: String::new(),
            }],
            standing_orders: vec![older.clone()],
            standing_orders_fetched: vec!["DE1".into()],
            ..Default::default()
        };
        let login = v.list_bank_connections().unwrap()[0].id;
        store_fetch(&v, ConnectorKind::Comdirect, login, data).unwrap();
        assert_eq!(v.list_standing_orders(vec![5]).unwrap().len(), 1);
    };
    fetch();
    v.note_standing_order(5, "x", &job(), State::Open).unwrap();
    fetch();
    assert_eq!(unclear(&v), [(5, "x".into())]);
    v.settle_unclear_standing_order("x".into()).unwrap();
    fetch();
    assert_eq!(unclear(&v), []);
}

#[test]
fn what_is_no_note_stops_neither_the_opening_nor_a_merge() {
    let dir = TempDir::new("standing-unclear-broken");
    let (a, b) = (device(&dir, "a", 5), device(&dir, "b", 9));
    for (rest, value) in [
        ("5.broken", "{"),
        ("5.later", "{\"state\":\"new\",\"order\":{}}"),
        ("5", "x"),
        ("x.y", "x"),
    ] {
        a.set_setting(format!("{PREFIX}{rest}"), value.into())
            .unwrap();
    }
    a.note_standing_order(5, "x", &job(), State::Sending)
        .unwrap();
    let path = a.file_path();
    drop(a);
    let a = Vault::open(path, KEY.to_vec()).unwrap();
    merge(&b, &a);
    assert_eq!(unclear(&a), [(5, "x".into())]);
    assert_eq!(unclear(&b), [(9, "x".into())]);
}

/// A bank that shows the name check, may already wait for the approval in its app, and may refuse.
struct AsksName {
    app: bool,
    refuses: bool,
}

#[async_trait]
impl BankConnector for AsksName {
    async fn begin(&mut self, _: &ConnectContext) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }
    async fn respond(&mut self, _: &ConnectContext, _: ChallengeResponse) -> CoreResult<Phase> {
        match self.refuses {
            true => Err(CoreError::invalid("refused")),
            false => Ok(Phase::Ready),
        }
    }
    async fn fetch(&mut self, _: &ConnectContext) -> CoreResult<FetchResult> {
        Ok(FetchResult::default())
    }
    async fn send_standing_order(
        &mut self,
        _: &ConnectContext,
        job: &StandingOrderJob,
    ) -> CoreResult<Phase> {
        Ok(Phase::ConfirmPayee(PayeeCheck {
            result: PayeeMatch::NoMatch,
            entered_name: job.recipient_name.clone(),
            iban: job.recipient_iban.clone(),
            bank_name: None,
            reason: None,
            notice: None,
        }))
    }
    fn order_submitted(&self) -> bool {
        true
    }
    fn approval_open_in_app(&self) -> bool {
        self.app
    }
}

fn session(v: &Arc<Vault>, app: bool, refuses: bool) -> TransferSession {
    let bank = Box::new(AsksName { app, refuses });
    let order = OrderKind::Standing(job());
    TransferSession::new(v.clone(), bank, ConnectContext::default(), order, 5)
}

/// The bank waits for the user's word on the name, unless its app already asks for the approval.
#[tokio::test]
async fn an_order_given_up_at_the_name_check_is_unclear_only_if_the_app_asks_for_it() {
    for app in [false, true] {
        let dir = TempDir::new("standing-unclear-name");
        let v = device(&dir, "a", 5);
        let s = session(&v, app, false);
        s.start().await.unwrap();
        assert_eq!(read(&v.db().unwrap(), "main").unwrap().len(), app as usize);
        assert_eq!(s.cancel().await != CancelOutcome::Cancelled, app);
        assert_eq!(unclear(&v).len(), app as usize);
    }
}

/// A backup restored meanwhile takes the running order for unclear.
#[tokio::test]
async fn a_clear_answer_settles_a_note_that_is_already_open() {
    for refuses in [false, true] {
        let dir = TempDir::new("standing-unclear-restored");
        let v = device(&dir, "a", 5);
        let s = session(&v, true, refuses);
        s.start().await.unwrap();
        recover_sending(&v.db().unwrap()).unwrap();
        assert_eq!(unclear(&v).len(), 1);
        assert_eq!(s.confirm_payee().await.is_err(), refuses);
        assert_eq!(unclear(&v), []);
        // kept as settled: it may be on another device already
        assert_eq!(read(&v.db().unwrap(), "main").unwrap().len(), 1);
    }
}
