//! "Depot abrufen" at Trade Republic: the depot's trades and the cash account's bookings are the
//! same timeline entries, so a sync of the depot alone stores both. Names and amounts are made up.

use std::sync::Arc;

use crate::connectors::{
    FetchResult, RemoteAccount, RemoteSecurityTransaction, RemoteTransaction, store_fetch,
};
use crate::dates::{days, iso, today};
use crate::models::{
    AccountKind, BookingFilter, ConnectorKind, SecurityDirection, SecurityTransaction,
};
use crate::vault::Vault;

const KIND: ConnectorKind = ConnectorKind::TradeRepublic;

fn balance(day: &str) -> i64 {
    day.replace('-', "").parse().unwrap()
}

struct Login {
    _dir: crate::test_support::TempDir,
    v: Arc<Vault>,
    conn: i64,
}

/// One trade as the connector delivers it: booking and activity under the same id. The balances
/// of both accounts follow the day, so a later fetch brings others.
fn fetched(id: &str, day: &str) -> FetchResult {
    let account = |r: &str, kind| RemoteAccount {
        external_ref: r.into(),
        name: r.into(),
        owner: String::new(),
        iban: String::new(),
        account_number: String::new(),
        currency: "EUR".into(),
        kind,
        balance_cents: balance(day),
        balance_date: day.into(),
    };
    FetchResult {
        accounts: vec![
            account("tr:cash", AccountKind::Checking),
            account("tr:depot", AccountKind::Brokerage),
        ],
        transactions: vec![RemoteTransaction {
            account_ref: "tr:cash".into(),
            external_id: id.into(),
            booking_date: day.into(),
            value_date: day.into(),
            amount_cents: -50_00,
            currency: "EUR".into(),
            counterparty: "Musterfonds Welt".into(),
            ..Default::default()
        }],
        security_transactions: vec![RemoteSecurityTransaction {
            account_ref: "tr:depot".into(),
            external_id: id.into(),
            cash_external_id: id.into(),
            transaction: SecurityTransaction {
                booking_date: day.into(),
                isin: "IE00B0000000".into(),
                name: "Musterfonds Welt".into(),
                direction: SecurityDirection::Buy,
                quantity: 2.0,
                price_cents: 25_00,
                currency: "EUR".into(),
                value_cents: 50_00,
                ..Default::default()
            },
        }],
        accounts_complete: true,
        ..Default::default()
    }
}

/// A login whose last full sync was `age` days ago.
fn login(age: i64) -> Login {
    let dir = crate::test_support::TempDir::new("girocrab-tr-single");
    let v = Vault::open(
        dir.join("v.db").to_string_lossy().into_owned(),
        vec![6u8; 32],
    )
    .unwrap();
    let conn = v
        .add_bank_connection(KIND, String::new(), "login".into())
        .unwrap();
    store_fetch(&v, KIND, conn, fetched("old", &iso(today() - days(age)))).unwrap();
    Login { _dir: dir, v, conn }
}

impl Login {
    fn account(&self, kind: AccountKind) -> crate::models::Account {
        let all = self.v.list_accounts().unwrap();
        all.into_iter().find(|a| a.kind == kind).unwrap()
    }

    fn fetch_only(&self, account_ref: &str) {
        let mut data = fetched("new", &iso(today()));
        data.keep_only(account_ref);
        store_fetch(&self.v, KIND, self.conn, data).unwrap();
    }

    /// Whether the cash account carries the balance of today's fetch.
    fn cash_is_current(&self) -> bool {
        self.account(AccountKind::Checking).balance_cents == balance(&iso(today()))
    }

    fn since(&self) -> String {
        let depot = self.account(AccountKind::Brokerage).id;
        let v = self.v.clone();
        let s = v.begin_account_sync(depot, "1234".into(), true).unwrap();
        s.clone_context().unwrap().since
    }

