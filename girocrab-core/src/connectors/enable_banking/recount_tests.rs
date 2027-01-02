//! The bank counts equal bookings (#4051): whole syncs of simulated days against a bank on this
//! machine, from the prepared context to the stored rows. Invented data only.
use std::sync::Mutex;

use super::tests::local_connector;
use super::*;
use crate::connectors::store_fetch;
use crate::models::ConnectorKind;
use crate::test_support::{TempDir, day_ago};

const PURCHASE: i64 = -60_000;
const REFUND: i64 = 10_000;

/// Day `n` of the simulation, which ends today: all of it lies within the 90 days.
fn day(n: i64) -> String {
    day_ago(88 - n)
}

/// What the bank answers when it is asked a second time in one sync.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Second {
    Complete,
    Fails(&'static str, &'static str),
    CutOff,
    /// Nothing from before the first listing, without saying so.
    Shorter,
    /// Only from this day on, which lies between the stored booking and the first listing.
    From(i64),
    /// Only the newest bookings, without saying so.
    Newest(usize),
    /// Without the newest booking.
    Lacking,
    /// The first page has no list; the oldest refund would have been on it.
    NoList,
    /// Complete, and the pending bookings were posted since the first listing.
    Posted,
}

struct Bank {
    /// (account, day, reference, cents); `#text`: no reference but this text, `~…`: pending,
    /// `?…`: listed without a day, `!…`: with a date that is none
    bookings: Vec<(&'static str, i64, String, i64)>,
    second: Second,
    /// The limit of the day is reached at the second account.
    refuses_second_account: bool,
    /// (account, `date_from`) of this sync's listings of booked entries
    asked: Vec<(String, String)>,
}

impl Bank {
    fn answer(&mut self, request: &str) -> (&'static str, String) {
        let path = request.split(' ').nth(1).unwrap_or_default();
        let uid = path.split('/').nth(2).unwrap_or_default().to_string();
        let Some((_, from)) = path.split_once("date_from=") else {
            return ("200 OK", "{}".into());
        };
        if from.contains("transaction_status=PDNG") {
            return ("200 OK", "{}".into());
        }
        let (from, later) = match from.split_once("&continuation_key=") {
            Some((from, _)) => (from, true),
            None => (from, false),
        };
        if later && self.second != Second::NoList {
            return ("500 Internal Server Error", "{}".into());
        }
        let first = self.asked.iter().find(|a| a.0 == uid).map(|a| a.1.clone());
        if !later {
            self.asked.push((uid.clone(), from.to_string()));
        }
        if first.is_some() && from < day(-2).as_str() {
            return ("422 Unprocessable Entity", "{}".into());
        }
        if uid == "zweit" && self.refuses_second_account {
            return (
                "429 Too Many Requests",
                json!({ "error": RATE_LIMIT }).to_string(),
            );
        }
        let second = if first.is_some() {
            self.second
        } else {
            Second::Complete
        };
        let from = match (second, first) {
            (Second::Fails(status, code), _) => {
                return (status, json!({ "error": code }).to_string());
            }
            (Second::Shorter, Some(first)) => first,
            (Second::From(start), Some(_)) => day(start),
            _ => from.to_string(),
        };
        if second == Second::Posted {
            for b in &mut self.bookings {
                b.2 = b.2.replace('~', "");
            }
        }
        let mut listed: Vec<_> = self
            .bookings
            .iter()
            .filter(|b| b.0 == uid && day(b.1) >= from)
            .collect();
        listed.sort_by_key(|b| -b.1);
        match second {
            Second::Newest(n) => listed.truncate(n),
            Second::Lacking => drop(listed.remove(0)),
            Second::NoList if !later => {
                return ("200 OK", json!({ "continuation_key": "more" }).to_string());
            }
            Second::NoList => {
                let oldest = listed.iter().rposition(|b| b.3 == REFUND).unwrap();
                listed.remove(oldest);
            }
            _ => {}
        }
        let entry = |b: &&(&str, i64, String, i64)| {
            json!({
                "entry_reference": if b.2.starts_with('#') { "" } else { b.2.trim_start_matches(['?', '!']) },
                "remittance_information": [if b.2.starts_with('#') { &b.2 } else { "" }],
                "booking_date": match b.2.chars().next() {
                    Some('?') => None,
                    Some('!') => Some("0000-00-00".to_string()),
                    _ => Some(day(b.1)),
                },
                "status": if b.2.starts_with('~') { "PDNG" } else { "BOOK" },
                "credit_debit_indicator": if b.3 < 0 { "DBIT" } else { "CRDT" },
                "transaction_amount": { "amount": (b.3.abs() / 100).to_string(), "currency": "EUR" },
            })
        };
        let mut page = json!({ "transactions": listed.iter().map(entry).collect::<Vec<_>>() });
        if second == Second::CutOff {
            page["continuation_key"] = "more".into();
        }
        ("200 OK", page.to_string())
    }
}

struct Device {
    bank: Arc<Mutex<Bank>>,
    vault: Arc<Vault>,
    conn: i64,
    connector: EnableBankingConnector,
    _dir: TempDir,
}

impl Device {
    fn new() -> Self {
        Self::of(Arc::new(Mutex::new(Bank {
            bookings: Vec::new(),
            second: Second::Complete,
            refuses_second_account: false,
            asked: Vec::new(),
        })))
    }

