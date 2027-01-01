use std::cell::Cell;
use std::collections::HashSet;
use std::sync::Arc;

use rusqlite::params;

use crate::models::*;
use crate::test_support::TempDir;
use crate::vault::Vault;

const GIRO: &str = "DE89370400440532013000";
const SAVINGS: &str = "DE75512108001245126199";
const FOREIGN: &str = "DE12500105170648489890";

struct Fx {
    _d: TempDir,
    v: Arc<Vault>,
    giro: i64,
    savings: i64,
    cash: i64,
    paypal: i64,
    card: i64,
    transfers: i64,
    paypal_transfers: i64,
    coffee: i64,
    rule: i64,
    /// The bookings added since the last `run`.
    new: Cell<HashSet<i64>>,
}

fn fx() -> Fx {
    let d = TempDir::new("counter-rule");
    let v = Vault::open(d.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
    let db = v.db().unwrap();
    db.execute("INSERT INTO account_groups(name) VALUES ('G')", [])
        .unwrap();
    let group = db.last_insert_rowid();
    let account = |name: &str, kind: &str, iban: &str| {
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, kind, iban) VALUES (?1, ?2, ?2, ?3, ?4)",
            params![group, name, kind, iban],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    let category = |name: &str, role: &str| {
        db.execute(
            "INSERT INTO categories(name, role) VALUES (?1, ?2)",
            params![name, role],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    let (giro, savings) = (
        account("Giro", "checking", GIRO),
        account("Tagesgeld", "savings", SAVINGS),
    );
    let (cash, paypal, card) = (
        account("Bargeld", "cash", ""),
        account("PayPal", "payment_service", ""),
        account("Visa", "credit_card", ""),
    );
    let transfers = category("Umbuchungen", "neutral");
    let paypal_transfers = category("Umbuchung PayPal", "neutral");
    let coffee = category("Kaffee", "consumption");
    let rule = insert_rule(
        &db,
        "counter_booking",
        "umbuchung|einzahlung",
        transfers,
        100,
    );
    drop(db);
    Fx {
        _d: d,
        v,
        giro,
        savings,
        cash,
        paypal,
        card,
        transfers,
        paypal_transfers,
        coffee,
        rule,
        new: Cell::default(),
    }
}

fn insert_rule(db: &rusqlite::Connection, kind: &str, pattern: &str, cat: i64, prio: i32) -> i64 {
    db.execute(
        "INSERT INTO rules(name, category_id, field, match_kind, pattern, priority) VALUES (?2, ?3, 'any', ?1, ?2, ?4)",
        params![kind, pattern, cat, prio],
    )
    .unwrap();
    db.last_insert_rowid()
}

impl Fx {
    /// A booking in March 2026.
    fn add(&self, account: i64, day: u32, cents: i64, text: &str, iban: &str) -> i64 {
        let db = self.v.db().unwrap();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose, counterparty_iban, category_source)
             VALUES (?1, 'x' || (SELECT count(*) FROM transactions), ?2, ?3, '', ?4, ?5, 'none')",
            params![account, format!("2026-03-{day:02}"), cents, text, iban],
        )
        .unwrap();
        let id = db.last_insert_rowid();
        let mut new = self.new.take();
        new.insert(id);
        self.new.set(new);
        id
    }

    fn set_manual(&self, id: i64, cat: i64) {
        self.v
            .db()
            .unwrap()
            .execute(
                "UPDATE transactions SET category_id = ?2, category_source = 'manual', rule_id = NULL WHERE id = ?1",
                params![id, cat],
            )
            .unwrap();
    }

    fn rule(&self, pattern: &str, cat: i64, prio: i32) -> i64 {
        insert_rule(&self.v.db().unwrap(), "keyword", pattern, cat, prio)
    }

    /// A rule of this kind before the general one, only for the savings account.
    fn special_rule_for_savings(&self) {
        let db = self.v.db().unwrap();
        let special = insert_rule(
            &db,
            "counter_booking",
            "umbuchung",
            self.paypal_transfers,
            1,
        );
        db.execute(
            "UPDATE rules SET account_id = ?1 WHERE id = ?2",
            [self.savings, special],
        )
        .unwrap();
        crate::rules::store_rule_accounts(&db, special, &[self.savings]).unwrap();
    }

    fn cat(&self, id: i64) -> Option<i64> {
        self.v
            .db()
            .unwrap()
            .query_row(
                "SELECT category_id FROM transactions WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap()
    }

    /// As after a fetch that brought the bookings added since the last run (#2957). A second run
    /// and a full one must leave the result alone.
    fn run(&self) {
        let new = self.new.take();
        Vault::apply_rules_to_new(&self.v.db().unwrap(), &new).unwrap();
        assert_eq!(self.v.apply_rules(true).unwrap(), 0, "second run");
        assert_eq!(self.v.apply_rules(false).unwrap(), 0, "full run");
    }
}

#[test]
fn own_iban_is_enough() {
    let f = fx();
    let out = f.add(f.giro, 2, -500_00, "Rücklage", SAVINGS);
    let own_only = f.add(f.giro, 20, -70_00, "Rücklage", SAVINGS);
    let foreign = f.add(f.giro, 2, -30_00, "Miete", FOREIGN);
    f.run();
    assert_eq!(f.cat(out), Some(f.transfers));
    assert_eq!(f.cat(own_only), Some(f.transfers));
    assert_eq!(f.cat(foreign), None);
}

/// The side without the evidence follows, also when it arrives later.
#[test]
fn both_sides_are_assigned() {
    for (text, iban) in [("Umbuchung", ""), ("Rücklage", SAVINGS)] {
        for together in [true, false] {
            let f = fx();
            let out = f.add(f.giro, 2, -500_00, text, iban);
            if !together {
                f.run();
            }
            let back = f.add(f.savings, 5, 500_00, "Gutschrift", "");
            f.run();
            for id in [out, back] {
                assert_eq!(f.cat(id), Some(f.transfers), "{text} {together}");
            }
        }
    }
}

#[test]
fn one_piece_of_evidence_is_not_enough() {
    let f = fx();
    let word = f.add(f.giro, 2, -500_00, "Umbuchung", "");
    let ticket = f.add(f.giro, 10, -15_00, "Konzertticket", "");
    let pocket_money = f.add(f.cash, 11, 15_00, "Taschengeld", "");
    // outside the window, and in another currency
    let (early, late) = (
        f.add(f.giro, 14, -80_00, "Umbuchung", ""),
        f.add(f.cash, 18, 80_00, "", ""),
    );
    let (eur, usd) = (
        f.add(f.giro, 24, -90_00, "Umbuchung", ""),
        f.add(f.cash, 24, 90_00, "", ""),
    );
    f.v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET currency = 'USD' WHERE id = ?1",
            [usd],
        )
        .unwrap();
    f.run();
    for id in [word, ticket, pocket_money, early, late, eur, usd] {
        assert_eq!(f.cat(id), None);
    }
}

#[test]
fn ambiguous_counter_bookings_stay_open() {
    let f = fx();
    let out = f.add(f.giro, 2, -50_00, "Umbuchung", "");
    let one = f.add(f.savings, 3, 50_00, "", "");
    let two = f.add(f.cash, 3, 50_00, "", "");
    f.run();
    for id in [out, one, two] {
        assert_eq!(f.cat(id), None);
    }
    // the own IBAN names the account, so only one of them is left
    let out = f.add(f.giro, 12, -50_00, "", SAVINGS);
    let one = f.add(f.savings, 13, 50_00, "", "");
    let two = f.add(f.cash, 13, 50_00, "", "");
    f.run();
    assert_eq!(
        [f.cat(out), f.cat(one), f.cat(two)],
        [Some(f.transfers), Some(f.transfers), None]
    );
}

/// A counter booking that already belongs to another transfer is no free choice.
#[test]
fn a_settled_pair_takes_no_third_booking() {
    let f = fx();
    let out = f.add(f.giro, 2, -50_00, "", "");
    let back = f.add(f.savings, 3, 50_00, "", "");
    f.set_manual(out, f.transfers);
    f.set_manual(back, f.transfers);
    let third = f.add(f.cash, 4, -50_00, "Umbuchung", "");
    f.run();
    assert_eq!(f.cat(third), None);
}

/// Neutral by hand on one side: the other gets the same category, not the rule's.
#[test]
fn takes_the_neutral_category_of_the_other_side() {
    let f = fx();
    let out = f.add(f.giro, 2, -20_00, "Abbuchung", "");
    let back = f.add(f.cash, 2, 20_00, "", "");
    f.set_manual(out, f.paypal_transfers);
    f.run();
    assert_eq!(f.cat(back), Some(f.paypal_transfers));
    assert_eq!(f.cat(out), Some(f.paypal_transfers));
    assert_eq!(f.v.apply_rule(f.rule, true).unwrap(), 0);
    assert_eq!(f.v.apply_rule(f.rule, false).unwrap(), 0);
}

/// The coffee fund of ADR 0003: an earlier rule files the payment, so the receipt is left
/// alone, whichever booking comes first and also when they arrive in separate fetches.
#[test]
fn coffee_fund_is_left_alone_in_any_order() {
    for payment_first in [true, false] {
        for together in [true, false] {
            let f = fx();
            f.rule("kasse", f.coffee, 1);
            let pay = || f.add(f.giro, 2, -10_00, "Kasse", SAVINGS);
            let receive = || f.add(f.savings, 2, 10_00, "Einzahlung", GIRO);
            let settle = || {
                if !together {
                    f.v.apply_rules(true).unwrap();
                }
            };
            let (paid, received) = if payment_first {
                let p = pay();
                settle();
                (p, receive())
            } else {
                let r = receive();
                settle();
                (pay(), r)
            };
            f.run();
            assert_eq!(f.cat(paid), Some(f.coffee));
            assert_eq!(f.cat(received), None, "{payment_first} {together}");
        }
    }
}

/// Changing one side by hand gives the other back; a manual category is never touched.
#[test]
fn manual_category_wins_and_releases_the_other_side() {
    let f = fx();
    let out = f.add(f.giro, 2, -500_00, "Umbuchung", "");
    let back = f.add(f.savings, 2, 500_00, "", "");
    f.run();
    assert_eq!(f.cat(back), Some(f.transfers));
    f.set_manual(out, f.coffee);
    f.run();
    assert_eq!([f.cat(out), f.cat(back)], [Some(f.coffee), None]);
    assert_eq!(f.v.apply_rule(f.rule, false).unwrap(), 0);
    assert_eq!(f.cat(out), Some(f.coffee));
}

/// A category removed by hand stays removed when other bookings arrive (#2957).
#[test]
fn a_removed_category_does_not_come_back_with_other_bookings() {
    let f = fx();
    let out = f.add(f.giro, 2, -500_00, "Umbuchung", "");
    let back = f.add(f.savings, 2, 500_00, "", "");
    f.run();
    f.v.set_transaction_category(out, None).unwrap();
    let other = f.add(f.giro, 20, -7_00, "Kiosk", "");
    Vault::apply_rules_to_new(&f.v.db().unwrap(), &HashSet::from([other])).unwrap();
    assert_eq!([f.cat(out), f.cat(back)], [None, Some(f.transfers)]);
}

/// A booking entered by hand without a category still follows its other side: nobody removed one.
#[test]
fn a_booking_entered_by_hand_follows_the_other_side() {
    let f = fx();
    let setup = crate::offline::ManualBookingSetup {
        booking_date: "2026-03-02".into(),
        amount_cents: 50_00,
        counterparty: "Geldautomat".into(),
        purpose: String::new(),
        category_id: None,
        note: String::new(),
    };
    let cash = f.v.save_manual_booking(f.cash, None, setup).unwrap();
    assert_eq!(f.cat(cash), None);
    let out = f.add(f.giro, 3, -50_00, "Umbuchung", "");
    f.run();
    assert_eq!([f.cat(out), f.cat(cash)], [Some(f.transfers); 2]);
}

/// A category chosen in the editor gives the other side back at once.
#[test]
fn a_category_chosen_in_the_editor_releases_the_other_side() {
    let f = fx();
    let mut setup = crate::offline::ManualBookingSetup {
        booking_date: "2026-03-02".into(),
        amount_cents: 50_00,
        counterparty: "Geldautomat".into(),
        purpose: String::new(),
        category_id: None,
        note: String::new(),
    };
    let save = |id, setup| f.v.save_manual_booking(f.cash, id, setup).unwrap();
    let cash = save(None, setup.clone());
    let out = f.add(f.giro, 3, -50_00, "Umbuchung", "");
    f.run();
    assert_eq!([f.cat(out), f.cat(cash)], [Some(f.transfers); 2]);
    setup.category_id = Some(f.coffee);
    save(Some(cash), setup);
    assert_eq!([f.cat(out), f.cat(cash)], [None, Some(f.coffee)]);
}

/// An ordinary rule in the list: whichever stands first wins.
#[test]
fn list_position_decides() {
    for (prio, coffee_wins) in [(1, true), (200, false)] {
        let f = fx();
        f.rule("rücklage", f.coffee, prio);
        let out = f.add(f.giro, 2, -500_00, "Rücklage", SAVINGS);
        f.run();
        let want = if coffee_wins { f.coffee } else { f.transfers };
        assert_eq!(f.cat(out), Some(want));
    }
}

#[test]
fn split_and_investment_bookings_stay() {
    let f = fx();
    let split = f.add(f.giro, 2, -500_00, "Umbuchung", "");
    let back = f.add(f.savings, 2, 500_00, "", "");
    f.v.db()
        .unwrap()
        .execute(
            "INSERT INTO transaction_splits(uuid, position, transaction_id, category_id, amount_cents) VALUES ('s1', 0, ?1, ?2, -50000)",
            params![split, f.coffee],
        )
        .unwrap();
    let plan = f.add(f.giro, 9, -25_00, "Sparplan", SAVINGS);
    f.run();
    for id in [split, back, plan] {
        assert_eq!(f.cat(id), None);
    }
}

#[test]
fn payment_service_and_card_pairs() {
    let f = fx();
    let payout = f.add(f.paypal, 2, -20_00, "Auszahlung", "");
    let credit = f.add(f.giro, 4, 20_00, "PayPal", FOREIGN);
    // seven days apart, only the card's text names the settlement
    let settled = f.add(f.card, 10, 45_90, "AUSGLEICH", "");
    let debit = f.add(f.giro, 16, -45_90, "Karte 03", "");
    // the bank funds a purchase: only the payment to the shop is spending
    let funding = f.add(f.giro, 22, -30_00, "PayPal", "");
    let top_up = f.add(f.paypal, 22, 30_00, "Bankgutschrift", "");
    let shop = f.add(f.paypal, 22, -30_00, "Bestellung", "");
    f.run();
    for id in [payout, credit, settled, debit, funding, top_up] {
        assert_eq!(f.cat(id), Some(f.transfers));
    }
    assert_eq!(f.cat(shop), None);
}

/// Without a neutral target, switched off, or limited to another account: nothing.
#[test]
fn assigns_nothing_without_a_usable_rule() {
    for case in ["category", "disabled", "account"] {
        let f = fx();
        {
            let db = f.v.db().unwrap();
            let set = |sql: &str, value: i64| {
                db.execute(&format!("UPDATE rules SET {sql} = ?1"), [value])
                    .unwrap();
            };
            match case {
                "category" => set("category_id", f.coffee),
                "disabled" => set("enabled", 0),
                _ => {
                    set("account_id", f.cash);
                    crate::rules::store_rule_accounts(&db, f.rule, &[f.cash]).unwrap();
                }
            }
        }
        let out = f.add(f.giro, 2, -500_00, "Umbuchung", SAVINGS);
        f.run();
        assert_eq!(f.cat(out), None, "{case}");
    }
}

#[test]
fn preview_apply_and_run_agree() {
    let f = fx();
    let out = f.add(f.giro, 2, -500_00, "Umbuchung", "");
    let back = f.add(f.savings, 2, 500_00, "", "");
    f.add(f.giro, 20, -7_00, "Umbuchung", "");
    let rule = f.v.list_rules().unwrap().remove(0);
    assert_eq!(rule.match_kind, MatchKind::CounterBooking);
    let shown = f.v.preview_rule(rule.clone(), 10).unwrap();
    let shown: HashSet<i64> = shown.iter().map(|b| b.id).collect();
    assert_eq!(shown, HashSet::from([out, back]));
    assert_eq!(f.v.apply_rule(f.rule, true).unwrap(), 2);
    f.run();
    let skips = f.v.rule_skipped_matches(f.rule, true).unwrap();
    assert_eq!(skips.already_applied, 2);
}

/// A rule that could never match is refused, but one whose category lost its role can still be
/// switched off.
#[test]
fn saving_needs_a_neutral_category() {
    let f = fx();
    let mut rule = f.v.list_rules().unwrap().remove(0);
    rule.pattern = "transfer".into();
    f.v.save_rule(rule.clone()).unwrap();
    let saved = f.v.list_rules().unwrap().remove(0);
    assert_eq!(saved.match_kind, MatchKind::CounterBooking);
    assert_eq!(saved.pattern, "transfer");
    rule.category_id = f.coffee;
    assert!(f.v.save_rule(rule.clone()).is_err());
    rule.enabled = false;
    f.v.save_rule(rule.clone()).unwrap();
    rule.enabled = true;
    assert!(f.v.save_rule(rule.clone()).is_err());
    // the category lost its role: moving the rule (the Mac renumbers the list) still works
    f.v.db()
        .unwrap()
        .execute("UPDATE rules SET enabled = 1", [])
        .unwrap();
    rule.priority = 10;
    f.v.save_rule(rule).unwrap();
}

/// New rules go before the rule for transfers while it stands last, and keep their own order.
#[test]
fn new_rules_go_before_a_trailing_counter_rule() {
    let f = fx();
    let names = || -> Vec<String> {
        f.v.list_rules()
            .unwrap()
            .into_iter()
            .map(|r| r.name)
            .collect()
    };
    let add = |name: &str| {
        let rules = f.v.list_rules().unwrap();
        let mut rule = rules[0].clone();
        rule.id = 0;
        rule.name = name.into();
        rule.pattern = name.into();
        rule.match_kind = MatchKind::Keyword;
        rule.priority = rules.iter().map(|r| r.priority).max().unwrap() + 1;
        f.v.save_rule(rule).unwrap()
    };
    let transfers = names().remove(0);
    add("eins");
    add("zwei");
    assert_eq!(names(), ["eins", "zwei", transfers.as_str()]);
    // moved up by the user: new rules go to the end again
    let mut moved = f.v.list_rules().unwrap().remove(2);
    moved.priority = 0;
    f.v.save_rule(moved).unwrap();
    add("drei");
    assert_eq!(names(), [transfers.as_str(), "eins", "zwei", "drei"]);
}

/// Without a free number before it, the rule for transfers keeps its own number and edit time: a
/// newer time would win a merge over a change made on another device.
#[test]
fn a_new_rule_never_changes_the_trailing_counter_rule() {
    for start in [0, 1, 20, i32::MAX] {
        let f = fx();
        let mut transfers = f.v.list_rules().unwrap().remove(0);
        transfers.priority = start;
        f.v.save_rule(transfers.clone()).unwrap();
        let edited = || -> (i32, i64) {
            f.v.db()
                .unwrap()
                .query_row(
                    "SELECT priority, updated_ms FROM rules WHERE id = ?1",
                    [transfers.id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap()
        };
        f.v.db()
            .unwrap()
            .execute("UPDATE rules SET updated_ms = 5", [])
            .unwrap();
        let mut expected = Vec::new();
        for n in 0..25 {
            let name = format!("Regel {n}");
            let mut rule = transfers.clone();
            rule.id = 0;
            rule.name = name.clone();
            rule.pattern = name.clone();
            rule.match_kind = MatchKind::Keyword;
            rule.priority = start.saturating_add(1);
            f.v.save_rule(rule).unwrap();
            expected.push(name);
        }
        expected.push(transfers.name.clone());
        let names: Vec<String> =
            f.v.list_rules()
                .unwrap()
                .into_iter()
                .map(|r| r.name)
                .collect();
        assert_eq!(names, expected, "start {start}");
        assert_eq!(edited(), (start, 5), "start {start}");
    }
}

/// A rule that stopped being one for transfers since it was looked up gets no special place.
#[test]
fn a_rule_edited_to_another_kind_is_not_overtaken() {
    let f = fx();
    let mut last = f.v.list_rules().unwrap().remove(0);
    let trailing = Some(last.id);
    last.match_kind = MatchKind::Keyword;
    last.pattern = "umbuchung".into();
    f.v.save_rule(last.clone()).unwrap();
    let mut rule = last.clone();
    rule.id = 0;
    rule.name = "neu".into();
    rule.priority = last.priority + 1;
    f.v.save_rule_before(rule, trailing).unwrap();
    let names: Vec<String> =
        f.v.list_rules()
            .unwrap()
            .into_iter()
            .map(|r| r.name)
            .collect();
    assert_eq!(names, [last.name.as_str(), "neu"]);
}

/// A new vault recognises transfers from the start and can still be replaced by an import.
#[test]
fn new_vaults_get_the_rule_last() {
    let d = TempDir::new("counter-starter");
    let v = Vault::open(d.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
    v.seed_starter_categories().unwrap();
    let untouched = || crate::demo::is_untouched_starter(&v.db().unwrap()).unwrap();
    let rules = v.list_rules().unwrap();
    let last = rules.last().unwrap().clone();
    assert_eq!(last.match_kind, MatchKind::CounterBooking);
    let role = Vault::category_roles(&v.db().unwrap()).unwrap()[&last.category_id].0;
    assert_eq!(role, CategoryRole::Neutral);
    assert!(untouched());

    // a new rule fits before it without editing it, so an edit on another device survives
    let stamp = || -> i64 {
        v.db()
            .unwrap()
            .query_row(
                "SELECT updated_ms FROM rules WHERE id = ?1",
                [last.id],
                |r| r.get(0),
            )
            .unwrap()
    };
    let id = v
        .save_rule(Rule {
            id: 0,
            priority: last.priority + 10,
            ..rules[0].clone()
        })
        .unwrap();
    let ids: Vec<i64> = v.list_rules().unwrap().iter().map(|r| r.id).collect();
    assert_eq!(ids[ids.len() - 2..], [id, last.id]);
    assert_eq!(stamp(), 0);
    v.db()
        .unwrap()
        .execute("DELETE FROM rules WHERE id = ?1", [id])
        .unwrap();

    // deleting it is an edit; a vault seeded before the rule existed never had it
    v.delete_rule(last.id).unwrap();
    assert!(!untouched());
    v.db()
        .unwrap()
        .execute("DELETE FROM rules WHERE id = ?1", [last.id])
        .unwrap();
    assert!(untouched());
}

/// A new vault has no category or rule for refunds (#3735). One seeded with them keeps both and
/// still counts as untouched, unless the user edits something.
#[test]
fn only_older_vaults_have_the_category_and_rule_for_refunds() {
    let d = TempDir::new("starter-refund");
    let v = Vault::open(d.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
    v.seed_starter_categories().unwrap();
    let untouched = || crate::demo::is_untouched_starter(&v.db().unwrap()).unwrap();
    let count = || {
        let categories = v.list_categories(None, None).unwrap();
        let rules = v.list_rules().unwrap();
        (
            categories
                .iter()
                .filter(|c| c.name == "Erstattungen")
                .count(),
            rules.iter().filter(|r| r.name == "Erstattungen").count(),
        )
    };
    assert_eq!(count(), (0, 0));
    assert!(untouched());
    crate::demo::add_former_refund_starter(&v.db().unwrap()).unwrap();
    assert_eq!(count(), (1, 1));
    assert!(untouched());
    for edit in [
        "UPDATE rules SET updated_ms = ?1 WHERE name = 'Erstattungen'",
        "UPDATE categories SET name_ms = ?1 WHERE name = 'Erstattungen'",
    ] {
        v.db().unwrap().execute(edit, [5]).unwrap();
        assert!(!untouched(), "{edit}");
        v.db().unwrap().execute(edit, [0]).unwrap();
        assert!(untouched());
    }
}

/// A file whose counter-booking rule the user had moved up keeps its order.
#[test]
fn imported_rules_keep_their_order() {
    let source = fx();
    source.rule("vorn", source.coffee, 1);
    source.rule("hinten", source.coffee, 200);
    let db = source.v.db().unwrap();
    db.execute(
        "UPDATE rules SET name = 'mitte', pattern = 'mitte' WHERE id = ?1",
        [source.rule],
    )
    .unwrap();
    drop(db);
    let ids = source
        .v
        .list_rules()
        .unwrap()
        .iter()
        .map(|r| r.id)
        .collect();
    let file = source.v.export_rules(ids).unwrap();

    for (keeps_rule, expected) in [
        (
            true,
            vec!["vorn", "mitte", "hinten", "umbuchung|einzahlung"],
        ),
        (false, vec!["vorn", "mitte", "hinten"]),
    ] {
        let target = fx();
        if !keeps_rule {
            target.v.delete_rule(target.rule).unwrap();
        }
        target.v.import_rules_and_tags(file.clone()).unwrap();
        let rules = target.v.list_rules().unwrap();
        let names: Vec<&str> = rules.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, expected);
    }
}

/// The target's category of the same name is no neutral one: the preview says so, not only the
/// import. A switched-off rule comes in.
#[test]
fn import_preview_names_a_missing_neutral_category() {
    let source = fx();
    for enabled in [true, false] {
        source
            .v
            .db()
            .unwrap()
            .execute("UPDATE rules SET enabled = ?1", [enabled])
            .unwrap();
        let file = source.v.export_rules(vec![source.rule]).unwrap();
        let target = fx();
        target.v.delete_rule(target.rule).unwrap();
        target
            .v
            .db()
            .unwrap()
            .execute("UPDATE categories SET role = 'consumption'", [])
            .unwrap();
        let preview = target.v.preview_rules_and_tags(file.clone()).unwrap();
        assert_eq!(preview.rules[0].problem.is_some(), enabled);
        target.v.import_rules_and_tags(file).unwrap();
        assert_eq!(target.v.list_rules().unwrap().is_empty(), enabled);
    }
}

/// The tag counts of the rule list include a counter-booking rule that adds tags.
#[test]
fn counts_tags_of_a_counter_booking_rule() {
    let f = fx();
    f.add(f.giro, 2, -500_00, "Rücklage", SAVINGS);
    let tag = f.v.create_tag("intern".into(), String::new()).unwrap().id;
    let keyword = f.rule("rücklage", f.coffee, 200);
    let tagged = |rule: i64| {
        f.v.db()
            .unwrap()
            .execute(
                "UPDATE rules SET tag_uuids = CASE WHEN id = ?1 THEN (SELECT json_array(uuid) FROM tags WHERE id = ?2) ELSE '' END",
                [rule, tag],
            )
            .unwrap();
        f.v.apply_rules(false).unwrap();
        let counts = f.v.rule_tag_counts().unwrap();
        counts
            .iter()
            .map(|c| (c.rule_id, c.booking_count))
            .collect::<Vec<_>>()
    };
    assert_eq!(tagged(f.rule), [(f.rule, 1)]);
    assert_eq!(tagged(keyword), [(keyword, 1)]);
}

/// A second possible counter booking arrives later: the pair is no longer clear, and a fetch
/// takes the assignment back like a full run.
#[test]
fn a_later_second_candidate_releases_the_pair() {
    let f = fx();
    let out = f.add(f.giro, 2, -50_00, "Umbuchung", "");
    let back = f.add(f.savings, 3, 50_00, "", "");
    // the own IBAN is enough by itself, whatever else arrives
    let named = f.add(f.giro, 12, -70_00, "", SAVINGS);
    f.run();
    assert_eq!(f.cat(out), Some(f.transfers));
    assert_eq!(f.cat(back), Some(f.transfers));
    let third = f.add(f.cash, 4, 50_00, "", "");
    f.add(f.savings, 12, 70_00, "", "");
    f.add(f.savings, 13, 70_00, "", "");
    f.run();
    assert_eq!([f.cat(out), f.cat(back), f.cat(third)], [None; 3]);
    assert_eq!(f.cat(named), Some(f.transfers));
    // newer than the copy on another device, so a merge does not bring the category back
    let ms = "SELECT category_ms FROM transactions WHERE id = ?1";
    let db = f.v.db().unwrap();
    assert_eq!(db.query_row(ms, [out], |r| r.get(0)), Ok(1));
}

/// The counter booking is gone (its account was removed): a fetch keeps the assignment.
#[test]
fn a_fetch_keeps_the_assignment_without_the_counter_booking() {
    let f = fx();
    let out = f.add(f.giro, 2, -50_00, "Umbuchung", "");
    f.add(f.savings, 3, 50_00, "", "");
    f.run();
    f.v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET deleted_ms = 1 WHERE id = ?1",
            [f.savings],
        )
        .unwrap();
    assert_eq!(f.v.apply_rules(true).unwrap(), 0);
    assert_eq!(f.cat(out), Some(f.transfers));
}

/// Only separators: no wording, so an empty booking text is no evidence.
#[test]
fn a_pattern_without_words_is_no_evidence() {
    let f = fx();
    f.v.db()
        .unwrap()
        .execute("UPDATE rules SET pattern = '|' WHERE id = ?1", [f.rule])
        .unwrap();
    let ticket = f.add(f.giro, 2, -15_00, "Konzertticket", "");
    let pocket_money = f.add(f.cash, 2, 15_00, "Taschengeld", "");
    let named = f.add(f.giro, 12, -70_00, "", SAVINGS);
    f.run();
    assert_eq!([f.cat(ticket), f.cat(pocket_money)], [None; 2]);
    assert_eq!(f.cat(named), Some(f.transfers));
}

/// An amount without a counterpart of opposite sign is skipped.
#[test]
fn the_smallest_amount_is_skipped() {
    let f = fx();
    let one = f.add(f.giro, 2, i64::MIN, "Umbuchung", "");
    let two = f.add(f.savings, 2, i64::MIN, "", "");
    let rule = f.v.list_rules().unwrap().remove(0);
    assert!(f.v.preview_rule(rule, 10).unwrap().is_empty());
    assert_eq!([f.cat(one), f.cat(two)], [None; 2]);
}

/// Another neutral category chosen by hand on one side: the other follows on a fetch, and
/// goes back to the rule's once that choice is taken back.
#[test]
fn follows_a_changed_neutral_category() {
    let f = fx();
    let out = f.add(f.giro, 2, -50_00, "Umbuchung", "");
    let back = f.add(f.savings, 3, 50_00, "", "");
    f.run();
    assert_eq!(f.cat(back), Some(f.transfers));
    f.set_manual(out, f.paypal_transfers);
    f.run();
    assert_eq!([f.cat(out), f.cat(back)], [Some(f.paypal_transfers); 2]);
    f.v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET category_id = NULL, category_source = 'none' WHERE id = ?1",
            [out],
        )
        .unwrap();
    f.run();
    assert_eq!([f.cat(out), f.cat(back)], [Some(f.transfers); 2]);
}

/// Card pairs may lie seven days apart, but only with the wording of a settlement.
#[test]
fn a_distant_card_pair_needs_settlement_wording() {
    let f = fx();
    let credit = f.add(f.card, 10, 45_90, "Erstattung", "");
    let debit = f.add(f.giro, 16, -45_90, "Umbuchung", "");
    f.run();
    assert_eq!([f.cat(credit), f.cat(debit)], [None; 2]);
}

/// A rule of this kind for one account, before the general one: both sides get its category,
/// whichever booking arrives first.
#[test]
fn a_special_rule_decides_for_both_sides_in_any_order() {
    for order in ["together", "out first", "back first"] {
        let f = fx();
        f.special_rule_for_savings();
        let send = || f.add(f.giro, 2, -500_00, "Umbuchung", SAVINGS);
        let receive = || f.add(f.savings, 2, 500_00, "", GIRO);
        let (out, back) = match order {
            "out first" => {
                let out = send();
                f.run();
                assert_eq!(f.cat(out), Some(f.transfers));
                (out, receive())
            }
            "back first" => {
                let back = receive();
                f.run();
                (send(), back)
            }
            _ => (send(), receive()),
        };
        f.run();
        let got = [f.cat(out), f.cat(back)];
        assert_eq!(got, [Some(f.paypal_transfers); 2], "{order}");
    }
}

/// Paying 30 € through the payment service, funded by the bank, is 30 € of spending and no income:
/// bank debit and top-up are a transfer, whichever booking arrives first.
#[test]
fn a_funded_purchase_counts_once_in_any_order() {
    for iban in ["", GIRO] {
        for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0], [0, 2, 1]] {
            let f = fx();
            let mut ids = [0; 3];
            for i in order {
                ids[i] = match i {
                    0 => f.add(f.giro, 22, -30_00, "PayPal", ""),
                    1 => f.add(f.paypal, 22, 30_00, "Bankgutschrift", iban),
                    _ => f.add(f.paypal, 23, -30_00, "Bestellung", ""),
                };
                f.run();
            }
            let got = ids.map(|id| f.cat(id));
            let transfer = Some(f.transfers);
            assert_eq!(got, [transfer, transfer, None], "{order:?} {iban}");
            let page = f.v.list_transactions(BookingFilter::default()).unwrap();
            assert_eq!((page.consumption_cents, page.income_cents), (-30_00, 0));
        }
    }
}

