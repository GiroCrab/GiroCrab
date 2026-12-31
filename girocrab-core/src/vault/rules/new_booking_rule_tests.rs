//! Which bookings the rules, their tags and the loans' expressions look at when a step other than a
//! fetch brings bookings (#2957): only the ones it brought. The fetch is in
//! `connectors/tests/rules_on_fetch.rs`, the database import in its own tests. Invented data only.
use std::sync::Arc;

use rusqlite::params;

use crate::loans::LoanSetup;
use crate::models::*;
use crate::offline::ManualBookingSetup;
use crate::savings::{SavingsInterval, SavingsSetup};
use crate::vault::Vault;

struct Fx {
    v: Arc<Vault>,
    giro: i64,
    groceries: i64,
    loan: i64,
    /// The user removed the category and the tag the rule gave it.
    cleared: i64,
    /// Fits the rule and the loan's expression, but nobody applied them.
    waiting: i64,
    _dir: crate::test_support::TempDir,
}

fn fx() -> Fx {
    let (_dir, v) = crate::test_support::open("new-booking-rules");
    let giro = v
        .create_offline_account("Giro".into(), AccountKind::Checking, "EUR".into(), 500_00)
        .unwrap();
    let loan = v
        .create_manual_loan(LoanSetup {
            name: "Kredit".into(),
            original_cents: Some(5_000_00),
            anchor_date: "2020-01-01".into(),
            anchor_balance_cents: 1_000_00,
            interest_rate_ppm: Some(0),
            match_expr: "Musterkredit".into(),
        })
        .unwrap();
    let tag = v.create_tag("Test".into(), "#808080".into()).unwrap().id;
    let mut f = Fx {
        groceries: category(&v, "Groceries"),
        v,
        giro,
        loan,
        cleared: 0,
        waiting: 0,
        _dir,
    };
    f.cleared = f.stored("cleared", "");
    f.rule(f.groceries, "Musterladen|Zinsgutschrift", None, &[tag]);
    f.v.apply_rules(true).unwrap();
    assert_eq!(f.state(f.cleared), (Some(f.groceries), 1));
    f.clear(f.cleared);
    f.waiting = f.stored("waiting", "Musterkredit");
    f
}

fn category(v: &Vault, name: &str) -> i64 {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO categories(name, role) VALUES (?1, 'consumption')",
        [name],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn manual(cents: i64, name: &str, purpose: &str) -> ManualBookingSetup {
    ManualBookingSetup {
        booking_date: "2026-05-10".into(),
        amount_cents: cents,
        counterparty: name.into(),
        purpose: purpose.into(),
        category_id: None,
        note: String::new(),
    }
}

impl Fx {
    /// A booking of 10 € at the shop that is there without any rule run.
    fn stored(&self, id: &str, purpose: &str) -> i64 {
        let db = self.v.db().unwrap();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, currency, counterparty, purpose)
             VALUES (?1, ?2, '2026-05-01', -1000, 'EUR', 'Musterladen', ?3)",
            params![self.giro, id, purpose],
        )
        .unwrap();
        db.last_insert_rowid()
    }

    /// Saves a rule without applying it. A pattern with a colon is an expression.
    fn rule(&self, category_id: i64, pattern: &str, min: Option<i64>, tags: &[i64]) -> i64 {
        let rule = Rule {
            id: 0,
            name: pattern.into(),
            category_id,
            field: RuleField::Any,
            match_kind: if pattern.contains(':') {
                MatchKind::Expression
            } else {
                MatchKind::Keyword
            },
            pattern: pattern.into(),
            case_sensitive: false,
            min_amount_cents: min,
            max_amount_cents: None,
            account_ids: vec![],
            priority: 0,
            enabled: true,
            match_count: 0,
            tag_ids: tags.to_vec(),
        };
        self.v.save_rule(rule).unwrap()
    }

    /// Removes category and tags by hand.
    fn clear(&self, id: i64) {
        self.v.set_transaction_category(id, None).unwrap();
        self.v.set_booking_tags(id, vec![]).unwrap();
    }

    fn one<T: rusqlite::types::FromSql>(&self, sql: &str, value: i64) -> T {
        let db = self.v.db().unwrap();
        db.query_row(sql, [value], |r| r.get(0)).unwrap()
    }

    /// Category and number of tags.
    fn state(&self, id: i64) -> (Option<i64>, i64) {
        (
            self.one("SELECT category_id FROM transactions WHERE id = ?1", id),
            self.one(
                "SELECT count(*) FROM transaction_tags WHERE transaction_id = ?1",
                id,
            ),
        )
    }

    fn balance(&self, account: i64) -> i64 {
        self.one("SELECT balance_cents FROM accounts WHERE id = ?1", account)
    }

    /// The step brought `new`, which pays 5 € into the loan if `linked`.
    fn check(&self, new: i64, linked: bool) {
        assert_eq!(self.state(new), (Some(self.groceries), 1), "new");
        assert_eq!(self.state(self.cleared), (None, 0), "removed by hand");
        assert_eq!(self.state(self.waiting), (None, 0), "never applied");
        let links = self.v.list_loan_links().unwrap();
        let links: Vec<i64> = links.iter().map(|l| l.transaction_id).collect();
        assert_eq!(links, if linked { vec![new] } else { vec![] });
        let paid = if linked { 5_00 } else { 0 };
        assert_eq!(self.balance(self.loan), -1_000_00 + paid);
        // the two stored bookings and the new one
        assert_eq!(self.balance(self.giro), 500_00 - 20_00 - paid);
    }
}

