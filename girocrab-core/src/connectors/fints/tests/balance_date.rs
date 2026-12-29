//! The date of a bank balance, from the fetch to the day balances (#3770): some banks send the
//! current amount dated with the last booking day, others really send an older balance.
use std::sync::Arc;

use super::*;
use crate::models::{BookingFilter, ConnectorKind};
use crate::test_support::{TempDir, day_ago, insert_tx, open};
use crate::vault::Vault;

/// A booking of the statement: days ago, cents, counterparty.
type Row = (i64, i64, &'static str);

const START: Row = (5, 500, "Start");
const A: Row = (0, 2_000, "Eingang A");
const B: Row = (0, 800, "Eingang B");

struct Login {
    _dir: TempDir,
    vault: Arc<Vault>,
    kind_code: u32,
    currency: &'static str,
}

fn login(name: &str) -> Login {
    let (dir, vault) = open(name);
    vault
        .add_bank_connection(ConnectorKind::FinTsGeneric, String::new(), "login".into())
        .unwrap();
    Login {
        _dir: dir,
        vault,
        kind_code: 1,
        currency: "EUR",
    }
}

impl Login {
    /// Fetches HISAL (`cents`, dated `dated` days ago) and the statement, and stores both.
    async fn fetch(&self, cents: i64, dated: i64, rows: &[Row]) {
        let mark = |c: i64| if c < 0 { 'D' } else { 'C' };
        let amount = |c: i64| format!("{},{:02}", c.abs() / 100, c.abs() % 100);
        let day = |n: i64| day_ago(n).replace('-', "");
        let hisal: &'static str = Box::leak(
            format!(
                "{ACCEPT}HISAL:3:7:3+{IBAN_A}+Girokonto+{cur}+{}:{}:{cur}:{}'",
                mark(cents),
                amount(cents),
                day(dated),
                cur = self.currency,
            )
            .into_boxed_str(),
        );
        let mut mt940 = format!(
            ":20:X\r\n:25:20041155/532013000\r\n:28C:0/1\r\n:60F:C250101{}0,00\r\n",
            self.currency
        );
        for (ago, cents, name) in rows {
            let d = day(*ago);
            mt940 += &format!(
                ":61:{}{}{}{}NTRFNONREF\r\n:86:166?00GUTSCHRIFT?20{name}?32{name}\r\n",
                &d[2..],
                &d[4..],
                mark(*cents),
                amount(*cents)
            );
        }
        mt940 += "-\r\n";
        let (url, _) = mock_bank(vec![hisal, reply_with_binary("HIKAZ:3:7:3+", &mt940)]);
        let state = serde_json::json!({"system_id": "123", "sec_func": "946", "tan_method_name": "", "tan_medium": "", "versions": {"HKSAL": [7], "HKKAZ": [7]}, "tan_required": {}});
        let mut c = two_step_connector(&url, state);
        let mut acc = upd_acc("0532013000", "", IBAN_A, "Konto", &["HKSAL", "HKKAZ"]);
        acc.kind_code = self.kind_code;
        acc.currency = self.currency.into();
        c.upd = vec![acc];
        let data = c.fetch(&test_ctx()).await.unwrap();
        assert_eq!(data.accounts[0].balance_date, day_ago(dated));
        assert_eq!(data.transactions.len(), rows.len());
        let connection = self.connection();
        crate::connectors::store_fetch(&self.vault, ConnectorKind::FinTsGeneric, connection, data)
            .unwrap();
    }

    fn connection(&self) -> i64 {
        self.vault.list_bank_connections().unwrap()[0].id
    }

    fn account(&self) -> crate::models::Account {
        self.vault.list_accounts().unwrap().remove(0)
    }

    fn filter(&self) -> BookingFilter {
        BookingFilter {
            account_ids: vec![self.account().id],
            with_balances: true,
            ..Default::default()
        }
    }

    /// Day balances of the list, newest first; the history and the wealth view must agree.
    fn days(&self) -> Vec<(i64, i64)> {
        let id = self.account().id;
        let history = self.vault.balance_history(vec![id], 10).unwrap();
        self.vault
            .list_transactions(self.filter())
            .unwrap()
            .day_balances
            .iter()
            .map(|d| {
                let ago = (0..10).find(|n| day_ago(*n) == d.date).unwrap();
                let point = history.iter().find(|p| p.date == d.date).unwrap();
                assert_eq!(point.balance_cents, d.balance_cents, "history {ago}");
                let wealth = self.vault.wealth_snapshot_on(d.date.clone(), vec![id]);
                let wealth = wealth.unwrap().accounts[0].balance_cents;
                assert_eq!(wealth, d.balance_cents, "wealth {ago}");
                (ago, d.balance_cents)
            })
            .collect()
    }
}