/// The payment to the shop stays spending, also next to money from the service on the bank account.
#[test]
fn a_refund_to_the_bank_does_not_pair_with_the_purchase() {
    let f = fx();
    let bank = f.add(f.giro, 22, -30_00, "PayPal", "");
    let top_up = f.add(f.paypal, 22, 30_00, "Bankgutschrift", "");
    let shop = f.add(f.paypal, 22, -30_00, "Bestellung", "");
    let refund = f.add(f.giro, 24, 30_00, "PayPal", "");
    f.run();
    assert_eq!([f.cat(bank), f.cat(top_up)], [Some(f.transfers); 2]);
    assert_eq!([f.cat(shop), f.cat(refund)], [None; 2]);
}

/// A purchase paid from the balance and refunded to the bank: filed as spending by hand, the refund
/// cancels out the purchase, also when the rule already ran over both.
#[test]
fn a_refund_filed_by_hand_reduces_the_spending() {
    let f = fx();
    let shop = f.add(f.paypal, 22, -30_00, "Bestellung", "");
    let refund = f.add(f.giro, 24, 30_00, "PayPal", "");
    f.run();
    f.set_manual(refund, f.coffee);
    f.run();
    assert_eq!([f.cat(shop), f.cat(refund)], [None, Some(f.coffee)]);
    let page = f.v.list_transactions(BookingFilter::default()).unwrap();
    assert_eq!((page.consumption_cents, page.income_cents), (0, 0));
    f.v.apply_rule(f.rule, false).unwrap();
    assert_eq!(f.cat(refund), Some(f.coffee));
}

