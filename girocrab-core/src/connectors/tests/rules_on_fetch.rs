//! Which bookings the rules, their tags and the loans' expressions look at after a fetch (#2957):
//! the ones it brought, not the whole vault. Invented data only.
use std::sync::Arc;

use super::super::persist::store_fetch;
use crate::connectors::*;
use crate::loans::LoanSetup;
use crate::models::*;
use crate::vault::Vault;

const SAVINGS_IBAN: &str = "DE00000000001000000002";
const SHOP_IBAN: &str = "DE00000000001000000003";

struct Fx {
    v: Arc<Vault>,
    conn: i64,
    groceries: i64,
    _dir: crate::test_support::TempDir,
}

fn fx() -> Fx {
    let dir = crate::test_support::TempDir::new("girocrab-rules-on-fetch");
    let path = dir.join("v.db").to_string_lossy().to_string();
    let v = Vault::open(path, vec![4u8; 32]).unwrap();
    let groceries = category(&v, "Groceries", "consumption");
    let conn = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    Fx {
        v,
        conn,
        groceries,
        _dir: dir,
    }
}

fn category(v: &Vault, name: &str, role: &str) -> i64 {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO categories(name, role) VALUES (?1, ?2)",
        [name, role],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn account(external_ref: &str, iban: &str) -> RemoteAccount {
    RemoteAccount {
        external_ref: external_ref.into(),
        name: external_ref.into(),
        owner: String::new(),
        iban: iban.into(),
        account_number: String::new(),
        currency: "EUR".into(),
        kind: AccountKind::Checking,
        balance_cents: 0,
        balance_date: "2026-05-20".into(),
    }
}

fn booking(account: &str, id: &str, day: u32, cents: i64, name: &str) -> RemoteTransaction {
    RemoteTransaction {
        account_ref: account.into(),
        external_id: id.into(),
        booking_date: format!("2026-05-{day:02}"),
        value_date: format!("2026-05-{day:02}"),
        amount_cents: cents,
        currency: "EUR".into(),
        counterparty: name.into(),
        ..Default::default()
    }
}

impl Fx {
    fn fetch(&self, transactions: &[&RemoteTransaction]) -> SyncSummary {
        let accounts = vec![
            account("giro", "DE00000000001000000001"),
            account("savings", SAVINGS_IBAN),
        ];
        self.fetch_as(ConnectorKind::Comdirect, self.conn, accounts, transactions)
    }

    fn fetch_as(
        &self,
        kind: ConnectorKind,
        conn: i64,
        accounts: Vec<RemoteAccount>,
        transactions: &[&RemoteTransaction],
    ) -> SyncSummary {
        let data = FetchResult {
            accounts,
            transactions: transactions.iter().map(|t| (*t).clone()).collect(),
            ..Default::default()
        };
        store_fetch(&self.v, kind, conn, data).unwrap()
    }

    /// Saves a rule without applying it.
    fn rule(&self, field: RuleField, kind: MatchKind, pattern: &str, cat: i64, tags: &[i64]) {
        let rule = Rule {
            id: 0,
            name: pattern.into(),
            category_id: cat,
            field,
            match_kind: kind,
            pattern: pattern.into(),
            case_sensitive: false,
            min_amount_cents: None,
            max_amount_cents: None,
            account_ids: vec![],
            priority: 0,
            enabled: true,
            match_count: 0,
            tag_ids: tags.to_vec(),
        };
        self.v.save_rule(rule).unwrap();
    }

    fn tag(&self) -> i64 {
        let tag = self.v.create_tag("Test".into(), "#808080".into());
        tag.unwrap().id
    }

    fn one<T: rusqlite::types::FromSql>(&self, sql: &str, external_id: &str) -> T {
        let db = self.v.db().unwrap();
        db.query_row(sql, [external_id], |r| r.get(0)).unwrap()
    }

    fn id(&self, external_id: &str) -> i64 {
        self.one(
            "SELECT id FROM transactions WHERE external_id = ?1 AND deleted_ms IS NULL",
            external_id,
        )
    }

    fn cat(&self, external_id: &str) -> Option<i64> {
        self.one(
            "SELECT category_id FROM transactions WHERE external_id = ?1 AND deleted_ms IS NULL",
            external_id,
        )
    }

    fn tags(&self, external_id: &str) -> i64 {
        self.one(
            "SELECT count(*) FROM transaction_tags WHERE transaction_id =
                 (SELECT id FROM transactions WHERE external_id = ?1 AND deleted_ms IS NULL)",
            external_id,
        )
    }
}

/// A rule saved without applying it files and tags what comes from now on. The bookings already
/// there wait for "apply all rules".
#[test]
fn rules_leave_stored_bookings_alone() {
    let f = fx();
    let old = booking("giro", "old", 1, -10_00, "Musterladen");
    let new = booking("giro", "new", 2, -20_00, "Musterladen");
    f.fetch(&[&old]);
    let tag = f.tag();
    f.rule(
        RuleField::Any,
        MatchKind::Keyword,
        "Musterladen",
        f.groceries,
        &[tag],
    );

    assert_eq!(f.fetch(&[&old, &new]).transactions_categorized, 1);
    assert_eq!([f.cat("old"), f.cat("new")], [None, Some(f.groceries)]);
    assert_eq!([f.tags("old"), f.tags("new")], [0, 1]);

    f.v.apply_rules(true).unwrap();
    assert_eq!(f.cat("old"), Some(f.groceries));
    assert_eq!(f.tags("old"), 1);
}

#[test]
fn a_category_removed_by_hand_stays_empty() {
    let f = fx();
    f.rule(
        RuleField::Any,
        MatchKind::Keyword,
        "Musterladen",
        f.groceries,
        &[],
    );
    let shop = booking("giro", "shop", 1, -10_00, "Musterladen");
    f.fetch(&[&shop]);
    assert_eq!(f.cat("shop"), Some(f.groceries));
    f.v.set_transaction_category(f.id("shop"), None).unwrap();
    assert_eq!(f.fetch(&[&shop]).transactions_categorized, 0);
    assert_eq!(f.cat("shop"), None);
}

/// A counter-booking rule (#3510) still reaches the side that was there first.
#[test]
fn the_first_side_of_a_transfer_follows_the_second() {
    let f = fx();
    let neutral = category(&f.v, "Transfers", "neutral");
    let tag = f.tag();
    f.rule(
        RuleField::Any,
        MatchKind::CounterBooking,
        "Umbuchung",
        neutral,
        &[tag],
    );
    let out = booking("giro", "out", 1, -500_00, "Umbuchung");
    let back = booking("savings", "back", 4, 500_00, "Gutschrift");
    f.fetch(&[&out]);
    assert_eq!(f.cat("out"), None);
    // saved without applying it: not for the bookings already there
    f.rule(
        RuleField::Any,
        MatchKind::Keyword,
        "Gutschrift|Musterladen",
        0,
        &[tag],
    );

    assert_eq!(f.fetch(&[&out, &back]).transactions_categorized, 2);
    assert_eq!([f.cat("out"), f.cat("back")], [Some(neutral); 2]);
    assert_eq!([f.tags("out"), f.tags("back")], [1, 1]);
}

/// The bank names the recipient only days later: until then no rule could know the booking.
#[test]
fn a_recipient_the_bank_adds_later_counts_as_new() {
    let f = fx();
    f.rule(
        RuleField::Any,
        MatchKind::Keyword,
        "Musterladen",
        f.groceries,
        &[],
    );
    f.fetch(&[&booking("giro", "debit", 1, -10_00, "")]);
    assert_eq!(f.cat("debit"), None);
    f.fetch(&[&booking("giro", "debit", 1, -10_00, "Musterladen")]);
    assert_eq!(f.cat("debit"), Some(f.groceries));
}

/// The imported row that stays takes over the IBAN of the untouched copy, so a rule for that
/// IBAN has to look at it: the copy's category goes with the copy.
#[test]
fn an_imported_row_that_replaces_its_copy_is_looked_at_again() {
    let f = fx();
    let mut shop = booking("giro", "shop", 1, -10_00, "Musterladen");
    shop.counterparty_iban = SHOP_IBAN.into();
    f.rule(
        RuleField::CounterpartyIban,
        MatchKind::Keyword,
        SHOP_IBAN,
        f.groceries,
        &[],
    );
    f.fetch(&[&shop]);
    assert_eq!(f.cat("shop"), Some(f.groceries));
    f.v.db()
        .unwrap()
        .execute(
            "INSERT INTO transactions(account_id, external_id, import_fp, booking_date, value_date,
                     amount_cents, currency, counterparty)
             SELECT account_id, 'mm-1', 'fp', booking_date, value_date, amount_cents, currency, counterparty
               FROM transactions WHERE external_id = 'shop'",
            [],
        )
        .unwrap();
    let imported = f.id("mm-1");

    f.fetch(&[&shop]);
    assert_eq!(f.id("shop"), imported, "the imported row stays");
    assert_eq!(f.cat("shop"), Some(f.groceries));
}

