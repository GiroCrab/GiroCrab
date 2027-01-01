//! What the user entered on a card hold goes to the booking that replaces it (#3232).
//! Modelled on the comdirect case `rest-vormerkung-wird-gebucht`: the bank links neither
//! by a reference. Invented data only.
use std::sync::Arc;

use super::super::persist::store_fetch;
use crate::connectors::*;
use crate::models::{AccountKind, ConnectorKind};
use crate::vault::Vault;

struct Sync {
    v: Arc<Vault>,
    conn: i64,
    kind: ConnectorKind,
    hold_prefix: &'static str,
    _dir: crate::test_support::TempDir,
}

impl Sync {
    fn new() -> Self {
        Self::of(ConnectorKind::Comdirect, "pending-hold-comdirect-")
    }

    fn enable_banking() -> Self {
        Self::of(ConnectorKind::EnableBanking, "pending-hold-eb-")
    }

    fn of(kind: ConnectorKind, hold_prefix: &'static str) -> Self {
        let dir = crate::test_support::TempDir::new("girocrab-hold-takeover");
        let path = dir.join("v.db").to_string_lossy().to_string();
        let v = Vault::open(path, vec![4u8; 32]).unwrap();
        v.seed_starter_categories().unwrap();
        let conn = v
            .add_bank_connection(kind, String::new(), "login".into())
            .unwrap();
        Self {
            v,
            conn,
            hold_prefix,
            kind,
            _dir: dir,
        }
    }