#[tokio::test]
async fn a_current_balance_with_an_old_date_counts_new_bookings_once() {
    // the report in #3770: 5 € on the last booking day, today 20 € and 8 € come in
    let l = login("bd-report");
    l.fetch(500, 5, &[START]).await;
    assert_eq!(l.days(), [(5, 500)]);
    l.fetch(3_300, 5, &[START, A, B]).await;
    assert_eq!(l.account().balance_cents, 3_300);
    assert_eq!(l.days(), [(0, 3_300), (5, 500)]);

    // the exports follow the same date
    let xml = l
        .vault
        .camt053_export(crate::export::Camt053Request {
            account_id: l.account().id,
            date_from: None,
            date_to: None,
            booking_ids: None,
            version: crate::export::CamtVersion::V02,
            created_at: "2026-03-31T12:00:00+02:00".into(),
        })
        .unwrap();
    assert!(xml.contains(">33.00</Amt>"), "{xml}");
    assert!(!xml.contains(">61.00</Amt>"), "{xml}");
    let mut print = crate::export::BookingPrintRequest {
        filter: l.filter(),
        ..Default::default()
    };
    print.options.show_daily_balance = true;
    let html = l.vault.print_booking_report(print).unwrap().html;
    assert!(html.contains("33,00"), "{html}");
    assert!(!html.contains("61,00"), "{html}");
}

#[tokio::test]
async fn a_really_older_balance_still_gets_the_later_bookings() {
    let l = login("bd-old");
    l.fetch(500, 5, &[START]).await;
    // the bank's balance is one booking day behind
    l.fetch(500, 5, &[START, A, B]).await;
    assert_eq!(l.account().balance_date, day_ago(5));
    assert_eq!(l.days(), [(0, 3_300), (5, 500)]);
    // the same answer again, without new bookings
    l.fetch(500, 5, &[START, A, B]).await;
    assert_eq!(l.days(), [(0, 3_300), (5, 500)]);
}

#[tokio::test]
async fn an_older_balance_that_moves_by_the_same_amount_every_day_stays_older() {
    // Yesterday's balance moves by exactly today's booking: only the date tells them apart, and
    // it agrees with what was stored before.
    let l = login("bd-equal");
    let (x, y) = ((1, 1_000, "Rate 1"), (0, 1_000, "Rate 2"));
    l.fetch(500, 5, &[START, x]).await;
    assert_eq!(l.days(), [(1, 1_500), (5, 500)]);
    l.fetch(1_500, 1, &[START, x, y]).await;
    assert_eq!(l.account().balance_date, day_ago(1));
    assert_eq!(l.days(), [(0, 2_500), (1, 1_500), (5, 500)]);
}

#[tokio::test]
async fn several_fetches_a_day_keep_the_day_balances() {
    let l = login("bd-again");
    l.fetch(500, 5, &[START]).await;
    l.fetch(2_500, 5, &[START, A]).await;
    assert_eq!(l.days(), [(0, 2_500), (5, 500)]);
    l.fetch(2_500, 5, &[START, A]).await;
    assert_eq!(l.days(), [(0, 2_500), (5, 500)]);
    l.fetch(3_300, 5, &[START, A, B]).await;
    assert_eq!(l.days(), [(0, 3_300), (5, 500)]);
    // later the bank dates the same balance with the new booking day
    l.fetch(3_300, 0, &[START, A, B]).await;
    assert_eq!(l.days(), [(0, 3_300), (5, 500)]);
}

#[tokio::test]
async fn late_bookings_with_an_old_booking_day_are_part_of_the_proof() {
    let l = login("bd-late");
    let late = (7, 300, "Nachzuegler");
    l.fetch(500, 5, &[START]).await;
    l.fetch(2_800, 5, &[START, late, A]).await;
    assert_eq!(l.days(), [(0, 2_800), (5, 800), (7, 300)]);
}

#[tokio::test]
async fn older_bookings_loaded_later_are_no_proof() {
    let l = login("bd-history");
    l.fetch(500, 5, &[START, A]).await;
    assert_eq!(l.days(), [(0, 2_500), (5, 500)]);
    // the same older balance again, and an old booking that happens to undo today's
    l.fetch(500, 5, &[START, A, (7, -2_000, "Nachgeladen")])
        .await;
    assert_eq!(l.account().balance_date, day_ago(5));
    assert_eq!(l.days(), [(0, 2_500), (5, 500), (7, 0)]);
}

