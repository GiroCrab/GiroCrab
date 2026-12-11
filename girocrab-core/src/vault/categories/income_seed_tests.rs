//! `Vault::seed_income_roles` (#931): which categories start as income.

use rusqlite::params;

use super::*;

fn vault(dir: &crate::test_support::TempDir) -> std::sync::Arc<Vault> {
    let v = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7; 32]).unwrap();
    let c = v.db().unwrap();
    c.execute("INSERT INTO account_groups(name) VALUES ('G')", [])
        .unwrap();
    c.execute(
        "INSERT INTO accounts(group_id, external_ref, name) VALUES ((SELECT id FROM account_groups), 'A', 'K')",
        [],
    )
    .unwrap();
    drop(c);
    v
}

fn cat(v: &Vault, name: &str, parent: Option<i64>) -> i64 {
    v.create_category(name.into(), parent, "tag".into(), "".into())
        .unwrap()
}

fn tx(v: &Vault, cents: i64, currency: &str, category: Option<i64>) -> i64 {
    let c = v.db().unwrap();
    let n: i64 = c
        .query_row("SELECT COUNT(*) FROM transactions", [], |r| r.get(0))
        .unwrap();
    c.execute(
        "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, currency, category_id)
         VALUES ((SELECT id FROM accounts LIMIT 1), ?1, '2026-01-01', ?2, ?3, ?4)",
        params![format!("x{n}"), cents, currency, category],
    )
    .unwrap();
    c.last_insert_rowid()
}

fn seed(v: &Vault, created_after: Option<i64>) -> Vec<i64> {
    Vault::seed_income_roles(&v.db().unwrap(), created_after).unwrap()
}