/// A purchase and, days later, its refund, both by way of the payment service: only the payment to
/// the shop and the shop's refund count, and with the refund filed as spending they cancel out.
#[test]
fn a_refund_by_way_of_the_service_leaves_only_shop_bookings() {
    let f = fx();
    let bought = [
        f.add(f.giro, 2, -30_00, "PayPal", ""),
        f.add(f.paypal, 2, 30_00, "Bankgutschrift", ""),
    ];
    let shop = f.add(f.paypal, 2, -30_00, "Bestellung", "");
    f.run();
    let refund = f.add(f.paypal, 12, 30_00, "Rückzahlung", "");
    let back = [
        f.add(f.paypal, 12, -30_00, "Auszahlung", ""),
        f.add(f.giro, 14, 30_00, "PayPal", ""),
    ];
    f.run();
    assert_eq!(
        [bought, back]
            .concat()
            .iter()
            .map(|id| f.cat(*id))
            .collect::<Vec<_>>(),
        [Some(f.transfers); 4]
    );
    assert_eq!([f.cat(shop), f.cat(refund)], [None; 2]);
    f.set_manual(shop, f.coffee);
    f.set_manual(refund, f.coffee);
    f.run();
    let page = f.v.list_transactions(BookingFilter::default()).unwrap();
    assert_eq!((page.consumption_cents, page.income_cents), (0, 0));
}