    fn of(bank: Arc<Mutex<Bank>>) -> Self {
        let (dir, vault) = crate::test_support::open("girocrab-recount");
        for (key, value) in [
            ("enablebanking.application_id", "app"),
            ("enablebanking.private_key_pem", "key"),
            ("enablebanking.redirect_url", "https://localhost/"),
        ] {
            vault.set_setting(key.into(), value.into()).unwrap();
        }
        let conn = vault
            .add_bank_connection(ConnectorKind::EnableBanking, String::new(), "login".into())
            .unwrap();
        // not the first fetch of the login, which reaches further back
        vault.cancel_full_history(conn).unwrap();
        let api = bank.clone();
        let mut connector = local_connector(move |r| api.lock().unwrap().answer(r));
        connector.st.accounts = ["giro", "zweit"]
            .map(|uid| EbAccount {
                uid: uid.into(),
                ext_ref: uid.into(),
                history_done: true,
                details_done: true,
                cash_account_type: "CACC".into(),
                ..Default::default()
            })
            .to_vec();
        Self {
            bank,
            vault,
            conn,
            connector,
            _dir: dir,
        }
    }

    fn book(&self, day: i64, reference: &str, cents: i64) {
        let booking = ("giro", day, reference.to_string(), cents);
        self.bank.lock().unwrap().bookings.push(booking);
    }

    /// The bank corrects the date of the booking of reference `R` on day `from`.
    fn redate(&self, from: i64, to: i64) {
        let mut bank = self.bank.lock().unwrap();
        let of_r = |b: &&mut (_, i64, String, _)| b.1 == from && b.2 == "R";
        bank.bookings.iter_mut().find(of_r).unwrap().1 = to;
    }

    /// One sync; how often the bank was asked for the bookings of `giro`.
    async fn sync(&mut self) -> usize {
        self.bank.lock().unwrap().asked.clear();
        let session = self
            .vault
            .clone()
            .begin_sync(self.conn, String::new(), true);
        let ctx = session.unwrap().clone_context().unwrap();
        let data = self.connector.fetch(&ctx).await.unwrap();
        assert!(self.connector.st.accounts.iter().all(|a| a.history_done));
        store_fetch(&self.vault, ConnectorKind::EnableBanking, self.conn, data).unwrap();
        let bank = self.bank.lock().unwrap();
        bank.asked.iter().filter(|a| a.0 == "giro").count()
    }

    /// An ordinary booking on `start` + 10, fetched: the next listing begins on `start`.
    async fn next_start(&mut self, start: i64) {
        self.book(start + 10, &format!("S{start}"), -500);
        assert_eq!(self.sync().await, 1);
    }