#[tokio::test]
async fn bookings_that_cancel_out_change_nothing() {
    let l = login("bd-zero");
    let back = (0, -2_000, "Ruecklauf");
    l.fetch(500, 5, &[START]).await;
    l.fetch(500, 5, &[START, A, back]).await;
    assert_eq!(l.days(), [(0, 500), (5, 500)]);
    l.fetch(1_300, 5, &[START, A, back, B]).await;
    assert_eq!(l.days(), [(0, 1_300), (5, 500)]);
    // down to a balance of zero
    let out = (0, -1_300, "Ausgang");
    l.fetch(0, 5, &[START, A, back, B, out]).await;
    assert_eq!(l.days(), [(0, 0), (5, 500)]);
}

#[tokio::test]
async fn pending_bookings_are_no_proof_and_do_not_count() {
    let l = login("bd-pending");
    l.fetch(500, 5, &[START]).await;
    insert_tx(&l.vault, l.account().id, &day_ago(0), -700, "EUR", true);
    l.fetch(3_300, 5, &[START, A, B]).await;
    assert_eq!(l.days(), [(0, 3_300), (5, 500)]);
}

#[tokio::test]
async fn an_amount_that_does_not_fit_keeps_the_date_of_the_bank() {
    // 1 € more than the bookings explain, and a first fetch without a balance before it
    let l = login("bd-no-proof");
    l.fetch(500, 5, &[START]).await;
    l.fetch(3_400, 5, &[START, A, B]).await;
    assert_eq!(l.account().balance_date, day_ago(5));
    let first = login("bd-first");
    first.fetch(3_300, 5, &[START, A, B]).await;
    assert_eq!(first.account().balance_date, day_ago(5));
}

#[tokio::test]
async fn a_wrong_date_stored_earlier_heals_with_the_next_booking() {
    let l = login("bd-heal");
    l.fetch(500, 5, &[START]).await;
    l.fetch(2_500, 5, &[START, A]).await;
    // as an earlier version left it
    let sql = format!(
        "UPDATE accounts SET balance_date = '{d}'; UPDATE bank_balance_observations SET balance_date = '{d}'",
        d = day_ago(5)
    );
    l.vault.db().unwrap().execute_batch(&sql).unwrap();
    assert_eq!(l.days(), [(0, 4_500), (5, 2_500)]);
    l.fetch(3_300, 5, &[START, A, B]).await;
    assert_eq!(l.days(), [(0, 3_300), (5, 500)]);
}

#[tokio::test]
async fn an_account_in_another_currency_is_corrected_the_same_way() {
    let mut l = login("bd-usd");
    l.currency = "USD";
    l.fetch(500, 5, &[START]).await;
    // a euro booking never moves a dollar balance
    insert_tx(&l.vault, l.account().id, &day_ago(0), 9_900, "EUR", false);
    l.fetch(3_300, 5, &[START, A, B]).await;
    assert_eq!(l.account().currency, "USD");
    assert_eq!(l.days(), [(0, 3_300), (5, 500)]);
}

#[tokio::test]
async fn a_credit_card_keeps_the_date_of_the_bank() {
    let mut l = login("bd-card");
    l.kind_code = 50;
    l.fetch(-500, 5, &[(5, -500, "Start")]).await;
    l.fetch(-2_500, 5, &[(5, -500, "Start"), (0, -2_000, "Einkauf")])
        .await;
    assert_eq!(l.account().kind, AccountKind::CreditCard);
    assert_eq!(l.account().balance_date, day_ago(5));
}

#[tokio::test]
async fn a_second_device_takes_over_the_corrected_date() {
    let (a, b) = (login("bd-dev-a"), open("bd-dev-b"));
    let merge = |into: &Vault, from: &Vault| {
        into.merge_other_vault(from.file_path(), vec![9u8; 32])
            .unwrap()
    };
    a.fetch(500, 5, &[START]).await;
    merge(&b.1, &a.vault);
    let b = Login {
        _dir: b.0,
        vault: b.1,
        kind_code: 1,
        currency: "EUR",
    };
    a.fetch(2_500, 5, &[START, A]).await;
    merge(&b.vault, &a.vault);
    assert_eq!(b.days(), [(0, 2_500), (5, 500)]);
    // the other device fetches next, then both agree
    b.fetch(3_300, 5, &[START, A, B]).await;
    merge(&a.vault, &b.vault);
    merge(&b.vault, &a.vault);
    for l in [&a, &b] {
        assert_eq!(l.days(), [(0, 3_300), (5, 500)]);
    }
}