#[test]
fn a_booking_entered_by_hand() {
    let f = fx();
    let booking = manual(-5_00, "Musterladen", "Musterkredit");
    let new = f.v.save_manual_booking(f.giro, None, booking).unwrap();
    f.check(new, true);
    // asked for, the rules reach every booking without a category
    f.v.apply_rules(true).unwrap();
    assert_eq!(f.state(f.waiting), (Some(f.groceries), 1));
    assert_eq!(f.v.list_loan_links().unwrap().len(), 2);
}

#[test]
fn an_interest_credit() {
    let f = fx();
    let setup = SavingsSetup {
        rate_ppm: 20_000,
        interval: SavingsInterval::Yearly,
        start_date: "2024-01-01".into(),
    };
    let savings =
        f.v.create_savings_account("Tagesgeld".into(), "EUR".into(), 1_000_00, setup)
            .unwrap();
    let credit = f.one(
        "SELECT min(id) FROM transactions WHERE account_id = ?1",
        savings,
    );
    f.check(credit, false);
    let credits: i64 = f.one(
        "SELECT sum(amount_cents) FROM transactions WHERE account_id = ?1",
        savings,
    );
    assert_eq!(f.balance(savings), 1_000_00 + credits);
}

#[test]
fn a_transfer_just_sent() {
    let f = fx();
    let job = crate::connectors::TransferJob {
        source_iban: String::new(),
        source_owner: String::new(),
        recipient_name: "Musterladen".into(),
        recipient_iban: "DE00000000001000000003".into(),
        recipient_bic: None,
        amount_cents: 5_00,
        purpose: "Musterkredit".into(),
        instant: false,
        execution_date: None,
        end_to_end_id: "E2E".into(),
    };
    f.v.record_pending_transfer(f.giro, &job, "Überweisung (vorgemerkt)")
        .unwrap();
    let new = f.one(
        "SELECT id FROM transactions WHERE account_id = ?1 AND external_id LIKE 'pending-%'",
        f.giro,
    );
    f.check(new, true);
}

#[test]
fn a_file_import() {
    let f = fx();
    let import = || {
        let csv = "Datum;Name;Verwendungszweck;Betrag\n10.05.2026;Musterladen;Musterkredit;-5,00\n";
        f.v.import_moneymoney_data(csv.into(), "a.csv".into(), Some(f.giro), true, true)
            .unwrap()
    };
    assert_eq!(import().imported, 1);
    let new = f.one(
        "SELECT id FROM transactions WHERE account_id = ?1 AND external_id LIKE 'mm-%'",
        f.giro,
    );
    f.check(new, true);
    // the same file again finds the booking there and leaves it to the user
    f.clear(new);
    assert_eq!(import().duplicates, 1);
    assert_eq!(f.state(new), (None, 0));
}

/// The case from the issue, with bookings entered by hand only.
#[test]
fn a_category_removed_by_hand_does_not_come_back_with_the_next_booking() {
    let f = fx();
    let save = |id, booking| f.v.save_manual_booking(f.giro, id, booking).unwrap();
    let shop = save(None, manual(-5_00, "Musterladen", ""));
    assert_eq!(f.state(shop), (Some(f.groceries), 1));
    f.clear(shop);
    save(None, manual(-3_00, "Kiosk", ""));
    assert_eq!(f.state(shop), (None, 0));
    // nor with an edit of its text, or when it is removed in the editor
    save(Some(shop), manual(-5_00, "Musterladen Mitte", ""));
    assert_eq!(f.state(shop), (None, 0));
    let mut other = manual(-7_00, "Musterladen", "");
    let id = save(None, other.clone());
    assert_eq!(f.state(id).0, Some(f.groceries));
    other.category_id = None;
    save(Some(id), other);
    assert_eq!(f.state(id).0, None);
}

