use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use rusqlite::params;

use crate::models::AccountKind;
use crate::vault::Vault;

pub(super) fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "gc-groups-{tag}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) fn open(dir: &std::path::Path, file: &str) -> Arc<Vault> {
    Vault::open(dir.join(file).to_string_lossy().into(), vec![7u8; 32]).unwrap()
}

/// Same bank login + accounts in a vault: (Giro, Depot, Visa) with balances.
fn seed(v: &Vault) -> Vec<i64> {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO bank_connections(connector, display_name, login_name) VALUES ('fints:12345678', 'Bank', 'me')",
        [],
    )
    .unwrap();
    let con = db.last_insert_rowid();
    db.execute("INSERT INTO account_groups(name) VALUES ('G')", [])
        .unwrap();
    let g = db.last_insert_rowid();
    let mut ids = vec![];
    for (ext, name, kind, bal) in [
        ("A1", "Giro", "checking", 100_00),
        ("A2", "Depot", "brokerage", 5_000_00),
        ("A3", "Visa", "credit_card", -50_00),
    ] {
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, kind, balance_cents) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![con, g, ext, name, kind, bal],
        )
        .unwrap();
        ids.push(db.last_insert_rowid());
    }
    ids
}

fn tick() {
    std::thread::sleep(Duration::from_millis(3));
}

