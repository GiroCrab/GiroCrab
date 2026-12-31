//! Which stored row an equal refund gets, seen through `store_fetch` alone (#4051). Invented data only.
use super::super::persist::store_fetch;
use crate::connectors::*;
use crate::models::{AccountKind, ConnectorKind};
use crate::vault::Vault;

fn dates_after(newest_first: bool) -> Vec<String> {
    let dir = crate::test_support::TempDir::new("girocrab-reversal-rows");
    let path = dir.join("v.db").to_string_lossy().to_string();
    let v = Vault::open(path, vec![6u8; 32]).unwrap();
    let kind = ConnectorKind::EnableBanking;
    let conn = v
        .add_bank_connection(kind, String::new(), "login".into())
        .unwrap();
    let refund = |day: &str, purpose: &str| RemoteTransaction {
        account_ref: "giro".into(),
        external_id: "R".into(),
        booking_date: day.into(),
        value_date: day.into(),
        amount_cents: 10_000,
        currency: "EUR".into(),
        counterparty: "Beispielladen".into(),
        purpose: purpose.into(),
        ..Default::default()
    };
    let first = vec![
        refund("2026-03-20", "Erstattung"),
        refund("2026-04-05", "Erstattung"),
    ];
    let mut second = vec![
        refund("2026-03-20", "Erstattung berichtigt"),
        refund("2026-04-05", "Erstattung berichtigt"),
        refund("2026-05-05", "Erstattung"),
    ];
    if newest_first {
        second.reverse();
    }
    for transactions in [first, second] {
        let data = FetchResult {
            accounts: vec![RemoteAccount {
                external_ref: "giro".into(),
                name: "Girokonto".into(),
                owner: String::new(),
                iban: "DE00000000001000000001".into(),
                account_number: String::new(),
                currency: "EUR".into(),
                kind: AccountKind::Checking,
                balance_cents: 0,
                balance_date: "2026-05-20".into(),
            }],
            transactions,
            ..Default::default()
        };
        store_fetch(&v, kind, conn, data).unwrap();
    }
    let db = v.db().unwrap();
    let mut q = db
        .prepare("SELECT booking_date FROM transactions WHERE deleted_ms IS NULL ORDER BY 1")
        .unwrap();
    q.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn a_third_equal_refund_is_not_lost_when_the_bank_changes_the_texts_of_the_others() {
    for newest_first in [false, true] {
        assert_eq!(
            dates_after(newest_first),
            ["2026-03-20", "2026-04-05", "2026-05-05"],
            "{newest_first}"
        );
    }
}