/// Rules can match amounts: a new amount is looked at again, but a removed category stays removed.
#[test]
fn a_new_amount_is_evaluated_again() {
    let f = fx();
    let save = |id, cents, category_id| {
        let mut booking = manual(cents, "Kiosk", "");
        booking.category_id = category_id;
        let id = f.v.save_manual_booking(f.giro, id, booking).unwrap();
        (id, f.state(id).0)
    };
    let (applied, _) = save(None, 10_00, None);
    let (small, large) = (category(&f.v, "Small"), category(&f.v, "Large"));
    f.rule(large, "Kiosk", Some(20_00), &[]);
    let rule = f.rule(small, "Kiosk", Some(5_00), &[]);
    // a rule the user applied leaves a time on the booking, like an edit
    assert_eq!(f.v.apply_rule(rule, true).unwrap(), 1);
    assert_eq!(save(Some(applied), 30_00, Some(small)).1, Some(large));

    let (kiosk, category) = save(None, 1_00, None);
    assert_eq!(category, None, "no rule fits");
    assert_eq!(save(Some(kiosk), 10_00, None).1, Some(small));

    f.v.set_transaction_category(kiosk, None).unwrap();
    assert_eq!(save(Some(kiosk), 30_00, None).1, None);
}

/// A category removed by hand says nothing about the loan link and the tags: a new amount still
/// brings them.
#[test]
fn a_new_amount_without_a_category_still_links_and_tags() {
    let f = fx();
    let loan = LoanSetup {
        name: "Raten".into(),
        original_cents: None,
        anchor_date: "2020-01-01".into(),
        anchor_balance_cents: 1_000_00,
        interest_rate_ppm: Some(0),
        match_expr: "Kiosk amount<-20".into(),
    };
    let loan = f.v.create_manual_loan(loan).unwrap();
    let tag = f.v.create_tag("Rate".into(), "#808080".into()).unwrap().id;
    let booking = |cents| manual(cents, "Kiosk", "");
    let id = f.v.save_manual_booking(f.giro, None, booking(-10_00));
    let id = id.unwrap();
    f.v.set_transaction_category(id, Some(f.groceries)).unwrap();
    f.v.set_transaction_category(id, None).unwrap();
    f.rule(f.groceries, "Kiosk", None, &[tag]);

    f.v.save_manual_booking(f.giro, Some(id), booking(-30_00))
        .unwrap();
    assert_eq!(f.state(id), (None, 1));
    assert_eq!(f.balance(loan), -970_00);
}

/// Rules can match notes: a note an import fills in is looked at like a completed purpose.
#[test]
fn a_note_filled_in_by_an_import() {
    let f = fx();
    let tag = f.v.create_tag("Reise".into(), "#808080".into()).unwrap().id;
    f.rule(f.groceries, "comment:Urlaub", None, &[tag]);
    let import = |notes| {
        let csv = "Datum;Name;Verwendungszweck;Betrag;Notiz\n\
                   10.05.2026;Kiosk;Eis;-5,00;Urlaub\n11.05.2026;Kiosk;Saft;-6,00;Urlaub\n";
        f.v.import_moneymoney_data(csv.into(), "a.csv".into(), Some(f.giro), true, notes)
            .unwrap()
    };
    assert_eq!(import(false).imported, 2);
    let id = |cents| f.one("SELECT id FROM transactions WHERE amount_cents = ?1", cents);
    let (open, cleared) = (id(-5_00), id(-6_00));
    f.v.set_transaction_category(cleared, Some(f.groceries))
        .unwrap();
    f.v.set_transaction_category(cleared, None).unwrap();

    assert_eq!(import(true).duplicates, 2);
    assert_eq!(f.state(open), (Some(f.groceries), 1));
    assert_eq!(f.state(cleared), (None, 1));
}

/// A rule the user applied leaves a time on the booking. When a new amount drops its category,
/// nobody removed it by hand: the next amount may bring it again.
#[test]
fn a_category_lost_to_an_amount_may_come_back() {
    let f = fx();
    let save = |id, cents, category_id| {
        let setup = ManualBookingSetup {
            category_id,
            ..manual(cents, "Kiosk", "")
        };
        let id = f.v.save_manual_booking(f.giro, id, setup).unwrap();
        (id, f.state(id).0)
    };
    let (kiosk, _) = save(None, 10_00, None);
    let large = category(&f.v, "Large");
    let rule = f.rule(large, "Kiosk", Some(5_00), &[]);
    assert_eq!(f.v.apply_rule(rule, true).unwrap(), 1);
    assert_eq!(save(Some(kiosk), 1_00, Some(large)).1, None);
    assert_eq!(save(Some(kiosk), 10_00, None).1, Some(large));
    // removed by hand: it stays away
    assert_eq!(save(Some(kiosk), 10_00, None).1, None);
    assert_eq!(save(Some(kiosk), 20_00, None).1, None);
}