fn names(v: &Vault) -> Vec<(String, Vec<String>)> {
    v.list_user_groups()
        .unwrap()
        .into_iter()
        .map(|g| (g.name, g.accounts.into_iter().map(|a| a.name).collect()))
        .collect()
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

#[test]
fn create_rename_delete() {
    let dir = temp_dir("crud");
    let v = open(&dir, "a.db");
    let ids = seed(&v);

    // nothing grouped yet: only "Ohne Gruppe", sorted by kind (Giro, Visa, Depot)
    let gs = v.list_user_groups().unwrap();
    assert_eq!(gs.len(), 1);
    assert!(gs[0].is_ungrouped && gs[0].uuid.is_empty());
    assert_eq!(names(&v)[0].1, s(&["Giro", "Visa", "Depot"]));

    let privat = v
        .create_user_group(" Privat ".into(), "person".into())
        .unwrap();
    assert!(
        v.create_user_group("privat".into(), "person".into())
            .is_err(),
        "names are unique, ignoring case"
    );
    assert!(v.create_user_group("  ".into(), "person".into()).is_err());
    let firma = v
        .create_user_group("Firma".into(), "briefcase".into())
        .unwrap();

    // empty user groups are listed (drop targets)
    assert_eq!(
        names(&v),
        vec![
            ("Privat".into(), vec![]),
            ("Firma".into(), vec![]),
            ("Ohne Gruppe".into(), s(&["Giro", "Visa", "Depot"]))
        ]
    );

    v.move_account_to_group(ids[0], Some(privat.clone()), None)
        .unwrap();
    v.move_account_to_group(ids[1], Some(privat.clone()), Some(0))
        .unwrap();
    v.move_account_to_group(ids[2], Some(firma.clone()), None)
        .unwrap();
    let gs = v.list_user_groups().unwrap();
    assert_eq!(
        gs.len(),
        2,
        "no 'Ohne Gruppe' when every account is grouped"
    );
    assert_eq!(
        names(&v)[0].1,
        s(&["Depot", "Giro"]),
        "index 0 puts Depot first"
    );
    assert_eq!(gs[0].balance_cents, 5_100_00);
    assert_eq!(gs[0].sf_symbol, "person");

    v.update_user_group(firma.clone(), "Geschäft".into(), "building.2".into(), true)
        .unwrap();
    assert!(
        v.update_user_group(firma.clone(), "PRIVAT".into(), "x".into(), true)
            .is_err()
    );
    assert!(
        v.update_user_group("nope".into(), "X".into(), "x".into(), true)
            .is_err()
    );

    v.reorder_user_groups(vec![firma.clone(), privat.clone()])
        .unwrap();
    v.reorder_accounts_in_group(Some(privat.clone()), vec![ids[0], ids[1], ids[2]])
        .unwrap();
    assert_eq!(
        names(&v),
        vec![
            ("Geschäft".into(), s(&["Visa"])),
            ("Privat".into(), s(&["Giro", "Depot"]))
        ]
    );

    // deleting keeps the accounts, they go to "Ohne Gruppe"
    v.delete_user_group(privat.clone()).unwrap();
    assert!(
        v.move_account_to_group(ids[0], Some(privat), None).is_err(),
        "deleted group"
    );
    assert_eq!(
        names(&v),
        vec![
            ("Geschäft".into(), s(&["Visa"])),
            ("Ohne Gruppe".into(), s(&["Giro", "Depot"]))
        ]
    );
    assert_eq!(v.list_accounts().unwrap().len(), 3);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn excluded_group_leaves_the_total() {
    let dir = temp_dir("total");
    let v = open(&dir, "a.db");
    let ids = seed(&v);
    let firma = v
        .create_user_group("Firma".into(), "briefcase".into())
        .unwrap();
    v.move_account_to_group(ids[1], Some(firma.clone()), None)
        .unwrap();
    let total = |v: &Vault| {
        v.balance_history(vec![], 1)
            .unwrap()
            .last()
            .unwrap()
            .balance_cents
    };
    assert_eq!(total(&v), 5_050_00);

    v.update_user_group(firma.clone(), "Firma".into(), "briefcase".into(), false)
        .unwrap();
    let accs = v.list_accounts().unwrap();
    assert!(!accs.iter().find(|a| a.id == ids[1]).unwrap().in_total);
    assert!(accs.iter().find(|a| a.id == ids[0]).unwrap().in_total);
    assert_eq!(total(&v), 50_00, "Depot excluded from the overall total");
    // explicitly selected accounts are still summed
    let one = v.balance_history(vec![ids[1]], 1).unwrap();
    assert_eq!(one.last().unwrap().balance_cents, 5_000_00);
    assert!(!v.list_user_groups().unwrap()[0].include_in_total);
    let _ = std::fs::remove_dir_all(dir);
}

/// GiroCrab/GiroCrab#208: an "Alle" group holding everything, with an "Alt"
/// subgroup of old accounts. Archived accounts and subgroups taken out of
/// the total must not count in the group sums.
#[test]
fn group_sums_skip_archived_accounts_and_excluded_subgroups() {
    let dir = temp_dir("sums208");
    let v = open(&dir, "a.db");
    let ids = seed(&v); // Giro 100, Depot 5000, Visa -50
    let alle = v.create_user_group("Alle".into(), "folder".into()).unwrap();
    let alt = v
        .create_user_group("Alt".into(), "archivebox".into())
        .unwrap();
    v.set_user_group_parent(alt.clone(), Some(alle.clone()))
        .unwrap();
    v.move_account_to_group(ids[0], Some(alle.clone()), None)
        .unwrap();
    v.move_account_to_group(ids[1], Some(alle.clone()), None)
        .unwrap();
    v.move_account_to_group(ids[2], Some(alt.clone()), None)
        .unwrap();
    let sums = |v: &Vault| -> HashMap<String, i64> {
        v.list_user_groups()
            .unwrap()
            .into_iter()
            .map(|g| (g.name, g.balance_cents))
            .collect()
    };
    let kind_sum = |v: &Vault| -> i64 {
        v.list_account_groups()
            .unwrap()
            .iter()
            .map(|g| g.balance_cents)
            .sum()
    };
    assert_eq!(sums(&v)["Alle"], 5_050_00);
    assert_eq!(sums(&v)["Alt"], -50_00);
    assert_eq!(kind_sum(&v), 5_050_00);

    // archiving the Visa: it stays in "Alt", but no sum counts it any more
    v.set_account_archived(ids[2], true).unwrap();
    let s = sums(&v);
    assert_eq!(s["Alt"], 0);
    assert_eq!(s["Alle"], 5_100_00);
    assert_eq!(kind_sum(&v), 5_100_00);
    let alt_group = v
        .list_user_groups()
        .unwrap()
        .into_iter()
        .find(|g| g.name == "Alt")
        .unwrap();
    assert_eq!(alt_group.accounts.len(), 1, "archived account still listed");
    v.set_account_archived(ids[2], false).unwrap();

    // "Alt" out of the total: its own header keeps showing its money sum
    // (review point 1 on #1100) – it only falls out of the overview figures
    // ("Alle" no longer adds it); accounts and bookings stay
    v.update_user_group(alt.clone(), "Alt".into(), "archivebox".into(), false)
        .unwrap();
    let s = sums(&v);
    assert_eq!(s["Alt"], -50_00, "own sum keeps showing");
    assert_eq!(s["Alle"], 5_100_00);

    // the parent out of the total too: both excluded groups keep showing
    // their own sums (review point 1 on #1100) — they only fall out of the
    // overview figures, never to zero in their own header
    v.update_user_group(alle.clone(), "Alle".into(), "folder".into(), false)
        .unwrap();
    let s = sums(&v);
    assert_eq!(s["Alle"], 5_100_00, "own sum keeps showing (Giro + Depot)");
    assert_eq!(s["Alt"], -50_00, "own sum keeps showing (Visa is back)");
    v.update_user_group(alt.clone(), "Alt".into(), "archivebox".into(), true)
        .unwrap();
    assert_eq!(
        sums(&v)["Alt"],
        -50_00,
        "own sum wins over the inherited exclusion"
    );
    // the re-included subgroup rolls up into the excluded parent's own sum
    assert_eq!(sums(&v)["Alle"], 5_050_00);

    // the account's own switch still applies inside an excluded group's own
    // sum (review point 1 on #1100): the group exclusion keeps the header,
    // the account switch keeps dropping the account from money sums
    v.update_user_group(alt.clone(), "Alt".into(), "archivebox".into(), false)
        .unwrap();
    v.set_account_include_in_total(ids[2], false).unwrap();
    assert_eq!(
        sums(&v)["Alt"],
        0,
        "the switched-out account leaves even the excluded group's own sum"
    );
    v.set_account_include_in_total(ids[2], true).unwrap();
    assert_eq!(sums(&v)["Alt"], -50_00);
    v.update_user_group(alt.clone(), "Alt".into(), "archivebox".into(), true)
        .unwrap();

    // both back in: the full sums return
    v.update_user_group(alle.clone(), "Alle".into(), "folder".into(), true)
        .unwrap();
    let s = sums(&v);
    assert_eq!(s["Alle"], 5_050_00);
    assert_eq!(s["Alt"], -50_00);
    let _ = std::fs::remove_dir_all(dir);
}

/// An order account (Bestellkonto) outside the totals sums its evidence value
/// only in a group of nothing but order accounts: in a group with money
/// accounts, and in the groups above, its negative balance would distort the
/// money sum.
#[test]
fn order_account_counts_only_in_a_group_of_order_accounts() {
    let dir = temp_dir("orders");
    let v = open(&dir, "a.db");
    let ids = seed(&v); // Giro 100, Depot 5000, Visa -50
    let order = {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, kind, balance_cents, include_in_total)
             VALUES ((SELECT MIN(id) FROM account_groups), 'O1', 'Bestellungen', 'order', -30000, 0)",
            [],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    let privat = v
        .create_user_group("Privat".into(), "folder".into())
        .unwrap();
    for id in [ids[0], order] {
        v.move_account_to_group(id, Some(privat.clone()), None)
            .unwrap();
    }
    let sum = |v: &Vault, name: &str| -> (i64, Vec<(String, i64)>) {
        let g = v
            .list_user_groups()
            .unwrap()
            .into_iter()
            .find(|g| g.name == name)
            .unwrap();
        let by_currency = g
            .balances
            .into_iter()
            .map(|c| (c.currency, c.cents))
            .collect();
        (g.balance_cents, by_currency)
    };
    // a group with a money account: only the Giro counts
    assert_eq!(sum(&v, "Privat"), (100_00, vec![("EUR".into(), 100_00)]));

    // a group of order accounts only shows their evidence value, but hands
    // nothing up to the group above
    let orders = v
        .create_user_group("Bestellkonten".into(), "shippingbox".into())
        .unwrap();
    v.move_account_to_group(order, Some(orders.clone()), None)
        .unwrap();
    assert_eq!(sum(&v, "Bestellkonten").0, -300_00);
    v.set_user_group_parent(orders.clone(), Some(privat.clone()))
        .unwrap();
    assert_eq!(sum(&v, "Bestellkonten").0, -300_00);
    assert_eq!(sum(&v, "Privat"), (100_00, vec![("EUR".into(), 100_00)]));

    // a parent whose subtree holds only order accounts shows their value too
    let archiv = v
        .create_user_group("Archiv".into(), "archivebox".into())
        .unwrap();
    v.set_user_group_parent(orders.clone(), Some(archiv.clone()))
        .unwrap();
    assert_eq!(sum(&v, "Archiv").0, -300_00);
    assert_eq!(sum(&v, "Privat").0, 100_00);
    v.set_user_group_parent(orders.clone(), Some(privat.clone()))
        .unwrap();

    // switched into the totals by the user, it is money everywhere
    v.set_account_include_in_total(order, true).unwrap();
    assert_eq!(sum(&v, "Privat").0, -200_00);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn new_bank_account_joins_its_siblings_group() {
    let dir = temp_dir("place");
    let v = open(&dir, "a.db");
    let ids = seed(&v);
    let mama = v.create_user_group("Mama".into(), "person".into()).unwrap();
    v.move_account_to_group(ids[0], Some(mama.clone()), None)
        .unwrap();
    v.move_account_to_group(ids[1], Some(mama.clone()), None)
        .unwrap();
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name) SELECT connection_id, group_id, 'A4', 'Neu' FROM accounts WHERE id = ?1",
        [ids[0]],
    )
    .unwrap();
    let new = db.last_insert_rowid();
    super::place_new_account(&db, new).unwrap();
    let (uuid, ms): (Option<String>, i64) = db
        .query_row(
            "SELECT user_group_uuid, placement_ms FROM accounts WHERE id = ?1",
            [new],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(uuid.as_deref(), Some(mama.as_str()));
    assert_eq!(
        ms, 0,
        "automatic placement never beats a user choice on sync"
    );

    // other login without grouped accounts → stays ungrouped
    db.execute("INSERT INTO accounts(group_id, external_ref, name) SELECT group_id, 'X', 'Bar' FROM accounts LIMIT 1", []).unwrap();
    let other = db.last_insert_rowid();
    super::place_new_account(&db, other).unwrap();
    let uuid: Option<String> = db
        .query_row(
            "SELECT user_group_uuid FROM accounts WHERE id = ?1",
            [other],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(uuid, None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn merge_newest_edit_wins_and_deletions_stick() {
    let dir = temp_dir("merge");
    let key = vec![7u8; 32];
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let ia = seed(&a);
    let ib = seed(&b);

    // A creates a group and moves Giro into it → B gets both
    let privat = a
        .create_user_group("Privat".into(), "person".into())
        .unwrap();
    a.move_account_to_group(ia[0], Some(privat.clone()), None)
        .unwrap();
    tick();
    let st = b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    assert!(st.groups_updated >= 2);
    assert_eq!(names(&b)[0], ("Privat".into(), s(&["Giro"])));

    // concurrent edits: B renames the group, A moves Visa in and renames an account
    b.update_user_group(privat.clone(), "Familie".into(), "person.2".into(), true)
        .unwrap();
    tick();
    a.move_account_to_group(ia[2], Some(privat.clone()), None)
        .unwrap();
    a.rename_account(ia[1], "Mein Depot".into()).unwrap();
    tick();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    a.merge_other_vault(b.file_path(), key.clone()).unwrap();
    for v in [&a, &b] {
        assert_eq!(
            names(v),
            vec![
                ("Familie".into(), s(&["Giro", "Visa"])),
                ("Ohne Gruppe".into(), s(&["Mein Depot"]))
            ]
        );
    }
    // an older rename doesn't overwrite a newer one
    let depot_b = ib[1];
    b.rename_account(depot_b, "Depot B".into()).unwrap();
    tick();
    a.rename_account(ia[1], "Depot A".into()).unwrap();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    a.merge_other_vault(b.file_path(), key.clone()).unwrap();
    for v in [&a, &b] {
        assert!(
            v.list_accounts()
                .unwrap()
                .iter()
                .any(|x| x.name == "Depot A")
        );
    }

    // saving the name an account already has is no edit: the other device's rename stays
    tick();
    a.rename_account(ia[1], "Depot neu".into()).unwrap();
    tick();
    b.rename_account(depot_b, "Depot A".into()).unwrap();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    a.merge_other_vault(b.file_path(), key.clone()).unwrap();
    for v in [&a, &b] {
        assert!(
            v.list_accounts()
                .unwrap()
                .iter()
                .any(|x| x.name == "Depot neu")
        );
    }

    // A deletes the group; B (which still has it) must not bring it back
    tick();
    a.delete_user_group(privat.clone()).unwrap();
    a.merge_other_vault(b.file_path(), key.clone()).unwrap();
    assert!(a.list_user_groups().unwrap().iter().all(|g| g.is_ungrouped));
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    for v in [&a, &b] {
        let gs = v.list_user_groups().unwrap();
        assert_eq!(gs.len(), 1);
        assert!(gs[0].is_ungrouped);
        assert_eq!(gs[0].accounts.len(), 3);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn merge_brings_new_accounts_with_their_group() {
    let dir = temp_dir("merge-new");
    let key = vec![7u8; 32];
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let ia = seed(&a);
    let g = a
        .create_user_group("Kinder".into(), "figure.and.child.holdinghands".into())
        .unwrap();
    a.move_account_to_group(ia[2], Some(g.clone()), None)
        .unwrap();
    let st = b.merge_other_vault(a.file_path(), key).unwrap();
    assert_eq!(st.accounts_added, 3);
    assert_eq!(names(&b)[0], ("Kinder".into(), s(&["Visa"])));
    let _ = std::fs::remove_dir_all(dir);
}

fn colors(v: &Vault) -> Vec<(String, String)> {
    let mut c: Vec<_> = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .map(|a| (a.name, a.color_hex))
        .collect();
    c.sort();
    c
}

#[test]
fn account_colors_default_stable_and_sync() {
    let dir = temp_dir("colors");
    let key = vec![7u8; 32];
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let bar = |v: &Vault| {
        let db = v.db().unwrap();
        db.execute(
            "INSERT OR IGNORE INTO account_groups(name) VALUES ('H')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name) \
             VALUES ((SELECT id FROM account_groups WHERE name = 'H'), 'unrelated', 'Bar')",
            [],
        )
        .unwrap();
    };
    // the same accounts, created in a different order → different local ids
    let ia = seed(&a);
    bar(&a);
    bar(&b);
    seed(&b);

    // same default colours on both devices, distinct, nothing stored
    let ca = colors(&a);
    assert_eq!(ca, colors(&b));
    let distinct: std::collections::HashSet<_> = ca.iter().map(|(_, c)| c.clone()).collect();
    assert_eq!(
        distinct.len(),
        ca.len(),
        "no two accounts share a default colour"
    );
    assert!(
        ca.iter()
            .all(|(_, c)| super::ACCOUNT_COLOR_PALETTE[..super::DISTINCT].contains(&c.as_str())),
        "a few accounts only get the clearly distinct hues"
    );
    assert!(
        ca.iter()
            .all(|(_, c)| super::ACCOUNT_COLOR_PALETTE.contains(&c.as_str()))
    );
    let stored: i64 = a
        .db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM accounts WHERE color_hex IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, 0);

    // a user choice syncs both ways; the newer one wins
    assert!(a.set_account_color(ia[0], Some("blue".into())).is_err());
    assert!(a.set_account_color(999, Some("#123456".into())).is_err());
    a.set_account_color(ia[0], Some("#abcdef".into())).unwrap();
    tick();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    let giro = |v: &Vault| {
        v.list_accounts()
            .unwrap()
            .into_iter()
            .find(|x| x.name == "Giro")
            .unwrap()
            .color_hex
    };
    assert_eq!(giro(&b), "#ABCDEF");
    let gb = b
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|x| x.name == "Giro")
        .unwrap()
        .id;
    b.set_account_color(gb, None).unwrap();
    tick();
    a.merge_other_vault(b.file_path(), key.clone()).unwrap();
    assert_eq!(
        giro(&a),
        ca.iter().find(|(n, _)| n == "Giro").unwrap().1,
        "reset to default syncs too"
    );
    assert_eq!(super::account_color_palette().len(), 12);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn group_color_syncs_newer_wins_and_resets() {
    let dir = temp_dir("groupcolor");
    let key = vec![7u8; 32];
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    seed(&a);
    seed(&b);
    let g = a
        .create_user_group("Privat".into(), "person".into())
        .unwrap();
    let color = |v: &Vault| {
        v.list_user_groups()
            .unwrap()
            .into_iter()
            .find(|x| x.uuid == g)
            .unwrap()
            .color_hex
    };
    assert_eq!(color(&a), "", "no colour until one is chosen");
    assert!(
        a.set_user_group_color(g.clone(), Some("blue".into()))
            .is_err()
    );
    assert!(
        a.set_user_group_color("nope".into(), Some("#123456".into()))
            .is_err()
    );
    a.set_user_group_color(g.clone(), Some("#abcdef".into()))
        .unwrap();
    assert_eq!(color(&a), "#ABCDEF");
    tick();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    assert_eq!(color(&b), "#ABCDEF");
    // a newer choice on the other device wins, also back to none
    b.set_user_group_color(g.clone(), None).unwrap();
    tick();
    a.merge_other_vault(b.file_path(), key.clone()).unwrap();
    assert_eq!(color(&a), "");
    let ungrouped = a
        .list_user_groups()
        .unwrap()
        .into_iter()
        .find(|x| x.is_ungrouped);
    assert!(ungrouped.is_none_or(|u| u.color_hex.is_empty()));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn account_symbol_choice_syncs_newer_wins() {
    let dir = temp_dir("symbols");
    let key = vec![7u8; 32];
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let ia = seed(&a);
    seed(&b);
    let giro = |v: &Vault| {
        v.list_accounts()
            .unwrap()
            .into_iter()
            .find(|x| x.name == "Giro")
            .unwrap()
    };
    assert!(a.set_account_symbol(ia[0], " ".into()).is_err());
    assert!(a.set_account_symbol(999, "house".into()).is_err());
    a.set_account_symbol(ia[0], "house".into()).unwrap();
    assert_eq!(giro(&a).sf_symbol, "house");
    tick();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    assert_eq!(giro(&b).sf_symbol, "house");
    // a later choice on the other device wins back
    let gb = giro(&b).id;
    b.set_account_symbol(gb, "briefcase".into()).unwrap();
    tick();
    a.merge_other_vault(b.file_path(), key.clone()).unwrap();
    assert_eq!(giro(&a).sf_symbol, "briefcase");
    // merging the older state again changes nothing
    b.merge_other_vault(a.file_path(), key).unwrap();
    assert_eq!(giro(&b).sf_symbol, "briefcase");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn account_symbol_reset_returns_to_kind_symbol_and_syncs() {
    // #169 on top of #183: the choice lives in `sf_symbol` + `symbol_ms`
    let dir = temp_dir("symbol-reset");
    let key = vec![7u8; 32];
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let ia = seed(&a);
    seed(&b);
    let giro = |v: &Vault| {
        v.list_accounts()
            .unwrap()
            .into_iter()
            .find(|x| x.name == "Giro")
            .unwrap()
    };
    assert!(a.reset_account_symbol(999).is_err());
    a.set_account_symbol(ia[0], "car".into()).unwrap();
    tick();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    assert_eq!(giro(&b).sf_symbol, "car");
    // back to the kind's symbol on B – and A follows
    let gb = giro(&b).id;
    b.reset_account_symbol(gb).unwrap();
    assert_eq!(giro(&b).sf_symbol, AccountKind::Checking.sf_symbol());
    tick();
    a.merge_other_vault(b.file_path(), key).unwrap();
    assert_eq!(giro(&a).sf_symbol, AccountKind::Checking.sf_symbol());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_a_symbol_the_user_picked_counts_as_own() {
    // #3237: the app keeps such a symbol instead of showing the bank's logo
    let dir = temp_dir("own-symbol");
    let v = open(&dir, "a.db");
    let ids = seed(&v);
    let own = || {
        v.list_accounts()
            .unwrap()
            .into_iter()
            .find(|x| x.id == ids[0])
            .unwrap()
            .custom_symbol
    };
    assert!(!own(), "the symbol of the kind");
    // a new kind leaves the stored symbol behind; nobody picked it
    v.set_account_kind(ids[0], AccountKind::CreditCard).unwrap();
    assert!(!own());
    v.set_account_symbol(ids[0], "car".into()).unwrap();
    assert!(own());
    // "Standardsymbol"
    v.reset_account_symbol(ids[0]).unwrap();
    assert!(!own());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn default_colors_distinct_up_to_twelve_and_respect_choices() {
    let dir = temp_dir("colors12");
    let v = open(&dir, "a.db");
    let ids = seed(&v);
    let add = |n: usize| {
        let db = v.db().unwrap();
        for i in 0..n {
            db.execute(
                "INSERT INTO accounts(group_id, external_ref, name) VALUES (1, ?1, ?1)",
                [format!("X{i}-{}", uuid::Uuid::new_v4())],
            )
            .unwrap();
        }
    };
    let counts = |v: &Vault| {
        let mut m: HashMap<String, usize> = HashMap::new();
        for a in v.list_accounts().unwrap() {
            *m.entry(a.color_hex).or_default() += 1;
        }
        m
    };
    // a chosen colour is reserved: no default account gets it
    v.set_account_color(ids[0], Some(super::ACCOUNT_COLOR_PALETTE[3].into()))
        .unwrap();
    add(9); // 12 accounts
    let c = counts(&v);
    assert_eq!(c.len(), 12, "12 accounts → 12 different colours");
    assert_eq!(c[super::ACCOUNT_COLOR_PALETTE[3]], 1);
    add(1); // 13th account: colours repeat as evenly as possible
    let c = counts(&v);
    assert_eq!(c.len(), 12);
    assert_eq!(c.values().max(), Some(&2));
    let _ = std::fs::remove_dir_all(dir);
}

/// Creates a group and gives it a fixed uuid, so a test knows which one
/// survives when two same-name groups are combined (the lower uuid).
fn group_with_uuid(v: &Vault, name: &str, uuid: &str) -> String {
    let made = v.create_user_group(name.into(), "folder".into()).unwrap();
    v.db()
        .unwrap()
        .execute(
            "UPDATE user_groups SET uuid = ?2 WHERE uuid = ?1",
            params![made, uuid],
        )
        .unwrap();
    uuid.to_string()
}

fn live_groups(v: &Vault) -> Vec<(String, String)> {
    v.list_user_groups()
        .unwrap()
        .into_iter()
        .filter(|g| !g.is_ungrouped)
        .map(|g| (g.uuid, g.name))
        .collect()
}

#[test]
fn same_name_groups_combine_on_sync() {
    let dir = temp_dir("samename");
    let key = vec![7u8; 32];
    let (a, b, c) = (open(&dir, "a.db"), open(&dir, "b.db"), open(&dir, "c.db"));
    let (ia, ib, ic) = (seed(&a), seed(&b), seed(&c));
    let keep = "00000000-0000-4000-8000-000000000000";
    let lose = "ffffffff-ffff-4fff-8fff-ffffffffffff";

    // both devices create "Privat" independently (different case even)
    group_with_uuid(&a, "Privat", keep);
    a.move_account_to_group(ia[0], Some(keep.into()), None)
        .unwrap();
    tick();
    group_with_uuid(&b, "privat", lose);
    b.update_user_group(lose.into(), "privat".into(), "person".into(), false)
        .unwrap();
    b.move_account_to_group(ib[2], Some(lose.into()), None)
        .unwrap();
    // C only knows B's group so far and puts Depot into it
    c.merge_other_vault(b.file_path(), key.clone()).unwrap();
    tick();
    c.move_account_to_group(ic[1], Some(lose.into()), None)
        .unwrap();
    tick();

    // A ← B, B ← A: one group, same uuid, newest settings, both accounts
    a.merge_other_vault(b.file_path(), key.clone()).unwrap();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    for v in [&a, &b] {
        assert_eq!(live_groups(v), vec![(keep.into(), "privat".into())]);
        let g = &v.list_user_groups().unwrap()[0];
        assert_eq!(g.sf_symbol, "person");
        assert!(!g.include_in_total);
        let mut accs: Vec<_> = g.accounts.iter().map(|x| x.name.clone()).collect();
        accs.sort();
        assert_eq!(accs, s(&["Giro", "Visa"]));
    }
    assert_eq!(synced_state(&a), synced_state(&b));
    // C hasn't seen the combination yet: its later placement into the old
    // group follows the pointer instead of dropping to "Ohne Gruppe"
    c.merge_other_vault(a.file_path(), key.clone()).unwrap();
    a.merge_other_vault(c.file_path(), key.clone()).unwrap();
    for v in [&a, &c] {
        assert_eq!(live_groups(v), vec![(keep.into(), "privat".into())]);
        assert_eq!(v.list_user_groups().unwrap()[0].accounts.len(), 3);
    }
    // the group is no longer stuck: saving it (same name) works, and so does
    // a case-only rename
    a.update_user_group(keep.into(), "privat".into(), "house".into(), true)
        .unwrap();
    a.update_user_group(keep.into(), "Privat".into(), "house".into(), true)
        .unwrap();
    assert_eq!(live_groups(&a), vec![(keep.into(), "Privat".into())]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn deleted_group_stays_deleted_after_later_rename() {
    let dir = temp_dir("delwins");
    let key = vec![7u8; 32];
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let (ia, ib) = (seed(&a), seed(&b));
    let g = a.create_user_group("Haus".into(), "house".into()).unwrap();
    a.move_account_to_group(ia[0], Some(g.clone()), None)
        .unwrap();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    tick();

    a.delete_user_group(g.clone()).unwrap();
    tick();
    // B, not synced yet, renames the group and moves another account in
    b.update_user_group(g.clone(), "Wohnung".into(), "house".into(), true)
        .unwrap();
    b.move_account_to_group(ib[1], Some(g.clone()), None)
        .unwrap();
    tick();

    a.merge_other_vault(b.file_path(), key.clone()).unwrap();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    assert_eq!(synced_state(&a), synced_state(&b));
    for v in [&a, &b] {
        let gs = v.list_user_groups().unwrap();
        assert_eq!(gs.len(), 1, "deleted group came back");
        assert!(gs[0].is_ungrouped);
        assert_eq!(gs[0].accounts.len(), 3);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn user_merges_groups_and_other_devices_follow() {
    let dir = temp_dir("usermerge");
    let key = vec![7u8; 32];
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let ia = seed(&a);
    seed(&b);
    let privat = a
        .create_user_group("Privat".into(), "person".into())
        .unwrap();
    let familie = a
        .create_user_group("Familie".into(), "person.2".into())
        .unwrap();
    a.move_account_to_group(ia[0], Some(privat.clone()), None)
        .unwrap();
    a.move_account_to_group(ia[1], Some(familie.clone()), None)
        .unwrap();
    a.move_account_to_group(ia[2], Some(familie.clone()), None)
        .unwrap();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    tick();

    a.merge_user_groups(familie.clone(), privat.clone())
        .unwrap();
    assert_eq!(
        names(&a),
        vec![("Privat".into(), s(&["Giro", "Depot", "Visa"]))]
    );
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    a.merge_other_vault(b.file_path(), key.clone()).unwrap();
    for v in [&a, &b] {
        assert_eq!(
            names(v),
            vec![("Privat".into(), s(&["Giro", "Depot", "Visa"]))]
        );
    }
    assert!(a.merge_user_groups(familie, privat).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

fn user_version(v: &Vault) -> i64 {
    v.db()
        .unwrap()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap()
}

fn columns(v: &Vault, table: &str) -> Vec<String> {
    let db = v.db().unwrap();
    let mut st = db
        .prepare("SELECT name FROM pragma_table_info(?1)")
        .unwrap();
    st.query_map([table], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn total(v: &Vault) -> i64 {
    v.balance_history(vec![], 1)
        .unwrap()
        .last()
        .unwrap()
        .balance_cents
}

/// Takes the v7 additions out again, leaving the schema a v6 build (GiroCrab
/// ≤ 0.5.x, `main` before this PR) writes: no `user_groups` table, none of
/// the new `accounts` columns, `user_version` 6.
fn downgrade_to_v6(v: &Vault) {
    let db = v.db().unwrap();
    db.execute_batch("DROP TABLE user_groups; DROP TABLE sync_log;")
        .unwrap();
    for (col, _) in super::ACCOUNT_COLUMNS {
        db.execute_batch(&format!("ALTER TABLE accounts DROP COLUMN {col};"))
            .unwrap();
    }
    db.execute_batch("PRAGMA user_version = 6;").unwrap();
}

/// (a) A vault written by a v6 build is migrated in place when the new build
/// opens it: nothing is lost, all accounts land in "Ohne Gruppe" and count
/// towards the total, and opening it again changes nothing.
#[test]
fn v6_vault_is_migrated_by_this_build() {
    let dir = temp_dir("v6");
    let v = open(&dir, "vault.db");
    let ids = seed(&v);
    downgrade_to_v6(&v);
    assert_eq!(user_version(&v), 6);
    assert!(!columns(&v, "accounts").contains(&"user_group_uuid".to_string()));
    assert!(columns(&v, "user_groups").is_empty());
    // what a v6 build shows as the total: all accounts
    let before: i64 = v
        .db()
        .unwrap()
        .query_row("SELECT sum(balance_cents) FROM accounts", [], |r| r.get(0))
        .unwrap();
    drop(v);

    for round in 0..2 {
        let v = open(&dir, "vault.db");
        assert_eq!(
            user_version(&v),
            crate::vault::SCHEMA_VERSION,
            "round {round}"
        );
        let cols = columns(&v, "accounts");
        for (col, _) in super::ACCOUNT_COLUMNS {
            assert!(cols.contains(&col.to_string()), "accounts.{col}");
        }
        assert!(columns(&v, "user_groups").contains(&"merged_into".to_string()));
        assert_eq!(total(&v), before, "visible total unchanged");
        let accs = v.list_accounts().unwrap();
        assert_eq!(accs.len(), 3);
        assert!(accs.iter().all(|a| a.in_total && !a.color_hex.is_empty()));
        if round == 0 {
            assert!(accs.iter().all(|a| a.user_group_uuid.is_none()));
            assert_eq!(
                names(&v),
                vec![("Ohne Gruppe".into(), s(&["Giro", "Visa", "Depot"]))]
            );
            // usable right away
            let g = v
                .create_user_group("Privat".into(), "person".into())
                .unwrap();
            v.move_account_to_group(ids[0], Some(g), None).unwrap();
        } else {
            // opening again changes nothing
            assert_eq!(names(&v)[0], ("Privat".into(), s(&["Giro"])));
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// (c) A v7 vault opened and written by a v6 build, then opened by this build
/// again. A v6 build never lowers `user_version` (it only migrates when the
/// version is below 6) and writes accounts with explicit column lists, so the
/// v7 columns keep their values or defaults. Simulated here with the
/// statements a v6 build runs: a rename (`rename_account` without `name_ms`)
/// and a new account from a bank sync (no group placement).
#[test]
fn v7_vault_survives_a_round_trip_through_a_v6_build() {
    let dir = temp_dir("roundtrip");
    let v = open(&dir, "vault.db");
    let ids = seed(&v);
    let firma = v
        .create_user_group("Firma".into(), "briefcase".into())
        .unwrap();
    v.move_account_to_group(ids[0], Some(firma.clone()), None)
        .unwrap();
    v.update_user_group(firma.clone(), "Firma".into(), "briefcase".into(), false)
        .unwrap();
    v.set_account_color(ids[0], Some("#DC2626".into())).unwrap();
    drop(v);

    // --- the v6 build ---
    {
        let v = open(&dir, "vault.db");
        let db = v.db().unwrap();
        db.execute(
            "UPDATE accounts SET name = 'Geschäftskonto' WHERE id = ?1",
            [ids[0]],
        )
        .unwrap();
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, kind, balance_cents)
             SELECT connection_id, group_id, 'A4', 'Tagesgeld', 'savings', 1000_00 FROM accounts WHERE id = ?1",
            [ids[0]],
        )
        .unwrap();
    }

    // --- back in this build ---
    let v = open(&dir, "vault.db");
    assert_eq!(user_version(&v), crate::vault::SCHEMA_VERSION);
    let gs = v.list_user_groups().unwrap();
    assert_eq!(gs[0].uuid, firma);
    assert!(!gs[0].include_in_total);
    let mut listed = names(&v);
    listed[1].1.sort();
    assert_eq!(
        listed,
        vec![
            ("Firma".into(), s(&["Geschäftskonto"])),
            ("Ohne Gruppe".into(), s(&["Depot", "Tagesgeld", "Visa"]))
        ]
    );
    let accs = v.list_accounts().unwrap();
    let giro = accs.iter().find(|a| a.id == ids[0]).unwrap();
    assert_eq!(giro.color_hex, "#DC2626");
    // the account the v6 build added counts towards the total; Firma doesn't
    assert_eq!(total(&v), 5_000_00 - 50_00 + 1000_00);
    let _ = std::fs::remove_dir_all(dir);
}

/// Known limit, pinned: a rename made by a v6 build carries no `name_ms`, so
/// an older but stamped rename from a v7 device wins the next merge.
#[test]
fn v6_rename_loses_against_a_stamped_rename_on_merge() {
    let dir = temp_dir("v6rename");
    let key = vec![7u8; 32];
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let ia = seed(&a);
    let ib = seed(&b);
    b.rename_account(ib[0], "Giro (B)".into()).unwrap();
    tick();
    // later, a v6 build renames the same account on A without a stamp
    a.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET name = 'Giro (A, v6)' WHERE id = ?1",
            [ia[0]],
        )
        .unwrap();
    a.merge_other_vault(b.file_path(), key).unwrap();
    let name = |v: &Vault, id: i64| {
        v.list_accounts()
            .unwrap()
            .into_iter()
            .find(|x| x.id == id)
            .unwrap()
            .name
    };
    assert_eq!(name(&a, ia[0]), "Giro (B)");
    let _ = std::fs::remove_dir_all(dir);
}

/// Everything that syncs, keyed by synced identities only: both devices
/// must end up byte-for-byte equal here after merging both ways.
#[allow(clippy::type_complexity)]
fn synced_state(
    v: &Vault,
) -> (
    Vec<(
        String,
        String,
        String,
        i64,
        i64,
        Option<i64>,
        Option<String>,
    )>,
    Vec<(String, Option<String>, i64, i64, String)>,
) {
    let db = v.db().unwrap();
    let groups = db
        .prepare(
            "SELECT uuid, name, sf_symbol, include_in_total, sort_order, deleted_ms, merged_into
             FROM user_groups ORDER BY uuid",
        )
        .unwrap()
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let accounts = db
        .prepare(
            "SELECT external_ref, user_group_uuid, user_sort_order, placement_ms, name
             FROM accounts ORDER BY external_ref",
        )
        .unwrap()
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    (groups, accounts)
}

fn sync_both_ways(a: &Vault, b: &Vault) {
    let key = vec![7u8; 32];
    a.merge_other_vault(b.file_path(), key.clone()).unwrap();
    b.merge_other_vault(a.file_path(), key).unwrap();
}

/// Review point 3: edits of different fields on two devices both survive.
#[test]
fn concurrent_edits_of_different_fields_both_survive() {
    let dir = temp_dir("fields");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    seed(&a);
    seed(&b);
    let g = a
        .create_user_group("Privat".into(), "folder".into())
        .unwrap();
    let h = a
        .create_user_group("Firma".into(), "folder".into())
        .unwrap();
    sync_both_ways(&a, &b);
    tick();
    // A renames and reorders; later B changes symbol and total flag
    a.update_user_group(g.clone(), "Familie".into(), "folder".into(), true)
        .unwrap();
    a.reorder_user_groups(vec![h.clone(), g.clone()]).unwrap();
    tick();
    b.update_user_group(g.clone(), "Privat".into(), "house".into(), false)
        .unwrap();
    tick();
    sync_both_ways(&a, &b);
    for v in [&a, &b] {
        let gs = live_groups(v);
        assert_eq!(
            gs,
            vec![(h.clone(), "Firma".into()), (g.clone(), "Familie".into())]
        );
        let fam = v
            .list_user_groups()
            .unwrap()
            .into_iter()
            .find(|x| x.uuid == g)
            .unwrap();
        assert_eq!(fam.sf_symbol, "house");
        assert!(!fam.include_in_total);
    }
    assert_eq!(synced_state(&a), synced_state(&b));
    let _ = std::fs::remove_dir_all(dir);
}

/// Review point 4: sort positions that collide after a merge still give
/// the same order on every device (no local ids in the tie-break).
#[test]
fn order_inside_a_group_is_the_same_on_every_device() {
    let dir = temp_dir("order");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let ia = seed(&a);
    let ib = seed(&b);
    // Giro and Visa of the same kind, and B's local ids in the other order
    for v in [&a, &b] {
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET kind = 'checking' WHERE external_ref = 'A3'",
                [],
            )
            .unwrap();
    }
    b.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET id = id + 100 WHERE external_ref = 'A1'",
            [],
        )
        .unwrap();
    let ib = [ib[0] + 100, ib[1], ib[2]];
    let g = a.create_user_group("Alle".into(), "folder".into()).unwrap();
    sync_both_ways(&a, &b);
    // each device puts a different account of that kind first → both at 0
    a.move_account_to_group(ia[0], Some(g.clone()), Some(0))
        .unwrap();
    b.move_account_to_group(ib[2], Some(g.clone()), Some(0))
        .unwrap();
    sync_both_ways(&a, &b);
    let ga = names(&a);
    assert_eq!(ga[0].1.len(), 2, "both accounts in the group");
    assert_eq!(ga, names(&b));
    assert_eq!(synced_state(&a), synced_state(&b));
    let _ = std::fs::remove_dir_all(dir);
}

/// (name, depth, sum, own accounts) of all named groups, in list order.
fn tree(v: &Vault) -> Vec<(String, u32, i64, Vec<String>)> {
    v.list_user_groups()
        .unwrap()
        .into_iter()
        .filter(|g| !g.is_ungrouped)
        .map(|g| {
            (
                g.name,
                g.depth,
                g.balance_cents,
                g.accounts.into_iter().map(|a| a.name).collect(),
            )
        })
        .collect()
}

fn group(v: &Vault, name: &str) -> crate::models::UserGroup {
    v.list_user_groups()
        .unwrap()
        .into_iter()
        .find(|g| g.name == name)
        .unwrap()
}

/// (EUR sum, per-currency sums) of a group.
fn currency_sums(g: crate::models::UserGroup) -> (i64, Vec<(String, i64)>) {
    (
        g.balance_cents,
        g.balances
            .into_iter()
            .map(|c| (c.currency, c.cents))
            .collect(),
    )
}

/// A group shows every currency, not just EUR (#1844): per currency, EUR
/// last, rolled up into the parent; `balance_cents` stays the EUR sum.
#[test]
fn group_balances_list_every_currency() {
    let dir = temp_dir("currencies");
    let v = open(&dir, "a.db");
    let ids = seed(&v);
    v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET currency = 'USD' WHERE id = ?1",
            params![ids[1]],
        )
        .unwrap();
    let top = v.create_user_group("Oben".into(), "folder".into()).unwrap();
    let sub = v
        .create_user_group("Unten".into(), "folder".into())
        .unwrap();
    v.set_user_group_parent(sub.clone(), Some(top.clone()))
        .unwrap();
    v.move_account_to_group(ids[0], Some(top.clone()), None)
        .unwrap();
    v.move_account_to_group(ids[1], Some(sub.clone()), None)
        .unwrap();
    let usd = ("USD".to_string(), 5_000_00);
    let eur = ("EUR".to_string(), 100_00);
    assert_eq!(currency_sums(group(&v, "Unten")), (0, vec![usd.clone()]));
    assert_eq!(
        currency_sums(group(&v, "Oben")),
        (100_00, vec![usd.clone(), eur.clone()])
    );
    // the account left without a group: EUR only
    let rest = v
        .list_user_groups()
        .unwrap()
        .into_iter()
        .find(|g| g.is_ungrouped)
        .unwrap();
    assert_eq!(
        currency_sums(rest),
        (-50_00, vec![("EUR".to_string(), -50_00)])
    );

    // an excluded subgroup keeps its own sums but no longer counts above
    v.update_user_group(sub.clone(), "Unten".into(), "folder".into(), false)
        .unwrap();
    assert_eq!(currency_sums(group(&v, "Unten")), (0, vec![usd]));
    assert_eq!(currency_sums(group(&v, "Oben")), (100_00, vec![eur]));
    let _ = std::fs::remove_dir_all(dir);
}

/// An account without a currency counts as EUR and codes are upper case,
/// like „Alle Konten“ (#2154): the group row never drops such an account.
#[test]
fn group_sums_count_empty_currency_as_eur() {
    let dir = temp_dir("empty-currency");
    let v = open(&dir, "a.db");
    let ids = seed(&v);
    {
        let db = v.db().unwrap();
        db.execute(
            "UPDATE accounts SET currency = '' WHERE id = ?1",
            params![ids[0]],
        )
        .unwrap();
        db.execute(
            "UPDATE accounts SET currency = 'usd' WHERE id = ?1",
            params![ids[1]],
        )
        .unwrap();
    }
    let x = v.create_user_group("X".into(), "folder".into()).unwrap();
    v.move_account_to_group(ids[0], Some(x.clone()), None)
        .unwrap();
    v.move_account_to_group(ids[1], Some(x.clone()), None)
        .unwrap();
    let want = (
        100_00,
        vec![("USD".to_string(), 5_000_00), ("EUR".to_string(), 100_00)],
    );
    assert_eq!(currency_sums(group(&v, "X")), want);
    // an excluded group keeps its own sums by the same rule
    v.update_user_group(x, "X".into(), "folder".into(), false)
        .unwrap();
    assert_eq!(currency_sums(group(&v, "X")), want);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn subgroups_nest_sum_up_and_inherit_the_total_switch() {
    let dir = temp_dir("nest");
    let v = open(&dir, "a.db");
    let ids = seed(&v);
    let new = |n: &str| v.create_user_group(n.into(), "folder".into()).unwrap();
    let (immo, nsu, hn, privat) = (
        new("Immobilien"),
        new("ETW Neckarsulm"),
        new("ETW Heilbronn"),
        new("Privat"),
    );
    v.set_user_group_parent(nsu.clone(), Some(immo.clone()))
        .unwrap();
    v.set_user_group_parent(hn.clone(), Some(immo.clone()))
        .unwrap();
    v.move_account_to_group(ids[0], Some(nsu.clone()), None)
        .unwrap();
    v.move_account_to_group(ids[1], Some(hn.clone()), None)
        .unwrap();
    v.move_account_to_group(ids[2], Some(immo.clone()), None)
        .unwrap();
    assert_eq!(
        tree(&v),
        vec![
            ("Immobilien".into(), 0, 5_050_00, s(&["Visa"])),
            ("ETW Neckarsulm".into(), 1, 100_00, s(&["Giro"])),
            ("ETW Heilbronn".into(), 1, 5_000_00, s(&["Depot"])),
            ("Privat".into(), 0, 0, vec![]),
        ]
    );
    assert_eq!(group(&v, "ETW Heilbronn").parent_uuid, Some(immo.clone()));

    // not into itself or its own subgroups; unknown groups are rejected
    assert!(
        v.set_user_group_parent(immo.clone(), Some(immo.clone()))
            .is_err()
    );
    assert!(
        v.set_user_group_parent(immo.clone(), Some(nsu.clone()))
            .is_err()
    );
    assert!(
        v.set_user_group_parent(immo.clone(), Some("nope".into()))
            .is_err()
    );
    // deeper nesting, and back to the top level
    v.set_user_group_parent(immo.clone(), Some(privat.clone()))
        .unwrap();
    assert_eq!(
        tree(&v)
            .iter()
            .map(|g| (g.0.as_str(), g.1, g.2))
            .collect::<Vec<_>>(),
        vec![
            ("Privat", 0, 5_050_00),
            ("Immobilien", 1, 5_050_00),
            ("ETW Neckarsulm", 2, 100_00),
            ("ETW Heilbronn", 2, 5_000_00),
        ]
    );
    v.set_user_group_parent(immo.clone(), None).unwrap();

    // excluding the parent excludes the accounts of its subgroups too
    v.update_user_group(immo.clone(), "Immobilien".into(), "house".into(), false)
        .unwrap();
    assert!(v.list_accounts().unwrap().iter().all(|a| !a.in_total));
    let hn_group = group(&v, "ETW Heilbronn");
    assert!(hn_group.include_in_total && !hn_group.in_total);
    assert_eq!(
        v.balance_history(vec![], 1)
            .unwrap()
            .last()
            .unwrap()
            .balance_cents,
        0
    );
    v.update_user_group(immo.clone(), "Immobilien".into(), "house".into(), true)
        .unwrap();

    // deleting a subgroup moves its accounts up into the parent …
    v.delete_user_group(nsu).unwrap();
    assert_eq!(
        tree(&v)[0],
        ("Immobilien".into(), 0, 5_050_00, s(&["Visa", "Giro"]))
    );
    // … and deleting the parent moves its subgroups up, its accounts to "Ohne Gruppe"
    v.delete_user_group(immo).unwrap();
    assert_eq!(
        names(&v),
        vec![
            ("ETW Heilbronn".to_string(), s(&["Depot"])),
            ("Privat".to_string(), vec![]),
            ("Ohne Gruppe".to_string(), s(&["Visa", "Giro"])),
        ]
    );
    assert_eq!(group(&v, "ETW Heilbronn").depth, 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn nesting_syncs_and_survives_conflicts() {
    let dir = temp_dir("nest-sync");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let (ia, _) = (seed(&a), seed(&b));
    let new = |n: &str| a.create_user_group(n.into(), "folder".into()).unwrap();
    let (x, y, z) = (new("X"), new("Y"), new("Z"));
    a.move_account_to_group(ia[0], Some(y.clone()), None)
        .unwrap();
    a.set_user_group_parent(y.clone(), Some(x.clone())).unwrap();
    tick();
    sync_both_ways(&a, &b);
    let shape = |v: &Vault| {
        tree(v)
            .into_iter()
            .map(|g| (g.0, g.1, g.2))
            .collect::<Vec<_>>()
    };
    let nested = vec![
        ("X".to_string(), 0, 100_00),
        ("Y".to_string(), 1, 100_00),
        ("Z".to_string(), 0, 0),
    ];
    assert_eq!(shape(&a), nested);
    assert_eq!(shape(&b), nested);

    // both devices nest two groups into each other: no loop, same tree on both
    a.set_user_group_parent(z.clone(), Some(y.clone())).unwrap();
    tick();
    b.set_user_group_parent(x.clone(), Some(z.clone())).unwrap();
    tick();
    sync_both_ways(&a, &b);
    assert_eq!(shape(&a), shape(&b));
    assert_eq!(shape(&a).len(), 3, "every group is still listed");
    assert!(shape(&a).iter().any(|g| g.1 == 0));

    // a parent deleted on one device: its subgroups move up on the other
    b.set_user_group_parent(x.clone(), None).unwrap();
    b.set_user_group_parent(z.clone(), None).unwrap();
    tick();
    sync_both_ways(&a, &b);
    assert_eq!(shape(&a), nested);
    // (B still has Y inside X when A deletes X)
    a.delete_user_group(x).unwrap();
    tick();
    sync_both_ways(&a, &b);
    let flat = vec![("Y".to_string(), 0, 100_00), ("Z".to_string(), 0, 0)];
    assert_eq!(shape(&a), flat);
    assert_eq!(shape(&b), flat);

    // combining groups takes the subgroups along
    a.set_user_group_parent(y.clone(), Some(z.clone())).unwrap();
    let w = a.create_user_group("W".into(), "folder".into()).unwrap();
    a.merge_user_groups(z, w).unwrap();
    tick();
    sync_both_ways(&a, &b);
    let merged = vec![("W".to_string(), 0, 100_00), ("Y".to_string(), 1, 100_00)];
    assert_eq!(shape(&a), merged);
    assert_eq!(shape(&b), merged);
    let _ = std::fs::remove_dir_all(dir);
}

fn account(v: &Vault, name: &str) -> crate::models::Account {
    v.list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.name == name)
        .unwrap()
}

fn archived(v: &Vault, name: &str) -> Option<i64> {
    account(v, name).archived_unix
}

#[test]
fn archived_account_keeps_group_and_history_but_leaves_total_and_rules() {
    let dir = temp_dir("archive");
    let v = open(&dir, "a.db");
    let ids = seed(&v);
    let umzug = v
        .create_user_group("Depotumzug".into(), "folder".into())
        .unwrap();
    v.move_account_to_group(ids[1], Some(umzug.clone()), None)
        .unwrap();
    {
        let db = v.db().unwrap();
        for (acc, ext) in [(ids[0], "g1"), (ids[1], "d1")] {
            db.execute(
                "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty)
                 VALUES (?1, ?2, date('now', 'localtime', '-1 day'), -10_00, 'Bäckerei Krume')",
                params![acc, ext],
            )
            .unwrap();
        }
        db.execute("INSERT INTO categories(name) VALUES ('Essen')", [])
            .unwrap();
    }
    let current_total = |v: &Vault| -> i64 {
        v.list_accounts()
            .unwrap()
            .into_iter()
            .filter(|a| a.in_total && a.currency == "EUR")
            .map(|a| a.balance_cents)
            .sum()
    };
    assert_eq!(current_total(&v), 5_050_00);
    assert!(v.set_account_archived(999, true).is_err());

    v.set_account_archived(ids[1], true).unwrap();
    let depot = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == ids[1])
        .unwrap();
    let since = depot.archived_unix.expect("archived");
    assert!(!depot.in_total);
    assert!(
        depot.in_history,
        "archived account stays eligible for history"
    );
    assert_eq!(depot.transaction_count, 1, "bookings kept");
    assert_eq!(
        current_total(&v),
        50_00,
        "archived account leaves the current overall total"
    );
    // leaves today's aggregate chart point immediately (#2781), while keeping pre-archive history
    let agg = v.balance_history(vec![], 3).unwrap();
    assert_eq!(
        agg.iter().map(|p| p.balance_cents).collect::<Vec<_>>(),
        vec![5_070_00, 5_050_00, 50_00]
    );
    // still a member of its group, but no longer in its sum (GiroCrab/GiroCrab#208);
    // an explicit selection keeps its history
    let groups = v.list_user_groups().unwrap();
    let g = groups.iter().find(|g| g.uuid == umzug).unwrap();
    assert_eq!(g.accounts.len(), 1);
    assert_eq!(g.balance_cents, 0);
    let hist = v.balance_history(vec![ids[1]], 3).unwrap();
    assert_eq!(hist.last().unwrap().balance_cents, 5_000_00);
    assert_eq!(hist.first().unwrap().balance_cents, 5_010_00);
    // archiving again keeps the date
    tick();
    v.set_account_archived(ids[1], true).unwrap();
    assert_eq!(archived(&v, "Depot"), Some(since));

    // rules only touch bookings of active accounts
    let cat: i64 = v
        .db()
        .unwrap()
        .query_row("SELECT id FROM categories WHERE name = 'Essen'", [], |r| {
            r.get(0)
        })
        .unwrap();
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO rules(name, category_id, pattern) VALUES ('Bäcker', ?1, 'krume')",
            [cat],
        )
        .unwrap();
    assert_eq!(v.apply_rules(false).unwrap(), 1);
    let cats = |v: &Vault| -> Vec<(String, Option<i64>)> {
        let db = v.db().unwrap();
        let mut st = db
            .prepare("SELECT external_id, category_id FROM transactions ORDER BY external_id")
            .unwrap();

        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(
        cats(&v),
        vec![("d1".into(), None), ("g1".into(), Some(cat))]
    );

    // reactivated: back in the total, rules apply again
    v.set_account_archived(ids[1], false).unwrap();
    assert_eq!(archived(&v, "Depot"), None);
    assert_eq!(current_total(&v), 5_050_00);
    assert_eq!(v.apply_rules(false).unwrap(), 1);
    assert_eq!(cats(&v)[0].1, Some(cat));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn archived_state_syncs_and_newest_change_wins() {
    let dir = temp_dir("archive-sync");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let key = vec![7u8; 32];
    let (ia, _) = (seed(&a), seed(&b));
    a.set_account_archived(ia[0], true).unwrap();
    tick();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    assert_eq!(archived(&b, "Giro"), archived(&a, "Giro"));
    assert!(archived(&b, "Giro").is_some());
    assert_eq!(archived(&b, "Visa"), None);

    // reactivated on B later: wins on A, and an old archive never comes back
    let gb = b
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|x| x.name == "Giro")
        .unwrap()
        .id;
    b.set_account_archived(gb, false).unwrap();
    tick();
    a.merge_other_vault(b.file_path(), key.clone()).unwrap();
    assert_eq!(archived(&a, "Giro"), None);
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    assert_eq!(archived(&b, "Giro"), None);

    // an account new to the other device arrives archived
    let c = open(&dir, "c.db");
    a.set_account_archived(ia[2], true).unwrap();
    c.merge_other_vault(a.file_path(), key).unwrap();
    assert!(archived(&c, "Visa").is_some());
    assert_eq!(archived(&c, "Giro"), None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn account_color_hash_never_changes() {
    // Every device must pick the same default colour for the same account.
    assert_eq!(
        crate::user_groups::account_color_hash("fints", "12345678", "user", "ACC-1"),
        0x0f11_c659_fa84_e823
    );
}

fn note(v: &Vault, name: &str) -> String {
    account(v, name).note
}

/// #980: the account note syncs like the name (it used to be a vault setting
/// keyed by the local account id, which no merge read).
#[test]
fn account_notes_sync_both_ways() {
    let dir = temp_dir("notes");
    let key = vec![7u8; 32];
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    // the same accounts under different local ids
    let ia = seed(&a);
    {
        let db = b.db().unwrap();
        db.execute("INSERT INTO account_groups(name) VALUES ('H')", [])
            .unwrap();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name) \
             VALUES ((SELECT id FROM account_groups WHERE name = 'H'), 'bar', 'Bar')",
            [],
        )
        .unwrap();
    }
    let ib = seed(&b);
    assert_ne!(ia, ib);

    assert!(a.set_account_note(999, "x".into()).is_err());
    a.set_account_note(ia[0], "  Reisekasse \n".into()).unwrap();
    assert_eq!(note(&a, "Giro"), "Reisekasse");
    tick();
    let st = b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    assert!(
        st.groups_updated > 0,
        "a merge that only brings a note reloads the app"
    );
    assert_eq!(note(&b, "Giro"), "Reisekasse");
    assert_eq!(note(&b, "Depot"), "");

    // the newer edit wins; saving an unchanged note is no edit (nothing to sync)
    b.set_account_note(ib[0], "Urlaub".into()).unwrap();
    tick();
    let before = a.change_count();
    a.set_account_note(ia[0], "Reisekasse".into()).unwrap();
    assert_eq!(a.change_count(), before);
    a.set_account_note(ia[1], "Sparplan".into()).unwrap();
    tick();
    sync_both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(note(v, "Giro"), "Urlaub");
        assert_eq!(note(v, "Depot"), "Sparplan");
    }

    // a cleared note syncs too
    b.set_account_note(ib[1], String::new()).unwrap();
    tick();
    sync_both_ways(&a, &b);
    assert_eq!(note(&a, "Depot"), "");

    // an account new to the other device arrives with its note
    let c = open(&dir, "c.db");
    c.merge_other_vault(a.file_path(), key).unwrap();
    assert_eq!(note(&c, "Giro"), "Urlaub");
    let _ = std::fs::remove_dir_all(dir);
}

fn bank_label(v: &Vault, name: &str) -> Option<String> {
    account(v, name).bank_label
}

/// #1467: what the sidebar shows instead of the bank name – `None` the bank
/// name, `Some("")` nothing, else the user's own text.
#[test]
fn bank_label_is_set_trimmed_and_cleared() {
    let dir = temp_dir("bank-label");
    let a = open(&dir, "a.db");
    let ia = seed(&a);
    assert!(a.set_account_bank_label(999, None).is_err());
    assert_eq!(bank_label(&a, "Giro"), None);
    a.set_account_bank_label(ia[0], Some("  Haushalt \n".into()))
        .unwrap();
    assert_eq!(bank_label(&a, "Giro").as_deref(), Some("Haushalt"));
    // the same choice again is no edit (nothing to sync)
    let before = a.change_count();
    a.set_account_bank_label(ia[0], Some("Haushalt".into()))
        .unwrap();
    assert_eq!(a.change_count(), before);
    // only blanks: no own name, so nothing is shown
    a.set_account_bank_label(ia[0], Some("  ".into())).unwrap();
    assert_eq!(bank_label(&a, "Giro").as_deref(), Some(""));
    a.set_account_bank_label(ia[0], None).unwrap();
    assert_eq!(bank_label(&a, "Giro"), None);
    let _ = std::fs::remove_dir_all(dir);
}

/// #1467: the choice syncs like the note: the newer edit wins, back to the
/// bank name included, and a new device gets it with the account.
#[test]
fn bank_label_syncs_both_ways() {
    let dir = temp_dir("bank-label-sync");
    let key = vec![7u8; 32];
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let ia = seed(&a);
    let ib = seed(&b);
    a.set_account_bank_label(ia[0], Some("Haushalt".into()))
        .unwrap();
    tick();
    let st = b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    assert!(
        st.groups_updated > 0,
        "a merge that only brings it reloads the app"
    );
    assert_eq!(bank_label(&b, "Giro").as_deref(), Some("Haushalt"));

    b.set_account_bank_label(ib[0], Some(String::new()))
        .unwrap();
    tick();
    a.set_account_bank_label(ia[1], Some("Broker".into()))
        .unwrap();
    tick();
    sync_both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(bank_label(v, "Giro").as_deref(), Some(""));
        assert_eq!(bank_label(v, "Depot").as_deref(), Some("Broker"));
    }

    a.set_account_bank_label(ia[0], None).unwrap();
    tick();
    sync_both_ways(&a, &b);
    assert_eq!(bank_label(&b, "Giro"), None);

    let c = open(&dir, "c.db");
    c.merge_other_vault(a.file_path(), key).unwrap();
    assert_eq!(bank_label(&c, "Depot").as_deref(), Some("Broker"));
    let _ = std::fs::remove_dir_all(dir);
}

/// #1716: the time of a single fetch travels with the account; the later one
/// wins on both devices and a missing one never overwrites a set one.
#[test]
fn last_fetch_of_an_account_syncs_by_the_later_time() {
    let dir = temp_dir("last-fetch-sync");
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let ia = seed(&a);
    let ib = seed(&b);
    let set = |v: &Vault, id: i64, ts: Option<i64>| {
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET last_fetch_unix = ?2 WHERE id = ?1",
                params![id, ts],
            )
            .unwrap();
    };
    let fetch = |v: &Vault, name: &str| account(v, name).last_fetch_unix;
    assert_eq!(fetch(&a, "Giro"), None);
    set(&a, ia[0], Some(2_000));
    set(&b, ib[0], Some(1_000));
    set(&b, ib[1], Some(3_000));
    tick();
    sync_both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(fetch(v, "Giro"), Some(2_000));
        assert_eq!(fetch(v, "Depot"), Some(3_000));
    }
    // merging again changes nothing
    let st = a.merge_other_vault(b.file_path(), vec![7u8; 32]).unwrap();
    assert_eq!(st.groups_updated, 0);
    let _ = std::fs::remove_dir_all(dir);
}

/// #1467 review: two devices that chose differently under the same stamp end
/// up with the same choice (a fixed order: bank name, hidden, then the text).
#[test]
fn bank_labels_with_equal_stamps_converge() {
    let dir = temp_dir("bank-label-tie");
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    seed(&a);
    seed(&b);
    for (v, label) in [(&a, "Haushalt"), (&b, "")] {
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET bank_label = ?1, bank_label_ms = 5000 WHERE name = 'Giro'",
                [label],
            )
            .unwrap();
    }
    sync_both_ways(&a, &b);
    sync_both_ways(&a, &b);
    assert_eq!(bank_label(&a, "Giro"), bank_label(&b, "Giro"));
    assert_eq!(bank_label(&a, "Giro").as_deref(), Some("Haushalt"));
    let _ = std::fs::remove_dir_all(dir);
}

/// #980: notes moved out of the settings on two devices have no edit time:
/// neither text is lost, every device ends up with the same one, further
/// merges change nothing, and the first edit after that wins as usual.
#[test]
fn moved_notes_that_differ_are_combined_on_every_device() {
    let dir = temp_dir("notes-moved");
    let key = vec![7u8; 32];
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let ia = seed(&a);
    seed(&b);
    for (v, name, text) in [
        (&a, "Visa", "Gemeinschaftskonto"),
        (&b, "Visa", "Anna\nGemeinschaftskonto"),
        (&a, "Giro", "Urlaub"),
        (&b, "Giro", "Reisekasse"),
    ] {
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET note = ?1, note_ms = ?2 WHERE name = ?3",
                params![text, super::MOVED_NOTE_MS, name],
            )
            .unwrap();
    }
    sync_both_ways(&a, &b);
    sync_both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(note(v, "Visa"), "Anna\nGemeinschaftskonto");
        assert_eq!(note(v, "Giro"), "Reisekasse\nUrlaub");
    }
    let st = a.merge_other_vault(b.file_path(), key).unwrap();
    assert_eq!(st.groups_updated, 0, "nothing left to merge");
    a.set_account_note(ia[0], "Urlaub".into()).unwrap();
    sync_both_ways(&a, &b);
    assert_eq!(note(&b, "Giro"), "Urlaub");
    let _ = std::fs::remove_dir_all(dir);
}

/// #980: a peer still on schema 31 keeps editing its notes in the settings,
/// without a stamp. Its snapshot is migrated before every merge: its notes fill
/// empty ones here, but never replace or pile up on a note this device has.
#[test]
fn notes_of_an_older_peer_arrive_without_replacing_edits() {
    let dir = temp_dir("notes-old");
    let key = vec![7u8; 32];
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let ia = seed(&a);
    let ib = seed(&b);
    a.set_account_note(ia[0], "Neu".into()).unwrap();
    a.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET note = 'Verschoben', note_ms = ?2 WHERE id = ?1",
            params![ia[2], super::MOVED_NOTE_MS],
        )
        .unwrap();
    {
        let db = b.db().unwrap();
        db.execute_batch(
            "ALTER TABLE accounts DROP COLUMN note;
             ALTER TABLE accounts DROP COLUMN note_ms;
             PRAGMA user_version = 31;",
        )
        .unwrap();
        for (id, text) in [(ib[0], "Alt"), (ib[1], "Depotnotiz"), (ib[2], "Alt")] {
            db.execute(
                "INSERT INTO settings(key, value) VALUES (?1, ?2)",
                params![format!("account.note.{id}"), text],
            )
            .unwrap();
        }
    }
    // each merge migrates a fresh copy, as the sync folder does
    let merge_peer = |a: &Vault| {
        b.checkpoint().unwrap();
        let peer = dir.join("peer.db");
        std::fs::copy(b.file_path(), &peer).unwrap();
        a.merge_other_vault(peer.to_string_lossy().into(), key.clone())
            .unwrap();
    };
    merge_peer(&a);
    assert_eq!(note(&a, "Giro"), "Neu");
    assert_eq!(note(&a, "Depot"), "Depotnotiz");
    assert_eq!(note(&a, "Visa"), "Verschoben");
    // the old build edits again: nothing piles up on the moved note
    b.db()
        .unwrap()
        .execute(
            "UPDATE settings SET value = 'Neuer' WHERE key = ?1",
            [format!("account.note.{}", ib[2])],
        )
        .unwrap();
    merge_peer(&a);
    assert_eq!(note(&a, "Visa"), "Verschoben");
    let _ = std::fs::remove_dir_all(dir);
}

/// #980 review: a note from a device whose clock runs ahead must not undo a
/// later edit here.
#[test]
fn an_edit_wins_over_a_note_stamped_by_a_clock_ahead() {
    let dir = temp_dir("notes-clock");
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let ia = seed(&a);
    let ib = seed(&b);
    let ahead = crate::dates::now_ms() + 5 * 60_000;
    a.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET note = 'A', note_ms = ?2 WHERE id = ?1",
            params![ia[0], ahead],
        )
        .unwrap();
    sync_both_ways(&a, &b);
    assert_eq!(note(&b, "Giro"), "A");
    b.set_account_note(ib[0], "B".into()).unwrap();
    sync_both_ways(&a, &b);
    assert_eq!(
        (note(&a, "Giro"), note(&b, "Giro")),
        ("B".into(), "B".into())
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// A merge that only renames an account counts, so the app reloads.
#[test]
fn a_rename_alone_counts_as_a_merged_change() {
    let dir = temp_dir("rename-count");
    let key = vec![7u8; 32];
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let ia = seed(&a);
    seed(&b);
    sync_both_ways(&a, &b);
    tick();
    a.rename_account(ia[0], "Haushalt".into()).unwrap();
    let st = b.merge_other_vault(a.file_path(), key).unwrap();
    assert!(st.groups_updated > 0);
    account(&b, "Haushalt");
    let _ = std::fs::remove_dir_all(dir);
}

/// #980 review: two moved notes are combined whole (blank lines kept) and
/// trimmed like a saved note, so an unchanged form does not differ from it.
#[test]
fn moved_notes_combine_whole_and_trimmed() {
    use super::combine_moved_notes as combine;
    assert_eq!(combine("A", "B\n\nA"), "B\n\nA");
    assert_eq!(combine("Urlaub ", "Reise"), "Reise\nUrlaub");
    assert_eq!(combine("Urlaub", "Reise"), combine("Reise", "Urlaub"));
    let both = combine("A\n", "B");
    assert_eq!(both, "A\nB");
    assert_eq!(combine(&both, "A"), both);
    assert_eq!(combine("", "X"), "X");
}

#[test]
fn stamp_zero_notes_fill_only_missing_notes() {
    let dir = temp_dir("notes-stamp0-fill");
    let key = vec![7u8; 32];
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let ia = seed(&a);
    let ib = seed(&b);
    // Existing stamp-0 note "A" must not be replaced by lexicographically larger stamp-0 note "Z".
    a.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET note = 'A', note_ms = 0 WHERE id = ?1",
            [ia[0]],
        )
        .unwrap();
    // Timestamped clear on Depot must not be refilled by a stamp-0 note.
    a.set_account_note(ia[1], "Temp".into()).unwrap();
    a.set_account_note(ia[1], String::new()).unwrap();
    {
        let db = b.db().unwrap();
        db.execute_batch(
            "ALTER TABLE accounts DROP COLUMN note;
             ALTER TABLE accounts DROP COLUMN note_ms;
             PRAGMA user_version = 31;",
        )
        .unwrap();
        for (id, text) in [(ib[0], "Z"), (ib[1], "Alt"), (ib[2], "Gefuellt")] {
            db.execute(
                "INSERT INTO settings(key, value) VALUES (?1, ?2)",
                params![format!("account.note.{id}"), text],
            )
            .unwrap();
        }
    }
    b.checkpoint().unwrap();
    let peer = dir.join("peer.db");
    std::fs::copy(b.file_path(), &peer).unwrap();
    a.merge_other_vault(peer.to_string_lossy().into(), key)
        .unwrap();
    assert_eq!(note(&a, "Giro"), "A");
    assert_eq!(note(&a, "Depot"), "");
    assert_eq!(note(&a, "Visa"), "Gefuellt");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn moved_notes_across_three_devices_are_order_independent_without_duplicates() {
    let dir = temp_dir("notes-three-devices");
    let key = vec![7u8; 32];
    // Order 1: A merges C, then B
    let a1 = open(&dir, "a1.db");
    let b1 = open(&dir, "b1.db");
    let c1 = open(&dir, "c1.db");
    seed(&a1);
    seed(&b1);
    seed(&c1);
    // Order 2: A merges B, then C
    let a2 = open(&dir, "a2.db");
    let b2 = open(&dir, "b2.db");
    let c2 = open(&dir, "c2.db");
    seed(&a2);
    seed(&b2);
    seed(&c2);
    for (v, giro_note, visa_note) in [
        (&a1, "A", "Zeile 2\n\nZeile 1"),
        (&b1, "B", "Notiz B"),
        (&c1, "C", "Zeile 1"),
        (&a2, "A", "Zeile 2\n\nZeile 1"),
        (&b2, "B", "Notiz B"),
        (&c2, "C", "Zeile 1"),
    ] {
        let db = v.db().unwrap();
        db.execute(
            "UPDATE accounts SET note = ?1, note_ms = ?2 WHERE name = 'Giro'",
            params![giro_note, super::MOVED_NOTE_MS],
        )
        .unwrap();
        db.execute(
            "UPDATE accounts SET note = ?1, note_ms = ?2 WHERE name = 'Visa'",
            params![visa_note, super::MOVED_NOTE_MS],
        )
        .unwrap();
    }
    a1.merge_other_vault(c1.file_path(), key.clone()).unwrap();
    a1.merge_other_vault(b1.file_path(), key.clone()).unwrap();

    a2.merge_other_vault(b2.file_path(), key.clone()).unwrap();
    a2.merge_other_vault(c2.file_path(), key.clone()).unwrap();

    assert_eq!(note(&a1, "Giro"), "A\nB\nC");
    assert_eq!(note(&a2, "Giro"), "A\nB\nC");
    assert_eq!(note(&a1, "Visa"), "Notiz B\nZeile 2\n\nZeile 1");
    assert_eq!(note(&a2, "Visa"), "Notiz B\nZeile 2\n\nZeile 1");

    // Merging the two results changes nothing and repeats no text.
    let st = a1.merge_other_vault(a2.file_path(), key).unwrap();
    assert_eq!(st.groups_updated, 0);
    assert_eq!(note(&a1, "Giro"), "A\nB\nC");
    assert_eq!(note(&a1, "Visa"), "Notiz B\nZeile 2\n\nZeile 1");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn moved_note_over_stamp_zero_preserves_constituents_in_three_way_merge() {
    let dir = temp_dir("notes-stamp0-moved-constituents");
    let key = vec![7u8; 32];

    // Order 1: A (stamp-0 empty) merges B (moved with 2 constituents), then C (moved with 1 constituent)
    let a1 = open(&dir, "a1.db");
    let b1 = open(&dir, "b1.db");
    let c1 = open(&dir, "c1.db");
    seed(&a1);
    seed(&b1);
    seed(&c1);

    // Order 2: A (stamp-0 empty) merges C first, then B
    let a2 = open(&dir, "a2.db");
    let b2 = open(&dir, "b2.db");
    let c2 = open(&dir, "c2.db");
    seed(&a2);
    seed(&b2);
    seed(&c2);

    for a in [&a1, &a2] {
        let db = a.db().unwrap();
        db.execute(
            "UPDATE accounts SET note = '', note_ms = 0 WHERE name = 'Giro'",
            [],
        )
        .unwrap();
    }
    for b in [&b1, &b2] {
        let db = b.db().unwrap();
        let id: i64 = db
            .query_row("SELECT id FROM accounts WHERE name = 'Giro'", [], |r| {
                r.get(0)
            })
            .unwrap();
        db.execute(
            "UPDATE accounts SET note = ?1, note_ms = ?2 WHERE id = ?3",
            params!["Alpha\nBeta — Details", super::MOVED_NOTE_MS, id],
        )
        .unwrap();
        super::write_moved_parts(
            &db,
            id,
            &["Alpha".to_string(), "Beta — Details".to_string()],
        )
        .unwrap();
    }
    for c in [&c1, &c2] {
        let db = c.db().unwrap();
        db.execute(
            "UPDATE accounts SET note = ?1, note_ms = ?2 WHERE name = 'Giro'",
            params!["Beta", super::MOVED_NOTE_MS],
        )
        .unwrap();
    }

    a1.merge_other_vault(b1.file_path(), key.clone()).unwrap();
    a1.merge_other_vault(c1.file_path(), key.clone()).unwrap();

    a2.merge_other_vault(c2.file_path(), key.clone()).unwrap();
    a2.merge_other_vault(b2.file_path(), key).unwrap();

    // Because "Beta" is contained in constituent "Beta — Details", both orders must yield the exact same combined note.
    assert_eq!(note(&a1, "Giro"), "Alpha\nBeta — Details");
    assert_eq!(note(&a2, "Giro"), "Alpha\nBeta — Details");
    let _ = std::fs::remove_dir_all(dir);
}

fn kind_section(v: &Vault, name: &str) -> (String, String, i64) {
    v.db()
        .unwrap()
        .query_row(
            "SELECT a.kind, g.name, a.kind_ms FROM accounts a JOIN account_groups g ON g.id = a.group_id
              WHERE a.name = ?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
}

/// #2164: kind and owner of an account both devices know sync like the name:
/// the newer edit wins, a new kind lands in its sidebar section on the other
/// device too, and a new device gets both with the account.
#[test]
fn kind_and_owner_sync_both_ways() {
    let dir = temp_dir("kind-owner-sync");
    let key = vec![7u8; 32];
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let ia = seed(&a);
    let ib = seed(&b);
    a.set_account_kind(ia[2], AccountKind::Savings).unwrap();
    a.set_account_owner(ia[2], "  Jochen ".into()).unwrap();
    tick();
    let st = b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    assert!(
        st.groups_updated > 0,
        "a merge that only brings them reloads the app"
    );
    assert_eq!(account(&b, "Visa").kind, AccountKind::Savings);
    assert_eq!(account(&b, "Visa").owner, "Jochen");
    let (kind, section, _) = kind_section(&b, "Visa");
    assert_eq!(kind, "savings");
    assert_eq!(section, kind_section(&a, "Visa").1);

    // edits of different accounts on both sides survive, the newer edit wins
    b.set_account_owner(ib[2], "Anna".into()).unwrap();
    tick();
    a.set_account_kind(ia[0], AccountKind::Cash).unwrap();
    tick();
    sync_both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(account(v, "Visa").owner, "Anna");
        assert_eq!(account(v, "Visa").kind, AccountKind::Savings);
        assert_eq!(account(v, "Giro").kind, AccountKind::Cash);
    }
    assert_eq!(kind_section(&a, "Giro"), kind_section(&b, "Giro"));
    // merging again changes nothing
    let st = a.merge_other_vault(b.file_path(), key.clone()).unwrap();
    assert_eq!(st.groups_updated, 0);

    // clearing the owner is an edit as well
    a.set_account_owner(ia[2], String::new()).unwrap();
    tick();
    sync_both_ways(&a, &b);
    assert_eq!(account(&b, "Visa").owner, "");

    let c = open(&dir, "c.db");
    c.merge_other_vault(a.file_path(), key).unwrap();
    assert_eq!(account(&c, "Giro").kind, AccountKind::Cash);
    assert_eq!(kind_section(&c, "Giro"), kind_section(&a, "Giro"));
    let _ = std::fs::remove_dir_all(dir);
}

/// #2164: choosing the kind or owner an account already has is no edit, so it
/// cannot win over a real edit made on another device in the meantime.
#[test]
fn the_same_kind_or_owner_again_is_no_edit() {
    let dir = temp_dir("kind-owner-same");
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let ia = seed(&a);
    let ib = seed(&b);
    assert!(a.set_account_kind(999, AccountKind::Cash).is_err());
    assert!(a.set_account_owner(999, "X".into()).is_err());
    a.set_account_kind(ia[0], AccountKind::Checking).unwrap();
    a.set_account_owner(ia[0], String::new()).unwrap();
    assert_eq!(kind_section(&a, "Giro").2, 0);
    let owner_ms = |v: &Vault| -> i64 {
        v.db()
            .unwrap()
            .query_row(
                "SELECT owner_ms FROM accounts WHERE name = 'Giro'",
                [],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_eq!(owner_ms(&a), 0);

    b.set_account_kind(ib[0], AccountKind::Savings).unwrap();
    b.set_account_owner(ib[0], "Anna".into()).unwrap();
    tick();
    a.set_account_kind(ia[0], AccountKind::Checking).unwrap();
    a.set_account_owner(ia[0], String::new()).unwrap();
    sync_both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(account(v, "Giro").kind, AccountKind::Savings);
        assert_eq!(account(v, "Giro").owner, "Anna");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// #2607: an account the bank delivers without IBAN takes one the user types in (checked
/// and normalised); it then counts as own IBAN. A bank's IBAN cannot be changed.
#[test]
fn a_typed_iban_is_checked_and_a_bank_iban_stays() {
    let dir = temp_dir("iban-typed");
    let a = open(&dir, "a.db");
    let ia = seed(&a);
    a.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET iban = 'DE89370400440532013000' WHERE id = ?1",
            [ia[2]],
        )
        .unwrap();
    assert!(account(&a, "Giro").iban_editable);
    assert!(!account(&a, "Visa").iban_editable);

    assert!(a.set_account_iban(ia[0], "DE00 1234".into()).is_err());
    assert!(
        a.set_account_iban(ia[0], "DE89 3704 0044 0532 0130 00".into())
            .is_err(),
        "the IBAN of another own account"
    );
    assert_eq!(account(&a, "Giro").iban, "");
    a.set_account_iban(ia[0], " de02 1203 0000 0000 2020 51 ".into())
        .unwrap();
    assert_eq!(account(&a, "Giro").iban, "DE02120300000000202051");
    assert!(account(&a, "Giro").iban_editable);
    let own = Vault::own_ibans(&a.db().unwrap()).unwrap();
    assert!(own.contains("DE02120300000000202051"));

    assert!(
        a.set_account_iban(ia[2], "DE02120300000000202051".into())
            .is_err()
    );
    assert!(a.set_account_iban(ia[2], String::new()).is_err());
    assert_eq!(account(&a, "Visa").iban, "DE89370400440532013000");
    assert!(a.set_account_iban(999, String::new()).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

/// #2607: a typed-in IBAN and its removal reach the other device like the owner, but never
/// replace an IBAN the other device has from its bank.
#[test]
fn a_typed_iban_syncs_but_never_replaces_a_bank_iban() {
    let dir = temp_dir("iban-sync");
    let key = vec![7u8; 32];
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let ia = seed(&a);
    let ib = seed(&b);
    b.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET iban = 'DE89370400440532013000' WHERE id = ?1",
            [ib[2]],
        )
        .unwrap();
    a.set_account_iban(ia[0], "DE02120300000000202051".into())
        .unwrap();
    a.set_account_iban(ia[2], "DE75512108001245126199".into())
        .unwrap();
    tick();
    let st = b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    assert!(st.groups_updated > 0, "a merge that only brings it reloads");
    assert_eq!(account(&b, "Giro").iban, "DE02120300000000202051");
    assert!(account(&b, "Giro").iban_editable);
    assert_eq!(account(&b, "Visa").iban, "DE89370400440532013000");

    b.set_account_iban(ib[0], String::new()).unwrap();
    tick();
    sync_both_ways(&a, &b);
    assert_eq!(account(&a, "Giro").iban, "");
    assert_eq!(account(&a, "Visa").iban, "DE89370400440532013000");
    assert!(!account(&a, "Visa").iban_editable);
    let st = a.merge_other_vault(b.file_path(), key).unwrap();
    assert_eq!(st.groups_updated, 0, "merging again changes nothing");
    let _ = std::fs::remove_dir_all(dir);
}

/// The bank gave the account another IBAN and only one device knows: each keeps what its bank said.
#[test]
fn two_ibans_from_the_bank_stay_on_their_devices() {
    for (on_a, on_b) in [
        ("DE89370400440532013000", "DE75512108001245126199"),
        ("DE75512108001245126199", "DE89370400440532013000"),
    ] {
        let dir = temp_dir("iban-bank-both");
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        for (v, iban) in [(&a, on_a), (&b, on_b)] {
            let id = seed(v)[2];
            let sql = "UPDATE accounts SET iban = ?1, iban_ms = 0 WHERE id = ?2";
            v.db().unwrap().execute(sql, params![iban, id]).unwrap();
        }
        sync_both_ways(&a, &b);
        assert_eq!(account(&a, "Visa").iban, on_a);
        assert_eq!(account(&b, "Visa").iban, on_b);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A bank-sourced IBAN (`iban_ms = 0`) beats a user-typed IBAN
/// (`iban_ms > 0`) symmetrically in both merge directions.
#[test]
fn bank_iban_beats_typed_iban_symmetrically_in_both_directions() {
    for a_first in [true, false] {
        let dir = temp_dir("iban-bank-sym");
        let a = open(&dir, "a.db");
        let b = open(&dir, "b.db");
        let ia = seed(&a);
        let ib = seed(&b);
        a.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET iban = 'DE89370400440532013000', iban_ms = 0 WHERE id = ?1",
                [ia[2]],
            )
            .unwrap();
        b.set_account_iban(ib[2], "DE75512108001245126199".into())
            .unwrap();
        tick();
        if a_first {
            sync_both_ways(&a, &b);
        } else {
            sync_both_ways(&b, &a);
        }
        for v in [&a, &b] {
            let visa = account(v, "Visa");
            assert_eq!(visa.iban, "DE89370400440532013000", "a_first: {a_first}");
            assert!(!visa.iban_editable, "a_first: {a_first}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Concurrent edits to account specs (owner, kind, initial_balance)
/// and metadata (name, color, include_in_total) converge symmetrically in both merge orders,
/// and a repeated merge reports zero updates.
#[test]
fn live_account_specs_and_meta_converge_symmetrically_across_vaults() {
    for a_first in [true, false] {
        let dir = temp_dir("acc-specs-meta-sym");
        let a = open(&dir, "a.db");
        let b = open(&dir, "b.db");
        let ia = seed(&a);
        let ib = seed(&b);
        a.set_account_owner(ia[0], "Alice".into()).unwrap();
        a.rename_account(ia[0], "Hauptkonto".into()).unwrap();
        tick();
        b.set_account_kind(ib[0], crate::models::AccountKind::Savings)
            .unwrap();
        b.set_account_color(ib[0], Some("#059669".into())).unwrap();
        b.set_account_include_in_total(ib[0], false).unwrap();
        if a_first {
            sync_both_ways(&a, &b);
        } else {
            sync_both_ways(&b, &a);
        }
        assert_eq!(
            crate::sync_merge::synced_state(&a),
            crate::sync_merge::synced_state(&b),
            "a_first: {a_first}"
        );
        let st = a.merge_other_vault(b.file_path(), vec![7u8; 32]).unwrap();
        assert_eq!(st.groups_updated, 0, "a_first: {a_first}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// #2607 review: two devices that typed one IBAN into two different accounts end with
/// it on the newer one only, in either merge order.
#[test]
fn one_iban_typed_into_two_accounts_stays_on_the_newer_one() {
    for a_first in [true, false] {
        let dir = temp_dir("iban-twice");
        let a = open(&dir, "a.db");
        let b = open(&dir, "b.db");
        let ia = seed(&a);
        let ib = seed(&b);
        a.set_account_iban(ia[0], "DE02120300000000202051".into())
            .unwrap();
        tick();
        b.set_account_iban(ib[2], "DE02120300000000202051".into())
            .unwrap();
        tick();
        if a_first {
            sync_both_ways(&a, &b);
        } else {
            sync_both_ways(&b, &a);
        }
        for v in [&a, &b] {
            assert_eq!(account(v, "Giro").iban, "", "a_first: {a_first}");
            assert_eq!(account(v, "Visa").iban, "DE02120300000000202051");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A peer's genuine IBAN edit at `ms + 1` still wins over a doubled-IBAN repair
/// (`iban = '', iban_ms = ms + 1`) regardless of merge order, because a non-empty IBAN
/// outranks `""` at equal stamps.
#[test]
fn doubled_iban_repair_converges_with_peer_edit_at_ms_plus_one() {
    for ab_first in [true, false] {
        let dir = temp_dir("iban-repair-stamp");
        let a = open(&dir, "a.db");
        let b = open(&dir, "b.db");
        let c = open(&dir, "c.db");
        for v in [&a, &b, &c] {
            seed(v);
        }
        // A typed DE02... on Giro at 5000; B typed DE02... on Visa at 6000;
        // C genuinely edited Giro to a different IBAN at 5001 (exactly ms + 1).
        a.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET iban = 'DE02120300000000202051', iban_ms = 5000 WHERE name = 'Giro'",
                [],
            )
            .unwrap();
        b.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET iban = 'DE02120300000000202051', iban_ms = 6000 WHERE name = 'Visa'",
                [],
            )
            .unwrap();
        c.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET iban = 'DE75512108001245126199', iban_ms = 5001 WHERE name = 'Giro'",
                [],
            )
            .unwrap();

        if ab_first {
            sync_both_ways(&a, &b);
            assert_eq!(account(&a, "Giro").iban, "");
            sync_both_ways(&a, &c);
            sync_both_ways(&b, &c);
        } else {
            sync_both_ways(&b, &c);
            sync_both_ways(&a, &c);
            sync_both_ways(&a, &b);
        }
        for v in [&a, &b, &c] {
            assert_eq!(
                account(v, "Giro").iban,
                "DE75512108001245126199",
                "ab_first: {ab_first}"
            );
            assert_eq!(
                account(v, "Visa").iban,
                "DE02120300000000202051",
                "ab_first: {ab_first}"
            );
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// #2607 review: one IBAN typed into two accounts under the same stamp ends on the
/// account with the smaller reference (Giro `A1`, not Visa `A3`), on both devices.
#[test]
fn one_iban_typed_into_two_accounts_under_one_stamp_stays_on_one() {
    for a_first in [true, false] {
        let dir = temp_dir("iban-tie");
        let a = open(&dir, "a.db");
        let b = open(&dir, "b.db");
        seed(&a);
        seed(&b);
        for (v, name) in [(&a, "Giro"), (&b, "Visa")] {
            v.db()
                .unwrap()
                .execute(
                    "UPDATE accounts SET iban = 'DE02120300000000202051', iban_ms = 5000 WHERE name = ?1",
                    [name],
                )
                .unwrap();
        }
        if a_first {
            sync_both_ways(&a, &b);
        } else {
            sync_both_ways(&b, &a);
        }
        for v in [&a, &b] {
            assert_eq!(account(v, "Giro").iban, "DE02120300000000202051");
            assert_eq!(account(v, "Visa").iban, "", "a_first: {a_first}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Sets IBAN `DE02120300000000202051` as typed under stamp 5000 on the account `name`.
fn type_iban_at_5000(v: &Vault, name: &str) {
    v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET iban = 'DE02120300000000202051', iban_ms = 5000 WHERE name = ?1",
            [name],
        )
        .unwrap();
}

/// #2607 review: an equal stamp no reference decides (the same reference on two logins)
/// clears the IBAN on both accounts instead of leaving it on two, on both devices.
#[test]
fn one_iban_typed_under_one_stamp_into_two_logins_with_one_reference_is_cleared() {
    for a_first in [true, false] {
        let dir = temp_dir("iban-tie-ref");
        let a = open(&dir, "a.db");
        let b = open(&dir, "b.db");
        for v in [&a, &b] {
            seed(v);
            v.db()
                .unwrap()
                .execute_batch(
                    "INSERT INTO bank_connections(connector, display_name, login_name)
                         VALUES ('fints:87654321', 'Bank 2', 'me');
                     INSERT INTO accounts(connection_id, group_id, external_ref, name, kind)
                         VALUES (last_insert_rowid(), (SELECT id FROM account_groups WHERE name = 'G'),
                                 'A1', 'Giro 2', 'checking');",
                )
                .unwrap();
        }
        type_iban_at_5000(&a, "Giro");
        type_iban_at_5000(&b, "Giro 2");
        if a_first {
            sync_both_ways(&a, &b);
        } else {
            sync_both_ways(&b, &a);
        }
        for v in [&a, &b] {
            assert_eq!(account(v, "Giro").iban, "", "a_first: {a_first}");
            assert_eq!(account(v, "Giro 2").iban, "", "a_first: {a_first}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// #2607 review: one account under different references on the two devices (#537) can
/// make each device keep the IBAN on another account when both merge at once; the next
/// sync clears both, and no two accounts are left holding it.
#[test]
fn a_tie_decided_differently_on_two_devices_leaves_no_doubled_iban() {
    let dir = temp_dir("iban-tie-two-refs");
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    seed(&a);
    seed(&b);
    // Visa sorts after Giro on a, before it on b
    for (v, visa_ref) in [(&a, "A3"), (&b, "A0")] {
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET account_number = '4711', external_ref = ?1 WHERE name = 'Visa'",
                [visa_ref],
            )
            .unwrap();
    }
    type_iban_at_5000(&a, "Giro");
    type_iban_at_5000(&b, "Visa");
    // both merge the other's state at the same time
    let (a0, b0) = (dir.join("a0.db"), dir.join("b0.db"));
    a.write_snapshot(a0.to_string_lossy().into()).unwrap();
    b.write_snapshot(b0.to_string_lossy().into()).unwrap();
    a.merge_peer_snapshot(b0.to_string_lossy().into()).unwrap();
    b.merge_peer_snapshot(a0.to_string_lossy().into()).unwrap();
    sync_both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(account(v, "Giro").iban, "");
        assert_eq!(account(v, "Visa").iban, "");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// #2607 review: a bank's IBAN written with other spaces (U+00A0) is still the IBAN
/// of that account: typing it into another one is refused.
#[test]
fn a_bank_iban_with_other_spaces_is_not_typed_into_a_second_account() {
    let dir = temp_dir("iban-nbsp");
    let a = open(&dir, "a.db");
    let ia = seed(&a);
    a.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET iban = 'DE89\u{a0}3704\u{a0}0044\u{a0}0532\u{a0}0130\u{a0}00' WHERE id = ?1",
            [ia[2]],
        )
        .unwrap();
    assert!(
        a.set_account_iban(ia[0], "DE89370400440532013000".into())
            .is_err()
    );
    assert_eq!(account(&a, "Giro").iban, "");
    let _ = std::fs::remove_dir_all(dir);
}

/// #2607 review: the same account under another reference of the login (#537) is
/// still found by its number after one device typed an IBAN into it, also when the
/// other device has that IBAN from its bank, in both merge directions.
#[test]
fn a_typed_iban_does_not_split_an_account_fetched_another_way() {
    for (bank_iban_on_b, into_b) in [(false, true), (false, false), (true, true), (true, false)] {
        let dir = temp_dir("iban-other-ref");
        let a = open(&dir, "a.db");
        let b = open(&dir, "b.db");
        let ia = seed(&a);
        seed(&b);
        for (v, ext) in [(&a, "A1"), (&b, "FINTS-A1")] {
            v.db()
                .unwrap()
                .execute(
                    "UPDATE accounts SET account_number = '1234567', external_ref = ?1 WHERE name = 'Giro'",
                    [ext],
                )
                .unwrap();
        }
        if bank_iban_on_b {
            b.db()
                .unwrap()
                .execute(
                    "UPDATE accounts SET iban = 'DE02120300000000202051' WHERE name = 'Giro'",
                    [],
                )
                .unwrap();
        }
        a.set_account_iban(ia[0], "DE02120300000000202051".into())
            .unwrap();
        let (into, from) = if into_b { (&b, &a) } else { (&a, &b) };
        into.merge_other_vault(from.file_path(), vec![7u8; 32])
            .unwrap();
        let giros: Vec<_> = into
            .list_accounts()
            .unwrap()
            .into_iter()
            .filter(|x| x.name == "Giro")
            .collect();
        let case = format!("bank IBAN on b: {bank_iban_on_b}, into b: {into_b}");
        assert_eq!(giros.len(), 1, "no second account ({case})");
        assert_eq!(giros[0].iban, "DE02120300000000202051", "{case}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// #2164: two devices with different values under the same stamp end up with
/// the same one (the larger value), and further merges change nothing.
#[test]
fn kinds_and_owners_with_equal_stamps_converge() {
    let dir = temp_dir("kind-owner-tie");
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    seed(&a);
    seed(&b);
    for (v, kind, owner) in [(&a, "cash", "Anna"), (&b, "savings", "Jochen")] {
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET kind = ?1, kind_ms = 5000, owner = ?2, owner_ms = 5000
                  WHERE name = 'Giro'",
                [kind, owner],
            )
            .unwrap();
    }
    sync_both_ways(&a, &b);
    sync_both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(account(v, "Giro").kind, AccountKind::Savings);
        assert_eq!(account(v, "Giro").owner, "Jochen");
    }
    let st = a.merge_other_vault(b.file_path(), vec![7u8; 32]).unwrap();
    assert_eq!(st.groups_updated, 0);
    let _ = std::fs::remove_dir_all(dir);
}

/// #2164: the original loan amount syncs like the name: the newer edit wins,
/// clearing it included; the same amount again is no edit, and an amount one
/// side derived from its bookings (stamp 0) is no edit either.
#[test]
fn original_loan_amount_syncs_both_ways() {
    let dir = temp_dir("loan-amount-sync");
    let key = vec![7u8; 32];
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let ia = seed(&a);
    let ib = seed(&b);
    let amount = |v: &Vault, name: &str| account(v, name).initial_balance_cents;
    assert!(a.set_account_initial_balance(999, Some(1)).is_err());
    a.set_account_initial_balance(ia[2], Some(-12_000_00))
        .unwrap();
    tick();
    let st = b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    assert!(st.groups_updated > 0);
    assert_eq!(amount(&b, "Visa"), Some(12_000_00));

    b.set_account_initial_balance(ib[2], Some(15_000_00))
        .unwrap();
    tick();
    // the same amount again on the older side is no edit and does not win
    a.set_account_initial_balance(ia[2], Some(12_000_00))
        .unwrap();
    sync_both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(amount(v, "Visa"), Some(15_000_00));
    }

    a.set_account_initial_balance(ia[2], None).unwrap();
    tick();
    sync_both_ways(&a, &b);
    assert_eq!(amount(&b, "Visa"), None);

    // derived from the bookings on one side only (no stamp): no edit, it stays there
    b.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET initial_balance_cents = 9_000_00 WHERE id = ?1",
            [ib[0]],
        )
        .unwrap();
    sync_both_ways(&a, &b);
    assert_eq!(amount(&a, "Giro"), None);
    assert_eq!(amount(&b, "Giro"), Some(9_000_00));
    let st = a.merge_other_vault(b.file_path(), key).unwrap();
    assert_eq!(st.groups_updated, 0);
    let _ = std::fs::remove_dir_all(dir);
}

/// #2164 review: values that differ from before the stamps (stamp 0 on both
/// sides) are no edits: the first merge after the update keeps each device's
/// own kind, owner and amount instead of picking one by value.
#[test]
fn unedited_differences_stay_as_they_are() {
    let dir = temp_dir("kind-owner-unedited");
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    seed(&a);
    seed(&b);
    a.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET kind = 'cash', owner = 'Anna', initial_balance_cents = 5
              WHERE name = 'Giro'",
            [],
        )
        .unwrap();
    sync_both_ways(&a, &b);
    let giro = account(&a, "Giro");
    assert_eq!(giro.kind, AccountKind::Cash);
    assert_eq!(giro.owner, "Anna");
    assert_eq!(giro.initial_balance_cents, Some(5));
    let giro = account(&b, "Giro");
    assert_eq!(giro.kind, AccountKind::Checking);
    assert_eq!(giro.owner, "");
    assert_eq!(giro.initial_balance_cents, None);
    let _ = std::fs::remove_dir_all(dir);
}

/// #2164 review: a new manual loan without an original amount stores the
/// anchor balance in its place; that is derived, not an edit, and never
/// replaces an amount entered on another device. Emptying the field in the
/// editor of an existing loan is an edit: the anchor balance takes the place
/// of the entered amount, also on the other devices.
#[test]
fn a_loan_amount_cleared_in_the_editor_syncs_a_derived_one_does_not() {
    let dir = temp_dir("loan-anchor-amount");
    let key = vec![7u8; 32];
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let setup = |anchor: i64| crate::loans::LoanSetup {
        name: "Autokredit".into(),
        original_cents: None,
        anchor_date: "2026-01-31".into(),
        anchor_balance_cents: anchor,
        interest_rate_ppm: None,
        match_expr: String::new(),
    };
    let amount = |v: &Vault| account(v, "Autokredit").initial_balance_cents;
    // created on A without an amount: derived, B's entry wins
    let id = a.create_manual_loan(setup(20_000_00)).unwrap();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    let id_b = account(&b, "Autokredit").id;
    tick();
    b.set_account_initial_balance(id_b, Some(25_000_00))
        .unwrap();
    sync_both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(amount(v), Some(25_000_00));
    }
    // a new Stand on A keeps it
    tick();
    a.set_loan_anchor(id, "2026-06-30".into(), 18_000_00)
        .unwrap();
    assert_eq!(amount(&a), Some(25_000_00));
    // A empties the field in the editor: the anchor balance, on both devices
    tick();
    a.update_manual_loan(id, setup(17_000_00)).unwrap();
    assert_eq!(amount(&a), Some(17_000_00));
    sync_both_ways(&a, &b);
    assert_eq!(amount(&b), Some(17_000_00));
    let _ = std::fs::remove_dir_all(dir);
}

/// #2164 review: a repaid loan saved without an amount stores 0 in its place;
/// that is no amount for the editor, so later saves of the loan still work,
/// and the cleared amount keeps its stamp.
#[test]
fn a_repaid_loan_without_an_amount_can_still_be_saved() {
    let dir = temp_dir("loan-zero-amount");
    let a = open(&dir, "a.db");
    let setup = |original: Option<i64>, anchor: i64| crate::loans::LoanSetup {
        name: "Autokredit".into(),
        original_cents: original,
        anchor_date: "2026-01-31".into(),
        anchor_balance_cents: anchor,
        interest_rate_ppm: None,
        match_expr: String::new(),
    };
    let loan_amount = |v: &Vault, id: i64| {
        v.list_manual_loans()
            .unwrap()
            .into_iter()
            .find(|l| l.account_id == id)
            .unwrap()
            .setup
            .original_cents
    };
    // created from a booking: no amount, anchor 0
    let id = a.create_manual_loan(setup(None, 0)).unwrap();
    assert_eq!(loan_amount(&a, id), None);
    a.set_loan_anchor(id, "2026-02-28".into(), 0).unwrap();
    // an entered amount, cleared again on a repaid loan
    a.update_manual_loan(id, setup(Some(20_000_00), 0)).unwrap();
    tick();
    a.update_manual_loan(id, setup(None, 0)).unwrap();
    let ms: i64 = a
        .db()
        .unwrap()
        .query_row(
            "SELECT initial_balance_ms FROM accounts WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(ms > 0);
    assert_eq!(loan_amount(&a, id), None);
    a.set_loan_anchor(id, "2026-03-31".into(), 0).unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

/// #2164 review: a new Stand alone keeps the original amount and its sync
/// stamp, so it does not win against a newer amount from another device.
#[test]
fn a_new_loan_anchor_keeps_the_original_amount_and_its_stamp() {
    let dir = temp_dir("loan-anchor-stamp");
    let a = open(&dir, "a.db");
    let id = a
        .create_manual_loan(crate::loans::LoanSetup {
            name: "Autokredit".into(),
            original_cents: Some(20_000_00),
            anchor_date: "2026-01-31".into(),
            anchor_balance_cents: 18_000_00,
            interest_rate_ppm: None,
            match_expr: String::new(),
        })
        .unwrap();
    let stamp = |v: &Vault| -> (Option<i64>, i64) {
        v.db()
            .unwrap()
            .query_row(
                "SELECT initial_balance_cents, initial_balance_ms FROM accounts WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    };
    let before = stamp(&a);
    assert_eq!(before.0, Some(20_000_00));
    tick();
    a.set_loan_anchor(id, "2026-10-31".into(), 15_000_00)
        .unwrap();
    assert_eq!(stamp(&a), before);
    let _ = std::fs::remove_dir_all(dir);
}

/// #2164 review: an edit from a device that has not seen a deletion yet does
/// not land on the local tombstone (and is no change to reload for).
#[test]
fn edits_do_not_reach_a_locally_deleted_account() {
    let dir = temp_dir("kind-owner-tombstone");
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let ia = seed(&a);
    let ib = seed(&b);
    tick();
    b.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET deleted_ms = ?1 WHERE id = ?2",
            params![crate::dates::now_ms(), ib[2]],
        )
        .unwrap();
    tick();
    a.set_account_owner(ia[2], "Anna".into()).unwrap();
    let st = b.merge_other_vault(a.file_path(), vec![7u8; 32]).unwrap();
    assert_eq!(st.groups_updated, 0);
    let (owner, owner_ms): (String, i64) = b
        .db()
        .unwrap()
        .query_row(
            "SELECT owner, owner_ms FROM accounts WHERE id = ?1",
            [ib[2]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((owner.as_str(), owner_ms), ("", 0));
    let _ = std::fs::remove_dir_all(dir);
}

/// Each group as "Parent › Name: accounts" (accounts sorted), sorted by path.
fn paths(v: &Vault) -> Vec<String> {
    let gs = v.list_user_groups().unwrap();
    let name_of = |uuid: &str| gs.iter().find(|g| g.uuid == uuid).unwrap().name.clone();
    let mut out: Vec<(String, String)> = gs
        .iter()
        .filter(|g| !g.is_ungrouped)
        .map(|g| {
            let mut accs: Vec<&str> = g.accounts.iter().map(|a| a.name.as_str()).collect();
            accs.sort_unstable();
            let path = match &g.parent_uuid {
                Some(p) => format!("{} › {}", name_of(p), g.name),
                None => g.name.clone(),
            };
            (path, accs.join(", "))
        })
        .collect();
    out.sort();
    out.into_iter().map(|(p, a)| format!("{p}: {a}")).collect()
}

/// #2627: groups in different parents may share a name, siblings may not.
#[test]
fn same_name_groups_in_different_parents() {
    let dir = temp_dir("samename-parents");
    let v = open(&dir, "a.db");
    let ids = seed(&v);
    let new = |n: &str| v.create_user_group(n.into(), "folder".into()).unwrap();
    let (giro, depots) = (new("Girokonten"), new("Depots"));
    let closed_giro = new("Aufgelöst");
    v.set_user_group_parent(closed_giro.clone(), Some(giro.clone()))
        .unwrap();
    // the name is free at the top level again
    let closed_depots = new("aufgelöst");
    v.set_user_group_parent(closed_depots.clone(), Some(depots.clone()))
        .unwrap();
    v.move_account_to_group(ids[0], Some(closed_giro.clone()), None)
        .unwrap();
    v.move_account_to_group(ids[1], Some(closed_depots.clone()), None)
        .unwrap();
    let top = new("Aufgelöst");
    assert_eq!(
        paths(&v),
        s(&[
            "Aufgelöst: ",
            "Depots: ",
            "Depots › aufgelöst: Depot",
            "Girokonten: ",
            "Girokonten › Aufgelöst: Giro",
        ])
    );
    // siblings still can't share one: not by creating, moving or renaming
    assert!(
        v.create_user_group("AUFGELöST".into(), "folder".into())
            .is_err()
    );
    assert!(
        v.set_user_group_parent(top.clone(), Some(giro.clone()))
            .is_err()
    );
    assert!(
        v.update_user_group(top.clone(), "depots".into(), "folder".into(), true)
            .is_err()
    );
    assert!(
        v.update_user_group(
            closed_depots.clone(),
            "AUFGELöST".into(),
            "folder".into(),
            true
        )
        .is_ok(),
        "a case-only rename of a subgroup"
    );
    // a subgroup may take a name that only another parent has
    let other = new("Alt");
    v.set_user_group_parent(other.clone(), Some(depots.clone()))
        .unwrap();
    v.update_user_group(other, "Aufgelöst".into(), "folder".into(), true)
        .expect_err("a sibling has the name");
    v.update_user_group(top, "Alt".into(), "folder".into(), true)
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

/// #2627: the merge combines same-name groups only in the same parent. Two
/// devices' "Girokonten" become one, and so do the "Aufgelöst" groups in them
/// once their parents are one; the "Aufgelöst" in "Depots" stays apart.
#[test]
fn sync_combines_same_name_groups_only_in_the_same_parent() {
    let dir = temp_dir("samename-sync");
    let key = vec![7u8; 32];
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let (ia, ib) = (seed(&a), seed(&b));
    let nested = |v: &Vault, parent: &str, name: &str| {
        let p = v.create_user_group(parent.into(), "folder".into()).unwrap();
        let c = v.create_user_group(name.into(), "folder".into()).unwrap();
        v.set_user_group_parent(c.clone(), Some(p)).unwrap();
        c
    };
    let a_closed = nested(&a, "Girokonten", "Aufgelöst");
    a.move_account_to_group(ia[0], Some(a_closed), None)
        .unwrap();
    tick();
    let b_closed = nested(&b, "Girokonten", "Aufgelöst");
    let b_depot = nested(&b, "Depots", "Aufgelöst");
    b.move_account_to_group(ib[2], Some(b_closed), None)
        .unwrap();
    b.move_account_to_group(ib[1], Some(b_depot), None).unwrap();

    a.merge_other_vault(b.file_path(), key.clone()).unwrap();
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    for v in [&a, &b] {
        assert_eq!(
            paths(v),
            s(&[
                "Depots: ",
                "Depots › Aufgelöst: Depot",
                "Girokonten: ",
                "Girokonten › Aufgelöst: Giro, Visa",
            ])
        );
    }
    assert_eq!(synced_state(&a), synced_state(&b));
    let _ = std::fs::remove_dir_all(dir);
}

/// #2627: deleting or combining a group brings its subgroups next to others;
/// one with the same name there is combined with it, accounts and all.
#[test]
fn delete_and_merge_combine_same_name_subgroups() {
    let dir = temp_dir("samename-delete");
    let v = open(&dir, "a.db");
    let ids = seed(&v);
    let new = |n: &str| v.create_user_group(n.into(), "folder".into()).unwrap();
    let (giro, depots, cards) = (new("Girokonten"), new("Depots"), new("Karten"));
    for (parent, account) in [(&giro, ids[0]), (&depots, ids[1]), (&cards, ids[2])] {
        let closed = new("Aufgelöst");
        v.set_user_group_parent(closed.clone(), Some(parent.clone()))
            .unwrap();
        v.move_account_to_group(account, Some(closed), None)
            .unwrap();
    }
    v.merge_user_groups(depots, giro.clone()).unwrap();
    assert_eq!(
        paths(&v),
        s(&[
            "Girokonten: ",
            "Girokonten › Aufgelöst: Depot, Giro",
            "Karten: ",
            "Karten › Aufgelöst: Visa",
        ])
    );
    // "Karten › Aufgelöst" moves up to the top level, where no group has its name
    v.delete_user_group(cards).unwrap();
    assert_eq!(
        paths(&v),
        s(&[
            "Aufgelöst: Visa",
            "Girokonten: ",
            "Girokonten › Aufgelöst: Depot, Giro",
        ])
    );
    // deleting "Girokonten" brings its "Aufgelöst" next to that one
    v.delete_user_group(giro).unwrap();
    assert_eq!(paths(&v), s(&["Aufgelöst: Depot, Giro, Visa"]));
    let _ = std::fs::remove_dir_all(dir);
}

/// #2627 review: two devices nesting P and Q into each other leave a parent
/// loop in the stored data, shown cut at P (P on top, Q inside it). A group in
/// Q may then be called "P". Moving Q elsewhere would open the loop and put P
/// next to it, so that move is refused and nothing changes.
#[test]
fn move_that_opens_a_parent_loop_beside_a_namesake_is_refused() {
    let dir = temp_dir("samename-loop");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let p = group_with_uuid(&a, "P", "10000000-0000-4000-8000-000000000000");
    let q = group_with_uuid(&a, "Q", "20000000-0000-4000-8000-000000000000");
    let c = a.create_user_group("C".into(), "folder".into()).unwrap();
    sync_both_ways(&a, &b);
    a.set_user_group_parent(p.clone(), Some(q.clone())).unwrap();
    tick();
    b.set_user_group_parent(q.clone(), Some(p)).unwrap();
    tick();
    sync_both_ways(&a, &b);
    let d = a.create_user_group("D".into(), "folder".into()).unwrap();
    a.set_user_group_parent(d.clone(), Some(q.clone())).unwrap();
    a.update_user_group(d, "P".into(), "folder".into(), true)
        .unwrap();
    let before = paths(&a);
    assert_eq!(before, s(&["C: ", "P: ", "P › Q: ", "Q › P: "]));
    assert!(a.set_user_group_parent(q, Some(c)).is_err());
    assert_eq!(paths(&a), before);
    let _ = std::fs::remove_dir_all(dir);
}

/// Review of #2795, point 4: a name stored with spaces around it (from another device)
/// counts as taken, as every merge would combine the two anyway.
#[test]
fn a_name_stored_with_spaces_is_taken() {
    let dir = temp_dir("samename-spaces");
    let v = open(&dir, "a.db");
    let trips = v
        .create_user_group("Reisen".into(), "folder".into())
        .unwrap();
    v.db()
        .unwrap()
        .execute(
            "UPDATE user_groups SET name = ' Reisen ' WHERE uuid = ?1",
            [&trips],
        )
        .unwrap();
    assert!(
        v.create_user_group("reisen".into(), "folder".into())
            .is_err()
    );
    let other = v
        .create_user_group("Urlaub".into(), "folder".into())
        .unwrap();
    assert!(
        v.update_user_group(other, "Reisen".into(), "folder".into(), true)
            .is_err()
    );
    // the group itself keeps its name
    v.update_user_group(trips, "Reisen".into(), "folder".into(), true)
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}