/// A debit right after a top-up of the same amount looks like a purchase, unless its own text,
/// an own IBAN or the rule's wording shows the payout.
#[test]
fn a_debit_next_to_a_top_up_needs_evidence_of_a_payout() {
    for (text, iban, clear) in [
        ("Weiter", "", false),
        ("Shop, Bankeinzug", "", false),
        ("Weiter", GIRO, true),
        ("Umbuchung", "", true),
        ("Auszahlung", "", true),
    ] {
        let f = fx();
        let bank = f.add(f.giro, 22, -30_00, "PayPal", "");
        let top_up = f.add(f.paypal, 22, 30_00, "Bankgutschrift", "");
        let payout = f.add(f.paypal, 23, -30_00, text, iban);
        let received = f.add(f.giro, 24, 30_00, "PayPal", "");
        f.run();
        assert_eq!([f.cat(bank), f.cat(top_up)], [Some(f.transfers); 2]);
        let expected = clear.then_some(f.transfers);
        assert_eq!(
            [f.cat(payout), f.cat(received)],
            [expected; 2],
            "{text} {iban}"
        );
    }
}

/// Two payment services, each with a top-up and a purchase: no purchase pairs with the top-up of
/// the other service, whichever booking arrives first and whether that account has an IBAN.
#[test]
fn purchases_on_two_services_stay_spending_in_any_order() {
    for (top_ups_first, iban) in [(true, ""), (false, ""), (true, SAVINGS), (false, SAVINGS)] {
        let f = fx();
        let db = f.v.db().unwrap();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, kind, iban) VALUES (1, 'P2', 'P2', 'payment_service', ?1)",
            [iban],
        )
        .unwrap();
        let second = db.last_insert_rowid();
        drop(db);
        let mut bookings = vec![(30_00, "Bankgutschrift"), (-30_00, "Bestellung")];
        if !top_ups_first {
            bookings.reverse();
        }
        let mut ids = Vec::new();
        for (cents, text) in bookings {
            ids.extend([f.paypal, second].map(|a| f.add(a, 22, cents, text, "")));
        }
        f.run();
        for id in ids {
            assert_eq!(f.cat(id), None, "top-ups first: {top_ups_first} {iban}");
        }
    }
}

