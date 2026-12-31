//! Schema step 85 (`Vault::seed_investment_roles`, #3667) on vaults of schema 84.

use std::collections::BTreeMap;
use std::sync::Arc;

use rusqlite::params;

use super::*;
use crate::merchants::FlowKind;
use crate::test_support::TempDir;

fn open(dir: &TempDir) -> Arc<Vault> {
    Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7; 32]).unwrap()
}

fn vault(dir: &TempDir) -> Arc<Vault> {
    let v = open(dir);
    v.db()
        .unwrap()
        .execute_batch(
            "INSERT INTO account_groups(name) VALUES ('G');
             INSERT INTO accounts(group_id, external_ref, name)
                 SELECT id, 'A', 'Giro' FROM account_groups WHERE name = 'G';",
        )
        .unwrap();
    v
}

/// Opens the vault again as one the build before step 85 wrote.
fn upgrade(v: Arc<Vault>, dir: &TempDir) -> Arc<Vault> {
    v.db()
        .unwrap()
        .execute_batch("PRAGMA user_version = 84")
        .unwrap();
    drop(v);
    open(dir)
}

fn cat(v: &Vault, name: &str, parent: Option<i64>) -> i64 {
    v.create_category(name.into(), parent, "tag".into(), "".into())
        .unwrap()
}

/// A role nobody chose, as an earlier step or import wrote it.
fn automatic(v: &Vault, id: i64, role: &str) {
    v.db()
        .unwrap()
        .execute(
            "UPDATE categories SET role = ?2, role_ms = 0 WHERE id = ?1",
            params![id, role],
        )
        .unwrap();
}

fn tx(v: &Vault, cents: i64, purpose: &str, category: Option<i64>) -> i64 {
    let c = v.db().unwrap();
    let n: i64 = c
        .query_row("SELECT COUNT(*) FROM transactions", [], |r| r.get(0))
        .unwrap();
    c.execute(
        "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, currency,
                                  counterparty, purpose, category_id, category_source)
         VALUES ((SELECT id FROM accounts WHERE external_ref = 'A'), ?1, '2026-01-01', ?2, 'EUR',
                 'Muster', ?3, ?4, 'manual')",
        params![format!("x{n}"), cents, purpose, category],
    )
    .unwrap();
    c.last_insert_rowid()
}

/// (own role, whether it was chosen) by category.
fn roles(v: &Vault) -> BTreeMap<i64, (Option<CategoryRole>, bool)> {
    Vault::explicit_roles(&v.db().unwrap())
        .unwrap()
        .into_iter()
        .map(|(id, (role, ms))| (id, (role, ms > 0)))
        .collect()
}

fn flows(v: &Vault) -> BTreeMap<i64, FlowKind> {
    let page = v.list_transactions(BookingFilter::default()).unwrap();
    page.transactions.iter().map(|b| (b.id, b.flow)).collect()
}

fn part(category_id: i64, amount_cents: i64) -> crate::models::TransactionSplitInput {
    crate::models::TransactionSplitInput {
        uuid: None,
        category_id: Some(category_id),
        amount_cents,
        note: String::new(),
    }
}

const INVESTMENT: (Option<CategoryRole>, bool) = (Some(CategoryRole::Investment), false);
const NONE: (Option<CategoryRole>, bool) = (None, false);

/// Only a category whose bookings and split parts all count as investments gets the role.
#[test]
fn only_investment_bookings_give_the_role() {
    let dir = TempDir::new("invest-all");
    let v = vault(&dir);
    let [all, by_part, mixed, on_loan, empty, clothes] = [
        "Geldanlage",
        "Fonds",
        "Gemischt",
        "Rate",
        "Leer",
        "Kleidung",
    ]
    .map(|name| cat(&v, name, None));
    tx(&v, -100_00, "Sparplan Januar", Some(all));
    tx(&v, 20_00, "Storno Sparplan Januar", Some(all));
    let split = tx(&v, -80_00, "Sparplan Februar", None);
    v.set_transaction_splits(split, vec![part(by_part, -50_00), part(mixed, -30_00)])
        .unwrap();
    tx(&v, -10_00, "Einkauf", Some(mixed));
    let linked = tx(&v, -40_00, "Sparplan März", Some(on_loan));
    let loan = v
        .create_manual_loan(crate::loans::LoanSetup {
            name: "Kredit".into(),
            original_cents: Some(1_000_00),
            anchor_date: "2025-12-31".into(),
            anchor_balance_cents: 1_000_00,
            interest_rate_ppm: None,
            match_expr: String::new(),
        })
        .unwrap();
    v.set_booking_loan(linked, Some(loan)).unwrap();
    tx(&v, -60_00, "Einkauf", Some(clothes));

    let v = upgrade(v, &dir);
    let roles = roles(&v);
    assert_eq!(roles[&all], INVESTMENT);
    assert_eq!(roles[&by_part], INVESTMENT);
    for id in [mixed, on_loan, empty, clothes] {
        assert_eq!(roles[&id], NONE);
    }
}