/// (own role, stamp) as stored.
fn stored(v: &Vault, id: i64) -> (Option<String>, i64) {
    v.db()
        .unwrap()
        .query_row(
            "SELECT role, role_ms FROM categories WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
}

fn income() -> (Option<String>, i64) {
    (Some("income".into()), 0)
}

/// Every currency must take in more than it pays out; a category without bookings or
/// with a net of exactly zero stays.
#[test]
fn every_currency_must_earn() {
    let dir = crate::test_support::TempDir::new("seed-currency");
    let v = vault(&dir);
    let earns = cat(&v, "Nebenjob", None);
    tx(&v, 30_000, "EUR", Some(earns));
    tx(&v, -10_000, "EUR", Some(earns));
    let mixed = cat(&v, "Auslandshonorar", None);
    tx(&v, 30_000, "EUR", Some(mixed));
    tx(&v, -500, "USD", Some(mixed));
    let both = cat(&v, "Mieteinnahmen", None);
    tx(&v, 30_000, "EUR", Some(both));
    tx(&v, 500, "CHF", Some(both));
    let even = cat(&v, "Ausgleich", None);
    tx(&v, 500, "EUR", Some(even));
    tx(&v, -500, "EUR", Some(even));
    let empty = cat(&v, "Leer", None);
    // no currency = the account's (EUR); spelling does not matter
    let spelled = cat(&v, "Schreibweisen", None);
    tx(&v, 3_000, "", Some(spelled));
    tx(&v, -1_000, "eur", Some(spelled));
    tx(&v, -1_000, "EUR", Some(spelled));

    assert_eq!(seed(&v, None), vec![earns, both, spelled]);
    assert_eq!(stored(&v, earns), income());
    for id in [mixed, even, empty] {
        assert_eq!(stored(&v, id), (None, 0));
    }
    // the category list shows it with the role (stamp 0: no user choice)
    let listed = v.list_categories(None, None).unwrap();
    let c = listed.iter().find(|c| c.id == earns).unwrap();
    assert_eq!(c.effective_role, CategoryRole::Income);
    // a second run finds nothing left to do
    assert_eq!(seed(&v, None), Vec::<i64>::new());
}

/// Only the topmost qualifying category gets the role; a sub-category that pays out more
/// keeps its parent as it is, and its earning sibling gets the role on its own.
#[test]
fn only_the_topmost_category_and_every_inheriting_child_counts() {
    let dir = crate::test_support::TempDir::new("seed-tree");
    let v = vault(&dir);
    let side = cat(&v, "Nebeneinkünfte", None);
    let fees = cat(&v, "Honorare", Some(side));
    let sales = cat(&v, "Verkäufe", Some(fees));
    tx(&v, 50_000, "EUR", Some(fees));
    tx(&v, 2_000, "EUR", Some(sales));
    tx(&v, 1_000, "EUR", Some(side));
    // parent without bookings of its own does not qualify; its child does
    let folder = cat(&v, "Ordner", None);
    let refunds = cat(&v, "Rückzahlungen", Some(folder));
    tx(&v, 700, "EUR", Some(refunds));
    // a spending child keeps the parent; the earning sibling still qualifies
    let car = cat(&v, "Auto", None);
    tx(&v, 100, "EUR", Some(car));
    let fuel = cat(&v, "Tanken", Some(car));
    tx(&v, -8_000, "EUR", Some(fuel));
    let resale = cat(&v, "Wiederverkauf", Some(car));
    tx(&v, 900, "EUR", Some(resale));

    let mut want = vec![side, refunds, resale];
    want.sort_unstable();
    assert_eq!(seed(&v, None), want);
    for id in [fees, sales, folder, car, fuel] {
        assert_eq!(stored(&v, id), (None, 0), "{id}");
    }
    let roles = Vault::category_roles(&v.db().unwrap()).unwrap();
    assert_eq!(roles[&sales], (CategoryRole::Income, false));
    assert_eq!(roles[&fuel], (CategoryRole::Consumption, false));
}

/// A sub-category with a role of its own (seeded or chosen, also a chosen consumption) is
/// not counted and keeps its role; its children inherit from it.
#[test]
fn sub_categories_with_an_own_role_are_skipped_and_kept() {
    let dir = crate::test_support::TempDir::new("seed-own-role");
    let v = vault(&dir);
    let work = cat(&v, "Selbstständig", None);
    tx(&v, 90_000, "EUR", Some(work));
    let invest = cat(&v, "Rücklage", Some(work));
    v.db()
        .unwrap()
        .execute(
            "UPDATE categories SET role = 'investment' WHERE id = ?1",
            [invest],
        )
        .unwrap();
    let below = cat(&v, "Fonds", Some(invest));
    tx(&v, -50_000, "EUR", Some(below));
    let costs = cat(&v, "Betriebskosten", Some(work));
    v.set_category_role(costs, Some(CategoryRole::Consumption))
        .unwrap();
    tx(&v, -30_000, "EUR", Some(costs));
    let tools = cat(&v, "Werkzeug", Some(costs));
    tx(&v, -5_000, "EUR", Some(tools));

    assert_eq!(seed(&v, None), vec![work]);
    assert_eq!(stored(&v, invest), (Some("investment".into()), 0));
    assert_eq!(stored(&v, costs).0.as_deref(), Some("consumption"));
    let roles = Vault::category_roles(&v.db().unwrap()).unwrap();
    assert_eq!(roles[&below].0, CategoryRole::Investment);
    assert_eq!(roles[&tools].0, CategoryRole::Consumption);
}

/// A role the user chose, an explicit reset to inherit and a child inheriting a chosen
/// consumption stay as they are.
#[test]
fn user_choices_stay() {
    let dir = crate::test_support::TempDir::new("seed-choices");
    let v = vault(&dir);
    let chosen = cat(&v, "Gewählt", None);
    v.set_category_role(chosen, Some(CategoryRole::Consumption))
        .unwrap();
    tx(&v, 1_000, "EUR", Some(chosen));
    let child = cat(&v, "Erbt Gewähltes", Some(chosen));
    tx(&v, 1_000, "EUR", Some(child));
    let parent = cat(&v, "Eltern", None);
    let reset = cat(&v, "Zurückgesetzt", Some(parent));
    v.set_category_role(reset, None).unwrap();
    tx(&v, 1_000, "EUR", Some(reset));
    // the reset child still counts for its parent, which qualifies
    tx(&v, 1_000, "EUR", Some(parent));

    assert_eq!(seed(&v, None), vec![parent]);
    assert_eq!(stored(&v, chosen).0.as_deref(), Some("consumption"));
    assert_eq!(stored(&v, child), (None, 0));
    let (role, ms) = stored(&v, reset);
    assert_eq!(role, None);
    assert!(ms > 0);
}

/// Split parts count toward their own category, not the booking's.
#[test]
fn split_parts_count_toward_their_category() {
    let dir = crate::test_support::TempDir::new("seed-splits");
    let v = vault(&dir);
    let refund = cat(&v, "Erstattung", None);
    let shop = cat(&v, "Einkauf", None);
    let id = tx(&v, -5_000, "EUR", Some(refund));
    let part = |category, amount_cents| TransactionSplitInput {
        uuid: None,
        category_id: Some(category),
        amount_cents,
        note: String::new(),
    };
    v.set_transaction_splits(id, vec![part(refund, 10_000), part(shop, -15_000)])
        .unwrap();

    assert_eq!(seed(&v, None), vec![refund]);
    assert_eq!(stored(&v, shop), (None, 0));
}

/// An import passes the last id before it: categories that already existed stay.
#[test]
fn created_after_limits_to_new_categories() {
    let dir = crate::test_support::TempDir::new("seed-created-after");
    let v = vault(&dir);
    let old = cat(&v, "Alt", None);
    tx(&v, 1_000, "EUR", Some(old));
    let last = Vault::last_category_id(&v.db().unwrap()).unwrap();
    let new = cat(&v, "Neu", None);
    tx(&v, 1_000, "EUR", Some(new));
    // a new category below an old one, which would have qualified itself
    let new_child = cat(&v, "Neu darunter", Some(old));
    tx(&v, 1_000, "EUR", Some(new_child));

    let mut want = vec![new, new_child];
    want.sort_unstable();
    assert_eq!(seed(&v, Some(last)), want);
    assert_eq!(stored(&v, old), (None, 0));
}

/// The seeded role (stamp 0) meets a device that has not updated yet (no role, stamp 0) or
/// one where the user chose a role: the same result in both merge directions.
#[test]
fn seeded_role_merges_the_same_in_both_directions() {
    for (other_role, other_ms, expected) in [
        ("NULL", 0, CategoryRole::Income),
        ("'consumption'", 5, CategoryRole::Consumption),
        ("NULL", 5, CategoryRole::Consumption),
    ] {
        for reverse in [false, true] {
            let a_dir = crate::test_support::TempDir::new("seed-merge-a");
            let b_dir = crate::test_support::TempDir::new("seed-merge-b");
            let a = vault(&a_dir);
            let b = vault(&b_dir);
            for (v, role, ms) in [(&a, "'income'", 0), (&b, other_role, other_ms)] {
                v.db()
                    .unwrap()
                    .execute(
                        &format!(
                            "INSERT INTO categories(id, parent_id, name, uuid, name_ms, role, role_ms)
                               VALUES (101, NULL, 'Nebenjob', 'u-side', 1, {role}, {ms})"
                        ),
                        [],
                    )
                    .unwrap();
            }
            let (dst, src) = if reverse { (&b, &a_dir) } else { (&a, &b_dir) };
            dst.merge_other_vault(src.join("v.db").to_string_lossy().into(), vec![7; 32])
                .unwrap();
            let cats = dst.list_categories(None, None).unwrap();
            let side = cats.iter().find(|c| c.name == "Nebenjob").unwrap();
            let case = format!("other={other_role}@{other_ms}, reverse={reverse}");
            assert_eq!(side.effective_role, expected, "{case}");
        }
    }
}