/// A deleted booking the bank delivers again (#2502) is back in the list, and so are the rules.
#[test]
fn a_booking_that_comes_back_counts_as_new() {
    let f = fx();
    let shop = booking("giro", "shop", 1, -10_00, "Musterladen");
    f.fetch(&[&shop]);
    f.v.delete_bookings(vec![f.id("shop")]).unwrap();
    f.rule(
        RuleField::Any,
        MatchKind::Keyword,
        "Musterladen",
        f.groceries,
        &[],
    );
    f.fetch(&[&shop]);
    assert_eq!(f.cat("shop"), Some(f.groceries));
}

/// A loan's expression links the new payment only, and the plan's balance follows it.
#[test]
fn a_loan_expression_links_new_payments_only() {
    let f = fx();
    let old = booking("giro", "old", 1, -100_00, "Musterkredit");
    let new = booking("giro", "new", 15, -100_00, "Musterkredit");
    f.fetch(&[&old]);
    let loan =
        f.v.create_manual_loan(LoanSetup {
            name: "Kredit".into(),
            original_cents: Some(5_000_00),
            anchor_date: "2026-04-30".into(),
            anchor_balance_cents: 1_000_00,
            interest_rate_ppm: Some(0),
            match_expr: "Musterkredit".into(),
        })
        .unwrap();
    let balance = || {
        let accounts = f.v.list_accounts().unwrap();
        accounts
            .iter()
            .find(|a| a.id == loan)
            .unwrap()
            .balance_cents
    };
    assert_eq!(balance(), -900_00, "saving the loan links what is there");
    // unlinked behind the app's back, as an account that was archived at the time would be
    f.v.db()
        .unwrap()
        .execute("DELETE FROM loan_links", [])
        .unwrap();

    f.fetch(&[&old, &new]);
    let linked: i64 = f.one(
        "SELECT count(*) FROM loan_links l JOIN transactions t ON t.id = l.transaction_id
          WHERE t.external_id = ?1",
        "new",
    );
    assert_eq!(linked, 1);
    let all: i64 = f.one("SELECT count(*) FROM loan_links WHERE ?1 = ''", "");
    assert_eq!(all, 1, "the stored payment stays unlinked");
    assert_eq!(balance(), -900_00);
}