/// A chosen role stays, also one chosen on a parent, and so does the choice to inherit.
#[test]
fn choices_are_never_overwritten() {
    let dir = TempDir::new("invest-chosen");
    let v = vault(&dir);
    let [chosen, reset, parent, sales, free] =
        ["Eigen", "Geerbt", "Oben", "Wertpapierverkäufe", "Frei"].map(|name| cat(&v, name, None));
    let child = cat(&v, "Darunter", Some(parent));
    for id in [chosen, reset, child, free] {
        tx(&v, -100_00, "Sparplan", Some(id));
    }
    tx(&v, 100_00, "Verkauf", Some(sales));
    for id in [chosen, parent, sales] {
        v.set_category_role(id, Some(CategoryRole::Consumption))
            .unwrap();
    }
    v.set_category_role(reset, None).unwrap();
    let mut expected = roles(&v);
    assert_eq!(expected[&reset], (None, true));
    // only the category nobody decided about changes
    expected.insert(free, INVESTMENT);
    assert_eq!(roles(&upgrade(v, &dir)), expected);
}

/// Securities categories known by name get the role without bookings, with other bookings and
/// in place of the automatic income role their sales had earned them.
#[test]
fn securities_categories_get_the_role_by_name() {
    let dir = TempDir::new("invest-name");
    let v = vault(&dir);
    let sales = cat(&v, "Wertpapierverkäufe", None);
    automatic(&v, sales, "income");
    let dividends = cat(&v, "Ausschüttungen", Some(sales));
    let income = cat(&v, "Einkünfte", None);
    automatic(&v, income, "income");
    let below_income = cat(&v, "Wertpapierverkäufe", Some(income));
    let saving = cat(&v, "Sparen & Anlegen", None);
    let purchases = cat(&v, "Wertpapieranlage", Some(saving));
    let sale = tx(&v, 500_00, "Verkauf", Some(sales));
    let dividend = tx(&v, 7_00, "Ertrag", Some(dividends));
    let purchase = tx(&v, -200_00, "Kauf", Some(purchases));
    tx(&v, 50_00, "Verkauf", Some(purchases));

    let v = upgrade(v, &dir);
    let roles = roles(&v);
    for id in [sales, below_income, purchases] {
        assert_eq!(roles[&id], INVESTMENT);
    }
    assert_eq!(roles[&dividends], (Some(CategoryRole::Income), false));
    assert_eq!(roles[&income], (Some(CategoryRole::Income), false));
    assert_eq!(roles[&saving], NONE);
    let flows = flows(&v);
    assert_eq!(flows[&sale], FlowKind::Investment);
    assert_eq!(flows[&purchase], FlowKind::Investment);
    assert_eq!(flows[&dividend], FlowKind::Income);
}

/// A sub-category with other bookings keeps the role it had when its parent gets the role;
/// an empty one follows the parent.
#[test]
fn sub_category_with_other_bookings_keeps_its_role() {
    let dir = TempDir::new("invest-child");
    let v = vault(&dir);
    let parent = cat(&v, "Geldanlage", None);
    let folder = cat(&v, "Bank", Some(parent));
    let fees = cat(&v, "Gebühren", Some(folder));
    let plan = cat(&v, "Plan", Some(fees));
    let follows = cat(&v, "Spesen", Some(parent));
    v.set_category_role(follows, None).unwrap();
    let expense = tx(&v, -3_00, "Entgelt", Some(follows));
    tx(&v, -100_00, "Sparplan", Some(parent));
    let fee = tx(&v, -5_00, "Entgelt", Some(fees));
    tx(&v, -25_00, "Sparplan", Some(plan));

    let v = upgrade(v, &dir);
    let roles = roles(&v);
    assert_eq!(roles[&parent], INVESTMENT);
    assert_eq!(roles[&folder], NONE);
    assert_eq!(roles[&fees], (Some(CategoryRole::Consumption), false));
    assert_eq!(roles[&plan], INVESTMENT);
    assert_eq!(flows(&v)[&fee], FlowKind::Consumption);
    // whoever chose „Wie übergeordnete Kategorie“ gets just that
    assert_eq!(roles[&follows], (None, true));
    assert_eq!(flows(&v)[&expense], FlowKind::Investment);
}

/// An import does not limit how deep categories go: the last one keeps its role too.
#[test]
fn deep_sub_category_keeps_its_role() {
    let dir = TempDir::new("invest-deep");
    let v = vault(&dir);
    let mut path = vec![cat(&v, "Ebene 0", None)];
    for level in 1..34 {
        path.push(cat(&v, &format!("Ebene {level}"), path.last().copied()));
    }
    tx(&v, -100_00, "Sparplan", Some(path[32]));
    let fee = tx(&v, -5_00, "Entgelt", Some(path[33]));

    let v = upgrade(v, &dir);
    assert_eq!(roles(&v)[&path[32]], INVESTMENT);
    assert_eq!(flows(&v)[&fee], FlowKind::Consumption);
}