    /// (bank day, amount) of the bookings of reference `R` that are not deleted.
    fn stored(&self) -> Vec<(String, i64)> {
        let sql = "SELECT date(date_ms / 1000, 'unixepoch'), amount_cents FROM transactions
                    WHERE deleted_ms IS NULL AND external_id LIKE 'R%' ORDER BY 1, 2";
        let db = self.vault.db().unwrap();
        let mut q = db.prepare(sql).unwrap();
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        rows.map(Result::unwrap).collect()
    }

    /// How many bookings of any reference are stored and not deleted.
    fn rows(&self) -> i64 {
        let sql = "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL";
        let db = self.vault.db().unwrap();
        db.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    /// The same as the bank has them.
    fn at_the_bank(&self) -> Vec<(String, i64)> {
        let bank = self.bank.lock().unwrap();
        let of_r = bank.bookings.iter().filter(|b| b.2 == "R");
        let mut all: Vec<_> = of_r.map(|b| (day(b.1), b.3)).collect();
        all.sort();
        all
    }

    /// Syncs with one extra request, stores what the bank has, and does not ask again.
    async fn settles(&mut self, case: &str) {
        for requests in [2, 1, 1] {
            assert_eq!(self.sync().await, requests, "{case}");
            assert_eq!(self.stored(), self.at_the_bank(), "{case}");
        }
    }
}

fn amounts(rows: &[(String, i64)]) -> Vec<i64> {
    let mut all: Vec<i64> = rows.iter().map(|r| r.1).collect();
    all.sort();
    all
}

/// The first refund, on day 5, is no longer listed when the other one or its new date arrives.
#[tokio::test]
async fn an_equal_refund_and_a_corrected_date_are_told_apart() {
    for purchase in [true, false] {
        for (days, corrected) in [(3, false), (10, false), (40, false)]
            .into_iter()
            .chain([1, 3, 7, 20].map(|days| (days, true)))
        {
            let mut d = Device::new();
            // the oldest day the bank shows is asked for, not one before it
            d.book(0, "S", -500);
            if purchase {
                d.book(1, "R", PURCHASE);
            }
            d.book(5, "R", REFUND);
            d.next_start(5 + days).await;
            if corrected {
                d.redate(5, 5 + days);
            } else {
                d.book(5 + days, "R", REFUND);
            }
            d.settles(&format!("{purchase}, {days}, {corrected}")).await;
        }
    }
}

/// A refund on the day of a stored equal one, which is still listed: two on that day, one stored.
#[tokio::test]
async fn an_equal_refund_on_the_day_of_a_stored_one_is_counted() {
    let mut d = Device::new();
    d.book(3, "R", PURCHASE);
    d.book(5, "R", REFUND);
    d.book(8, "R", REFUND);
    d.next_start(8).await;
    d.book(8, "R", REFUND);
    d.settles("same day").await;
}

/// The second listing also shows a purchase whose date the bank corrected long ago, unseen because
/// no listing reached back to it: still one purchase. It was not asked about, so it keeps the day
/// it was last fetched with.
#[tokio::test]
async fn an_old_correction_seen_only_in_the_second_listing_adds_no_booking() {
    let mut d = Device::new();
    d.book(3, "R", PURCHASE);
    d.book(29, "S", -500);
    d.book(30, "R", REFUND);
    d.next_start(42).await;
    d.redate(3, 28);
    d.book(45, "R", REFUND);
    for requests in [2, 1, 1] {
        assert_eq!(d.sync().await, requests);
        assert_eq!(amounts(&d.stored()), amounts(&d.at_the_bank()));
    }
}

/// The bank moved the first refund to an earlier day, unseen, before the second arrives.
#[tokio::test]
async fn a_refund_moved_back_is_not_taken_for_the_new_one() {
    let mut d = Device::new();
    d.book(3, "R", PURCHASE);
    d.book(29, "S", -500);
    d.book(30, "R", REFUND);
    d.next_start(42).await;
    d.redate(30, 4);
    d.book(45, "R", REFUND);
    d.settles("moved back").await;
}

/// A refund listed without a day, at first or later: one refund, and no second listing for it.
#[tokio::test]
async fn an_undated_refund_opens_no_question() {
    for (first, later) in [("R", "?R"), ("?R", "?R"), ("R", "!R"), ("!R", "!R")] {
        let mut d = Device::new();
        d.book(3, "R", PURCHASE);
        d.book(5, first, REFUND);
        d.next_start(20).await;
        // the first fetch was a while ago, and the bank still lists it
        let sql = "UPDATE transactions SET booking_date = ?1 WHERE amount_cents = 10000";
        d.vault.db().unwrap().execute(sql, [day(5)]).unwrap();
        d.bank.lock().unwrap().bookings[1] = ("giro", 40, later.into(), REFUND);
        for _ in 0..3 {
            assert_eq!(d.sync().await, 1, "{first}, {later}");
            assert_eq!(amounts(&d.stored()), [PURCHASE, REFUND], "{first}, {later}");
        }
    }
}

/// The bank also has a weekly payment from before the first one ever fetched, which an import holds
/// under another name: only the new payment is stored, or none if the bank corrected a date.
#[tokio::test]
async fn nothing_is_added_from_before_the_first_booking_fetched() {
    for moved in [false, true] {
        let mut d = Device::new();
        d.book(60, "R", REFUND);
        d.next_start(65).await;
        let sql = "INSERT INTO transactions(account_id, external_id, booking_date, value_date,
                                            amount_cents, currency, counterparty, purpose)
                   SELECT id, 'mm-' || ?1, ?1, ?1, 10000, 'EUR', 'Anderer Name', ''
                     FROM accounts WHERE external_ref = 'giro'";
        for n in [32, 39, 46, 53] {
            d.vault.db().unwrap().execute(sql, [day(n)]).unwrap();
            d.book(n, "R", REFUND);
        }
        if moved {
            d.redate(60, 76);
        } else {
            d.book(76, "R", REFUND);
        }
        // the four imported ones and `S65`
        let rows = if moved { 6 } else { 7 };
        for requests in [2, 1, 1] {
            assert_eq!((d.sync().await, d.rows()), (requests, rows), "{moved}");
        }
    }
}

#[test]
fn the_same_amount_in_another_currency_is_another_booking() {
    let euro = RemoteTransaction {
        external_id: "R".into(),
        amount_cents: 5_000,
        currency: "EUR".into(),
        ..Default::default()
    };
    let mut other = euro.clone();
    assert!(equal_bookings(&euro, &other));
    other.currency = "CHF".into();
    assert!(!equal_bookings(&euro, &other));
}

/// A refund of more than 90 days ago is not asked about: the bank would not show it.
#[tokio::test]
async fn a_refund_older_than_the_bank_shows_is_not_asked_about() {
    let mut d = Device::new();
    d.book(3, "R", PURCHASE);
    d.book(5, "R", REFUND);
    d.next_start(20).await;
    let sql = "UPDATE transactions SET booking_date = ?1, date_ms = strftime('%s', ?1) * 1000
                WHERE external_id LIKE 'R%'";
    d.vault.db().unwrap().execute(sql, [day(-5)]).unwrap();
    d.book(25, "R", REFUND);
    assert_eq!((d.sync().await, d.stored().len()), (1, 3));
}

/// The second listing also shows what nobody asked about: bookings without a reference whose text
/// or date the bank changed after they were fetched, and one that was never fetched.
#[tokio::test]
async fn the_second_listing_adds_only_the_equal_bookings() {
    let mut d = Device::new();
    d.book(2, "R", PURCHASE);
    d.book(5, "R", REFUND);
    for n in 6..16 {
        d.book(n, &format!("#Laden {n}"), -100 * n);
    }
    d.next_start(30).await;
    let before = d.rows();
    for b in &mut d.bank.lock().unwrap().bookings {
        match b.2.as_str() {
            "#Laden 6" | "#Laden 7" | "#Laden 8" => b.2.push_str(" berichtigt"),
            text if text.starts_with('#') => b.1 += 1,
            _ => {}
        }
    }
    d.book(4, "nie abgerufen", -1_000);
    d.book(41, "R", REFUND);
    d.settles("one refund").await;
    assert_eq!(d.rows(), before + 1);
}

/// A pending booking is posted between the two listings: stored as in the first, then posted.
#[tokio::test]
async fn the_first_listing_stays_as_it_is() {
    let mut d = Device::new();
    d.book(3, "R", PURCHASE);
    d.book(5, "R", REFUND);
    d.next_start(8).await;
    d.book(8, "R", REFUND);
    d.book(18, "~N", -700);
    d.bank.lock().unwrap().second = Second::Posted;
    for (requests, pending) in [(2, 1), (1, 0)] {
        assert_eq!(d.sync().await, requests);
        let sql = "SELECT count(*) FROM transactions
                    WHERE deleted_ms IS NULL AND external_id LIKE 'pending-%'";
        let held: i64 = d
            .vault
            .db()
            .unwrap()
            .query_row(sql, [], |r| r.get(0))
            .unwrap();
        assert_eq!((held, d.rows()), (pending, 5));
    }
}

/// Two purchases, the later one with a corrected date, while a refund is asked about: each keeps
/// its row, although only the later one is listed.
#[tokio::test]
async fn a_booking_not_asked_about_keeps_its_row() {
    let mut d = Device::new();
    d.book(5, "R", PURCHASE);
    d.book(6, "R", REFUND);
    d.book(11, "R", PURCHASE);
    d.next_start(4).await;
    d.redate(11, 12);
    d.next_start(8).await;
    d.book(12, "R", REFUND);
    d.settles("refund").await;
}

/// A refund stored long ago whose date the bank moved into the period: its new day counts.
#[tokio::test]
async fn a_booking_stored_long_ago_is_not_asked_about_again() {
    let mut d = Device::new();
    d.book(0, "S", -500);
    d.book(1, "R", REFUND);
    d.book(40, "R", REFUND);
    d.next_start(70).await;
    d.redate(1, 78);
    d.settles("moved").await;
    let sql = "UPDATE transactions SET booking_date = ?1 WHERE booking_date = ?2";
    let aged = d.vault.db().unwrap().execute(sql, [day(-5), day(1)]);
    assert_eq!(aged.unwrap(), 1);
    assert_eq!(d.sync().await, 1);
}

/// Several things of one price under one reference, given back one by one.
#[tokio::test]
async fn many_equal_purchases_and_refunds_are_all_kept() {
    let mut d = Device::new();
    for day in [2, 2, 3, 4, 6] {
        d.book(day, "R", -REFUND);
    }
    d.book(8, "R", REFUND);
    d.book(8, "R", REFUND);
    d.next_start(10).await;
    d.book(11, "R", REFUND);
    d.settles("third refund").await;
    // the third gets another date as the fourth and the fifth arrive on one day
    d.next_start(15).await;
    d.redate(11, 16);
    d.book(18, "R", REFUND);
    d.book(18, "R", REFUND);
    d.settles("one corrected, two new").await;
    // one more purchase, on the day a refund moves to
    d.next_start(30).await;
    d.book(31, "R", -REFUND);
    d.redate(18, 31);
    d.settles("purchase and corrected refund").await;
    assert_eq!(d.stored().len(), 11);
}

/// Without a usable second answer the first listing is stored and the days decide: a refund less
/// than a week after the other counts as the corrected one, a later one is another.
#[tokio::test]
async fn a_failed_second_listing_changes_nothing() {
    for second in [
        Second::Fails("429 Too Many Requests", RATE_LIMIT),
        Second::Fails("401 Unauthorized", "EXPIRED_SESSION"),
        Second::Fails("500 Internal Server Error", ""),
        Second::Fails("422 Unprocessable Entity", "WRONG_TRANSACTIONS_PERIOD"),
        Second::CutOff,
        Second::Shorter,
        Second::From(6),
        Second::Lacking,
        Second::NoList,
    ] {
        for (days, stored) in [(3, 2), (10, 3)] {
            let mut d = Device::new();
            d.book(3, "R", PURCHASE);
            d.book(5, "R", REFUND);
            d.book(6, "S6", -500);
            d.next_start(5 + days).await;
            d.book(5 + days, "R", REFUND);
            d.book(5 + days + 11, "S", -700);
            d.bank.lock().unwrap().second = second;
            for requests in [2, 1] {
                assert_eq!(d.sync().await, requests, "{second:?}, {days}");
                assert_eq!(d.stored().len(), stored, "{second:?}, {days}");
            }
            let new = "SELECT count(*) FROM transactions WHERE external_id = 'S'";
            let new: i64 = d
                .vault
                .db()
                .unwrap()
                .query_row(new, [], |r| r.get(0))
                .unwrap();
            assert_eq!(new, 1, "{second:?}, {days}");
        }
    }
}

/// The bank shows only its newest bookings and does not say so. If the stored refund may have been
/// cut off, the listing does not count; a complete one does, also when it is what shows that the
/// refund only got another date.
#[tokio::test]
async fn a_listing_cut_off_unsaid_loses_no_refund() {
    for (second, corrected) in [
        (Second::Newest(3), false),
        (Second::Newest(4), false),
        (Second::From(5), false),
        (Second::Newest(5), false),
        (Second::Newest(4), true),
    ] {
        let mut d = Device::new();
        d.book(3, "R", PURCHASE);
        d.book(5, "S5", -300);
        d.book(5, "R", REFUND);
        d.next_start(15).await;
        if corrected {
            d.redate(5, 15);
        } else {
            d.book(15, "R", REFUND);
        }
        d.bank.lock().unwrap().second = second;
        d.settles(&format!("{second:?}, {corrected}")).await;
    }
}

/// A date that is none says nothing about how far back the second listing reaches.
#[tokio::test]
async fn an_unreadable_date_does_not_make_a_cut_off_listing_count() {
    let mut d = Device::new();
    d.book(3, "R", PURCHASE);
    d.book(5, "R", REFUND);
    d.next_start(15).await;
    d.book(14, "!S14", -300);
    d.book(15, "R", REFUND);
    // `S15`, the new refund and `S14`
    d.bank.lock().unwrap().second = Second::Newest(3);
    d.settles("unreadable").await;
}

/// Two refunds are stored and the second listing is cut off after one of them: the one it shows
/// does not vouch for the other, whether that is of the same day or an earlier one.
#[tokio::test]
async fn a_listing_that_shows_one_of_two_stored_refunds_does_not_count() {
    for first in [5, 3] {
        let mut d = Device::new();
        d.book(3, "R", PURCHASE);
        d.book(first, "R", REFUND);
        d.book(5, "R", REFUND);
        d.next_start(15).await;
        d.book(15, "R", REFUND);
        // `S15`, the new refund and one of day 5
        d.bank.lock().unwrap().second = Second::Newest(3);
        d.settles(&format!("{first} and 5")).await;
    }
}

/// The account begins on the day of the stored refund, so no listing reaches further back. That
/// refund is still listed, so an equal one is another. If it is gone, the days decide.
#[tokio::test]
async fn at_the_first_day_of_an_account_a_listed_refund_counts() {
    for (purchase, days, corrected) in [
        (true, 10, false),
        (true, 3, false),
        (false, 10, false),
        (false, 3, false),
        (true, 3, true),
        (false, 10, true),
        (false, 3, true),
    ] {
        let mut d = Device::new();
        d.book(5, "R", REFUND);
        if purchase {
            d.book(5, "R", PURCHASE);
        }
        d.next_start(5 + days).await;
        if corrected {
            d.redate(5, 5 + days);
        } else {
            d.book(5 + days, "R", REFUND);
        }
        d.settles(&format!("{purchase}, {days}, {corrected}")).await;
    }
}

/// Known limit: the second listing lacks the stored refund and has nothing earlier. It looks the
/// same whether the refund got another date or was cut off beside a new one, so the days decide:
/// a date corrected by a week or more adds a row, a new refund within a week is lost.
#[tokio::test]
async fn known_limit_a_refund_gone_from_a_listing_with_nothing_earlier_is_judged_by_the_days() {
    for (corrected, days, stored, at_the_bank) in [
        (true, 3, 1, 1),
        (true, 10, 2, 1),
        (false, 3, 1, 2),
        (false, 10, 2, 2),
    ] {
        let mut d = Device::new();
        d.book(5, "R", PURCHASE);
        d.book(5, "R", REFUND);
        d.next_start(5 + days).await;
        if corrected {
            d.bank.lock().unwrap().bookings[1].1 = 5 + days;
        } else {
            d.book(5 + days, "R", REFUND);
            // without the last one, the stored refund
            d.bank.lock().unwrap().second = Second::Newest(3);
        }
        let refunds = |rows: Vec<(String, i64)>| rows.iter().filter(|r| r.1 == REFUND).count();
        for requests in [2, 1, 1] {
            let case = format!("{corrected}, {days}");
            assert_eq!(d.sync().await, requests, "{case}");
            assert_eq!(refunds(d.stored()), stored, "{case}");
            assert_eq!(refunds(d.at_the_bank()), at_the_bank, "{case}");
        }
    }
}

/// Without a usable second answer a corrected date goes to the refund of the period, not to the
/// older one that is no longer listed.
#[tokio::test]
async fn a_corrected_date_goes_to_the_refund_still_listed() {
    let mut d = Device::new();
    d.book(6, "R", REFUND);
    d.book(11, "R", REFUND);
    d.next_start(8).await;
    d.redate(11, 12);
    d.bank.lock().unwrap().second = Second::Shorter;
    assert_eq!(d.sync().await, 2);
    assert_eq!(d.stored(), d.at_the_bank());
}

/// The second question comes after the listings of all accounts, and not at all once the bank
/// refused one of them.
#[tokio::test]
async fn the_second_listing_takes_no_request_from_another_account() {
    let mut d = Device::new();
    d.book(3, "R", PURCHASE);
    d.book(5, "R", REFUND);
    d.next_start(8).await;
    d.book(8, "R", REFUND);
    d.sync().await;
    let asked = |d: &Device| -> Vec<String> {
        let bank = d.bank.lock().unwrap();
        bank.asked.iter().map(|a| a.0.clone()).collect()
    };
    assert_eq!(asked(&d), ["giro", "zweit", "giro"]);

    d.next_start(20).await;
    d.book(20, "R", REFUND);
    d.bank.lock().unwrap().refuses_second_account = true;
    d.sync().await;
    assert_eq!(asked(&d), ["giro", "zweit"]);
}

/// Once the bank refuses a second listing with its limit, no other account is asked about.
#[tokio::test]
async fn a_refused_second_listing_is_the_last_request() {
    for (status, code, requests) in [
        ("429 Too Many Requests", RATE_LIMIT, 3),
        ("500 Internal Server Error", "", 4),
    ] {
        let mut d = Device::new();
        let both = |d: &Device, day, reference: &str, cents| {
            for account in ["giro", "zweit"] {
                let booking = (account, day, reference.to_string(), cents);
                d.bank.lock().unwrap().bookings.push(booking);
            }
        };
        both(&d, 5, "R", REFUND);
        both(&d, 18, "S", -500);
        d.sync().await;
        both(&d, 8, "R", REFUND);
        d.bank.lock().unwrap().second = Second::Fails(status, code);
        d.sync().await;
        assert_eq!(d.bank.lock().unwrap().asked.len(), requests, "{code}");
    }
}

/// A chosen shorter period that is still to be fetched: the bookings from before it that the bank
/// listed again are not cut off. A card or an archived account gets no second listing.
#[tokio::test]
async fn an_equal_refund_is_kept_when_a_shorter_period_was_chosen() {
    for (card, archived) in [(false, false), (true, false), (false, true)] {
        let mut d = Device::new();
        d.book(50, "R", PURCHASE);
        d.book(60, "R", REFUND);
        d.next_start(70).await;
        d.book(64, "R", REFUND);
        let range = crate::connectors::HistoryRange::Days { days: 25 };
        d.vault.request_full_history(d.conn, range).unwrap();
        if card {
            d.connector.st.accounts[0].cash_account_type = "CARD".into();
        }
        if archived {
            let id = "SELECT id FROM accounts WHERE external_ref = 'giro'";
            let id = d
                .vault
                .db()
                .unwrap()
                .query_row(id, [], |r| r.get(0))
                .unwrap();
            d.vault.set_account_archived(id, true).unwrap();
        }
        let plain = !card && !archived;
        assert_eq!(
            d.sync().await,
            if plain { 2 } else { 1 },
            "{card}, {archived}"
        );
        assert_eq!(d.stored() == d.at_the_bank(), plain, "{card}, {archived}");
    }
}

/// A deleted refund that the bank lists again only to be counted stays deleted.
#[tokio::test]
async fn a_deleted_refund_does_not_come_back() {
    let mut d = Device::new();
    d.book(3, "R", PURCHASE);
    d.book(5, "R", REFUND);
    d.next_start(8).await;
    let sql = "SELECT id FROM transactions WHERE amount_cents = 10000";
    let id = d
        .vault
        .db()
        .unwrap()
        .query_row(sql, [], |r| r.get(0))
        .unwrap();
    d.vault.delete_bookings(vec![id]).unwrap();
    d.book(8, "R", REFUND);
    for requests in [2, 1, 1] {
        assert_eq!(d.sync().await, requests);
        assert_eq!(d.stored(), [(day(3), PURCHASE), (day(8), REFUND)]);
    }
}

fn merge(into: &Device, from: &Device) {
    let dir = TempDir::new("girocrab-recount-copy");
    let copy = dir.join("copy.db").to_string_lossy().to_string();
    from.vault.write_snapshot(copy.clone()).unwrap();
    into.vault.merge_peer_snapshot(copy).unwrap();
}

/// Two devices, whichever of them asks the bank and in both directions of the merge.
#[tokio::test]
async fn two_devices_keep_every_refund_once() {
    for corrected in [false, true] {
        for both_ask in [false, true] {
            for a_first in [false, true] {
                let mut a = Device::new();
                let mut b = Device::of(a.bank.clone());
                a.book(3, "R", PURCHASE);
                a.book(5, "R", REFUND);
                a.next_start(8).await;
                b.sync().await;
                if corrected {
                    a.redate(5, 8);
                } else {
                    a.book(8, "R", REFUND);
                }
                assert_eq!(a.sync().await, 2);
                if both_ask {
                    assert_eq!(b.sync().await, 2);
                }
                for _ in 0..2 {
                    if a_first {
                        merge(&a, &b);
                        merge(&b, &a);
                    } else {
                        merge(&b, &a);
                        merge(&a, &b);
                    }
                    for d in [&a, &b] {
                        let case = format!("{corrected}, {both_ask}, {a_first}");
                        assert_eq!(amounts(&d.stored()), amounts(&a.at_the_bank()), "{case}");
                    }
                    assert_eq!((a.sync().await, b.sync().await), (1, 1));
                }
            }
        }
    }
}

/// Random days: equal purchases and refunds, late and corrected ones, gaps between the syncs.
/// Always as many rows as the bank has bookings.
#[tokio::test]
async fn random_equal_refunds_are_stored_once() {
    for seed in 1..=4u64 {
        let mut d = Device::new();
        let mut state = seed;
        let mut below = move |n: i64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            ((state >> 33) % n as u64) as i64
        };
        d.book(0, "S", -500);
        d.book(1, "R", -REFUND);
        for today in 1..88 {
            d.book(today, &format!("S{today}"), -500);
            if below(6) == 0 {
                let cents = if below(4) == 0 { -REFUND } else { REFUND };
                d.book((today - below(9)).max(1), "R", cents);
            }
            if below(12) == 0 {
                let of_r = d.at_the_bank();
                let i = below(of_r.len() as i64) as usize;
                let from = (0..88).find(|&n| day(n) == of_r[i].0).unwrap();
                // within the window of the last sync, or into it
                d.redate(
                    from,
                    (from + 1 + below(20)).clamp((today - 5).max(from), today),
                );
            }
            if below(3) == 0 {
                assert!(d.sync().await <= 2);
                let (stored, bank) = (amounts(&d.stored()), amounts(&d.at_the_bank()));
                assert_eq!(stored, bank, "seed {seed}, day {today}");
            }
        }
    }
}