    fn bookings(&self) -> usize {
        let filter = BookingFilter {
            account_ids: vec![self.account(AccountKind::Checking).id],
            limit: 10,
            ..Default::default()
        };
        self.v.list_transactions(filter).unwrap().transactions.len()
    }

    fn activities(&self) -> Vec<SecurityTransaction> {
        let depot = self.account(AccountKind::Brokerage).id;
        self.v.list_security_transactions(depot).unwrap()
    }
}

#[test]
fn a_depot_fetched_alone_brings_its_bookings_and_links_them() {
    let l = login(30);
    l.fetch_only("tr:depot");
    assert_eq!(l.bookings(), 2);
    assert!(l.cash_is_current());
    let activities = l.activities();
    assert_eq!(activities.len(), 2);
    assert!(
        activities.iter().all(|t| t.cash_transaction_id.is_some()),
        "{activities:?}"
    );
    // both are as new as each other
    let time = |kind| l.account(kind).last_fetch_unix;
    assert!(time(AccountKind::Brokerage).is_some());
    assert_eq!(time(AccountKind::Checking), time(AccountKind::Brokerage));
    // the same entries again add nothing
    l.fetch_only("tr:depot");
    assert_eq!((l.bookings(), l.activities().len()), (2, 2));
}

/// #1124: the cash account alone stays alone.
#[test]
fn the_cash_account_fetched_alone_leaves_the_depot() {
    let l = login(30);
    l.fetch_only("tr:cash");
    assert_eq!((l.bookings(), l.activities().len()), (2, 1));
    assert_eq!(l.account(AccountKind::Brokerage).last_fetch_unix, None);
}

#[test]
fn a_cash_account_archived_or_switched_off_stays_as_it_was() {
    let back = |n: i64| iso(today() - days(n));
    for archived in [true, false] {
        let l = login(200);
        if archived {
            let cash = l.account(AccountKind::Checking).id;
            l.v.set_account_archived(cash, true).unwrap();
        } else {
            let v = l.v.clone();
            v.set_connection_account_choices(l.conn, vec!["tr:depot".into()])
                .unwrap();
        }
        assert_eq!(l.since(), back(90), "no longer way back for it");
        l.fetch_only("tr:depot");
        assert_eq!((l.bookings(), l.activities().len()), (1, 2));
        assert!(!l.cash_is_current());
        assert_eq!(l.account(AccountKind::Checking).last_fetch_unix, None);
    }
}

#[test]
fn a_depot_fetched_alone_reaches_back_to_the_last_booking() {
    let back = |n: i64| iso(today() - days(n));
    assert_eq!(login(200).since(), back(210), "no gap in the bookings");
    assert_eq!(login(5).since(), back(90), "the depot's own window stays");
}

#[test]
fn a_balance_the_bank_did_not_give_stays_as_it_was() {
    let l = login(30);
    let before = l.account(AccountKind::Checking).balance_cents;
    let mut data = fetched("new", &iso(today()));
    data.accounts[0].balance_cents = 0;
    data.balances_unknown.push("tr:cash".into());
    data.keep_only("tr:depot");
    store_fetch(&l.v, KIND, l.conn, data).unwrap();
    assert_eq!(l.account(AccountKind::Checking).balance_cents, before);
    assert_eq!(l.bookings(), 2);
}

/// The next full sync still reads the documents since the last full one.
#[test]
fn a_depot_fetched_alone_leaves_no_gap_in_the_documents() {
    let l = login(200);
    let last = today() - days(200);
    let unix = crate::dates::days_between(jiff::civil::date(1970, 1, 1), last) * 86_400;
    l.v.db()
        .unwrap()
        .execute("UPDATE bank_connections SET last_sync_unix = ?1", [unix])
        .unwrap();
    l.fetch_only("tr:depot");
    l.fetch_only("tr:depot");
    let request = l.v.documents_request(l.conn, None).unwrap();
    assert_eq!(request.catchup_since(), Some(iso(last - days(10)).as_str()));
}