/// Parking paid with PayPal on three days: which debit funds which top-up is open, but all of them
/// are transfers. Until the last debit arrives, the bookings near the gap stay open.
#[test]
fn equal_amounts_on_consecutive_days_are_paired() {
    let f = fx();
    let days = [6, 7, 8];
    let shops = days.map(|d| f.add(f.paypal, d, -2_50, "Parken", ""));
    let top_ups = days.map(|d| f.add(f.paypal, d, 2_50, "Bankgutschrift", ""));
    let first = [9, 9].map(|d| f.add(f.giro, d, -2_50, "PayPal", ""));
    f.run();
    assert_eq!(top_ups.map(|id| f.cat(id)), [None; 3]);
    let last = f.add(f.giro, 10, -2_50, "PayPal", "");
    f.run();
    for id in top_ups.into_iter().chain(first).chain([last]) {
        assert_eq!(f.cat(id), Some(f.transfers));
    }
    assert_eq!(shops.map(|id| f.cat(id)), [None; 3]);
    let page = f.v.list_transactions(BookingFilter::default()).unwrap();
    assert_eq!((page.consumption_cents, page.income_cents), (-7_50, 0));
}

/// Parking every day: a debit still missing at the end does not give back the days long before.
#[test]
fn a_missing_debit_leaves_distant_days_alone() {
    let f = fx();
    let top_ups: Vec<i64> = (1..=12)
        .map(|d| f.add(f.paypal, d, 2_50, "Bankgutschrift", ""))
        .collect();
    let debits: Vec<i64> = (1..=11)
        .map(|d| f.add(f.giro, d + 1, -2_50, "PayPal", ""))
        .collect();
    f.run();
    for id in top_ups[..6].iter().chain(&debits[..6]) {
        assert_eq!(f.cat(*id), Some(f.transfers));
    }
    assert_eq!([f.cat(top_ups[11]), f.cat(debits[10])], [None; 2]);
}