    fn fetch(&self, transactions: Vec<RemoteTransaction>) {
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
            hold_prefix: Some(self.hold_prefix.into()),
            ..Default::default()
        };
        store_fetch(&self.v, self.kind, self.conn, data).unwrap();
    }

    fn id(&self, external_id: &str) -> i64 {
        let db = self.v.db().unwrap();
        db.query_row(
            "SELECT id FROM transactions WHERE external_id = ?1",
            [external_id],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// As if everything so far had been stored 100 s earlier.
    fn wait(&self) {
        let sql = "UPDATE transactions SET imported_unix = imported_unix - 100";
        self.v.db().unwrap().execute(sql, []).unwrap();
    }

    fn merge(&self, other: &Self) {
        let path = other._dir.join("copy.db").to_string_lossy().to_string();
        let _ = std::fs::remove_file(&path);
        other.v.write_snapshot(path.clone()).unwrap();
        self.v.merge_other_vault(path, vec![4u8; 32]).unwrap();
    }

    /// A category no starter rule gives these bookings.
    fn chosen(&self) -> i64 {
        let db = self.v.db().unwrap();
        db.query_row("SELECT MAX(id) FROM categories", [], |r| r.get(0))
            .unwrap()
    }

    /// Category the user set (`None` = none of their own) and note.
    fn entries(&self, external_id: &str) -> (Option<i64>, String) {
        let db = self.v.db().unwrap();
        db.query_row(
            "SELECT CASE WHEN category_source = 'manual' THEN category_id END, note
               FROM transactions WHERE external_id = ?1",
            [external_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    }

    fn live(&self) -> Vec<String> {
        let db = self.v.db().unwrap();
        let mut q = db
            .prepare("SELECT external_id FROM transactions WHERE deleted_ms IS NULL ORDER BY 1")
            .unwrap();
        q.query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn categorise(&self, external_id: &str, note: &str) {
        let id = self.id(external_id);
        self.v
            .set_transaction_category(id, Some(self.chosen()))
            .unwrap();
        self.v.update_transaction_note(id, note.into()).unwrap();
    }
}

fn booking(id: &str, date: &str, cents: i64) -> RemoteTransaction {
    RemoteTransaction {
        account_ref: "giro".into(),
        external_id: id.into(),
        booking_date: date.into(),
        value_date: date.into(),
        amount_cents: cents,
        currency: "EUR".into(),
        counterparty: "MUSTERHANDEL".into(),
        purpose: "MUSTERHANDEL 0001 Kartenzahlung".into(),
        booking_text: "Card transaction".into(),
        ..Default::default()
    }
}

fn hold(id: &str, cents: i64) -> RemoteTransaction {
    RemoteTransaction {
        counterparty: String::new(),
        purpose: "MUSTER 0001 GOK".into(),
        value_date: String::new(),
        ..booking(&format!("pending-hold-comdirect-{id}"), "2026-05-18", cents)
    }
}

#[test]
fn the_booking_takes_over_category_and_note_of_its_hold() {
    let s = Sync::new();
    s.fetch(vec![hold("a", -26_44)]);
    s.categorise("pending-hold-comdirect-a", "Geschenk");
    s.fetch(vec![booking("REF-1", "2026-05-19", -26_44)]);
    assert_eq!(s.entries("REF-1"), (Some(s.chosen()), "Geschenk".into()));
}

#[test]
fn the_booking_takes_over_the_check_mark_of_its_hold() {
    let s = Sync::new();
    s.fetch(vec![hold("a", -26_44)]);
    let checked = |external_id: &str| -> (bool, i64) {
        s.v.db()
            .unwrap()
            .query_row(
                "SELECT checked, checked_ms FROM transactions WHERE external_id = ?1",
                [external_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    };
    s.v.set_transaction_checked(s.id("pending-hold-comdirect-a"), true)
        .unwrap();
    let by_hand = checked("pending-hold-comdirect-a");
    s.fetch(vec![booking("REF-1", "2026-05-19", -26_44)]);
    assert!(by_hand.0);
    assert_eq!(checked("REF-1"), by_hand);
}

#[test]
fn nothing_is_taken_over_when_the_match_is_not_unique() {
    // two bookings could be the hold
    let s = Sync::new();
    s.fetch(vec![hold("a", -26_44)]);
    s.categorise("pending-hold-comdirect-a", "Geschenk");
    s.fetch(vec![
        booking("REF-1", "2026-05-19", -26_44),
        booking("REF-2", "2026-05-20", -26_44),
    ]);
    assert_eq!(s.entries("REF-1"), (None, String::new()));
    assert_eq!(s.entries("REF-2"), (None, String::new()));

    // two holds could be the booking, whether or not both carry entries
    let s = Sync::new();
    s.fetch(vec![hold("a", -26_44), hold("b", -26_44)]);
    s.categorise("pending-hold-comdirect-a", "Geschenk");
    s.fetch(vec![booking("REF-1", "2026-05-19", -26_44)]);
    assert_eq!(s.entries("REF-1"), (None, String::new()));
}

#[test]
fn another_amount_or_a_late_or_earlier_booking_takes_nothing() {
    for other in [
        booking("REF-1", "2026-05-19", -26_45),
        booking("REF-1", "2026-05-26", -26_44),
        booking("REF-1", "2026-05-17", -26_44),
    ] {
        let s = Sync::new();
        s.fetch(vec![hold("a", -26_44)]);
        s.categorise("pending-hold-comdirect-a", "Geschenk");
        s.fetch(vec![other]);
        assert_eq!(s.entries("REF-1"), (None, String::new()));
    }
}

/// Open securities orders are holds too, though their ids do not start with `pending-`.
#[test]
fn another_open_hold_takes_nothing_over() {
    let mut s = Sync::new();
    s.hold_prefix = "fnz:order:";
    let order = |id: &str| RemoteTransaction {
        external_id: format!("fnz:order:{id}"),
        ..hold(id, -26_44)
    };
    s.fetch(vec![order("a")]);
    s.categorise("fnz:order:a", "Geschenk");
    // the order was changed and is listed under another id
    s.fetch(vec![order("b")]);
    assert_eq!(s.entries("fnz:order:b"), (None, String::new()));
}

#[test]
fn a_cleared_note_keeps_its_time_when_only_the_category_is_taken() {
    let s = Sync::new();
    s.fetch(vec![hold("a", -26_44)]);
    let id = s.id("pending-hold-comdirect-a");
    s.v.set_transaction_category(id, Some(s.chosen())).unwrap();
    // the booking arrives with a note the user cleared, as an adopted import does
    s.v.db()
        .unwrap()
        .execute_batch(
            "CREATE TEMP TRIGGER cleared_note AFTER INSERT ON transactions
             BEGIN UPDATE transactions SET note_ms = 5 WHERE id = new.id; END",
        )
        .unwrap();
    s.fetch(vec![booking("REF-1", "2026-05-19", -26_44)]);
    assert_eq!(s.entries("REF-1"), (Some(s.chosen()), String::new()));
    let note_ms: i64 =
        s.v.db()
            .unwrap()
            .query_row(
                "SELECT note_ms FROM transactions WHERE external_id = 'REF-1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
    assert_eq!(note_ms, 5);
}

/// A hold of Enable Banking, whose id ends in the bank's reference.
fn eb(reference: &str, cents: i64) -> RemoteTransaction {
    RemoteTransaction {
        external_id: format!("pending-hold-eb-{reference}"),
        ..hold("", cents)
    }
}

/// A hotel or petrol station books another amount than it reserved (#4045). With the bank's
/// reference on both there is no doubt that they are one payment.
#[test]
fn a_booking_with_the_reference_of_its_hold_takes_over_whatever_the_amount() {
    for (cents, taken) in [(-47_30, true), (-50_00, true), (47_30, false)] {
        let s = Sync::enable_banking();
        // a second open payment of the same amount must not matter
        s.fetch(vec![eb("R", -50_00), eb("S", -50_00)]);
        s.categorise("pending-hold-eb-R", "Hotel");
        s.fetch(vec![booking("R", "2026-05-29", cents)]);
        assert_eq!(s.live(), ["R"], "{cents}: one booking, no hold left");
        let (category, note) = if taken {
            (Some(s.chosen()), "Hotel")
        } else {
            (None, "")
        };
        assert_eq!(s.entries("R"), (category, note.into()), "{cents}");
    }
}

/// What the reference settles is out of the guess by amount, on both sides.
#[test]
fn the_reference_goes_before_the_amount() {
    // booking R has the amount of hold S, whether or not hold R has entries
    for r_has_entries in [true, false] {
        let s = Sync::enable_banking();
        s.fetch(vec![eb("S", -30_00), eb("R", -50_00)]);
        s.categorise("pending-hold-eb-S", "Kino");
        if r_has_entries {
            s.categorise("pending-hold-eb-R", "Hotel");
        }
        s.fetch(vec![booking("R", "2026-05-19", -30_00)]);
        let note = if r_has_entries { "Hotel" } else { "" };
        assert_eq!(s.entries("R").1, note);
    }
    // hold and booking listed together for a while, then another payment of that amount
    let s = Sync::enable_banking();
    s.fetch(vec![eb("R", -50_00)]);
    s.categorise("pending-hold-eb-R", "Hotel");
    s.fetch(vec![eb("R", -50_00), booking("R", "2026-05-19", -50_00)]);
    s.fetch(vec![
        booking("R", "2026-05-19", -50_00),
        booking("T", "2026-05-20", -50_00),
    ]);
    assert_eq!(s.entries("R").1, "Hotel");
    assert_eq!(s.entries("T").1, "");
}

/// Hold S goes without its booking. That of R happens to have the amount of S, another payment too:
/// two bookings S could mean, as without references.
#[test]
fn a_booking_settled_by_reference_still_leaves_doubt_about_another_hold() {
    let s = Sync::enable_banking();
    s.fetch(vec![eb("S", -30_00), eb("R", -50_00)]);
    s.categorise("pending-hold-eb-S", "Kino");
    s.wait();
    let day = "2026-05-19";
    s.fetch(vec![booking("R", day, -30_00), booking("T", day, -30_00)]);
    for id in ["R", "T"] {
        assert_eq!(s.entries(id), (None, String::new()), "{id}");
    }
}

/// Then only the amount is left to go by, as at any other bank.
#[test]
fn an_id_that_names_no_single_payment_is_no_reference() {
    // placeholder, id made from the content
    for id in ["0", "c0123456789abcdef"] {
        let s = Sync::enable_banking();
        s.fetch(vec![eb(id, -50_00)]);
        s.categorise(&format!("pending-hold-eb-{id}"), "Hotel");
        s.fetch(vec![booking(id, "2026-05-19", -1_99)]);
        assert_eq!(s.entries(id).1, "", "{id}");
    }
    // two bookings of one reference
    let s = Sync::enable_banking();
    s.fetch(vec![eb("R", -50_00)]);
    s.categorise("pending-hold-eb-R", "Hotel");
    s.fetch(vec![
        booking("R", "2026-05-19", -10_00),
        booking("R", "2026-05-19", -50_00),
    ]);
    let noted: i64 =
        s.v.db()
            .unwrap()
            .query_row(
                "SELECT SUM(amount_cents) FROM transactions WHERE note = 'Hotel' AND deleted_ms IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
    assert_eq!(noted, -50_00);
    // a deleted booking takes nothing, not even the reference's
    let s = Sync::enable_banking();
    s.fetch(vec![eb("R", -50_00)]);
    s.categorise("pending-hold-eb-R", "Hotel");
    s.wait();
    s.fetch(vec![eb("R", -50_00), booking("R", "2026-05-19", -47_30)]);
    let deleted = "UPDATE transactions SET deleted_ms = 1 WHERE external_id = 'R'";
    s.v.db().unwrap().execute(deleted, []).unwrap();
    s.fetch(vec![]);
    assert_eq!(s.entries("R").1, "");
    // an old booking of a reference the bank uses again
    let s = Sync::enable_banking();
    s.fetch(vec![booking("R", "2025-05-19", -9_00)]);
    s.fetch(vec![eb("R", -50_00)]);
    s.categorise("pending-hold-eb-R", "Hotel");
    s.fetch(vec![]);
    assert_eq!(s.entries("R").1, "");
}

/// The bank lists hold and booking together for a while (#4045).
#[test]
fn what_the_user_cleared_on_the_booking_stays_cleared() {
    // `None`: nothing is cleared, the control that this way does take over
    for hold_edited_later in [None, Some(false), Some(true)] {
        let pause = || std::thread::sleep(std::time::Duration::from_millis(2));
        let s = Sync::enable_banking();
        s.fetch(vec![eb("R", -50_00)]);
        s.categorise("pending-hold-eb-R", "Hotel");
        s.wait();
        let posted = || booking("R", "2026-05-19", -47_30);
        s.fetch(vec![eb("R", -50_00), posted()]);
        let Some(hold_edited_later) = hold_edited_later else {
            s.fetch(vec![posted()]);
            assert_eq!(s.entries("R"), (Some(s.chosen()), "Hotel".into()));
            continue;
        };
        s.categorise("R", "x");
        pause();
        let id = s.id("R");
        s.v.set_transaction_category(id, None).unwrap();
        s.v.update_transaction_note(id, String::new()).unwrap();
        if hold_edited_later {
            pause();
            s.categorise("pending-hold-eb-R", "Hotel Nord");
        }
        s.fetch(vec![posted()]);
        assert_eq!(s.live(), ["R"]);
        assert_eq!(s.entries("R"), (None, String::new()), "{hold_edited_later}");
    }
}

/// The hold went, its booking is not listed yet, and an earlier payment had the same reference.
#[test]
fn a_booking_stored_before_the_hold_takes_nothing() {
    for day in ["2026-05-16", "2026-05-18", "2026-05-19"] {
        let s = Sync::enable_banking();
        s.fetch(vec![booking("R", day, -12_00)]);
        s.wait();
        s.fetch(vec![booking("R", day, -12_00), eb("R", -50_00)]);
        s.categorise("pending-hold-eb-R", "Hotel");
        s.fetch(vec![booking("R", day, -12_00)]);
        assert_eq!(s.live(), ["R"]);
        assert_eq!(s.entries("R"), (None, String::new()), "{day}");
    }
}

/// Hold and booking are listed together, the booking dated a day earlier; the hold goes later, when
/// another payment of its amount arrives.
#[test]
fn a_booking_listed_beside_its_hold_takes_over_when_the_hold_goes() {
    for day in ["2026-05-17", "2026-05-19"] {
        let s = Sync::enable_banking();
        s.fetch(vec![eb("R", -50_00)]);
        s.categorise("pending-hold-eb-R", "Hotel");
        let posted = || booking("R", day, -50_00);
        s.fetch(vec![eb("R", -50_00), posted()]);
        s.fetch(vec![posted(), booking("T", "2026-05-19", -50_00)]);
        assert_eq!(s.entries("R"), (Some(s.chosen()), "Hotel".into()), "{day}");
        assert_eq!(s.entries("T").1, "", "{day}");
    }
}

/// A merge gives the rows new ids, in the order of their bank ids: `R1` before the hold, `z1` after it.
#[test]
fn what_a_merge_brought_does_not_change_which_booking_takes_over() {
    for reference in ["R1", "z1"] {
        let hold_id = format!("pending-hold-eb-{reference}");
        let posted = || booking(reference, "2026-05-19", -50_00);
        let other = || booking("T", "2026-05-20", -50_00);

        // the phone knows the booking before it hears of the hold and its note
        let (mac, phone) = (Sync::enable_banking(), Sync::enable_banking());
        mac.fetch(vec![eb(reference, -50_00)]);
        mac.wait();
        mac.categorise(&hold_id, "Hotel");
        phone.fetch(vec![posted()]);
        phone.merge(&mac);
        phone.fetch(vec![posted(), other()]);
        mac.merge(&phone);
        mac.fetch(vec![posted(), other()]);
        // a new device gets both at once
        let (old, new) = (Sync::enable_banking(), Sync::enable_banking());
        old.fetch(vec![eb(reference, -50_00)]);
        old.wait();
        old.categorise(&hold_id, "Hotel");
        old.fetch(vec![eb(reference, -50_00), posted()]);
        new.merge(&old);
        new.fetch(vec![posted(), other()]);
        for (s, device) in [(&mac, "mac"), (&phone, "phone"), (&new, "new")] {
            let label = format!("{reference}, {device}");
            assert_eq!(s.entries(reference).1, "Hotel", "{label}");
            assert!(s.entries(reference).0.is_some(), "{label}");
            assert_eq!(s.entries("T"), (None, String::new()), "{label}");
        }

        // an earlier payment under the same reference
        let (old, new) = (Sync::enable_banking(), Sync::enable_banking());
        let earlier = || booking(reference, "2026-05-18", -12_00);
        old.fetch(vec![earlier()]);
        old.wait();
        old.fetch(vec![earlier(), eb(reference, -50_00)]);
        old.categorise(&hold_id, "Hotel");
        new.merge(&old);
        new.fetch(vec![earlier()]);
        assert_eq!(new.entries(reference), (None, String::new()), "{reference}");
    }
}

/// Hold S is booked, the booking of R is not listed yet: another payment of their amount gets
/// nothing, as with two holds that name no reference.
#[test]
fn another_payment_does_not_get_the_entries_of_a_hold_without_its_booking() {
    let s = Sync::enable_banking();
    s.fetch(vec![eb("R", -50_00), eb("S", -50_00)]);
    s.categorise("pending-hold-eb-R", "Hotel");
    s.wait();
    let other = booking("T", "2026-05-20", -50_00);
    s.fetch(vec![booking("S", "2026-05-19", -50_00), other]);
    for id in ["S", "T"] {
        assert_eq!(s.entries(id), (None, String::new()), "{id}");
    }
}

/// Hold and booking `R` stored by one fetch: the order is not known, so the amount decides.
#[test]
fn of_a_booking_first_listed_beside_its_hold_only_the_same_amount_counts() {
    for (cents, note) in [(-50_00, "Hotel"), (-12_00, "")] {
        for reversed in [false, true] {
            let s = Sync::enable_banking();
            let mut list = vec![eb("R", -50_00), booking("R", "2026-05-18", cents)];
            if reversed {
                list.reverse();
            }
            s.fetch(list);
            s.categorise("pending-hold-eb-R", "Hotel");
            s.wait();
            s.fetch(vec![booking("R", "2026-05-18", cents)]);
            assert_eq!(s.entries("R").1, note, "{cents}, {reversed}");
        }
    }
}

/// Storing may take longer than a second: the time is the fetch's, not the row's.
#[test]
fn a_fetch_stores_all_its_bookings_under_one_time() {
    let s = Sync::enable_banking();
    let sql = "CREATE TEMP TABLE slow(n);
        CREATE TEMP TRIGGER slow AFTER INSERT ON transactions BEGIN
            INSERT INTO slow WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 3000000)
                SELECT count(*) FROM c;
        END";
    s.v.db().unwrap().execute_batch(sql).unwrap();
    let list = (0..8).map(|i| booking(&format!("N{i}"), "2026-05-18", -1_00 - i));
    s.fetch(list.collect());
    let times = "SELECT count(DISTINCT imported_unix) FROM transactions";
    let times: i64 =
        s.v.db()
            .unwrap()
            .query_row(times, [], |r| r.get(0))
            .unwrap();
    assert_eq!(times, 1);
}

/// Rules took a category back from the booking: that is no choice of the user's.
#[test]
fn a_booking_a_rule_left_without_category_takes_over() {
    let s = Sync::enable_banking();
    s.fetch(vec![eb("R", -50_00)]);
    s.categorise("pending-hold-eb-R", "Hotel");
    s.wait();
    let posted = || booking("R", "2026-05-19", -47_30);
    s.fetch(vec![eb("R", -50_00), posted()]);
    let sql = "UPDATE transactions SET category_id = NULL, category_source = 'none', category_ms = 2 WHERE external_id = 'R'";
    s.v.db().unwrap().execute(sql, []).unwrap();
    s.fetch(vec![posted()]);
    assert_eq!(s.entries("R"), (Some(s.chosen()), "Hotel".into()));
}

/// The bank may date the booking before the day its hold was first seen.
#[test]
fn a_booking_dated_shortly_before_its_hold_is_still_found_by_reference() {
    let s = Sync::enable_banking();
    s.fetch(vec![eb("R", -50_00)]);
    s.categorise("pending-hold-eb-R", "Hotel");
    s.fetch(vec![
        booking("R", "2026-05-17", -50_00),
        booking("T", "2026-05-19", -50_00),
    ]);
    assert_eq!(s.entries("R").1, "Hotel");
    assert_eq!(s.entries("T").1, "");
}

/// Banks reuse references: a hold that was never booked, and much later another payment with its
/// reference, or one in another currency.
#[test]
fn a_booking_long_after_the_hold_or_in_another_currency_is_another_payment() {
    // the hold is of 2026-05-18, the account in EUR; an empty currency is the account's
    for (hold_currency, day, currency, taken) in [
        ("EUR", "2026-06-18", "EUR", true),
        ("EUR", "2026-06-19", "EUR", false),
        ("EUR", "2026-05-19", "CHF", false),
        ("", "2026-05-19", "CHF", false),
        ("", "2026-05-19", "EUR", true),
        ("EUR", "2026-05-19", "", true),
        ("eur", "2026-05-19", "EUR", true),
    ] {
        let s = Sync::enable_banking();
        let currency_of = |currency: &str, t| RemoteTransaction {
            currency: currency.into(),
            ..t
        };
        s.fetch(vec![currency_of(hold_currency, eb("R", -50_00))]);
        s.categorise("pending-hold-eb-R", "Hotel");
        s.wait();
        s.fetch(vec![currency_of(currency, booking("R", day, -3_00))]);
        let expected = if taken {
            (Some(s.chosen()), "Hotel".into())
        } else {
            (None, String::new())
        };
        let label = format!("{hold_currency:?} -> {day} {currency:?}");
        assert_eq!(s.entries("R"), expected, "{label}");
    }
}

/// The reference names a booking of another amount, a second new booking has the amount of the
/// hold: a hotel that booked less, or a reference used again? Nobody gets the entries.
#[test]
fn reference_and_amount_that_name_two_bookings_leave_doubt() {
    // `T` counts on the days and in the currency in which a reference would
    for (day, currency, taken) in [
        ("2026-05-10", "EUR", true),
        ("2026-05-11", "EUR", false),
        ("2026-05-19", "EUR", false),
        ("2026-06-18", "EUR", false),
        ("2026-06-19", "EUR", true),
        ("2026-05-19", "", false),
        ("2026-05-19", "CHF", true),
    ] {
        for reversed in [false, true] {
            let s = Sync::enable_banking();
            s.fetch(vec![eb("R", -50_00)]);
            s.categorise("pending-hold-eb-R", "Hotel");
            s.wait();
            let mut list = vec![
                booking("R", "2026-05-19", -47_30),
                RemoteTransaction {
                    currency: currency.into(),
                    ..booking("T", day, -50_00)
                },
            ];
            if reversed {
                list.reverse();
            }
            s.fetch(list);
            let expected = if taken {
                (Some(s.chosen()), "Hotel".into())
            } else {
                (None, String::new())
            };
            assert_eq!(s.entries("R"), expected, "{day}, {currency:?}, {reversed}");
            assert_eq!(
                s.entries("T"),
                (None, String::new()),
                "{day}, {currency:?}, {reversed}"
            );
        }
    }
    // no doubt from another open hold
    let s = Sync::enable_banking();
    s.fetch(vec![eb("R", -50_00)]);
    s.categorise("pending-hold-eb-R", "Hotel");
    s.wait();
    s.fetch(vec![booking("R", "2026-05-19", -47_30), eb("N", -50_00)]);
    assert_eq!(s.entries("R"), (Some(s.chosen()), "Hotel".into()));
    // nor from a booking that was there before
    let s = Sync::enable_banking();
    let before = || booking("T", "2026-05-17", -50_00);
    s.fetch(vec![before()]);
    s.wait();
    s.fetch(vec![before(), eb("R", -50_00)]);
    s.categorise("pending-hold-eb-R", "Hotel");
    s.wait();
    s.fetch(vec![before(), booking("R", "2026-05-19", -47_30)]);
    assert_eq!(s.entries("R"), (Some(s.chosen()), "Hotel".into()));
    // doubt when the hold with the reference of the second one is in another currency
    let s = Sync::enable_banking();
    let other = RemoteTransaction {
        currency: "USD".into(),
        ..eb("S", -50_00)
    };
    s.fetch(vec![eb("R", -50_00), other]);
    s.categorise("pending-hold-eb-R", "Hotel");
    s.wait();
    let day = "2026-05-19";
    s.fetch(vec![booking("R", day, -47_30), booking("S", day, -50_00)]);
    for id in ["R", "S"] {
        assert_eq!(s.entries(id), (None, String::new()), "{id}");
    }
    // no doubt when the second one has a hold of its own
    let s = Sync::enable_banking();
    s.fetch(vec![eb("R", -50_00), eb("S", -50_00)]);
    s.categorise("pending-hold-eb-R", "Hotel");
    s.wait();
    let day = "2026-05-19";
    s.fetch(vec![booking("R", day, -47_30), booking("S", day, -50_00)]);
    assert_eq!(s.entries("R"), (Some(s.chosen()), "Hotel".into()));
    assert_eq!(s.entries("S"), (None, String::new()));
}

/// Hold R is in another currency or too old for the booking with its reference: that booking still
/// is no other hold's, even with the amount of one.
#[test]
fn a_booking_that_names_one_hold_never_takes_the_entries_of_another() {
    let day = "2026-05-19";
    // the reference, currency and day of hold R, and whether hold B's entries are taken over
    for (reference, currency, held, taken) in [
        ("R", "USD", "2026-05-18", false),
        ("R", "EUR", "2026-04-17", false),
        // controls: no reference at all, then only the amount counts
        ("0", "USD", "2026-05-18", true),
        ("0", "EUR", "2026-04-17", true),
    ] {
        let s = Sync::enable_banking();
        let other = RemoteTransaction {
            currency: currency.into(),
            booking_date: held.into(),
            ..eb(reference, -50_00)
        };
        s.fetch(vec![other, eb("B", -47_30)]);
        s.categorise("pending-hold-eb-B", "Kino");
        s.wait();
        s.fetch(vec![booking(reference, day, -47_30)]);
        let note = if taken { "Kino" } else { "" };
        assert_eq!(
            s.entries(reference).1,
            note,
            "{reference} {currency} {held}"
        );
    }
    // a reference on several bookings names none of them
    let s = Sync::enable_banking();
    let other = RemoteTransaction {
        currency: "USD".into(),
        ..eb("R", -50_00)
    };
    s.fetch(vec![other, eb("B", -47_30)]);
    s.categorise("pending-hold-eb-B", "Kino");
    s.wait();
    s.fetch(vec![booking("R", day, -47_30), booking("R", day, -9_00)]);
    let sql =
        "SELECT SUM(amount_cents) FROM transactions WHERE note = 'Kino' AND deleted_ms IS NULL";
    let noted: Option<i64> = s.v.db().unwrap().query_row(sql, [], |r| r.get(0)).unwrap();
    assert_eq!(noted, Some(-47_30));
}

impl Sync {
    fn tag(&self, name: &str) -> i64 {
        let known = self.v.list_tags().unwrap();
        known.iter().find(|t| t.name == name).map_or_else(
            || self.v.create_tag(name.into(), String::new()).unwrap().id,
            |t| t.id,
        )
    }

    fn set_tags(&self, external_id: &str, names: &[&str]) {
        let tags = names.iter().map(|n| self.tag(n)).collect();
        self.v.set_booking_tags(self.id(external_id), tags).unwrap();
    }

    /// The tags on a booking or its parts, by name, and their edit stamp.
    fn tags(&self, external_id: &str) -> (Vec<String>, i64) {
        let id = self.id(external_id);
        let db = self.v.db().unwrap();
        let mut names: Vec<String> = crate::tags::tags_for_bookings(&db, &[id])
            .unwrap()
            .remove(&id)
            .unwrap_or_default()
            .into_iter()
            .map(|t| t.name)
            .collect();
        names.sort();
        let sql = "SELECT tags_ms FROM transactions WHERE id = ?1";
        (names, db.query_row(sql, [id], |r| r.get(0)).unwrap())
    }

    fn tag_rule(&self, pattern: &str, tag: &str) {
        self.save_tag_rule(crate::models::MatchKind::Keyword, pattern, tag);
    }

    fn save_tag_rule(&self, match_kind: crate::models::MatchKind, pattern: &str, tag: &str) {
        let rule = crate::models::Rule {
            id: 0,
            name: tag.into(),
            category_id: 0,
            field: crate::models::RuleField::Any,
            match_kind,
            pattern: pattern.into(),
            case_sensitive: false,
            min_amount_cents: None,
            max_amount_cents: None,
            account_ids: Vec::new(),
            priority: 10,
            enabled: true,
            match_count: 0,
            tag_ids: vec![self.tag(tag)],
        };
        self.v.save_rule(rule).unwrap();
    }

    fn split(&self, external_id: &str, amounts: [i64; 2]) {
        let line = |amount_cents| crate::models::TransactionSplitInput {
            uuid: None,
            category_id: None,
            amount_cents,
            note: String::new(),
        };
        let id = self.id(external_id);
        let lines = amounts.map(line).to_vec();
        self.v.set_transaction_splits(id, lines).unwrap();
    }

    /// The parts of a split booking, the larger expense first.
    fn parts(&self, external_id: &str) -> Vec<String> {
        let id = self.id(external_id);
        let db = self.v.db().unwrap();
        let sql =
            "SELECT uuid FROM transaction_splits WHERE transaction_id = ?1 ORDER BY amount_cents";
        let mut q = db.prepare(sql).unwrap();
        let rows = q.query_map([id], |r| r.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    }

    fn set_part_tag(&self, external_id: &str, part: &str, tag: &str) {
        let (id, tags) = (self.id(external_id), vec![self.tag(tag)]);
        self.v.set_part_tags(id, part.into(), tags).unwrap();
    }

    fn part_tags(&self, external_id: &str, part: &str) -> Vec<String> {
        let id = self.id(external_id);
        let all = crate::tags::part_tags_for_bookings(&self.v.db().unwrap(), &[id]).unwrap();
        let tags = all.get(&(id, part.to_string()));
        let mut names: Vec<_> = tags.into_iter().flatten().map(|t| t.name.clone()).collect();
        names.sort();
        names
    }
}

const HOLD: &str = "pending-hold-eb-R";

/// A tag alone is enough, with the time the user set it; a deleted tag stays away.
#[test]
fn the_booking_takes_over_the_tags_of_its_hold() {
    for (reference, cents) in [("R", -47_30), ("0", -50_00)] {
        let s = Sync::enable_banking();
        let hold = format!("pending-hold-eb-{reference}");
        s.fetch(vec![eb(reference, -50_00)]);
        s.set_tags(&hold, &["Urlaub", "Alt"]);
        s.v.delete_tag(s.tag("Alt")).unwrap();
        let by_hand = s.tags(&hold);
        s.fetch(vec![booking(reference, "2026-05-19", cents)]);
        assert_eq!(by_hand.0, ["Urlaub"]);
        assert_eq!(s.tags(reference), by_hand, "{reference}");
    }
}

/// The booking has what the hold had and what its own rules give it. "0001" is on both, "GOK" only
/// on the hold, "MUSTERHANDEL" only on the booking.
#[test]
fn the_tags_of_the_hold_and_of_the_rules_add_up() {
    // the user's tags for the hold, `None`: untouched
    for (set, expected) in [
        (None, vec!["Beide", "Handel", "Vormerkung"]),
        (Some(vec!["Hand"]), vec!["Beide", "Hand", "Handel"]),
        // the control: nothing to hand over; a rule's tag comes back where the rule matches
        (Some(vec![]), vec!["Beide", "Handel"]),
    ] {
        // the booking comes when the hold goes, or beside it and has its rules' tags already
        for beside in [false, true] {
            let s = Sync::enable_banking();
            s.tag_rule("0001", "Beide");
            s.tag_rule("GOK", "Vormerkung");
            s.tag_rule("MUSTERHANDEL", "Handel");
            s.fetch(vec![eb("R", -50_00)]);
            assert_eq!(s.tags(HOLD).0, ["Beide", "Vormerkung"]);
            if let Some(names) = &set {
                s.set_tags(HOLD, names);
            }
            s.wait();
            if beside {
                s.fetch(vec![eb("R", -50_00), booking("R", "2026-05-19", -47_30)]);
                assert_eq!(s.tags("R").0, ["Beide", "Handel"]);
            }
            s.fetch(vec![booking("R", "2026-05-19", -47_30)]);
            assert_eq!(s.tags("R").0, expected, "{set:?}, {beside}");
        }
    }
}

/// Rules see the note the booking takes over, and give it their tags beside the hold's.
#[test]
fn a_rule_on_the_note_still_tags_the_booking() {
    for by_hand in [false, true] {
        let s = Sync::enable_banking();
        s.tag_rule("GOK", "Vormerkung");
        s.save_tag_rule(
            crate::models::MatchKind::Expression,
            "comment:Steuer",
            "Finanzamt",
        );
        s.fetch(vec![eb("R", -50_00)]);
        if by_hand {
            s.set_tags(HOLD, &["Urlaub"]);
        }
        s.v.update_transaction_note(s.id(HOLD), "Steuer 2026".into())
            .unwrap();
        s.fetch(vec![booking("R", "2026-05-19", -47_30)]);
        let from_hold = if by_hand { "Urlaub" } else { "Vormerkung" };
        assert_eq!(s.tags("R").0, ["Finanzamt", from_hold], "{by_hand}");
    }
}

/// A tag stays on the hold when its rule goes, so the booking gets it too, also when the user had
/// set it before there was a rule.
#[test]
fn what_becomes_of_a_rule_does_not_matter_for_the_tags_of_the_hold() {
    for how in ["kept", "deleted", "disabled", "edited", "made later"] {
        let s = Sync::enable_banking();
        if how != "made later" {
            s.tag_rule("GOK", "Urlaub");
        }
        s.fetch(vec![eb("R", -50_00)]);
        if how == "made later" {
            s.set_tags(HOLD, &["Urlaub"]);
            s.tag_rule("GOK", "Urlaub");
        }
        let rules = s.v.list_rules().unwrap();
        let mut rule = rules.into_iter().find(|r| r.name == "Urlaub").unwrap();
        match how {
            "deleted" => s.v.delete_rule(rule.id).unwrap(),
            "disabled" | "edited" => {
                rule.enabled = how == "edited";
                rule.pattern = "NIEMALS".into();
                s.v.save_rule(rule).unwrap();
            }
            _ => {}
        }
        assert_eq!(s.tags(HOLD).0, ["Urlaub"], "{how}");
        s.fetch(vec![booking("R", "2026-05-19", -47_30)]);
        assert_eq!(s.tags("R").0, ["Urlaub"], "{how}");
    }
}

/// A transfer between own accounts: that rule gives its tag again when it matches the booking.
#[test]
fn a_counter_booking_rule_does_not_block_the_tags_of_the_hold() {
    for (on_hold, expected) in [
        (vec!["Urlaub"], vec!["Umbuchung", "Urlaub"]),
        // taken off by hand: only the rule brings it
        (vec![], vec!["Umbuchung"]),
    ] {
        let s = Sync::enable_banking();
        let counter = crate::models::MatchKind::CounterBooking;
        let rules = s.v.list_rules().unwrap();
        let mut rule = rules.into_iter().find(|r| r.match_kind == counter).unwrap();
        rule.tag_ids = vec![s.tag("Umbuchung")];
        s.v.save_rule(rule).unwrap();
        let own = |t: RemoteTransaction| RemoteTransaction {
            counterparty_iban: "DE00000000001000000001".into(),
            ..t
        };
        s.fetch(vec![own(eb("R", -50_00))]);
        assert_eq!(s.tags(HOLD).0, ["Umbuchung"]);
        s.set_tags(HOLD, &on_hold);
        s.fetch(vec![own(booking("R", "2026-05-19", -47_30))]);
        assert_eq!(s.tags("R").0, expected);
    }
}

#[test]
fn a_booking_whose_tags_the_user_cleared_stays_without() {
    // `None`: the control that this way does take over
    for (on_booking, expected) in [
        (None, vec!["Urlaub"]),
        (Some(vec!["Arbeit"]), vec!["Arbeit", "Urlaub"]),
        (Some(vec![]), vec![]),
    ] {
        let s = Sync::enable_banking();
        s.fetch(vec![eb("R", -50_00)]);
        s.set_tags(HOLD, &["Urlaub"]);
        s.wait();
        let posted = || booking("R", "2026-05-19", -47_30);
        s.fetch(vec![eb("R", -50_00), posted()]);
        if let Some(names) = &on_booking {
            s.set_tags("R", &["Arbeit"]);
            s.set_tags("R", names);
        }
        s.fetch(vec![posted()]);
        assert_eq!(s.tags("R").0, expected, "{on_booking:?}");
    }
}

/// Known limit: a booking's stamp does not say what was taken off it, so of several tags the one the
/// user took off comes back when the hold still has it.
#[test]
fn known_limit_a_tag_taken_off_the_booking_alone_comes_back_from_the_hold() {
    let s = Sync::enable_banking();
    s.fetch(vec![eb("R", -50_00)]);
    s.set_tags(HOLD, &["Urlaub"]);
    s.wait();
    let posted = || booking("R", "2026-05-19", -47_30);
    s.fetch(vec![eb("R", -50_00), posted()]);
    s.set_tags("R", &["Arbeit", "Urlaub"]);
    s.set_tags("R", &["Arbeit"]);
    s.fetch(vec![posted()]);
    assert_eq!(s.tags("R").0, ["Arbeit", "Urlaub"]);
}

/// A hold cannot be split, its booking can: every part gets the tags, beside those of a rule.
#[test]
fn every_part_of_a_split_booking_gets_the_tags_of_the_hold() {
    for (rule, expected) in [(false, vec!["Urlaub"]), (true, vec!["Handel", "Urlaub"])] {
        let s = Sync::enable_banking();
        if rule {
            s.tag_rule("MUSTERHANDEL", "Handel");
        }
        s.fetch(vec![eb("R", -50_00)]);
        s.set_tags(HOLD, &["Urlaub"]);
        s.wait();
        let posted = || booking("R", "2026-05-19", -50_00);
        s.fetch(vec![eb("R", -50_00), posted()]);
        s.split("R", [-20_00, -30_00]);
        s.fetch(vec![posted()]);
        let id = s.id("R");
        let parts = crate::tags::part_tags_for_bookings(&s.v.db().unwrap(), &[id]).unwrap();
        assert_eq!(parts.len(), 2, "{rule}");
        for tags in parts.values() {
            let mut names: Vec<_> = tags.iter().map(|t| t.name.as_str()).collect();
            names.sort();
            assert_eq!(names, expected);
        }
    }
}

/// A split booking beside its hold on both devices; `tagged`: the hold has its tag already.
fn split_beside_its_hold(tagged: bool) -> (Sync, Sync, Vec<String>) {
    let (mac, phone) = (Sync::enable_banking(), Sync::enable_banking());
    mac.fetch(vec![eb("R", -50_00)]);
    if tagged {
        mac.set_tags(HOLD, &["Urlaub"]);
    }
    mac.wait();
    mac.fetch(vec![eb("R", -50_00), booking("R", "2026-05-19", -50_00)]);
    mac.split("R", [-20_00, -30_00]);
    phone.merge(&mac);
    let parts = mac.parts("R");
    (mac, phone, parts)
}

/// As if all tags so far had been set 10 s earlier: what follows is later, whatever the clock does.
fn time_passes(devices: [&Sync; 2]) {
    for s in devices {
        let db = s.v.db().unwrap();
        for table in ["transactions", "transaction_splits", "hidden_part_tags"] {
            let sql = format!("UPDATE {table} SET tags_ms = tags_ms - 10000 WHERE tags_ms > 0");
            db.execute(&sql, []).unwrap();
        }
    }
}

/// Each part keeps a time of its own: editing one part here does not make the tags handed to the
/// other one newer than what was entered on another device.
#[test]
fn an_edit_of_one_part_does_not_beat_an_edit_of_the_other_on_another_device() {
    let (mac, phone, parts) = split_beside_its_hold(true);
    time_passes([&mac, &phone]);
    phone.set_part_tag("R", &parts[1], "Arbeit");
    time_passes([&mac, &phone]);
    mac.set_part_tag("R", &parts[0], "Privat");
    mac.fetch(vec![booking("R", "2026-05-19", -50_00)]);
    assert_eq!(mac.part_tags("R", &parts[0]), ["Privat", "Urlaub"]);
    assert_eq!(mac.part_tags("R", &parts[1]), ["Urlaub"]);
    mac.merge(&phone);
    phone.merge(&mac);
    for s in [&mac, &phone] {
        assert_eq!(s.part_tags("R", &parts[0]), ["Privat", "Urlaub"]);
        assert_eq!(s.part_tags("R", &parts[1]), ["Arbeit"]);
    }
    assert_eq!(phone.tags("R"), mac.tags("R"));
}

/// The other device has the part as it was before the hand-over: that state must not win.
#[test]
fn the_tags_of_the_hold_pass_the_stamp_of_an_edited_part() {
    // with equal stamps the tag's random uuid decides: several, so that one of them would win
    for tag in [
        "Arbeit", "Auto", "Haus", "Kind", "Privat", "Reise", "Sport", "Zoo",
    ] {
        let (mac, phone, parts) = split_beside_its_hold(true);
        time_passes([&mac, &phone]);
        mac.set_part_tag("R", &parts[0], tag);
        phone.merge(&mac);
        mac.fetch(vec![booking("R", "2026-05-19", -50_00)]);
        mac.merge(&phone);
        phone.merge(&mac);
        for s in [&mac, &phone] {
            let tags = s.part_tags("R", &parts[0]);
            assert_eq!(tags.len(), 2, "{tag}: {tags:?}");
        }
    }
}

/// The hold was tagged after the other device's edit of the part.
#[test]
fn later_tags_of_the_hold_beat_an_older_edit_of_a_part() {
    let (mac, phone, parts) = split_beside_its_hold(false);
    time_passes([&mac, &phone]);
    phone.set_part_tag("R", &parts[0], "Alt");
    time_passes([&mac, &phone]);
    mac.set_tags(HOLD, &["Urlaub"]);
    mac.fetch(vec![booking("R", "2026-05-19", -50_00)]);
    mac.merge(&phone);
    phone.merge(&mac);
    for s in [&mac, &phone] {
        assert_eq!(s.part_tags("R", &parts[0]), ["Urlaub"]);
    }
}

/// Both devices know the hold's tags before they see it being booked. A rule tags the booking on
/// one of them, or none does.
#[test]
fn two_devices_that_know_the_tags_of_the_hold_end_up_the_same() {
    for with_rules in [false, true] {
        let (mac, phone) = (Sync::enable_banking(), Sync::enable_banking());
        if with_rules {
            mac.tag_rule("0001", "Beide");
        }
        mac.fetch(vec![eb("R", -50_00)]);
        mac.set_tags(HOLD, &["Urlaub"]);
        phone.merge(&mac);
        let posted = || booking("R", "2026-05-19", -47_30);
        for s in [&mac, &phone] {
            s.wait();
            s.fetch(vec![eb("R", -50_00), posted()]);
        }
        time_passes([&mac, &phone]);
        for s in [&mac, &phone] {
            s.fetch(vec![posted()]);
        }
        mac.merge(&phone);
        phone.merge(&mac);
        let settled = mac.tags("R");
        assert!(settled.0.contains(&"Urlaub".into()), "{with_rules}");
        assert_eq!(settled.0.len(), 1 + usize::from(with_rules));
        assert_eq!(phone.tags("R"), settled, "{with_rules}");
        // nothing moves any more
        mac.merge(&phone);
        phone.merge(&mac);
        assert_eq!((mac.tags("R"), phone.tags("R")), (settled.clone(), settled));
    }
}

/// The hand-over is no new edit: what the user entered on the booking since wins.
#[test]
fn an_edit_of_the_booking_on_another_device_beats_the_older_tags_of_the_hold() {
    for edited in [false, true] {
        let (mac, phone) = (Sync::enable_banking(), Sync::enable_banking());
        mac.fetch(vec![eb("R", -50_00)]);
        mac.set_tags(HOLD, &["Urlaub"]);
        time_passes([&mac, &phone]);
        // the phone never heard of the hold
        phone.fetch(vec![booking("R", "2026-05-19", -47_30)]);
        if edited {
            phone.set_tags("R", &["Arbeit"]);
        }
        time_passes([&mac, &phone]);
        mac.fetch(vec![booking("R", "2026-05-19", -47_30)]);
        mac.merge(&phone);
        phone.merge(&mac);
        let expected = if edited { ["Arbeit"] } else { ["Urlaub"] };
        assert_eq!(mac.tags("R").0, expected);
        assert_eq!(phone.tags("R"), mac.tags("R"));
    }
}

/// A rule tagged the booking later than the user tagged the hold, and the other device already has that
/// state: the tags handed over must pass the rule's stamp, or the older state wins at the merge.
#[test]
fn the_tags_of_the_hold_pass_the_stamp_a_rule_left_on_the_booking() {
    let (mac, phone) = (Sync::enable_banking(), Sync::enable_banking());
    let posted = || booking("R", "2026-05-19", -47_30);
    mac.fetch(vec![eb("R", -50_00)]);
    mac.set_tags(HOLD, &["Urlaub"]);
    mac.wait();
    time_passes([&mac, &phone]);
    mac.tag_rule("MUSTERHANDEL", "Handel");
    mac.fetch(vec![eb("R", -50_00), posted()]);
    phone.merge(&mac);
    assert_eq!(phone.tags("R").0, ["Handel"]);
    mac.fetch(vec![posted()]);
    mac.merge(&phone);
    phone.merge(&mac);
    assert_eq!(mac.tags("R").0, ["Handel", "Urlaub"]);
    assert_eq!(phone.tags("R"), mac.tags("R"));
}

/// Known limit: a rule stamps its tags with the real time. On a device that does not know the hold's
/// tags yet it is later than the user's edit, and wins on both.
#[test]
fn known_limit_a_later_rule_on_another_device_beats_the_tags_of_the_hold() {
    for with_rule in [false, true] {
        let (mac, phone) = (Sync::enable_banking(), Sync::enable_banking());
        for s in [&mac, &phone] {
            if with_rule {
                s.tag_rule("MUSTERHANDEL", "Handel");
            }
            s.fetch(vec![eb("R", -50_00)]);
        }
        mac.set_tags(HOLD, &["Urlaub"]);
        time_passes([&mac, &phone]);
        // the rule's stamp on the Mac is passed by one, the phone's is later still
        mac.fetch(vec![booking("R", "2026-05-19", -47_30)]);
        time_passes([&mac, &phone]);
        phone.fetch(vec![booking("R", "2026-05-19", -47_30)]);
        mac.merge(&phone);
        phone.merge(&mac);
        let expected = if with_rule { ["Handel"] } else { ["Urlaub"] };
        assert_eq!(mac.tags("R").0, expected);
        assert_eq!(phone.tags("R").0, expected);
    }
}