/// A role further up than the lookup reaches (33 levels) is not inherited.
#[test]
fn sub_category_out_of_reach_of_a_role_gets_its_own() {
    let dir = TempDir::new("invest-reach");
    let v = vault(&dir);
    let root = cat(&v, "Ebene 0", None);
    automatic(&v, root, "investment");
    let mut path = vec![root];
    for level in 1..34 {
        path.push(cat(&v, &format!("Ebene {level}"), path.last().copied()));
    }
    let near = tx(&v, -100_00, "Sparplan", Some(path[32]));
    let far = tx(&v, -100_00, "Sparplan", Some(path[33]));

    let v = upgrade(v, &dir);
    assert_eq!(flows(&v)[&near], FlowKind::Investment);
    assert_eq!(flows(&v)[&far], FlowKind::Investment);
}

/// An upgraded vault with the default categories, a linked refund and savings plans: the
/// default roles, the link and every figure stay, also when the step runs again.
#[test]
fn existing_vault_keeps_roles_links_and_figures() {
    let dir = TempDir::new("invest-existing");
    let v = vault(&dir);
    v.seed_starter_categories().unwrap();
    let defaults = roles(&v);
    let clothes = cat(&v, "Kleidung", None);
    let saving = cat(&v, "Geldanlage", None);
    let purchase = tx(&v, -100_00, "Kauf", Some(clothes));
    let refund = tx(&v, 30_00, "Retoure", Some(clothes));
    tx(&v, -200_00, "Sparplan", Some(saving));
    let returned = tx(&v, 50_00, "Storno Sparplan", Some(saving));
    tx(&v, 900_00, "Honorar", None);
    assert!(
        v.link_refund(refund, String::new(), purchase, String::new())
            .unwrap()
    );
    v.set_net_refunds_in_stats(true).unwrap();

    let figures = |v: &Vault| {
        let page = v.list_transactions(BookingFilter::default()).unwrap();
        let links = v.refund_links(refund).unwrap();
        (
            (page.income_cents, page.expense_cents),
            (page.consumption_cents, page.investment_cents),
            links
                .iter()
                .map(|l| (l.refund_id, l.original_id, l.allocated_cents))
                .collect::<Vec<_>>(),
        )
    };
    let expected = (
        (900_00, -270_00),
        (-70_00, -150_00),
        vec![(refund, purchase, 30_00)],
    );
    let mut v = v;
    for run in 1..=2 {
        v = upgrade(v, &dir);
        assert_eq!(figures(&v), expected, "run {run}");
        assert_eq!(flows(&v)[&returned], FlowKind::Investment);
        let mut now = roles(&v);
        assert_eq!(now.remove(&clothes), Some(NONE), "run {run}");
        assert_eq!(now.remove(&saving), Some(INVESTMENT), "run {run}");
        assert_eq!(now, defaults, "run {run}");
    }
}

/// Two upgraded devices, only one of which saw nothing but savings plans in the category: the
/// role wins on both, unless the other device's user chose one or chose to inherit.
#[test]
fn role_of_one_device_survives_the_merge() {
    for (choice, expected) in [
        (None, CategoryRole::Investment),
        (
            Some(Some(CategoryRole::Consumption)),
            CategoryRole::Consumption,
        ),
        (Some(None), CategoryRole::Consumption),
    ] {
        for reverse in [false, true] {
            let dirs = [TempDir::new("invest-a"), TempDir::new("invest-b")];
            let [a, b] = [0, 1].map(|device| {
                let dir = &dirs[device];
                let v = vault(dir);
                let saving = cat(&v, "Geldanlage", None);
                v.db()
                    .unwrap()
                    .execute("UPDATE categories SET uuid = 'u-saving', parent_ms = 1", [])
                    .unwrap();
                tx(&v, -100_00, "Sparplan", Some(saving));
                if device == 1 {
                    tx(&v, -5_00, "Einkauf", Some(saving));
                    if let Some(role) = choice {
                        v.set_category_role(saving, role).unwrap();
                    }
                }
                upgrade(v, dir)
            });
            let (dst, src) = if reverse { (b, 0) } else { (a, 1) };
            for _ in 0..2 {
                let other = dirs[src].join("v.db").to_string_lossy().into();
                dst.merge_other_vault(other, vec![7; 32]).unwrap();
                let cats = dst.list_categories(None, None).unwrap();
                let saving = cats.iter().find(|c| c.name == "Geldanlage").unwrap();
                assert_eq!(
                    saving.effective_role, expected,
                    "{choice:?}, reverse={reverse}"
                );
            }
        }
    }
}