/// The same number on both sides, but one may belong to a third account, or has no evidence.
#[test]
fn equal_amounts_need_the_same_two_accounts_and_evidence() {
    let f = fx();
    let outs = [2, 3].map(|d| f.add(f.giro, d, -50_00, "Umbuchung", ""));
    let ins = [f.savings, f.cash].map(|a| f.add(a, 3, 50_00, "", ""));
    // only the first debit reads like a transfer
    let rent = ["Umbuchung", "Miete"].map(|t| f.add(f.giro, 20, -80_00, t, ""));
    let other = [20, 21].map(|d| f.add(f.savings, d, 80_00, "", ""));
    f.run();
    for id in [outs, ins, rent, other].concat() {
        assert_eq!(f.cat(id), None);
    }
}

/// The user files the bank's debit as the purchase: the top-up follows no longer.
#[test]
fn a_bank_debit_filed_by_hand_releases_the_top_up() {
    let f = fx();
    let bank = f.add(f.giro, 22, -30_00, "PayPal", "");
    let top_up = f.add(f.paypal, 22, 30_00, "Bankgutschrift", "");
    f.add(f.paypal, 23, -30_00, "Bestellung", "");
    f.run();
    assert_eq!(f.cat(top_up), Some(f.transfers));
    f.set_manual(bank, f.coffee);
    f.run();
    assert_eq!(f.cat(top_up), None);
}