/// The credit Trade Republic leaves out is added after the bookings of the fetch.
#[test]
fn an_added_saveback_credit_is_new() {
    let f = fx();
    let kind = ConnectorKind::TradeRepublic;
    let conn =
        f.v.add_bank_connection(kind, String::new(), "login".into())
            .unwrap();
    f.rule(
        RuleField::Any,
        MatchKind::Keyword,
        "Saveback",
        f.groceries,
        &[],
    );
    let mut purchase = booking("tr:cash", "sb-1", 2, -5_47, "Global ETF");
    purchase.purpose = "Saveback".into();
    purchase.booking_text = "Saveback".into();
    let summary = f.fetch_as(kind, conn, vec![account("tr:cash", "")], &[&purchase]);
    assert_eq!(summary.transactions_imported, 2);
    assert_eq!(f.cat("tr:saveback-credit:sb-1"), Some(f.groceries));
}

/// A card portal names the card of a stored booking only later (#243).
#[test]
fn a_card_named_later_counts_as_new() {
    let f = fx();
    let kind = ConnectorKind::AmericanExpress;
    let conn =
        f.v.add_bank_connection(kind, String::new(), "login".into())
            .unwrap();
    f.rule(
        RuleField::BookingText,
        MatchKind::Keyword,
        "Erika",
        f.groceries,
        &[],
    );
    let mut shop = booking("card", "shop", 1, -10_00, "Musterladen");
    shop.booking_text = "Kartenumsatz".into();
    f.fetch_as(kind, conn, vec![account("card", "")], &[&shop]);
    assert_eq!(f.cat("shop"), None);
    shop.booking_text = "Kartenumsatz · Erika Mustermann".into();
    f.fetch_as(kind, conn, vec![account("card", "")], &[&shop]);
    assert_eq!(f.cat("shop"), Some(f.groceries));
}

/// The repair of old tax duplicates also reaches bookings the fetch no longer lists.
#[test]
fn an_imported_tax_row_that_replaces_its_copy_is_looked_at_again() {
    let f = fx();
    let kind = ConnectorKind::FordMoney;
    let conn =
        f.v.add_bank_connection(kind, String::new(), "login".into())
            .unwrap();
    f.rule(
        RuleField::Any,
        MatchKind::Keyword,
        "Kap.ertr|Kapitalertrag",
        f.groceries,
        &[],
    );
    let mut tax = booking("savings", "tax", 1, -10_00, "");
    tax.purpose = "Kap.ertr.st1".into();
    f.fetch_as(kind, conn, vec![account("savings", "")], &[&tax]);
    assert_eq!(f.cat("tax"), Some(f.groceries));
    f.v.db()
        .unwrap()
        .execute(
            "INSERT INTO transactions(account_id, external_id, import_fp, booking_date, value_date,
                     amount_cents, currency, purpose)
             SELECT account_id, 'mm-1', 'fp', booking_date, value_date, amount_cents, currency,
                    'Kapitalertragsteuer'
               FROM transactions WHERE external_id = 'tax'",
            [],
        )
        .unwrap();
    let imported = f.id("mm-1");

    f.fetch_as(kind, conn, vec![account("savings", "")], &[]);
    assert_eq!(f.id("tax"), imported, "the imported row stays");
    assert_eq!(f.cat("tax"), Some(f.groceries));
}
