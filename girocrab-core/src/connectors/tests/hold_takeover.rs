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
    hold_prefix: &'static str,
    _dir: crate::test_support::TempDir,
}

impl Sync {
    fn new() -> Self {
        let dir = crate::test_support::TempDir::new("girocrab-hold-takeover");
        let path = dir.join("v.db").to_string_lossy().to_string();
        let v = Vault::open(path, vec![4u8; 32]).unwrap();
        v.seed_starter_categories().unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
            .unwrap();
        Self {
            v,
            conn,
            hold_prefix: "pending-hold-comdirect-",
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
        store_fetch(&self.v, ConnectorKind::Comdirect, self.conn, data).unwrap();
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

    fn tag(&self, external_id: &str, name: &str) {
        let tag = self.v.create_tag(name.into(), String::new()).unwrap().id;
        self.v
            .set_booking_tags(self.id(external_id), vec![tag])
            .unwrap();
    }

    fn tags(&self, external_id: &str) -> Vec<String> {
        let db = self.v.db().unwrap();
        let mut q = db
            .prepare(
                "SELECT g.name FROM transaction_tags x JOIN tags g ON g.id = x.tag_id
                   JOIN transactions t ON t.id = x.transaction_id
                  WHERE t.external_id = ?1 ORDER BY 1",
            )
            .unwrap();
        q.query_map([external_id], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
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

/// Tags alone count as an entry too.
#[test]
fn the_booking_takes_over_the_tags_of_its_hold() {
    let s = Sync::new();
    s.fetch(vec![hold("a", -26_44)]);
    s.tag("pending-hold-comdirect-a", "Reise");
    s.fetch(vec![booking("REF-1", "2026-05-19", -26_44)]);
    assert_eq!(s.tags("REF-1"), ["Reise"]);
}

/// A hotel or petrol station books another amount than it reserved (#4045). With the bank's
/// reference on both there is no doubt that they are one payment.
#[test]
fn a_booking_with_the_reference_of_its_hold_takes_over_whatever_the_amount() {
    for (cents, taken) in [(-47_30, true), (-50_00, true), (47_30, false)] {
        let mut s = Sync::new();
        s.hold_prefix = "pending-hold-eb-";
        let open = |reference: &str| RemoteTransaction {
            external_id: format!("pending-hold-eb-{reference}"),
            ..hold("", -50_00)
        };
        // a second open payment of the same amount must not matter
        s.fetch(vec![open("R"), open("S")]);
        s.categorise("pending-hold-eb-R", "Hotel");
        s.tag("pending-hold-eb-R", "Reise");
        s.fetch(vec![booking("R", "2026-05-29", cents)]);
        assert_eq!(s.live(), ["R"], "{cents}: one booking, no hold left");
        let (category, note) = if taken {
            (Some(s.chosen()), "Hotel")
        } else {
            (None, "")
        };
        assert_eq!(s.entries("R"), (category, note.into()), "{cents}");
        assert_eq!(!s.tags("R").is_empty(), taken, "{cents}");
    }
}