#[test]
fn service_and_card_pairs_need_the_same_currency() {
    let f = fx();
    let payout = f.add(f.paypal, 2, -20_00, "Auszahlung", "");
    let credit = f.add(f.giro, 3, 20_00, "PayPal", "");
    let settled = f.add(f.card, 10, 45_90, "AUSGLEICH", "");
    let debit = f.add(f.giro, 12, -45_90, "Karte 03", "");
    f.v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET currency = 'USD' WHERE id IN (?1, ?2)",
            [payout, settled],
        )
        .unwrap();
    f.run();
    for id in [payout, credit, settled, debit] {
        assert_eq!(f.cat(id), None);
    }
}

/// A credit in another currency did not fund the debit, so that one is no purchase.
#[test]
fn a_credit_in_another_currency_makes_no_purchase() {
    for (currency, is_transfer) in [("USD", true), ("EUR", false)] {
        let f = fx();
        let payout = f.add(f.paypal, 2, -20_00, "Weiter", "");
        let other = f.add(f.paypal, 2, 20_00, "Rückzahlung", "");
        f.v.db()
            .unwrap()
            .execute(
                "UPDATE transactions SET currency = ?2 WHERE id = ?1",
                params![other, currency],
            )
            .unwrap();
        let credit = f.add(f.giro, 3, 20_00, "PayPal", "");
        f.run();
        let expected = is_transfer.then_some(f.transfers);
        assert_eq!([f.cat(payout), f.cat(credit)], [expected; 2], "{currency}");
        assert_eq!(f.cat(other), None, "{currency}");
    }
}

/// The same with the debit on the second of two payment services.
#[test]
fn a_credit_in_another_currency_on_the_second_service_makes_no_purchase() {
    for (currency, is_transfer) in [("USD", true), ("EUR", false)] {
        let f = fx();
        let db = f.v.db().unwrap();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, kind) VALUES (1, 'P2', 'P2', 'payment_service')",
            [],
        )
        .unwrap();
        let second = db.last_insert_rowid();
        drop(db);
        let top_up = f.add(f.paypal, 2, 30_00, "Bankgutschrift", "");
        let debit = f.add(second, 2, -30_00, "Weiter", "");
        let other = f.add(second, 2, 30_00, "Rückzahlung", "");
        f.v.db()
            .unwrap()
            .execute(
                "UPDATE transactions SET currency = ?2 WHERE id = ?1",
                params![other, currency],
            )
            .unwrap();
        f.run();
        let expected = is_transfer.then_some(f.transfers);
        assert_eq!([f.cat(top_up), f.cat(debit)], [expected; 2], "{currency}");
        assert_eq!(f.cat(other), None, "{currency}");
    }
}

/// One search finds a counter booking on the savings account, another one on the card.
#[test]
fn different_partners_in_two_searches_are_ambiguous() {
    let f = fx();
    let debit = f.add(f.giro, 16, -45_90, "", "");
    let settled = f.add(f.card, 10, 45_90, "AUSGLEICH", "");
    f.run();
    assert_eq!([f.cat(debit), f.cat(settled)], [Some(f.transfers); 2]);
    let savings = f.add(f.savings, 17, 45_90, "", "");
    f.set_manual(savings, f.paypal_transfers);
    f.run();
    assert_eq!([f.cat(debit), f.cat(settled)], [None; 2]);
}

/// What the first of two rules gives back is open to the second in the same run.
#[test]
fn a_booking_given_back_is_open_to_the_next_rule() {
    let f = fx();
    f.special_rule_for_savings();
    let bank = f.add(f.giro, 7, -10_00, "Einzahlung", "");
    let savings = f.add(f.savings, 7, 10_00, "PayPal", "");
    let service = f.add(f.paypal, 8, -10_00, "", "");
    f.run();
    assert_eq!(
        [f.cat(savings), f.cat(service)],
        [Some(f.paypal_transfers); 2]
    );
    f.set_manual(service, f.coffee);
    f.run();
    assert_eq!([f.cat(bank), f.cat(savings)], [Some(f.transfers); 2]);
}
