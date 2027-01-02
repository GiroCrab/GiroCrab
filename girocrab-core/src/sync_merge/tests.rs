mod rule_results;
mod stored_files;

use std::sync::Arc;

use rusqlite::{Connection, params};

use super::*;
use crate::offline::ManualBookingSetup;
use crate::vault::Vault;

/// A fresh directory that is removed when the test ends (`thread_temp_path`), also when
/// it fails. Most helpers here return only vaults, so a `TempDir` guard cannot live at
/// the call site: it would remove the directory while the vault is still open.
fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = crate::test_support::thread_temp_path(&format!("sync-{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn temp_dirs_are_removed_when_the_test_thread_ends() {
    let (dir, file) = std::thread::spawn(|| {
        let dir = temp_dir("cleanup");
        let v = open(&dir, "a.db");
        v.seed_starter_categories().unwrap();
        let file = dir.join("a.db");
        assert!(file.exists());
        (dir, file)
    })
    .join()
    .unwrap();
    assert!(!file.exists());
    assert!(!dir.exists());

    // Also when the test fails: the thread unwinds, closes the vault, then drops its dir.
    let (tx, rx) = std::sync::mpsc::channel();
    let failed = std::thread::spawn(move || {
        let dir = temp_dir("cleanup-panic");
        let _v = open(&dir, "a.db");
        tx.send(dir).unwrap();
        panic!("simulated test failure");
    })
    .join();
    assert!(failed.is_err());
    assert!(!rx.recv().unwrap().exists());
}

fn open(dir: &std::path::Path, file: &str) -> Arc<Vault> {
    Vault::open(dir.join(file).to_string_lossy().into(), vec![7u8; 32]).unwrap()
}

fn uuids(v: &Vault, sql: &str) -> Vec<String> {
    let db = v.db().unwrap();
    let mut st = db.prepare(sql).unwrap();
    st.query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
}

#[test]
fn migration_is_idempotent() {
    let dir = temp_dir("idem");
    let v = open(&dir, "a.db");
    v.seed_starter_categories().unwrap();
    let before = uuids(&v, "SELECT uuid FROM categories ORDER BY id");
    {
        let db = v.db().unwrap();
        migrate(&db).unwrap();
        migrate(&db).unwrap();
    }
    assert_eq!(before, uuids(&v, "SELECT uuid FROM categories ORDER BY id"));
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(before, uuids(&v, "SELECT uuid FROM categories ORDER BY id"));
}

/// The rule merge clears `rule_id` per deleted rule on every merge.
#[test]
fn bookings_are_indexed_by_rule() {
    let v = open(&temp_dir("ruleidx"), "a.db");
    let db = v.db().unwrap();
    migrate(&db).unwrap();
    let idx: Vec<String> = {
        let mut st = db
            .prepare(
                "SELECT il.name FROM pragma_index_list('transactions') il
                       JOIN pragma_index_info(il.name) ii WHERE ii.name = 'rule_id'",
            )
            .unwrap();
        let r = st.query_map([], |r| r.get(0)).unwrap();
        r.map(|r| r.unwrap()).collect()
    };
    assert_eq!(idx, ["tx_rule"]);
}

/// Counts filter `deleted_ms IS NULL`: the booking indexes they use cover it,
/// also in vaults whose indexes predate the column (upgraded once, then kept).
#[test]
fn booking_count_indexes_cover_deleted_ms() {
    let v = open(&temp_dir("coveridx"), "a.db");
    let db = v.db().unwrap();
    let cols = |name: &str| -> Vec<String> {
        let mut st = db
            .prepare("SELECT name FROM pragma_index_info(?1) ORDER BY seqno")
            .unwrap();
        let r = st.query_map([name], |r| r.get(0)).unwrap();
        r.map(|r| r.unwrap()).collect()
    };
    db.execute_batch(
        "DROP INDEX tx_account_checked; CREATE INDEX tx_account_checked ON transactions(account_id, checked);",
    )
    .unwrap();
    migrate(&db).unwrap();
    migrate(&db).unwrap();
    assert_eq!(cols("tx_rule"), ["rule_id", "deleted_ms"]);
    assert_eq!(
        cols("tx_account_category"),
        ["account_id", "category_id", "deleted_ms"]
    );
    assert_eq!(
        cols("tx_account_checked"),
        ["account_id", "checked", "deleted_ms"]
    );
}

/// A vault that ever had categories is never reseeded: the app seeds on
/// every unlock, and new starter categories would spread to the other devices.
#[test]
fn deleting_all_categories_does_not_reseed() {
    let v = open(&temp_dir("noreseed"), "a.db");
    assert!(v.seed_starter_categories().unwrap() > 0);
    let tops: Vec<i64> = {
        let db = v.db().unwrap();
        let mut st = db
            .prepare("SELECT id FROM categories WHERE parent_id IS NULL")
            .unwrap();
        let r = st.query_map([], |r| r.get(0)).unwrap();
        r.map(|r| r.unwrap()).collect()
    };
    for id in tops {
        v.delete_category(id).unwrap();
    }
    let live = "SELECT count(*) FROM categories WHERE deleted_ms IS NULL";
    assert_eq!(n(&v, live), 0);
    let all = n(&v, "SELECT count(*) FROM categories");
    assert_eq!(v.seed_starter_categories().unwrap(), 0);
    assert_eq!(n(&v, live), 0);
    assert_eq!(n(&v, "SELECT count(*) FROM categories"), all);
}

#[test]
fn same_category_path_gets_same_uuid_on_two_vaults() {
    let dir = temp_dir("path");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    a.seed_starter_categories().unwrap();
    b.seed_starter_categories().unwrap();
    let sql = "SELECT c.uuid FROM categories c ORDER BY c.name, c.id";
    let ua = uuids(&a, sql);
    assert!(!ua.is_empty());
    assert_eq!(ua, uuids(&b, sql));
    let distinct: std::collections::HashSet<_> = ua.iter().collect();
    assert_eq!(distinct.len(), ua.len());
    assert_eq!(
        category_uuid_for_path(&[" Lebensmittel ", "SUPERMARKT"]),
        category_uuid_for_path(&["lebensmittel", "supermarkt"])
    );
    assert_ne!(
        category_uuid_for_path(&["a", "b"]),
        category_uuid_for_path(&["a b"])
    );
}

#[test]
fn rule_uuid_depends_on_content_only() {
    let u = |p: &str, cs: bool, acc: Option<&str>| {
        rule_uuid_for_content("any", "keyword", p, cs, Some(1), None, acc, "cat")
    };
    assert_eq!(u("x", false, None), u("x", false, None));
    assert_ne!(u("x", false, None), u("y", false, None));
    assert_ne!(u("x", false, None), u("x", true, None));
    assert_ne!(u("x", false, None), u("x", false, Some("k|1")));
    assert_ne!(
        rule_uuid_for_content("any", "keyword", "x", false, Some(1), None, None, "c1"),
        rule_uuid_for_content("any", "keyword", "x", false, Some(1), None, None, "c2")
    );
}

#[test]
fn v7_vault_upgrades_and_keeps_rows() {
    let dir = temp_dir("v7");
    let path = dir.join("old.db").to_string_lossy().to_string();
    {
        let conn = Connection::open(&path).unwrap();
        Vault::apply_key(&conn, &[7u8; 32]).unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        conn.execute_batch(crate::vault::SCHEMA).unwrap();
        crate::user_groups::migrate(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO account_groups(id, name) VALUES (1, 'G');
             INSERT INTO accounts(id, group_id, external_ref, name) VALUES (1, 1, 'DE1', 'Giro');
             INSERT INTO categories(id, name) VALUES (1, 'Food');
             INSERT INTO rules(name, category_id, pattern) VALUES ('r', 1, 'lidl');
             INSERT INTO transactions(account_id, external_id, booking_date, amount_cents)
                 VALUES (1, 'e1', '2026-01-01', -100);
             PRAGMA user_version = 7;",
        )
        .unwrap();
    }
    let v = Vault::open(path, vec![7u8; 32]).unwrap();
    let db = v.db().unwrap();
    let version: i64 = db
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, crate::vault::SCHEMA_VERSION);
    let n = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(
        n("SELECT count(*) FROM categories WHERE uuid IS NOT NULL"),
        1
    );
    assert_eq!(n("SELECT count(*) FROM rules WHERE uuid IS NOT NULL"), 1);
    assert_eq!(
        n("SELECT count(*) FROM transactions WHERE deleted_ms IS NULL"),
        1
    );
    assert_eq!(n("SELECT count(*) FROM accounts"), 1);
}

#[test]
fn sync_keys_are_stable() {
    let dir = temp_dir("keys");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let seed = |v: &Vault, pad: i64| {
        let db = v.db().unwrap();
        db.execute_batch("INSERT INTO account_groups(id, name) VALUES (1, 'G');")
            .unwrap();
        for i in 0..pad {
            db.execute(
                "INSERT INTO bank_connections(connector, display_name, login_name) VALUES ('paypal', 'x', ?1)",
                [format!("pad{i}")],
            )
            .unwrap();
        }
        db.execute(
            "INSERT INTO bank_connections(connector, display_name, login_name, bank_code)
             VALUES ('traderepublic', 'TR', '+49 151 234567', '')",
            [],
        )
        .unwrap();
        let c = db.last_insert_rowid();
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name) VALUES (?1, 1, 'DE9', 'A')",
            [c],
        )
        .unwrap();
        let acc = db.last_insert_rowid();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name) VALUES (1, 'loose', 'L')",
            [],
        )
        .unwrap();
        let loose = db.last_insert_rowid();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents) VALUES (?1, 'e1', '2026-01-01', 5)",
            params![acc],
        )
        .unwrap();
        let t = db.last_insert_rowid();
        (
            connection_key(&db, c).unwrap(),
            account_key(&db, acc).unwrap(),
            account_key(&db, loose).unwrap(),
            booking_key(&db, t).unwrap(),
        )
    };
    let ka = seed(&a, 0);
    let kb = seed(&b, 3);
    assert_eq!(ka, kb);
    assert_eq!(ka.2, "|loose");
    assert!(ka.3.ends_with("|DE9|e1"));
    assert!(ka.0.starts_with("traderepublic|+"));
    // identical content converges even with different local ids
    let (c, d) = (open(&dir, "c.db"), open(&dir, "d.db"));
    seed(&c, 0);
    seed(&d, 0);
    assert_converged(&c, &d);
    assert_ne!(synced_state(&a), synced_state(&b));
}

#[test]
fn deleted_category_name_can_be_reused() {
    let dir = temp_dir("reuse");
    let v = open(&dir, "a.db");
    let db = v.db().unwrap();
    db.execute("INSERT INTO categories(name) VALUES ('Food')", [])
        .unwrap();
    db.execute(
        "UPDATE categories SET deleted_ms = 1 WHERE name = 'Food'",
        [],
    )
    .unwrap();
    db.execute("INSERT INTO categories(name) VALUES ('Food')", [])
        .unwrap();
    fill_missing_uuids(&db).unwrap();
    let u: Vec<String> = db
        .prepare("SELECT uuid FROM categories ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(u.len(), 2);
    assert_ne!(u[0], u[1]);
}

/// Backfill on a current vault: only starter provenance converges on the
/// deterministic path key. Custom rows and importer rows (`import:` provenance)
/// keep an identity of their own, so the same import on two devices stays two
/// categories and never steals a starter row's key.
#[test]
fn uuid_backfill_matches_only_starter_provenance() {
    let dir = temp_dir("fill-provenance");
    let v = open(&dir, "a.db");
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO categories(name, builtin_role) VALUES ('Freizeit', 'Freizeit')",
        [],
    )
    .unwrap();
    db.execute("INSERT INTO categories(name) VALUES ('Hobby')", [])
        .unwrap();
    db.execute(
        "INSERT INTO categories(name, builtin_role) VALUES ('Umbuchungen', 'import:transfers')",
        [],
    )
    .unwrap();
    fill_missing_uuids(&db).unwrap();
    let uuid = |name: &str| -> String {
        db.query_row("SELECT uuid FROM categories WHERE name = ?1", [name], |r| {
            r.get(0)
        })
        .unwrap()
    };
    assert_eq!(uuid("Freizeit"), category_uuid_for_path(&["Freizeit"]));
    assert_ne!(uuid("Hobby"), category_uuid_for_path(&["Hobby"]));
    assert_ne!(
        uuid("Umbuchungen"),
        category_uuid_for_path(&["Umbuchungen"])
    );
}

/// The other two branches of the backfill: rows from a v7 build (the v8 step) all take
/// their path key, also custom and nested ones, so v7 devices keep matching; and a path
/// key goes to one row only. The lowest id gets it, any later row with the same path
/// (or a path whose key some row already holds) gets a random UUID.
#[test]
fn uuid_backfill_v7_takes_path_keys_and_never_reuses_one() {
    let dir = temp_dir("fill-v7");
    let v = open(&dir, "a.db");
    let db = v.db().unwrap();
    db.execute_batch(
        "INSERT INTO categories(id, parent_id, name) VALUES (1, NULL, 'Hobby'), (2, 1, 'Modellbau');",
    )
    .unwrap();
    fill_missing_sync_keys(&db, true).unwrap();
    let uuid = |id: i64| -> String {
        db.query_row("SELECT uuid FROM categories WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .unwrap()
    };
    assert_eq!(uuid(1), category_uuid_for_path(&["Hobby"]));
    assert_eq!(uuid(2), category_uuid_for_path(&["Hobby", "Modellbau"]));

    // same-named starter siblings (allowed since v47) and a custom row already
    // holding the key of a later starter row's path
    db.execute_batch(&format!(
        "INSERT INTO categories(id, parent_id, name, builtin_role) VALUES
           (10, NULL, 'Freizeit', 'Freizeit'), (11, NULL, 'Freizeit', 'Freizeit');
         INSERT INTO categories(id, parent_id, name, uuid) VALUES (12, NULL, 'Eigene', '{}');
         INSERT INTO categories(id, parent_id, name, builtin_role) VALUES (13, NULL, 'Gesundheit', 'Gesundheit');",
        category_uuid_for_path(&["Gesundheit"])
    ))
    .unwrap();
    fill_missing_uuids(&db).unwrap();
    assert_eq!(uuid(10), category_uuid_for_path(&["Freizeit"]));
    assert_ne!(uuid(11), uuid(10));
    assert_ne!(uuid(13), category_uuid_for_path(&["Gesundheit"]));
}

/// Two vaults built the same way, with a category, a booking and its stamps.
fn identical_pair(dir: &std::path::Path) -> (Arc<Vault>, Arc<Vault>) {
    let pair = (open(dir, "p1.db"), open(dir, "p2.db"));
    for v in [&pair.0, &pair.1] {
        let db = v.db().unwrap();
        db.execute_batch(
            "INSERT INTO account_groups(id, name) VALUES (1, 'G');
             INSERT INTO accounts(id, group_id, external_ref, name) VALUES (1, 1, 'DE1', 'A');
             INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, note_ms)
                 VALUES (1, 'e1', '2026-01-01', 5, 10);
             INSERT INTO categories(name, uuid) VALUES ('Food', 'shared-food');",
        )
        .unwrap();
        fill_missing_uuids(&db).unwrap();
    }
    pair
}

#[test]
fn assert_converged_accepts_identical_vaults() {
    let dir = temp_dir("conv-ok");
    let (a, b) = identical_pair(&dir);
    assert_converged(&a, &b);
}

#[test]
fn assert_converged_panics_on_one_differing_stamp() {
    let dir = temp_dir("conv-stamp");
    let (a, b) = identical_pair(&dir);
    b.db()
        .unwrap()
        .execute("UPDATE transactions SET note_ms = 11", [])
        .unwrap();
    assert!(std::panic::catch_unwind(|| assert_converged(&a, &b)).is_err());
}

#[test]
fn assert_converged_panics_on_one_differing_deletion() {
    let dir = temp_dir("conv-del");
    let (a, b) = identical_pair(&dir);
    b.db()
        .unwrap()
        .execute("UPDATE categories SET deleted_ms = 5", [])
        .unwrap();
    assert!(std::panic::catch_unwind(|| assert_converged(&a, &b)).is_err());
}

const STAMP_COLS: [&str; 5] = [
    "category_ms",
    "note_ms",
    "checked_ms",
    "text_ms",
    "splits_ms",
];

fn stamps(v: &Vault) -> Vec<i64> {
    let db = v.db().unwrap();
    STAMP_COLS
        .iter()
        .map(|c| {
            db.query_row(
                &format!("SELECT {c} FROM transactions WHERE id = 1"),
                [],
                |r| r.get(0),
            )
            .unwrap()
        })
        .collect()
}

fn stamp_vault(tag: &str) -> Arc<Vault> {
    let v = open(&temp_dir(tag), "s.db");
    v.db()
        .unwrap()
        .execute_batch(
            "INSERT INTO account_groups(id, name) VALUES (1, 'G');
             INSERT INTO accounts(id, group_id, external_ref, name) VALUES (1, 1, 'DE1', 'A');
             INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents, counterparty)
                 VALUES (1, 1, 'e1', '2026-01-01', 5, 'Shop');",
        )
        .unwrap();
    v
}

#[test]
fn editing_a_booking_stamps_only_that_field() {
    let v = stamp_vault("stamp-fields");
    assert_eq!(stamps(&v), vec![0; 5]);
    let cat = v
        .create_category("Food".into(), None, String::new(), String::new())
        .unwrap();
    // (edit, index of the one stamp that must move)
    type Edit = Box<dyn Fn(&Vault)>;
    let edits: Vec<(usize, Edit)> = vec![
        (
            0,
            Box::new(move |v| v.set_transaction_category(1, Some(cat)).unwrap()),
        ),
        (
            1,
            Box::new(|v| v.update_transaction_note(1, "n".into()).unwrap()),
        ),
        (2, Box::new(|v| v.set_transaction_checked(1, true).unwrap())),
        (
            3,
            Box::new(|v| {
                v.update_transaction_text(1, "X".into(), "Y".into())
                    .unwrap()
            }),
        ),
        (
            4,
            Box::new(move |v| {
                v.set_transaction_splits(
                    1,
                    vec![
                        crate::models::TransactionSplitInput {
                            uuid: None,
                            category_id: Some(cat),
                            amount_cents: 3,
                            note: String::new(),
                        },
                        crate::models::TransactionSplitInput {
                            uuid: None,
                            category_id: None,
                            amount_cents: 2,
                            note: String::new(),
                        },
                    ],
                )
                .unwrap()
            }),
        ),
    ];
    for (idx, edit) in edits {
        let before = stamps(&v);
        edit(&v);
        let after = stamps(&v);
        for i in 0..5 {
            // splitting also takes the booking's own category, set by the first edit (#1662)
            if i == idx || (idx == 4 && i == 0) {
                assert!(
                    after[i] > 0 && after[i] >= before[i],
                    "{} not stamped",
                    STAMP_COLS[i]
                );
            } else {
                assert_eq!(after[i], before[i], "{} must not move", STAMP_COLS[i]);
            }
        }
    }
}

#[test]
fn rule_assignment_does_not_stamp() {
    let v = stamp_vault("stamp-rule");
    let cat = v
        .create_category("Food".into(), None, String::new(), String::new())
        .unwrap();
    v.save_rule(crate::models::Rule {
        id: 0,
        name: "shop".into(),
        category_id: cat,
        field: crate::models::RuleField::Counterparty,
        match_kind: crate::models::MatchKind::Keyword,
        pattern: "Shop".into(),
        case_sensitive: false,
        min_amount_cents: None,
        max_amount_cents: None,
        account_ids: Vec::new(),
        priority: 0,
        enabled: true,
        match_count: 0,
        tag_ids: Vec::new(),
    })
    .unwrap();
    v.apply_rules(false).unwrap();
    let src: String = v
        .db()
        .unwrap()
        .query_row(
            "SELECT category_source FROM transactions WHERE id = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(src, "rule");
    assert_eq!(stamps(&v), vec![0; 5]);
}

#[test]
fn manual_clear_stamps_and_lets_rules_refill() {
    let v = stamp_vault("stamp-clear");
    let cat = v
        .create_category("Food".into(), None, String::new(), String::new())
        .unwrap();
    v.save_rule(crate::models::Rule {
        id: 0,
        name: "shop".into(),
        category_id: cat,
        field: crate::models::RuleField::Counterparty,
        match_kind: crate::models::MatchKind::Keyword,
        pattern: "Shop".into(),
        case_sensitive: false,
        min_amount_cents: None,
        max_amount_cents: None,
        account_ids: Vec::new(),
        priority: 0,
        enabled: true,
        match_count: 0,
        tag_ids: Vec::new(),
    })
    .unwrap();
    v.set_transaction_category(1, None).unwrap();
    let ms = stamps(&v)[0];
    assert!(ms > 0);
    let row = |v: &Vault| -> (Option<i64>, String) {
        v.db()
            .unwrap()
            .query_row(
                "SELECT category_id, category_source FROM transactions WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    };
    assert_eq!(row(&v), (None, "none".to_string()));
    v.apply_rules(true).unwrap();
    assert_eq!(row(&v), (Some(cat), "rule".to_string()));
    assert_eq!(stamps(&v)[0], ms);
}

fn cat_stamps(v: &Vault, id: i64) -> Vec<i64> {
    let db = v.db().unwrap();
    db.query_row(
        "SELECT name_ms, parent_ms, symbol_ms, color_ms, budget_ms, order_ms FROM categories WHERE id = ?1",
        [id],
        |r| (0..6).map(|i| r.get(i)).collect::<Result<Vec<i64>, _>>(),
    )
    .unwrap()
}

fn plain_rule(category_id: i64, pattern: &str) -> crate::models::Rule {
    crate::models::Rule {
        id: 0,
        name: "r".into(),
        category_id,
        field: crate::models::RuleField::Any,
        match_kind: crate::models::MatchKind::Keyword,
        pattern: pattern.into(),
        case_sensitive: false,
        min_amount_cents: None,
        max_amount_cents: None,
        account_ids: Vec::new(),
        priority: 10,
        enabled: true,
        match_count: 0,
        tag_ids: Vec::new(),
    }
}

#[test]
fn rename_stamps_name_only() {
    let v = open(&temp_dir("rename"), "a.db");
    let id = v
        .create_category("Food".into(), None, "tag".into(), "#111111".into())
        .unwrap();
    // seeded stamps are 0 for a category without user edits
    v.db().unwrap().execute("UPDATE categories SET name_ms=0, parent_ms=0, symbol_ms=0, color_ms=0, budget_ms=0, order_ms=0", []).unwrap();
    v.update_category(id, "Essen".into(), None, "tag".into(), "#111111".into())
        .unwrap();
    let s = cat_stamps(&v, id);
    assert!(s[0] > 0, "{s:?}");
    assert_eq!(&s[1..], &[0, 0, 0, 0, 0]);
    // unchanged save stamps nothing more
    let before = s[0];
    v.update_category(id, "Essen".into(), None, "tag".into(), "#111111".into())
        .unwrap();
    assert_eq!(cat_stamps(&v, id)[0], before);
    // colour change stamps colour only
    v.update_category(id, "Essen".into(), None, "tag".into(), "#222222".into())
        .unwrap();
    let s = cat_stamps(&v, id);
    assert!(s[3] > 0);
    assert_eq!((s[1], s[2], s[4], s[5]), (0, 0, 0, 0));
}

#[test]
fn budget_stamps_budget_only() {
    let v = open(&temp_dir("budget"), "a.db");
    let id = v
        .create_category("Food".into(), None, "tag".into(), "#111111".into())
        .unwrap();
    v.db().unwrap().execute("UPDATE categories SET name_ms=0, parent_ms=0, symbol_ms=0, color_ms=0, budget_ms=0, order_ms=0", []).unwrap();
    v.set_category_budget(id, Some(5000)).unwrap();
    let s = cat_stamps(&v, id);
    assert!(s[4] > 0, "{s:?}");
    assert_eq!((s[0], s[1], s[2], s[3], s[5]), (0, 0, 0, 0, 0));
    // clearing is an edit too
    v.db()
        .unwrap()
        .execute("UPDATE categories SET budget_ms = 1", [])
        .unwrap();
    v.set_category_budget(id, None).unwrap();
    assert!(cat_stamps(&v, id)[4] > 1);
}

#[test]
fn deleting_a_category_soft_deletes_it_its_children_and_rules() {
    let v = open(&temp_dir("catdel"), "a.db");
    let parent = v
        .create_category("Home".into(), None, "tag".into(), "#111111".into())
        .unwrap();
    let child = v
        .create_category("Power".into(), Some(parent), "tag".into(), "#111111".into())
        .unwrap();
    let other = v
        .create_category("Other".into(), None, "tag".into(), "#111111".into())
        .unwrap();
    let rule = v.save_rule(plain_rule(child, "stadtwerke")).unwrap();
    let keep_rule = v.save_rule(plain_rule(other, "lidl")).unwrap();
    {
        let db = v.db().unwrap();
        db.execute_batch(
            "INSERT INTO account_groups(id, name) VALUES (1, 'G');
             INSERT INTO accounts(id, group_id, external_ref, name) VALUES (1, 1, 'DE1', 'A');",
        )
        .unwrap();
        for (i, c) in [("e1", child), ("e2", other)] {
            db.execute(
                "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, category_id, category_source, category_ms)
                 VALUES (1, ?1, '2026-01-01', -5, ?2, 'manual', 77)",
                params![i, c],
            )
            .unwrap();
        }
        db.execute(
            "INSERT INTO transaction_splits(id, transaction_id, category_id, amount_cents, uuid, position) VALUES (1, 2, ?1, -3, 'part-1', 0)",
            [child],
        )
        .unwrap();
        db.execute(
            "INSERT INTO transaction_splits(id, transaction_id, category_id, amount_cents, uuid, position) VALUES (2, 2, ?1, -2, 'part-2', 1)",
            [other],
        )
        .unwrap();
    }
    v.delete_category(parent).unwrap();
    let db = v.db().unwrap();
    let del = |t: &str, id: i64| -> Option<i64> {
        db.query_row(
            &format!("SELECT deleted_ms FROM {t} WHERE id = ?1"),
            [id],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert!(del("categories", parent).unwrap() > 0);
    assert!(del("categories", child).unwrap() > 0);
    assert!(del("categories", other).is_none());
    assert!(del("rules", rule).unwrap() > 0);
    assert!(del("rules", keep_rule).is_none());
    let (cat, src, ms): (Option<i64>, String, i64) = db
        .query_row("SELECT category_id, category_source, category_ms FROM transactions WHERE external_id='e1'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    assert_eq!((cat, src.as_str(), ms), (None, "none", 77));
    let (cat, src): (Option<i64>, String) = db
        .query_row(
            "SELECT category_id, category_source FROM transactions WHERE external_id='e2'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((cat, src.as_str()), (Some(other), "manual"));
    let split_cat = |id: i64| -> Option<i64> {
        db.query_row(
            "SELECT category_id FROM transaction_splits WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
    };
    // the split row stays, uncategorised; the unrelated split is untouched
    assert_eq!(split_cat(1), None);
    assert_eq!(split_cat(2), Some(other));
    drop(db);
    let ids: Vec<i64> = v
        .list_categories(None, None)
        .unwrap()
        .iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(ids, vec![other]);
    let rules: Vec<i64> = v.list_rules().unwrap().iter().map(|r| r.id).collect();
    assert_eq!(rules, vec![keep_rule]);
}

#[test]
fn save_rule_stamps_and_keeps_uuid_on_edit() {
    let v = open(&temp_dir("rule"), "a.db");
    let cat = v
        .create_category("Food".into(), None, "tag".into(), "#111111".into())
        .unwrap();
    let id = v.save_rule(plain_rule(cat, "lidl")).unwrap();
    let get = |v: &Vault| -> (String, i64) {
        v.db()
            .unwrap()
            .query_row(
                "SELECT uuid, updated_ms FROM rules WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    };
    let (uuid, ms) = get(&v);
    assert!(ms > 0);
    v.db()
        .unwrap()
        .execute("UPDATE rules SET updated_ms = 1", [])
        .unwrap();
    let mut r = plain_rule(cat, "lidl");
    r.id = id;
    r.pattern = "edeka".into();
    v.save_rule(r).unwrap();
    let (uuid2, ms2) = get(&v);
    assert_eq!(uuid, uuid2);
    assert!(ms2 > 1);
    // same content as a deleted rule: random uuid, content uuid stays taken
    v.delete_rule(id).unwrap();
    let (_, del_ms): (String, i64) = v
        .db()
        .unwrap()
        .query_row(
            "SELECT uuid, deleted_ms FROM rules WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(del_ms > 0);
    assert!(v.list_rules().unwrap().is_empty());
    let id2 = v.save_rule(plain_rule(cat, "lidl")).unwrap();
    let u2: String = v
        .db()
        .unwrap()
        .query_row("SELECT uuid FROM rules WHERE id = ?1", [id2], |r| r.get(0))
        .unwrap();
    assert_ne!(u2, uuid);
}

fn n(v: &Vault, sql: &str) -> i64 {
    v.db()
        .unwrap()
        .query_row(sql, [], |r| r.get::<_, i64>(0))
        .unwrap()
}

fn stored_identity(v: &Vault, id: i64) -> (String, String, i64) {
    v.db()
        .unwrap()
        .query_row(
            "SELECT sync_key, sync_origins, login_ms FROM bank_connections WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
}

#[test]
fn schema66_connection_identity_survives_edit_reuse_and_first_copy() {
    let dir = temp_dir("schema64-identity");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let add = |v: &Vault| {
        v.add_bank_connection(ConnectorKind::Direkt1822, "Bank".into(), "first".into())
            .unwrap()
    };
    let id = add(&a);
    let (key, origins, stamp) = stored_identity(&a, id);
    assert!(!key.is_empty());
    assert_ne!(origins, "[]");
    assert_eq!(stamp, 0);
    a.update_bank_connection(id, "Bank".into(), "second".into())
        .unwrap();
    let edited = stored_identity(&a, id);
    assert_eq!((&edited.0, &edited.1), (&key, &origins));
    assert!(edited.2 > stamp);
    let reused = add(&a);
    let independent = stored_identity(&a, reused);
    assert_ne!(independent.0, key);
    assert_ne!(independent.1, origins);
    merge(&b, &a);
    for (login, expected) in [("second", edited), ("first", independent)] {
        let copied = b
            .db()
            .unwrap()
            .query_row(
                "SELECT id FROM bank_connections WHERE login_name = ?1",
                [login],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored_identity(&b, copied), expected);
    }
}

#[test]
fn schema66_display_name_edit_repairs_missing_identity_without_stamping_login() {
    let dir = temp_dir("schema64-name-only");
    let v = open(&dir, "a.db");
    let id = v
        .add_bank_connection(ConnectorKind::Direkt1822, "Bank".into(), "login".into())
        .unwrap();
    let expected_key = stored_identity(&v, id).0;
    v.db().unwrap().execute("UPDATE bank_connections SET sync_key = NULL, sync_origins = '[]', created_ms = 9 WHERE id = ?1", [id]).unwrap();
    v.update_bank_connection(id, "Neuer Name".into(), "login".into())
        .unwrap();
    let (key, origins, stamp) = stored_identity(&v, id);
    assert_eq!(key, expected_key);
    assert_eq!(
        serde_json::from_str::<Vec<String>>(&origins).unwrap(),
        [format!("v65:9:{key}")]
    );
    assert_eq!(stamp, 0);
}

/// One connection `c` with two accounts and one booking each, plus an unrelated
/// loose account with a booking. Returns (connection, account 1, account 2, loose).
fn bank_fixture(v: &Vault) -> (i64, i64, i64, i64) {
    let db = v.db().unwrap();
    db.execute_batch("INSERT INTO account_groups(id, name) VALUES (1, 'G');")
        .unwrap();
    db.execute(
        "INSERT INTO bank_connections(connector, display_name, login_name, bank_code)
         VALUES ('fints:12345678', 'Bank', 'me', '12345678')",
        [],
    )
    .unwrap();
    let c = db.last_insert_rowid();
    let mut ids = Vec::new();
    for (conn, ext) in [(Some(c), "A1"), (Some(c), "A2"), (None, "loose")] {
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name) VALUES (?1, 1, ?2, ?2)",
            params![conn, ext],
        )
        .unwrap();
        let a = db.last_insert_rowid();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents)
             VALUES (?1, 'e1', '2026-01-01', -5)",
            [a],
        )
        .unwrap();
        ids.push(a);
    }
    (c, ids[0], ids[1], ids[2])
}

#[test]
fn deleting_connection_soft_deletes_it_accounts_and_bookings() {
    let v = open(&temp_dir("conndel"), "a.db");
    let (c, a1, _, loose) = bank_fixture(&v);
    v.delete_bank_connection(c).unwrap();
    assert_eq!(n(&v, "SELECT count(*) FROM bank_connections"), 1);
    assert_eq!(
        n(
            &v,
            "SELECT count(*) FROM bank_connections WHERE deleted_ms > 0"
        ),
        1
    );
    assert_eq!(n(&v, "SELECT count(*) FROM accounts"), 3);
    assert_eq!(
        n(&v, "SELECT count(*) FROM accounts WHERE deleted_ms > 0"),
        2
    );
    assert_eq!(n(&v, "SELECT count(*) FROM transactions"), 3);
    assert_eq!(
        n(&v, "SELECT count(*) FROM transactions WHERE deleted_ms > 0"),
        2
    );
    assert_eq!(
        n(
            &v,
            &format!(
                "SELECT count(*) FROM transactions WHERE account_id = {loose} AND deleted_ms IS NULL"
            )
        ),
        1
    );
    // the accounts keep their connection, so their sync keys stay stable
    assert_eq!(
        n(
            &v,
            &format!("SELECT connection_id FROM accounts WHERE id = {a1}")
        ),
        c
    );
}

#[test]
fn deleting_account_soft_deletes_it_and_its_bookings() {
    let v = open(&temp_dir("accdel"), "a.db");
    let (c, a1, a2, _) = bank_fixture(&v);
    v.set_account_archived(a1, true).unwrap();
    v.delete_account(a1).unwrap();
    assert_eq!(n(&v, "SELECT count(*) FROM accounts"), 3);
    assert_eq!(
        n(
            &v,
            &format!(
                "SELECT count(*) FROM transactions WHERE account_id = {a1} AND deleted_ms > 0"
            )
        ),
        1
    );
    assert_eq!(
        n(
            &v,
            "SELECT count(*) FROM bank_connections WHERE deleted_ms IS NULL"
        ),
        1
    );
    // the last account of a connection takes the connection along
    v.set_account_archived(a2, true).unwrap();
    v.delete_account(a2).unwrap();
    assert_eq!(
        n(
            &v,
            &format!("SELECT deleted_ms > 0 FROM bank_connections WHERE id = {c}")
        ),
        1
    );
}

#[test]
fn readding_connection_revives_it_with_new_created_ms() {
    let v = open(&temp_dir("revive"), "a.db");
    let id = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "Login".into())
        .unwrap();
    assert!(n(&v, "SELECT created_ms FROM bank_connections") > 1);
    v.db()
        .unwrap()
        .execute("UPDATE bank_connections SET created_ms = 1", [])
        .unwrap();
    v.delete_bank_connection(id).unwrap();
    let again = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    assert_eq!(again, id);
    assert_eq!(n(&v, "SELECT count(*) FROM bank_connections"), 1);
    assert_eq!(
        n(
            &v,
            "SELECT count(*) FROM bank_connections WHERE deleted_ms IS NULL"
        ),
        1
    );
    assert!(n(&v, "SELECT created_ms FROM bank_connections") > 1);
}

#[test]
fn deleted_connection_keeps_no_session_here_or_on_the_other_vault() {
    let dir = temp_dir("connsession");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let id = a
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    exec(
        &a,
        r#"UPDATE bank_connections SET state_json = '{"token":"secret"}'"#,
    );
    both_ways(&a, &b);
    assert_eq!(
        text(&b, "SELECT state_json FROM bank_connections"),
        r#"{"token":"secret"}"#
    );
    a.delete_bank_connection(id).unwrap();
    assert_eq!(text(&a, "SELECT state_json FROM bank_connections"), "{}");
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(
            n(
                v,
                "SELECT count(*) FROM bank_connections WHERE deleted_ms > 0"
            ),
            1
        );
        assert_eq!(text(v, "SELECT state_json FROM bank_connections"), "{}");
    }
    // a vault that never saw the connection gets a tombstone without session,
    // even from a tombstone that still carries one (older build)
    let c = open(&dir, "c.db");
    exec(
        &a,
        r#"UPDATE bank_connections SET state_json = '{"token":"secret"}'"#,
    );
    merge(&c, &a);
    assert_eq!(text(&c, "SELECT state_json FROM bank_connections"), "{}");
    exec(&a, "UPDATE bank_connections SET state_json = '{}'");
    // re-added, the connection starts without the old session
    let again = a
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    assert_eq!(again, id);
    assert_eq!(text(&a, "SELECT state_json FROM bank_connections"), "{}");
    both_ways(&a, &b);
    both_ways(&a, &c);
}

fn remote_account(ext: &str) -> crate::connectors::RemoteAccount {
    crate::connectors::RemoteAccount {
        external_ref: ext.into(),
        name: "Giro".into(),
        owner: String::new(),
        iban: String::new(),
        account_number: String::new(),
        currency: "EUR".into(),
        kind: crate::models::AccountKind::Checking,
        balance_cents: 0,
        balance_date: "2026-11-10".into(),
    }
}

fn bank_balance_fetch(v: &Vault, cents: i64, reported: bool) {
    let c = n(v, "SELECT id FROM bank_connections");
    let mut account = remote_account("card");
    account.kind = crate::models::AccountKind::CreditCard;
    account.balance_cents = cents;
    crate::connectors::store_fetch(
        v,
        ConnectorKind::Comdirect,
        c,
        crate::connectors::FetchResult {
            accounts: vec![account],
            transactions: vec![remote_tx("card", "example")],
            balances_reported: if reported {
                vec!["card".into()]
            } else {
                vec![]
            },
            ..Default::default()
        },
    )
    .unwrap();
}

#[test]
fn merge_reconciles_unknown_balance_on_matched_accounts() {
    for reported_zero in [false, true] {
        let dir = temp_dir(if reported_zero {
            "unknown-merge-zero"
        } else {
            "unknown-merge-amount"
        });
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        for (v, unknown) in [(&a, 1), (&b, 0)] {
            v.add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
                .unwrap();
            let db = v.db().unwrap();
            let (group, sym, order) =
                crate::connectors::group_for(crate::models::AccountKind::Checking);
            let gid = crate::vault::Vault::ensure_group(&db, group, sym, order).unwrap();
            let cents = if unknown == 1 {
                0
            } else if reported_zero {
                0
            } else {
                4_200
            };
            let date = if unknown == 1 { "" } else { "2026-11-10" };
            db.execute(
                "INSERT INTO accounts(connection_id, group_id, external_ref, name, kind, currency,
                        balance_cents, balance_date, balance_unknown)
                 SELECT id, ?1, 'shared', 'Giro', 'checking', 'EUR', ?2, ?3, ?4
                   FROM bank_connections LIMIT 1",
                params![gid, cents, date, unknown],
            )
            .unwrap();
        }
        // A zero counts as reported only with the bank observation every fetch writes for it;
        // the amount needs none (plain account merge path).
        if reported_zero {
            let id = n(&b, "SELECT id FROM accounts");
            crate::bank_balance::record(&b.db().unwrap(), id).unwrap();
        }
        both_ways(&a, &b);
        for v in [&a, &b] {
            assert_eq!(n(v, "SELECT balance_unknown FROM accounts"), 0);
            assert_eq!(
                n(v, "SELECT balance_cents FROM accounts"),
                if reported_zero { 0 } else { 4_200 }
            );
            assert_eq!(text(v, "SELECT balance_date FROM accounts"), "2026-11-10");
            // A reported zero produces a dated known balance, not an unknown placeholder.
            let listed = v.list_accounts().unwrap();
            assert_eq!(listed.len(), 1);
            assert!(!listed[0].balance_unknown);
            assert_eq!(listed[0].balance_date, "2026-11-10");
        }
    }
}

/// One card of both devices; each booking is one fetch without a balance from the bank, so the
/// amount is the open sum of the bookings.
fn unread_card_fetch(v: &Vault, external_id: &str, cents: i64) {
    let mut account = remote_account("card");
    account.kind = crate::models::AccountKind::CreditCard;
    let today = crate::dates::today_iso();
    let transactions = (cents != 0)
        .then(|| crate::connectors::RemoteTransaction {
            booking_date: today.clone(),
            amount_cents: cents,
            ..remote_tx("card", external_id)
        })
        .into_iter()
        .collect();
    let c = n(v, "SELECT id FROM bank_connections");
    crate::connectors::store_fetch(
        v,
        ConnectorKind::Comdirect,
        c,
        crate::connectors::FetchResult {
            accounts: vec![account],
            balances_unknown: vec!["card".into()],
            transactions,
            ..Default::default()
        },
    )
    .unwrap();
}

const CARD_STATE: &str = "SELECT balance_cents || '|' || currency || '|' || card_balance_derived
        || '|' || balance_unknown FROM accounts WHERE external_ref = 'card'";

#[test]
fn a_merged_open_card_amount_keeps_following_its_bookings() {
    // `known`: the card is on both devices before the merge, else the merge brings it
    for known in [true, false] {
        for derived_first in [true, false] {
            let dir = temp_dir(&format!("derived-card-{known}-{derived_first}"));
            let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
            for v in [&a, &b] {
                v.add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
                    .unwrap();
            }
            unread_card_fetch(&a, "t1", -2_015);
            if known {
                unread_card_fetch(&b, "", 0);
                assert_eq!(text(&b, CARD_STATE), "0|EUR|0|1");
            }
            if derived_first {
                merge(&a, &b);
            }
            merge(&b, &a);
            merge(&a, &b);
            for v in [&a, &b] {
                assert_eq!(text(v, CARD_STATE), "-2015|EUR|1|0");
            }
            // the next purchase without a balance moves the amount on the other device too
            unread_card_fetch(&b, "t2", -500);
            assert_eq!(text(&b, CARD_STATE), "-2515|EUR|1|0");
        }
    }
}

#[test]
fn a_card_zero_derived_from_its_bookings_replaces_the_unknown_state() {
    for derived_first in [true, false] {
        let dir = temp_dir(&format!("derived-card-zero-{derived_first}"));
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        for v in [&a, &b] {
            v.add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
                .unwrap();
            unread_card_fetch(v, "", 0);
        }
        // as the fetch leaves it once every open booking is gone (#2155)
        a.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET balance_date = '2026-11-10', card_balance_derived = 1,
                        balance_unknown = 0",
                [],
            )
            .unwrap();
        if derived_first {
            merge(&a, &b);
        }
        merge(&b, &a);
        merge(&a, &b);
        for v in [&a, &b] {
            assert_eq!(text(v, CARD_STATE), "0|EUR|1|0");
        }
    }
}

#[test]
fn a_merged_balance_brings_its_currency() {
    for cents in [4_200, 0] {
        let dir = temp_dir(&format!("unknown-merge-currency-{cents}"));
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        for (v, currency, known) in [(&a, "USD", true), (&b, "EUR", false)] {
            v.add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
                .unwrap();
            let mut account = remote_account("shared");
            account.currency = currency.into();
            account.balance_cents = if known { cents } else { 0 };
            let refs = vec!["shared".to_string()];
            let c = n(v, "SELECT id FROM bank_connections");
            crate::connectors::store_fetch(
                v,
                ConnectorKind::Comdirect,
                c,
                crate::connectors::FetchResult {
                    accounts: vec![account],
                    balances_reported: if known { refs.clone() } else { vec![] },
                    balances_unknown: if known { vec![] } else { refs },
                    ..Default::default()
                },
            )
            .unwrap();
        }
        merge(&b, &a);
        merge(&a, &b);
        for v in [&a, &b] {
            assert_eq!(
                text(
                    v,
                    "SELECT balance_cents || currency || balance_unknown FROM accounts"
                ),
                format!("{cents}USD0")
            );
        }
    }
}

/// Builds without `accounts.balance_unknown` stored an unread balance as a dated 0, and the
/// migration of such a device's vault cannot tell it from a real one.
#[test]
fn a_zero_placeholder_of_an_older_device_does_not_replace_the_unknown_state() {
    let dir = temp_dir("unknown-merge-old-device");
    let (new, old) = (open(&dir, "new.db"), open(&dir, "old.db"));
    for v in [&new, &old] {
        v.add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
            .unwrap();
        let mut fetch = crate::connectors::FetchResult {
            accounts: vec![remote_account("shared")],
            balances_unknown: vec!["shared".into()],
            ..Default::default()
        };
        fetch.accounts[0].kind = crate::models::AccountKind::Savings;
        let c = n(v, "SELECT id FROM bank_connections");
        crate::connectors::store_fetch(v, ConnectorKind::Comdirect, c, fetch).unwrap();
    }
    old.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET balance_unknown = 0, balance_date = '2026-11-10'",
            [],
        )
        .unwrap();
    let state = |v: &Vault| {
        let a = v.list_accounts().unwrap().remove(0);
        (a.balance_unknown, a.balance_cents, a.balance_date)
    };
    merge(&new, &old);
    assert_eq!(state(&new), (true, 0, String::new()));
    // and not in a later round either
    merge(&old, &new);
    merge(&new, &old);
    assert_eq!(state(&new), (true, 0, String::new()));

    // the next real balance of either device ends it on both
    let mut fetch = crate::connectors::FetchResult {
        accounts: vec![remote_account("shared")],
        balances_reported: vec!["shared".into()],
        ..Default::default()
    };
    fetch.accounts[0].kind = crate::models::AccountKind::Savings;
    let c = n(&old, "SELECT id FROM bank_connections");
    crate::connectors::store_fetch(&old, ConnectorKind::Comdirect, c, fetch).unwrap();
    both_ways(&new, &old);
    for v in [&new, &old] {
        assert_eq!(state(v), (false, 0, "2026-11-10".into()));
    }
}

#[test]
fn bank_balance_sync_same_day_both_orders() {
    for newer_first in [false, true] {
        let dir = temp_dir(if newer_first {
            "new-first"
        } else {
            "old-first"
        });
        let (old, new) = (open(&dir, "old.db"), open(&dir, "new.db"));
        for v in [&old, &new] {
            v.add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
                .unwrap();
        }
        bank_balance_fetch(&old, -1500, true);
        std::thread::sleep(std::time::Duration::from_millis(20));
        bank_balance_fetch(&new, -3200, true);
        // A placeholder zero must not re-stamp the old device's remembered balance.
        bank_balance_fetch(&old, 0, false);
        let (source, target) = if newer_first {
            (&new, &old)
        } else {
            (&old, &new)
        };
        merge(target, source);
        merge(source, target);
        for v in [&old, &new] {
            assert_eq!(n(v, "SELECT balance_cents FROM accounts"), -3200);
            assert_eq!(text(v, "SELECT balance_date FROM accounts"), "2026-11-10");
            let page = v
                .list_transactions(crate::models::BookingFilter {
                    account_ids: vec![n(v, "SELECT id FROM accounts")],
                    with_balances: true,
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(page.running_balances.len(), 1);
            assert_eq!(page.running_balances[0].balance_cents, -3200);
        }
        // An explicitly reported zero is a genuine new balance.
        bank_balance_fetch(&old, 0, true);
        merge(&new, &old);
        assert_eq!(n(&new, "SELECT balance_cents FROM accounts"), 0);
        merge(&old, &new);
        assert_eq!(n(&old, "SELECT balance_cents FROM accounts"), 0);
    }
}

fn fetch_card_zero(v: &Vault, day: &str, id: &str, reported: bool) {
    let mut card = remote_account("card");
    card.kind = crate::models::AccountKind::CreditCard;
    card.balance_date = day.into();
    let mut tx = remote_tx("card", id);
    tx.booking_date = if day.is_empty() {
        crate::dates::today_iso()
    } else {
        day.into()
    };
    tx.value_date = tx.booking_date.clone();
    crate::connectors::store_fetch(
        v,
        ConnectorKind::Comdirect,
        n(v, "SELECT id FROM bank_connections"),
        crate::connectors::FetchResult {
            accounts: vec![card],
            transactions: vec![tx],
            balances_reported: if reported {
                vec!["card".into()]
            } else {
                vec![]
            },
            ..Default::default()
        },
    )
    .unwrap();
}

#[test]
fn empty_card_fetch_updates_only_a_placeholder_date() {
    let v = open(&temp_dir("empty-card"), "a.db");
    let connection = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    let fetch = |day: &str, reported: bool| {
        let mut card = remote_account("card");
        card.kind = crate::models::AccountKind::CreditCard;
        card.balance_date = day.into();
        let mut data = crate::connectors::FetchResult {
            accounts: vec![card],
            ..Default::default()
        };
        if reported {
            data.balances_reported.push("card".into());
        }
        crate::connectors::store_fetch(&v, ConnectorKind::Comdirect, connection, data).unwrap();
        let card = v.list_accounts().unwrap().remove(0);
        assert_eq!(card.balance_cents, 0);
        card.balance_date
    };
    // No bookings, no bank balance: a placeholder can replace another placeholder.
    assert_eq!(fetch("2026-11-10", false), "2026-11-10");
    assert_eq!(fetch("2026-11-11", false), "2026-11-11");
    assert_eq!(n(&v, "SELECT count(*) FROM bank_balance_observations"), 0);
    // Once the bank actually reports zero, an empty fetch must leave its date alone.
    assert_eq!(fetch("2026-11-12", true), "2026-11-12");
    assert_eq!(fetch("2026-11-13", false), "2026-11-12");
    assert_eq!(n(&v, "SELECT count(*) FROM bank_balance_observations"), 1);
}

#[test]
fn reported_card_zero_survives_merge_and_a_fetch_without_a_balance() {
    let dir = temp_dir("reported-card-zero");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    a.add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    let today = crate::dates::today();
    let yesterday = crate::dates::iso(today.yesterday().unwrap());
    let today = crate::dates::iso(today);
    // The bank confirms zero despite a purchase in the incomplete booking history.
    fetch_card_zero(&a, &yesterday, "old", true);
    merge(&b, &a);
    let check = |v: &Vault, current| {
        let card = &v.list_accounts().unwrap()[0];
        assert_eq!(card.balance_cents, 0);
        assert_eq!(card.balance_date, yesterday);
        let page = v
            .list_transactions(crate::models::BookingFilter {
                account_ids: vec![card.id],
                with_balances: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page.running_balances[0].balance_cents, current);
        let history = v.balance_history(vec![card.id], 2).unwrap();
        assert_eq!(history[0].balance_cents, 0);
        assert_eq!(history[1].balance_cents, current);
        let snapshot = v.wealth_snapshot_on(today.clone(), vec![card.id]).unwrap();
        assert_eq!(snapshot.accounts[0].balance_cents, current);
    };
    check(&a, 0);
    check(&b, 0);
    // A new purchase moves the running balance once, not the bank's reference date.
    fetch_card_zero(&b, &today, "new", false);
    check(&b, -500);
    merge(&a, &b);
    check(&a, -500);
}

#[test]
fn reported_card_zero_without_a_date_is_still_a_bank_balance() {
    let v = open(&temp_dir("undated-card-zero"), "a.db");
    v.add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    fetch_card_zero(&v, "", "old", true);
    fetch_card_zero(&v, &crate::dates::today_iso(), "new", false);
    let card = &v.list_accounts().unwrap()[0];
    assert_eq!(card.balance_cents, 0);
    assert!(card.balance_date.is_empty());
    assert_eq!(
        v.balance_history(vec![card.id], 1).unwrap()[0].balance_cents,
        0
    );
}

#[test]
fn reported_card_zero_must_still_match_the_stored_balance() {
    let today = crate::dates::today_iso();
    for change in [
        "UPDATE accounts SET balance_date = ''",
        "UPDATE accounts SET currency = 'USD'; UPDATE transactions SET currency = ''",
        "UPDATE accounts SET card_balance_derived = 1",
        "UPDATE accounts SET balance_derived = 1",
        "UPDATE bank_balance_observations SET currency = 'USD'",
        "UPDATE bank_balance_observations SET balance_cents = 1",
    ] {
        let dir = temp_dir("stale-card-zero");
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        a.add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
            .unwrap();
        fetch_card_zero(&a, &today, "old", true);
        a.db().unwrap().execute_batch(change).unwrap();
        assert_eq!(
            a.list_accounts().unwrap()[0].balance_cents,
            -500,
            "{change}"
        );
        merge(&b, &a);
        assert_eq!(
            n(&b, "SELECT count(*) FROM bank_balance_observations"),
            0,
            "{change}"
        );
        // A placeholder with the observation's date must not make it current again.
        fetch_card_zero(&a, &today, "new", false);
        assert_eq!(
            a.list_accounts().unwrap()[0].balance_cents,
            -1_000,
            "{change}"
        );
    }
}

#[test]
fn bank_balance_sync_ignores_imports_and_protects_derived_accounts() {
    let dir = temp_dir("bank-balance-provenance");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    a.add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    bank_balance_fetch(&a, 1500, true);
    merge(&b, &a); // a newly added account carries the observation, too
    assert_eq!(
        n(&b, "SELECT balance_cents FROM bank_balance_observations"),
        1500
    );
    // Stand in for a subsequent import on A: it has no bank fetch stamp.
    a.db()
        .unwrap()
        .execute("UPDATE accounts SET balance_cents = 4000", [])
        .unwrap();
    merge(&b, &a);
    assert_eq!(n(&b, "SELECT balance_cents FROM accounts"), 1500);
    merge(&a, &b);
    assert_eq!(n(&a, "SELECT balance_cents FROM accounts"), 4000);

    a.db()
        .unwrap()
        .execute("UPDATE accounts SET balance_derived = 1", [])
        .unwrap();
    bank_balance_fetch(&b, 500, true);
    merge(&a, &b);
    assert_eq!(n(&a, "SELECT balance_cents FROM accounts"), 4000);
}

#[test]
fn bank_balance_sync_equal_fetch_times_converge() {
    for newer_first in [false, true] {
        let dir = temp_dir(if newer_first { "tie-a" } else { "tie-b" });
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        for (v, cents) in [(&a, 900), (&b, 500)] {
            v.add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
                .unwrap();
            bank_balance_fetch(v, cents, true);
            v.db()
                .unwrap()
                .execute("UPDATE bank_balance_observations SET fetched_ms = 42", [])
                .unwrap();
        }
        let (source, target) = if newer_first { (&a, &b) } else { (&b, &a) };
        merge(target, source);
        merge(source, target);
        assert_eq!(n(&a, "SELECT balance_cents FROM accounts"), 900);
        assert_eq!(n(&b, "SELECT balance_cents FROM accounts"), 900);
        assert_eq!(merge(&a, &b).groups_updated, 0);
    }
}

fn remote_tx(ext: &str, id: &str) -> crate::connectors::RemoteTransaction {
    crate::connectors::RemoteTransaction {
        account_ref: ext.into(),
        external_id: id.into(),
        booking_date: "2026-11-10".into(),
        value_date: "2026-11-10".into(),
        amount_cents: -500,
        currency: "EUR".into(),
        counterparty: "Shop".into(),
        purpose: "Kauf".into(),
        ..Default::default()
    }
}

#[test]
fn fetch_does_not_resurrect_deleted_booking() {
    let v = open(&temp_dir("noresurrect"), "a.db");
    let c = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    let fetch = |ids: &[&str]| crate::connectors::FetchResult {
        accounts: vec![remote_account("DE1")],
        transactions: ids.iter().map(|i| remote_tx("DE1", i)).collect(),
        adjust_balances: true,
        ..Default::default()
    };
    crate::connectors::store_fetch(&v, ConnectorKind::Comdirect, c, fetch(&["b1", "b2"])).unwrap();
    assert_eq!(n(&v, "SELECT created_ms > 1 FROM accounts"), 1);
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET deleted_ms = 5 WHERE external_id = 'b1'",
            [],
        )
        .unwrap();
    let before = n(&v, "SELECT balance_cents FROM accounts");
    let s = crate::connectors::store_fetch(&v, ConnectorKind::Comdirect, c, fetch(&["b1", "b2"]))
        .unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(n(&v, "SELECT count(*) FROM transactions"), 2);
    assert_eq!(
        n(
            &v,
            "SELECT deleted_ms FROM transactions WHERE external_id = 'b1'"
        ),
        5
    );
    assert_eq!(n(&v, "SELECT balance_cents FROM accounts"), before);
}

#[test]
fn fetch_starts_fresh_after_the_connection_was_added_again() {
    // deleted before the connection was added (again): the fetch starts fresh
    let v = open(&temp_dir("accrevive"), "a.db");
    let c = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    let fetch = || crate::connectors::FetchResult {
        accounts: vec![remote_account("DE1")],
        ..Default::default()
    };
    crate::connectors::store_fetch(&v, ConnectorKind::Comdirect, c, fetch()).unwrap();
    v.db()
        .unwrap()
        .execute("UPDATE accounts SET created_ms = 1, deleted_ms = 2", [])
        .unwrap();
    crate::connectors::store_fetch(&v, ConnectorKind::Comdirect, c, fetch()).unwrap();
    assert_eq!(n(&v, "SELECT count(*) FROM accounts"), 2);
    assert_eq!(
        n(&v, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
        1
    );
    assert!(
        n(
            &v,
            "SELECT created_ms FROM accounts WHERE deleted_ms IS NULL"
        ) > 2
    );
}

#[test]
fn deleted_account_stays_deleted_when_another_device_fetches_it() {
    let dir = temp_dir("accfetch");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let c_a = a
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    let fetch = || crate::connectors::FetchResult {
        accounts: vec![remote_account("DE1"), remote_account("DE2")],
        transactions: vec![remote_tx("DE1", "b1"), remote_tx("DE2", "b2")],
        adjust_balances: true,
        ..Default::default()
    };
    crate::connectors::store_fetch(&a, ConnectorKind::Comdirect, c_a, fetch()).unwrap();
    exec(&a, "UPDATE bank_connections SET created_ms = 1");
    exec(&a, "UPDATE accounts SET created_ms = 1");
    both_ways(&a, &b);
    let de1 = "SELECT id FROM accounts WHERE external_ref = 'DE1'";
    a.set_account_archived(n(&a, de1), true).unwrap();
    a.delete_account(n(&a, de1)).unwrap();
    both_ways(&a, &b);
    let c_b = n(&b, "SELECT id FROM bank_connections");
    // B's next fetch (and A's) still delivers DE1: it stays deleted
    crate::connectors::store_fetch(&b, ConnectorKind::Comdirect, c_b, fetch()).unwrap();
    crate::connectors::store_fetch(&a, ConnectorKind::Comdirect, c_a, fetch()).unwrap();
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(n(v, "SELECT count(*) FROM accounts"), 2);
        assert_eq!(
            n(
                v,
                "SELECT deleted_ms > 0 FROM accounts WHERE external_ref = 'DE1'"
            ),
            1
        );
        assert_eq!(
            n(
                v,
                "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL"
            ),
            1
        );
    }
    // Re-adding the connection permits a fresh import of the accounts.
    b.delete_bank_connection(c_b).unwrap();
    let again = b
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    assert_eq!(again, c_b);
    crate::connectors::store_fetch(&b, ConnectorKind::Comdirect, c_b, fetch()).unwrap();
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(
            n(v, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
            2
        );
        assert_eq!(
            n(
                v,
                "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL"
            ),
            2
        );
    }
}

/// An unconnected account (e.g. from an import) the user deleted: a fetch
/// over a connection that already existed then neither adopts nor recreates it.
#[test]
fn fetch_does_not_adopt_a_deleted_unlinked_account() {
    let v = open(&temp_dir("adoptdel"), "a.db");
    let c = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    exec(&v, "UPDATE bank_connections SET created_ms = 1");
    exec(&v, "INSERT INTO account_groups(id, name) VALUES (1, 'G')");
    exec(
        &v,
        "INSERT INTO accounts(group_id, external_ref, name, iban, created_ms, deleted_ms)
         VALUES (1, 'imported', 'Giro', 'DE02120300000000202051', 1, 5)",
    );
    let mut acc = remote_account("DE1");
    acc.iban = "DE02120300000000202051".into();
    let fetch = crate::connectors::FetchResult {
        accounts: vec![acc],
        transactions: vec![remote_tx("DE1", "b1")],
        ..Default::default()
    };
    crate::connectors::store_fetch(&v, ConnectorKind::Comdirect, c, fetch).unwrap();
    assert_eq!(n(&v, "SELECT count(*) FROM accounts"), 1);
    assert_eq!(text(&v, "SELECT external_ref FROM accounts"), "imported");
    assert_eq!(n(&v, "SELECT deleted_ms FROM accounts"), 5);
    assert_eq!(n(&v, "SELECT count(*) FROM transactions"), 0);
}

#[test]
fn pending_booking_removed_by_fetch_is_soft_deleted() {
    let v = open(&temp_dir("pending"), "a.db");
    let c = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    let fetch = |txs: Vec<crate::connectors::RemoteTransaction>| crate::connectors::FetchResult {
        accounts: vec![remote_account("DE1")],
        transactions: txs,
        hold_prefix: Some("hold-".into()),
        ..Default::default()
    };
    crate::connectors::store_fetch(
        &v,
        ConnectorKind::Comdirect,
        c,
        fetch(vec![remote_tx("DE1", "hold-1")]),
    )
    .unwrap();
    // an optimistic transfer booking older than 14 days
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, imported_unix)
             VALUES ((SELECT id FROM accounts), 'pending-e2e', '2026-01-01', -9, 1)",
            [],
        )
        .unwrap();
    crate::connectors::store_fetch(&v, ConnectorKind::Comdirect, c, fetch(vec![])).unwrap();
    assert_eq!(n(&v, "SELECT count(*) FROM transactions"), 2);
    assert_eq!(
        n(&v, "SELECT count(*) FROM transactions WHERE deleted_ms > 0"),
        2
    );
}

/// The holds of a card count into its earlier balances only with the balance they were fetched
/// with (#4439): not after a merge that brings another hold or the balance of another device.
#[test]
fn a_merge_ends_the_note_that_a_balance_has_its_holds_in_it() {
    for other in ["", "hold", "balance"] {
        let dir = temp_dir("holds-in-balance");
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        let kind = ConnectorKind::EnableBanking;
        let c = a
            .add_bank_connection(kind, String::new(), "login".into())
            .unwrap();
        let day = |back: i64| crate::dates::iso(crate::dates::today() - crate::dates::days(back));
        let fetch = |v: &Vault, conn: i64, noted: bool| {
            let mut card = remote_account("CARD");
            card.kind = crate::models::AccountKind::CreditCard;
            (card.balance_cents, card.balance_date) = (-10_000, day(0));
            let mut booked = remote_tx("CARD", "b1");
            let mut hold = remote_tx("CARD", "pending-hold-eb-h1");
            (booked.booking_date, booked.amount_cents) = (day(0), -8_000);
            (hold.booking_date, hold.amount_cents) = (day(0), -2_000);
            let data = crate::connectors::FetchResult {
                accounts: vec![card],
                transactions: vec![booked, hold],
                hold_prefix: Some("pending-hold-eb-".into()),
                holds_in_balance: if noted {
                    vec!["CARD".into()]
                } else {
                    Vec::new()
                },
                ..Default::default()
            };
            crate::connectors::store_fetch(v, kind, conn, data).unwrap();
        };
        fetch(&a, c, true);
        merge(&b, &a);
        let noted = |v: &Vault| {
            n(
                v,
                "SELECT count(*) FROM settings WHERE key LIKE 'balance.holds_in.%'",
            )
        };
        assert_eq!((noted(&a), noted(&b)), (1, 0), "device-local");
        match other {
            "hold" => exec(
                &b,
                &format!(
                    "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, currency)
                     SELECT id, 'pending-hold-eb-h2', '{}', -500, 'EUR' FROM accounts",
                    day(0)
                ),
            ),
            "balance" => {
                let cb = n(&b, "SELECT id FROM bank_connections");
                fetch(&b, cb, false);
                exec(
                    &b,
                    "UPDATE bank_balance_observations SET fetched_ms = fetched_ms + 60000",
                );
            }
            _ => {}
        }
        merge(&a, &b);
        let kept = i64::from(other.is_empty());
        assert_eq!(noted(&a), kept, "after a merge with another {other:?}");
    }
}

#[test]
fn twin_merge_soft_deletes_the_bank_copy() {
    let v = open(&temp_dir("twin"), "a.db");
    let csv = "Datum;Name;Verwendungszweck;Betrag;Kategorie;Notiz\n10.05.2026;REWE Markt;Einkauf;-12,50;;\n";
    let acc = v
        .import_moneymoney_data(csv.as_bytes().to_vec(), "t.csv".into(), None, true, true)
        .unwrap()
        .account_id;
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
         VALUES (?1, 'f1', '2026-05-10', -1250, 'REWE', 'Einkauf')",
        [acc],
    )
    .unwrap();
    let bank_id = db.last_insert_rowid();
    assert!(
        crate::importers::moneymoney_import::merge_synced_twin(
            &db,
            bank_id,
            "2026-05-10",
            -1250,
            "",
            "REWE",
            "Einkauf"
        )
        .unwrap()
    );
    let deleted: Option<i64> = db
        .query_row(
            "SELECT deleted_ms FROM transactions WHERE id = ?1",
            [bank_id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(deleted.unwrap() > 0);
    // the import row carries the bank's id and stays live
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM transactions WHERE external_id = 'f1' AND deleted_ms IS NULL",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
}

#[test]
fn twin_merge_keeps_a_rule_loan_link_the_moneymoney_row_is_excluded_from() {
    let v = open(&temp_dir("twin-loan"), "a.db");
    let csv = "Datum;Name;Verwendungszweck;Betrag;Kategorie;Notiz\n10.05.2026;REWE Markt;Einkauf;-12,50;;\n";
    let acc = v
        .import_moneymoney_data(csv.as_bytes().to_vec(), "t.csv".into(), None, true, true)
        .unwrap()
        .account_id;
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
         VALUES (?1, 'f1', '2026-05-10', -1250, 'REWE', 'Einkauf')",
        [acc],
    )
    .unwrap();
    let bank_id = db.last_insert_rowid();
    // the loan rule matched the bank row; the user excluded the MoneyMoney row from that loan
    db.execute(
        "INSERT INTO loan_links(transaction_id, loan_account_id, source) VALUES (?1, ?2, 'rule')",
        [bank_id, acc],
    )
    .unwrap();
    db.execute(
        "INSERT INTO loan_links(transaction_id, loan_account_id, source)
         SELECT id, ?1, 'excluded' FROM transactions WHERE id != ?2",
        [acc, bank_id],
    )
    .unwrap();
    assert!(
        !crate::importers::moneymoney_import::merge_synced_twin(
            &db,
            bank_id,
            "2026-05-10",
            -1250,
            "",
            "REWE",
            "Einkauf"
        )
        .unwrap()
    );
    let live: i64 = db
        .query_row(
            "SELECT count(*) FROM transactions WHERE id = ?1 AND deleted_ms IS NULL",
            [bank_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(live, 1);
}

#[test]
fn readding_a_connection_imports_only_current_bank_bookings() {
    let v = open(&temp_dir("cascade"), "a.db");
    let c = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    let fetch = |ids: &[&str]| crate::connectors::FetchResult {
        accounts: vec![remote_account("DE1")],
        transactions: ids.iter().map(|i| remote_tx("DE1", i)).collect(),
        ..Default::default()
    };
    crate::connectors::store_fetch(&v, ConnectorKind::Comdirect, c, fetch(&["b1", "b2", "b3"]))
        .unwrap();
    let live = |v: &Vault| {
        let mut ids = uuids(
            v,
            "SELECT external_id FROM transactions WHERE deleted_ms IS NULL ORDER BY 1",
        );
        ids.sort();
        ids
    };
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET deleted_ms = 5 WHERE external_id = 'b1'",
            [],
        )
        .unwrap();
    // connection delete + re-add + fetch
    v.delete_bank_connection(c).unwrap();
    assert!(live(&v).is_empty());
    let again = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    assert_eq!(again, c);
    assert!(live(&v).is_empty(), "bookings wait for the account");
    crate::connectors::store_fetch(&v, ConnectorKind::Comdirect, c, fetch(&["b1", "b2"])).unwrap();
    assert_eq!(live(&v), vec!["b1", "b2"]);
    // account delete (takes the connection along) + fetch: stays deleted
    let acc = n(&v, "SELECT id FROM accounts WHERE deleted_ms IS NULL");
    v.set_account_archived(acc, true).unwrap();
    v.delete_account(acc).unwrap();
    assert!(live(&v).is_empty());
    let stale =
        crate::connectors::store_fetch(&v, ConnectorKind::Comdirect, c, fetch(&["b1", "b2"]));
    assert!(matches!(stale, Err(CoreError::NotFound { .. })));
    assert!(live(&v).is_empty());
    // Re-add and import a fresh copy from the bank.
    v.add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    crate::connectors::store_fetch(&v, ConnectorKind::Comdirect, c, fetch(&["b1", "b2"])).unwrap();
    assert_eq!(live(&v), vec!["b1", "b2"]);
    assert_eq!(
        n(
            &v,
            "SELECT deleted_ms FROM transactions WHERE external_id = 'b1' AND deleted_ms = 5"
        ),
        5
    );
}

/// The demo vault plus what the demo lacks (bookings on the Tagesgeld,
/// a holding, splits, documents, budgets, an IBAN for transfer suggestions),
/// before anything is deleted.
fn soft_delete_world(v: &Vault) {
    v.seed_demo_data().unwrap();
    let db = v.db().unwrap();
    let id = |sql: &str| -> i64 { db.query_row(sql, [], |r| r.get(0)).unwrap() };
    let tagesgeld = id("SELECT id FROM accounts WHERE external_ref = 'demo-tagesgeld'");
    let depot = id("SELECT id FROM accounts WHERE external_ref = 'demo-depot'");
    let today = crate::dates::today();
    for (i, (ago, cents, cp, iban, purpose)) in [
        (70, 1250, "Musterbank", "", "Zinsgutschrift"),
        (40, 1250, "Musterbank", "", "Zinsgutschrift"),
        (10, 1250, "Musterbank", "", "Zinsgutschrift"),
        (
            15,
            -20000,
            "Max Muster",
            "DE02120300000000202051",
            "Umbuchung",
        ),
        (
            5,
            380000,
            "TechNova GmbH",
            "DE75512108001245126199",
            "Gehalt Bonus",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let date = crate::dates::iso(today - crate::dates::days(ago));
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                                      counterparty, counterparty_iban, purpose, booking_text)
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, 'GUTSCHRIFT')",
            params![tagesgeld, format!("tg-{i}"), date, cents, cp, iban, purpose],
        )
        .unwrap();
    }
    for acc in [tagesgeld, depot] {
        db.execute(
            "INSERT INTO holdings(account_id, isin, name, quantity, current_price_cents, value_cents)
             VALUES (?1, 'IE00B4L5Y983', 'MSCI World', 10, 9000, 90000)",
            [acc],
        )
        .unwrap();
    }
    db.execute(
        "UPDATE transactions SET counterparty_iban = 'DE89370400440532013000'
         WHERE counterparty = 'Autobank AG'",
        [],
    )
    .unwrap();
    // the tax refund on the giro counts as salary only through the Tagesgeld
    // booking marked as salary (same payer IBAN)
    db.execute(
        "UPDATE transactions SET counterparty_iban = 'DE75512108001245126199'
         WHERE counterparty = 'Finanzamt Musterstadt'",
        [],
    )
    .unwrap();
    let bonus = id("SELECT id FROM transactions WHERE external_id = 'tg-4'");
    let autobank = id("SELECT max(id) FROM transactions WHERE counterparty = 'Autobank AG'");
    let rewe = id("SELECT min(id) FROM transactions WHERE counterparty = 'REWE Markt GmbH'");
    let interest = id("SELECT min(id) FROM transactions WHERE external_id = 'tg-0'");
    let lebensmittel = id("SELECT id FROM categories WHERE name = 'Lebensmittel'");
    let supermarkt = id("SELECT id FROM categories WHERE name = 'Supermarkt'");
    let wohnen = id("SELECT id FROM categories WHERE name = 'Wohnen & Energie'");
    drop(db);
    v.set_booking_salary_flag(bonus, Some(true)).unwrap();
    v.set_category_budget(lebensmittel, Some(400_00)).unwrap();
    v.set_category_budget(supermarkt, Some(250_00)).unwrap();
    v.set_category_budget(wohnen, Some(1500_00)).unwrap();
    let split = |cat: Option<i64>, cents: i64| crate::models::TransactionSplitInput {
        uuid: None,
        category_id: cat,
        amount_cents: cents,
        note: "Teil".into(),
    };
    v.set_transaction_splits(
        autobank,
        vec![split(Some(wohnen), -20000), split(None, -8900)],
    )
    .unwrap();
    v.set_transaction_splits(
        rewe,
        vec![split(Some(supermarkt), -3000), split(Some(wohnen), -1782)],
    )
    .unwrap();
    v.set_transaction_splits(interest, vec![split(Some(wohnen), 1000), split(None, 250)])
        .unwrap();
    let pdf = |s: &str| crate::documents::simple_pdf(&[s.to_string()]);
    v.attach_document_to_booking(autobank, "autobank.pdf".into(), pdf("Autobank Rate"))
        .unwrap();
    v.attach_document_to_booking(interest, "zinsen.pdf".into(), pdf("Zinsen"))
        .unwrap();
    v.attach_document_to_account(
        tagesgeld,
        "Kontoauszug".into(),
        "auszug.pdf".into(),
        pdf("Kontoauszug Tagesgeld"),
        "kontoauszug".into(),
    )
    .unwrap();
}

/// Deletes one booking (the newer Autobank rate), one connection (the Amex
/// with the Visa account and its bookings), two accounts (the Tagesgeld with
/// bookings, a holding, splits and documents; the manual car loan), one
/// category tree (Lebensmittel with its subcategories and rules) and one rule.
fn soft_delete_items(v: &Vault) {
    let id = |sql: &str| -> i64 { v.db().unwrap().query_row(sql, [], |r| r.get(0)).unwrap() };
    let autobank = id("SELECT max(id) FROM transactions WHERE counterparty = 'Autobank AG'");
    soft_delete_booking(&v.db().unwrap(), autobank).unwrap();
    v.delete_bank_connection(id(&format!(
        "SELECT id FROM bank_connections WHERE connector = '{}'",
        ConnectorKind::AmericanExpress.as_str()
    )))
    .unwrap();
    for r in ["demo-tagesgeld", "demo-autokredit"] {
        let a = id(&format!(
            "SELECT id FROM accounts WHERE external_ref = '{r}' OR (name = 'Autokredit' AND '{r}' = 'demo-autokredit')"
        ));
        v.set_account_archived(a, true).unwrap();
        v.delete_account(a).unwrap();
    }
    v.delete_category(id("SELECT id FROM categories WHERE name = 'Lebensmittel'"))
        .unwrap();
    v.delete_rule(id(
        "SELECT r.id FROM rules r JOIN categories c ON c.id = r.category_id
         WHERE c.name = 'Internet & Telefon' ORDER BY r.id LIMIT 1",
    ))
    .unwrap();
}

/// Collects differences between the vault with soft-deleted rows and the one
/// where those rows never existed.
struct Mismatches(Vec<String>);

impl Mismatches {
    fn cmp<T: std::fmt::Debug>(&mut self, api: &str, a: T, b: T) {
        let (a, b) = (format!("{a:?}"), format!("{b:?}"));
        if a != b {
            // show the neighbourhood of the first difference
            let at = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
            let cut = |s: &str| {
                let start = s.floor_char_boundary(at.saturating_sub(200));
                let end = s.floor_char_boundary((at + 200).min(s.len()));
                s[start..end].to_string()
            };
            self.0
                .push(format!("{api}:\n  soft: {}\n  gone: {}", cut(&a), cut(&b)));
        }
    }
}

fn files_under(dir: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p.strip_prefix(dir).unwrap().to_string_lossy().into_owned());
            }
        }
    }
    out.sort();
    out
}

/// A vault with soft-deleted rows (`soft_delete_items`) answers every public
/// read API exactly like a copy where those rows were removed for good (the
/// old hard delete with its foreign-key cascades). APIs covered, each called
/// with every account / booking / connection / category / document id that
/// existed before the deletions where it takes one:
///
/// - vault: `list_bank_connections`, `list_accounts`, `list_account_groups`,
///   `list_holdings`, `balance_history`, `list_categories` (all time and a
///   date range), `list_transactions` (all, per account, per category with and
///   without subcategories, uncategorised, search, everyday/investment scope,
///   merchant), `list_rules`, `preview_rule`, `apply_rules` (count and the
///   bookings afterwards), `list_settings`, `export_bookings_csv`, `is_empty`
///   and `account_count` (also on a vault whose only rows are deleted)
/// - connections: `connection_status`
/// - planning: `list_category_budget_progress` (this and last month),
///   `list_transaction_splits`, `cashflow_by_period` (month, quarter, year),
///   `list_transfer_templates`
/// - recurring / salary: `list_recurring`, `recurring_month`,
///   `list_ignored_recurring`, `salary_cycle`
/// - loans: `list_manual_loans`, `preview_manual_loan`, `list_loan_links`,
///   `loan_schedule` (per account)
/// - insights: `merchant_stats` (every merchant key), `investment_dashboard`
/// - user groups: `list_user_groups`
/// - documents: `list_documents_for_booking`, `list_all_documents` (all, per
///   account, unlinked, search), `get_document_bytes`, `export_all_documents`,
///   `mirror_new_documents`, `auto_match_document` (text that fits the deleted
///   booking best)
/// - transfers / statements: `suggest_recipients`, `list_known_recipients`,
///   `auto_statements_enabled`
/// - imports: `preview_moneymoney_import` (rows unrelated to the deleted
///   bookings; rows that hit a deleted booking are kept from resurrecting it on
///   purpose, see Task 4)
///
/// Not compared: `preview_moneymoney_database` (its read of "no bookings yet"
/// is covered by `moneymoney_db::tests::deleted_bookings_do_not_count_as_existing`),
/// `preview_portal_capture` (only dedup by key, which must see deleted rows),
/// the placement written by `move_account_to_group` (see
/// `moving_an_account_ignores_deleted_neighbours`), and the APIs that only
/// write or return no stored data (setters, imports, settings getters,
/// catalogues, parsers, connector sessions, logos).
#[test]
fn soft_deleted_rows_appear_in_no_public_api() {
    use crate::models::{BookingFilter, BookingScope, PeriodGranularity};
    let dir = temp_dir("invisible");
    let a = open(&dir, "soft.db");
    soft_delete_world(&a);
    a.checkpoint().unwrap();
    std::fs::copy(dir.join("soft.db"), dir.join("gone.db")).unwrap();
    let b = open(&dir, "gone.db");

    // every id that existed before the deletions
    let all = |sql: &str| -> Vec<i64> {
        let db = a.db().unwrap();
        let mut st = db.prepare(sql).unwrap();
        st.query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    };
    let accounts = all("SELECT id FROM accounts ORDER BY id");
    let bookings = all("SELECT id FROM transactions ORDER BY id");
    let connections = all("SELECT id FROM bank_connections ORDER BY id");
    let categories = all("SELECT id FROM categories ORDER BY id");
    let documents = all("SELECT id FROM booking_documents ORDER BY id");
    let merchant_keys: Vec<String> = {
        let mut k: Vec<String> = a
            .list_transactions(BookingFilter::default())
            .unwrap()
            .transactions
            .into_iter()
            .map(|t| t.merchant.key)
            .collect();
        k.sort();
        k.dedup();
        k
    };

    soft_delete_items(&a);
    soft_delete_items(&b);
    b.db()
        .unwrap()
        .execute_batch(
            "DELETE FROM transactions WHERE deleted_ms IS NOT NULL;
             DELETE FROM rules WHERE deleted_ms IS NOT NULL;
             DELETE FROM accounts WHERE deleted_ms IS NOT NULL;
             DELETE FROM bank_connections WHERE deleted_ms IS NOT NULL;
             DELETE FROM categories WHERE deleted_ms IS NOT NULL;",
        )
        .unwrap();
    assert!(n(&a, "SELECT count(*) FROM transactions WHERE deleted_ms > 0") > 10);

    let mut m = Mismatches(Vec::new());
    macro_rules! both {
        ($label:expr, |$v:ident| $call:expr) => {{
            let r_a = {
                let $v = &a;
                $call
            };
            let r_b = {
                let $v = &b;
                $call
            };
            m.cmp(&$label, r_a, r_b);
        }};
    }

    both!("list_bank_connections", |v| v.list_bank_connections());
    both!("list_accounts", |v| v.list_accounts());
    both!("list_account_groups", |v| v.list_account_groups());
    both!("list_user_groups", |v| v.list_user_groups());
    both!("account_count", |v| v.account_count());
    both!("is_empty", |v| v.is_empty());
    both!("list_rules", |v| v.list_rules());
    both!("list_settings", |v| v.list_settings());
    both!("list_categories", |v| v.list_categories(None, None));
    let today = crate::dates::today();
    let ago = |d: i64| crate::dates::iso(today - crate::dates::days(d));
    both!("list_categories(range)", |v| v
        .list_categories(Some(ago(40)), Some(ago(0))));
    both!("balance_history(all)", |v| v.balance_history(vec![], 120));
    both!("list_manual_loans", |v| v.list_manual_loans());
    both!("list_loan_links", |v| v.list_loan_links());
    both!("list_transfer_templates", |v| v.list_transfer_templates());
    both!("investment_dashboard", |v| v.investment_dashboard(6));
    both!("list_recurring(all)", |v| v.list_recurring(vec![]));
    both!("list_ignored_recurring", |v| v
        .list_ignored_recurring(vec![]));
    both!("salary_cycle(all)", |v| v.salary_cycle(vec![]));
    let (year, month) = (i32::from(today.year()), today.month() as u32);
    for (y, mo) in [
        (year, month),
        if month == 1 {
            (year - 1, 12)
        } else {
            (year, month - 1)
        },
    ] {
        both!(format!("list_category_budget_progress({y}-{mo})"), |v| v
            .list_category_budget_progress(y, mo));
        both!(format!("recurring_month({y}-{mo})"), |v| v.recurring_month(
            vec![],
            y,
            mo
        ));
    }
    for g in [
        PeriodGranularity::Month,
        PeriodGranularity::Quarter,
        PeriodGranularity::Year,
    ] {
        both!(format!("cashflow_by_period({g:?})"), |v| v
            .cashflow_by_period(g, 6, None, true));
    }
    both!("suggest_recipients", |v| v
        .suggest_recipients(String::new(), 20));
    both!("suggest_recipients(query)", |v| v
        .suggest_recipients("Autobank".into(), 20));
    both!("list_known_recipients", |v| v
        .list_known_recipients(String::new()));

    for &id in &accounts {
        both!(format!("list_holdings({id})"), |v| v.list_holdings(id));
        both!(format!("balance_history({id})"), |v| v
            .balance_history(vec![id], 120));
        both!(format!("list_recurring({id})"), |v| v
            .list_recurring(vec![id]));
        both!(format!("salary_cycle({id})"), |v| v.salary_cycle(vec![id]));
        both!(format!("loan_schedule({id})"), |v| v.loan_schedule(id));
        both!(format!("auto_statements_enabled({id})"), |v| v
            .auto_statements_enabled(id));
        both!(format!("list_transactions(account {id})"), |v| v
            .list_transactions(BookingFilter {
                account_ids: vec![id],
                ..Default::default()
            }));
        both!(format!("list_all_documents(account {id})"), |v| v
            .list_all_documents(crate::documents::DocumentFilter {
                account_id: Some(id),
                doc_type: None,
                search: None,
                unlinked_only: false,
                connection_id: None,
            }));
        both!(format!("preview_manual_loan({id})"), |v| v
            .preview_manual_loan(
                Some(id),
                crate::loans::LoanSetup {
                    name: "Autokredit".into(),
                    original_cents: Some(15_000_00),
                    anchor_date: ago(60),
                    anchor_balance_cents: 9_400_00,
                    interest_rate_ppm: Some(49_900),
                    match_expr: "Autobank".into(),
                },
                12
            ));
    }
    for &id in &bookings {
        both!(format!("list_transaction_splits({id})"), |v| v
            .list_transaction_splits(id));
        both!(format!("list_documents_for_booking({id})"), |v| v
            .list_documents_for_booking(id));
    }
    for &id in &connections {
        both!(format!("connection_status({id})"), |v| v
            .connection_status(id));
    }
    for &id in &categories {
        for sub in [false, true] {
            both!(
                format!("list_transactions(category {id}, sub {sub})"),
                |v| v.list_transactions(BookingFilter {
                    category_id: Some(id),
                    include_subcategories: sub,
                    ..Default::default()
                })
            );
        }
    }
    for &id in &documents {
        both!(format!("get_document_bytes({id})"), |v| v
            .get_document_bytes(id));
    }
    for key in &merchant_keys {
        both!(format!("merchant_stats({key})"), |v| v
            .merchant_stats(key.clone()));
        both!(format!("list_transactions(merchant {key})"), |v| v
            .list_transactions(BookingFilter {
                merchant_key: Some(key.clone()),
                ..Default::default()
            }));
    }
    let filters = [
        BookingFilter::default(),
        BookingFilter {
            uncategorized_only: true,
            ..Default::default()
        },
        BookingFilter {
            search: Some("Autobank".into()),
            ..Default::default()
        },
        BookingFilter {
            search: Some("Musterbank".into()),
            ..Default::default()
        },
        BookingFilter {
            scope: BookingScope::Everyday,
            date_from: Some(ago(30)),
            ..Default::default()
        },
        BookingFilter {
            scope: BookingScope::Investments,
            ..Default::default()
        },
    ];
    for (i, f) in filters.iter().enumerate() {
        both!(format!("list_transactions(filter {i})"), |v| v
            .list_transactions(f.clone()));
        both!(format!("export_bookings_csv(filter {i})"), |v| v
            .export_bookings_csv(f.clone()));
    }
    for (i, f) in [
        crate::documents::DocumentFilter {
            account_id: None,
            doc_type: None,
            search: None,
            unlinked_only: false,
            connection_id: None,
        },
        crate::documents::DocumentFilter {
            account_id: None,
            doc_type: None,
            search: None,
            unlinked_only: true,
            connection_id: None,
        },
        crate::documents::DocumentFilter {
            account_id: None,
            doc_type: None,
            search: Some("Tagesgeld".into()),
            unlinked_only: false,
            connection_id: None,
        },
    ]
    .into_iter()
    .enumerate()
    {
        both!(format!("list_all_documents(filter {i})"), |v| v
            .list_all_documents(f.clone()));
    }
    let any_rule = |pattern: &str| crate::models::Rule {
        id: 0,
        name: "x".into(),
        category_id: n(&b, "SELECT min(id) FROM categories"),
        field: crate::models::RuleField::Any,
        match_kind: crate::models::MatchKind::Keyword,
        pattern: pattern.into(),
        case_sensitive: false,
        min_amount_cents: None,
        max_amount_cents: None,
        account_ids: Vec::new(),
        priority: 100,
        enabled: true,
        match_count: 0,
        tag_ids: Vec::new(),
    };
    for p in ["Autobank", "Musterbank", "a"] {
        both!(format!("preview_rule({p})"), |v| v
            .preview_rule(any_rule(p), 500));
    }
    let mm = "\"Datum\";\"Wertstellung\";\"Kategorie\";\"Name\";\"Verwendungszweck\";\"Konto\";\"Bank\";\"Betrag\";\"Währung\";\"Notiz\"\n\
\"15.03.2012\";\"15.03.2012\";\"Haushalt\\Supermarkt\";\"REWE Markt\";\"Einkauf\";\"\";\"\";\"-12,34\";\"EUR\";\"\"\n";
    let giro = n(
        &b,
        "SELECT id FROM accounts WHERE external_ref = 'demo-giro'",
    );
    for target in [None, Some(giro)] {
        both!(format!("preview_moneymoney_import({target:?})"), |v| v
            .preview_moneymoney_import(
                mm.as_bytes().to_vec(),
                "x.csv".into(),
                target
            ));
    }
    both!("auto_match_document", |v| v.auto_match_document(
        "autobank.pdf".into(),
        Vec::new(),
        Some(format!(
            "Autobank AG Rate Kreditvertrag 289,00 EUR {}",
            ago(24)
        ))
    ));
    for (api, run) in [("export_all_documents", 0), ("mirror_new_documents", 1)] {
        let out = |tag: &str| {
            let d = dir.join(format!("{api}-{tag}"));
            std::fs::create_dir_all(&d).unwrap();
            d
        };
        let (da, db) = (out("soft"), out("gone"));
        let call = |v: &Vault, d: &std::path::Path| {
            let d = d.to_string_lossy().into_owned();
            if run == 0 {
                v.export_all_documents(d)
            } else {
                v.mirror_new_documents(d)
            }
        };
        m.cmp(api, call(&a, &da), call(&b, &db));
        m.cmp(&format!("{api} files"), files_under(&da), files_under(&db));
    }
    // apply last: it writes
    both!("apply_rules", |v| v.apply_rules(false));
    both!("list_transactions after apply_rules", |v| v
        .list_transactions(BookingFilter::default()));

    // a vault whose only rows are deleted is empty
    let e = open(&dir, "empty.db");
    let cat = e
        .create_category("X".into(), None, String::new(), String::new())
        .unwrap();
    let conn = e
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    e.db()
        .unwrap()
        .execute_batch(&format!(
            "INSERT INTO account_groups(id, name) VALUES (1, 'G');
             INSERT INTO accounts(connection_id, group_id, external_ref, name) VALUES ({conn}, 1, 'A', 'A');"
        ))
        .unwrap();
    e.delete_category(cat).unwrap();
    e.delete_bank_connection(conn).unwrap();
    m.cmp("is_empty(only deleted rows)", e.is_empty(), Ok(true));
    m.cmp("account_count(only deleted rows)", e.account_count(), Ok(0));

    assert!(
        m.0.is_empty(),
        "{} APIs show soft-deleted rows:\n{}",
        m.0.len(),
        m.0.join("\n")
    );
}

/// The drop index of a move counts the accounts the user sees, so a deleted
/// account in the target group must not shift it.
#[test]
fn moving_an_account_ignores_deleted_neighbours() {
    let v = open(&temp_dir("moveidx"), "a.db");
    let (_, a1, a2, loose) = bank_fixture(&v);
    let g = v.create_user_group("G".into(), "folder".into()).unwrap();
    v.move_account_to_group(a1, Some(g.clone()), None).unwrap();
    v.move_account_to_group(a2, Some(g.clone()), None).unwrap();
    v.set_account_archived(a1, true).unwrap();
    v.delete_account(a1).unwrap();
    // visible group: [a2]; index 1 = after a2
    v.move_account_to_group(loose, Some(g.clone()), Some(1))
        .unwrap();
    let group = v
        .list_user_groups()
        .unwrap()
        .into_iter()
        .find(|x| x.uuid == g)
        .unwrap();
    let ids: Vec<i64> = group.accounts.iter().map(|a| a.id).collect();
    assert_eq!(ids, [a2, loose]);
}

// ------------------------------------------------------------ category / rule merge

fn merge(into: &Vault, from: &Vault) -> crate::vault::MergeStats {
    into.merge_other_vault(from.file_path(), vec![7u8; 32])
        .unwrap()
}

/// Merges both ways and checks that the vaults agree.
fn both_ways(a: &Vault, b: &Vault) {
    merge(a, b);
    merge(b, a);
    assert_converged(a, b);
}

fn text(v: &Vault, sql: &str) -> String {
    v.db().unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
}

/// Same account group and account on both vaults (bookings need one).
fn shared_account(v: &Vault) {
    v.db()
        .unwrap()
        .execute_batch(
            "INSERT INTO account_groups(id, name) VALUES (1, 'G');
             INSERT INTO accounts(id, group_id, external_ref, name) VALUES (1, 1, 'DE1', 'A');",
        )
        .unwrap();
}

/// A creates "Food" with old stamps, B gets it by a merge.
fn shared_food(tag: &str) -> (Arc<Vault>, Arc<Vault>, i64, i64) {
    let dir = temp_dir(tag);
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let id_a = a
        .create_category("Food".into(), None, "tag".into(), "#111111".into())
        .unwrap();
    a.db()
        .unwrap()
        .execute(
            "UPDATE categories SET name_ms=1, parent_ms=1, symbol_ms=1, color_ms=1, budget_ms=1, order_ms=1",
            [],
        )
        .unwrap();
    merge(&b, &a);
    let id_b = n(&b, "SELECT id FROM categories WHERE name = 'Food'");
    (a, b, id_a, id_b)
}

#[test]
fn rename_on_a_and_color_on_b_both_survive() {
    let (a, b, id_a, id_b) = shared_food("cat-fields");
    a.update_category(id_a, "Essen".into(), None, "tag".into(), "#111111".into())
        .unwrap();
    b.update_category(id_b, "Food".into(), None, "tag".into(), "#222222".into())
        .unwrap();
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(
            text(v, "SELECT name || ' ' || color_hex FROM categories"),
            "Essen #222222"
        );
        assert_eq!(n(v, "SELECT count(*) FROM categories"), 1);
    }
}

#[test]
fn newer_rename_wins_in_both_merge_orders() {
    for a_first in [true, false] {
        let (a, b, id_a, id_b) = shared_food("cat-newer");
        // the newer rename has the smaller value, so a tie-break can't fake it
        a.db()
            .unwrap()
            .execute(
                "UPDATE categories SET name = 'Zzz', name_ms = 100 WHERE id = ?1",
                [id_a],
            )
            .unwrap();
        b.db()
            .unwrap()
            .execute(
                "UPDATE categories SET name = 'Aaa', name_ms = 200 WHERE id = ?1",
                [id_b],
            )
            .unwrap();
        // equal stamps, different values: the larger value wins
        a.db()
            .unwrap()
            .execute(
                "UPDATE categories SET color_hex = '#aaaaaa', color_ms = 50",
                [],
            )
            .unwrap();
        b.db()
            .unwrap()
            .execute(
                "UPDATE categories SET color_hex = '#bbbbbb', color_ms = 50",
                [],
            )
            .unwrap();
        if a_first {
            both_ways(&a, &b);
        } else {
            both_ways(&b, &a);
        }
        for v in [&a, &b] {
            assert_eq!(
                text(v, "SELECT name || ' ' || color_hex FROM categories"),
                "Aaa #bbbbbb"
            );
        }
    }
}

#[test]
fn deleted_category_stays_deleted_against_older_edit() {
    let (a, b, id_a, id_b) = shared_food("cat-del");
    for v in [&a, &b] {
        shared_account(v);
        let cat = n(v, "SELECT id FROM categories WHERE name = 'Food'");
        v.db()
            .unwrap()
            .execute(
                "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents,
                     category_id, category_source, category_ms)
                 VALUES (1, 'e1', '2026-01-01', -5, ?1, 'manual', 7)",
                [cat],
            )
            .unwrap();
    }
    // B: a rule and a child on Food, and an edit older than A's deletion
    b.save_rule(plain_rule(id_b, "lidl")).unwrap();
    b.create_category("Bio".into(), Some(id_b), "tag".into(), "#111111".into())
        .unwrap();
    b.update_category(id_b, "Essen".into(), None, "tag".into(), "#111111".into())
        .unwrap();
    b.db()
        .unwrap()
        .execute("UPDATE categories SET name_ms = 2 WHERE id = ?1", [id_b])
        .unwrap();
    a.delete_category(id_a).unwrap();
    both_ways(&a, &b);
    // a later edit loses as well: delete wins
    b.db()
        .unwrap()
        .execute(
            "UPDATE categories SET name = 'Later', name_ms = 9999999999999 WHERE id = ?1",
            [id_b],
        )
        .unwrap();
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(
            n(
                v,
                "SELECT count(*) FROM categories WHERE deleted_ms IS NULL AND name != 'Bio'"
            ),
            0
        );
        // the child moved to the top level, the rule went with its category
        assert_eq!(
            n(
                v,
                "SELECT count(*) FROM categories WHERE name = 'Bio' AND parent_id IS NULL AND deleted_ms IS NULL"
            ),
            1
        );
        assert_eq!(
            n(v, "SELECT count(*) FROM rules WHERE deleted_ms IS NULL"),
            0
        );
        assert_eq!(
            n(
                v,
                "SELECT count(*) FROM transactions WHERE category_id IS NULL AND category_source = 'none'"
            ),
            1
        );
        assert!(v.list_categories(None, None).unwrap().len() == 1);
    }
}

#[test]
fn starter_categories_converge_and_custom_categories_keep_separate_uuids() {
    let dir = temp_dir("cat-import");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    for v in [&a, &b] {
        v.seed_starter_categories().unwrap();
        v.create_category("Hobby".into(), None, "tag".into(), "#111111".into())
            .unwrap();
    }
    let cats = n(&a, "SELECT count(*) FROM categories");
    let rules = n(&a, "SELECT count(*) FROM rules");
    assert!(cats > 1 && rules > 0);
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(n(v, "SELECT count(*) FROM categories"), cats + 1);
        assert_eq!(n(v, "SELECT count(*) FROM rules"), rules);
        assert_eq!(
            n(
                v,
                "SELECT count(*) FROM categories WHERE deleted_ms IS NOT NULL"
            ),
            0
        );
    }
}

#[test]
fn independently_created_same_name_category_trees_survive_sync() {
    let dir = temp_dir("cat-separate");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    for (v, name, food, bio, rule) in [
        (&a, "Food", "aaaa", "cccc", "r-1"),
        (&b, "food", "bbbb", "dddd", "r-2"),
    ] {
        shared_account(v);
        let f = v
            .create_category(name.into(), None, "tag".into(), "#111111".into())
            .unwrap();
        let c = v
            .create_category("Bio".into(), Some(f), "tag".into(), "#111111".into())
            .unwrap();
        let r = v.save_rule(plain_rule(f, "lidl")).unwrap();
        let db = v.db().unwrap();
        db.execute(
            "UPDATE categories SET uuid = ?1 WHERE id = ?2",
            params![food, f],
        )
        .unwrap();
        db.execute(
            "UPDATE categories SET uuid = ?1 WHERE id = ?2",
            params![bio, c],
        )
        .unwrap();
        db.execute(
            "UPDATE rules SET uuid = ?1, updated_ms = 5 WHERE id = ?2",
            params![rule, r],
        )
        .unwrap();
        db.execute(
            "INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents,
                 category_id, category_source, category_ms, purpose)
             VALUES (1, 1, ?2, '2026-01-01', -5, ?1, 'manual', 7, ?2)",
            params![f, food],
        )
        .unwrap();
        // the split on a booking of its own: a split booking keeps no category (#1662)
        db.execute(
            "INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents, purpose)
             VALUES (2, 1, ?1, '2026-01-02', -5, ?1)",
            params![bio],
        )
        .unwrap();
        db.execute(
            "INSERT INTO transaction_splits(transaction_id, category_id, amount_cents, uuid, position) VALUES (2, ?1, -5, ?2, 0)",
            params![c, bio],
        )
        .unwrap();
    }
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(
            uuids(
                v,
                "SELECT uuid FROM categories WHERE deleted_ms IS NULL ORDER BY uuid"
            ),
            ["aaaa", "bbbb", "cccc", "dddd"]
        );
        assert_eq!(
            uuids(
                v,
                "SELECT c.uuid FROM transactions t JOIN categories c ON c.id = t.category_id ORDER BY t.external_id"
            ),
            ["aaaa", "bbbb"]
        );
        assert_eq!(
            uuids(
                v,
                "SELECT c.uuid FROM transaction_splits s JOIN categories c ON c.id = s.category_id ORDER BY s.uuid"
            ),
            ["cccc", "dddd"]
        );
        assert_eq!(
            uuids(
                v,
                "SELECT c.uuid FROM rules r JOIN categories c ON c.id = r.category_id WHERE r.deleted_ms IS NULL ORDER BY r.uuid"
            ),
            ["aaaa", "bbbb"]
        );
        let cats = v.list_categories(None, None).unwrap();
        assert!(
            cats.iter()
                .any(|c| c.name == "food (2)" && c.edit_name == "food")
        );
        assert!(cats.iter().any(|c| c.path == "food (2) › Bio"));
        assert_eq!(
            uuids(
                v,
                "SELECT p.uuid FROM categories c JOIN categories p ON p.id = c.parent_id WHERE c.uuid IN ('cccc', 'dddd') ORDER BY c.uuid"
            ),
            ["aaaa", "bbbb"]
        );
    }
}

/// #1869: three devices with same-named sibling categories where a third device
/// renames and moves one of them must converge to the exact same category tree
/// and booking placement in every pairwise merge order.
#[test]
fn three_vault_same_name_categories_with_rename_and_move_converge_in_every_order() {
    let orders = [
        [(0, 1), (0, 2), (1, 2)],
        [(0, 1), (1, 2), (0, 2)],
        [(0, 2), (0, 1), (1, 2)],
        [(0, 2), (1, 2), (0, 1)],
        [(1, 2), (0, 1), (0, 2)],
        [(1, 2), (0, 2), (0, 1)],
    ];
    let tree = |v: &Vault| -> Vec<(String, String, String)> {
        let db = v.db().unwrap();
        let mut st = db
            .prepare(
                "SELECT c.uuid, c.name, IFNULL(p.uuid, '')
                 FROM categories c
                 LEFT JOIN categories p ON p.id = c.parent_id
                 WHERE c.deleted_ms IS NULL
                 ORDER BY c.uuid",
            )
            .unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let placements = |v: &Vault| -> Vec<(String, String)> {
        let db = v.db().unwrap();
        let mut st = db
            .prepare(
                "SELECT t.external_id, c.uuid
                 FROM transactions t
                 JOIN categories c ON c.id = t.category_id
                 WHERE t.deleted_ms IS NULL
                 ORDER BY t.external_id",
            )
            .unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let expected_tree = vec![
        ("cat-p".to_string(), "Privat".to_string(), String::new()),
        ("cat-x".to_string(), "Food".to_string(), String::new()),
        (
            "cat-y".to_string(),
            "Groceries".to_string(),
            "cat-p".to_string(),
        ),
    ];
    let expected_placements = vec![
        ("tx-x".to_string(), "cat-x".to_string()),
        ("tx-y".to_string(), "cat-y".to_string()),
        ("tx-z".to_string(), "cat-y".to_string()),
    ];

    for dir_mask in 0u8..8 {
        for order in orders {
            let tmp = crate::test_support::TempDir::new("cat-3way");
            let vaults = [
                open(tmp.path(), "a.db"),
                open(tmp.path(), "b.db"),
                open(tmp.path(), "c.db"),
            ];
            for v in &vaults {
                shared_account(v);
            }

            // Device A: category X ("Food") + parent P ("Privat") + booking tx-x in X.
            let p_a = vaults[0]
                .create_category("Privat".into(), None, "tag".into(), "#111111".into())
                .unwrap();
            let x_a = vaults[0]
                .create_category("Food".into(), None, "tag".into(), "#111111".into())
                .unwrap();
            {
                let db = vaults[0].db().unwrap();
                db.execute(
                    "UPDATE categories SET uuid = 'cat-p', name_ms = 10, parent_ms = 10 WHERE id = ?1",
                    [p_a],
                )
                .unwrap();
                db.execute(
                    "UPDATE categories SET uuid = 'cat-x', name_ms = 10, parent_ms = 10 WHERE id = ?1",
                    [x_a],
                )
                .unwrap();
                db.execute(
                    "INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents,
                         category_id, category_source, category_ms, purpose)
                     VALUES (1, 1, 'tx-x', '2026-01-01', -100, ?1, 'manual', 10, 'tx-x')",
                    [x_a],
                )
                .unwrap();
            }

            // Device B: same-named sibling Y ("Food", larger UUID) + booking tx-y in Y.
            let y_b = vaults[1]
                .create_category("Food".into(), None, "tag".into(), "#111111".into())
                .unwrap();
            {
                let db = vaults[1].db().unwrap();
                db.execute(
                    "UPDATE categories SET uuid = 'cat-y', name_ms = 10, parent_ms = 10 WHERE id = ?1",
                    [y_b],
                )
                .unwrap();
                db.execute(
                    "INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents,
                         category_id, category_source, category_ms, purpose)
                     VALUES (1, 1, 'tx-y', '2026-01-02', -200, ?1, 'manual', 10, 'tx-y')",
                    [y_b],
                )
                .unwrap();
            }

            // Device C: same Y, later renamed to "Groceries" and moved under P + booking tx-z in Y.
            let p_c = vaults[2]
                .create_category("Privat".into(), None, "tag".into(), "#111111".into())
                .unwrap();
            let y_c = vaults[2]
                .create_category(
                    "Groceries".into(),
                    Some(p_c),
                    "tag".into(),
                    "#111111".into(),
                )
                .unwrap();
            {
                let db = vaults[2].db().unwrap();
                db.execute(
                    "UPDATE categories SET uuid = 'cat-p', name_ms = 10, parent_ms = 10 WHERE id = ?1",
                    [p_c],
                )
                .unwrap();
                db.execute(
                    "UPDATE categories SET uuid = 'cat-y', name_ms = 20, parent_ms = 20 WHERE id = ?1",
                    [y_c],
                )
                .unwrap();
                db.execute(
                    "INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents,
                         category_id, category_source, category_ms, purpose)
                     VALUES (1, 1, 'tx-z', '2026-01-03', -300, ?1, 'manual', 20, 'tx-z')",
                    [y_c],
                )
                .unwrap();
            }

            // Run the pairwise schedule, then one more pass so every device has seen every update.
            for _ in 0..2 {
                for (step, &(i, j)) in order.iter().enumerate() {
                    if (dir_mask >> step) & 1 != 0 {
                        both_ways(&vaults[j], &vaults[i]);
                    } else {
                        both_ways(&vaults[i], &vaults[j]);
                    }
                }
            }

            for (idx, v) in vaults.iter().enumerate() {
                assert_eq!(
                    tree(v),
                    expected_tree,
                    "vault {idx}, dir_mask={dir_mask:#05b}, order={order:?}"
                );
                assert_eq!(
                    placements(v),
                    expected_placements,
                    "vault {idx}, dir_mask={dir_mask:#05b}, order={order:?}"
                );
            }
            for &(i, j) in &order {
                assert_zero(&merge(&vaults[i], &vaults[j]));
                assert_zero(&merge(&vaults[j], &vaults[i]));
            }
        }
    }
}

#[test]
fn rule_edit_newest_wins_and_deleted_rule_stays_deleted() {
    let dir = temp_dir("rule-merge");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let cat = a
        .create_category("Food".into(), None, "tag".into(), "#111111".into())
        .unwrap();
    let edited = a.save_rule(plain_rule(cat, "lidl")).unwrap();
    let doomed = a.save_rule(plain_rule(cat, "aldi")).unwrap();
    a.db()
        .unwrap()
        .execute("UPDATE rules SET updated_ms = 1", [])
        .unwrap();
    merge(&b, &a);
    let id = |v: &Vault, p: &str| n(v, &format!("SELECT id FROM rules WHERE pattern = '{p}'"));
    let (b_edited, b_doomed) = (id(&b, "lidl"), id(&b, "aldi"));
    let b_cat = n(&b, "SELECT id FROM categories WHERE name = 'Food'");
    // A edits first (older), B later; the newer one has the smaller value
    let mut r = plain_rule(cat, "zzz");
    r.id = edited;
    a.save_rule(r).unwrap();
    a.db()
        .unwrap()
        .execute("UPDATE rules SET updated_ms = 100 WHERE id = ?1", [edited])
        .unwrap();
    let mut r = plain_rule(b_cat, "aaa");
    r.id = b_edited;
    r.priority = 3;
    b.save_rule(r).unwrap();
    b.db()
        .unwrap()
        .execute(
            "UPDATE rules SET updated_ms = 200 WHERE id = ?1",
            [b_edited],
        )
        .unwrap();
    // A deletes the other rule, B edits it later: delete wins
    a.delete_rule(doomed).unwrap();
    let mut r = plain_rule(b_cat, "aldi süd");
    r.id = b_doomed;
    b.save_rule(r).unwrap();
    b.db()
        .unwrap()
        .execute(
            "UPDATE rules SET updated_ms = 9999999999999 WHERE id = ?1",
            [b_doomed],
        )
        .unwrap();
    both_ways(&a, &b);
    for v in [&a, &b] {
        let live: Vec<(String, i32)> = v
            .list_rules()
            .unwrap()
            .into_iter()
            .map(|r| (r.pattern, r.priority))
            .collect();
        assert_eq!(live, vec![("aaa".to_string(), 3)]);
        assert_eq!(n(v, "SELECT count(*) FROM rules"), 2);
    }
}

/// A v7 snapshot receives a migration UUID. An unrelated local category with the same
/// name retains its own identity and provenance.
#[test]
fn v7_snapshot_keeps_same_named_category_with_a_distinct_uuid() {
    let dir = temp_dir("v7-role");
    let a = open(&dir, "a.db");
    let own = a
        .create_category("Umbuchungen".into(), None, "tag".into(), "#123456".into())
        .unwrap();
    a.db()
        .unwrap()
        .execute("UPDATE categories SET uuid = 'u-own' WHERE id = ?1", [own])
        .unwrap();
    let (_, symbol, color, _) = crate::demo::STARTER_TREE
        .iter()
        .find(|(name, ..)| *name == "Umbuchungen")
        .unwrap();
    let path = dir.join("old.db").to_string_lossy().to_string();
    {
        let conn = Connection::open(&path).unwrap();
        Vault::apply_key(&conn, &[7u8; 32]).unwrap();
        conn.execute_batch(crate::vault::SCHEMA).unwrap();
        crate::user_groups::migrate(&conn).unwrap();
        conn.execute(
            "INSERT INTO categories(id, name, sf_symbol, color_hex) VALUES (1, 'Umbuchungen', ?1, ?2)",
            params![symbol, color],
        )
        .unwrap();
        conn.execute_batch("PRAGMA user_version = 7;").unwrap();
    }
    a.merge_other_vault(path, vec![7u8; 32]).unwrap();
    let cats = a.list_categories(None, None).unwrap();
    assert_eq!(cats.len(), 2);
    let builtin: Option<String> = a
        .db()
        .unwrap()
        .query_row(
            "SELECT builtin_role FROM categories WHERE id = ?1",
            [own],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(builtin, None);
}

#[test]
fn v7_snapshot_cannot_revive_deleted_category() {
    let dir = temp_dir("v7-revive");
    let a = open(&dir, "a.db");
    // A and the v7 snapshot share the historical sync identity for "Food".
    let food = a
        .create_category("Food".into(), None, "tag".into(), "#111111".into())
        .unwrap();
    a.db()
        .unwrap()
        .execute(
            "UPDATE categories SET uuid = ?1 WHERE id = ?2",
            params![category_uuid_for_path(&["Food"]), food],
        )
        .unwrap();
    a.save_rule(plain_rule(food, "lidl")).unwrap();
    // an old (v7) device got "Food" and its rule before A deleted them
    let path = dir.join("old.db").to_string_lossy().to_string();
    {
        let conn = Connection::open(&path).unwrap();
        Vault::apply_key(&conn, &[7u8; 32]).unwrap();
        conn.execute_batch(crate::vault::SCHEMA).unwrap();
        crate::user_groups::migrate(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO categories(id, name, color_hex) VALUES (1, 'Food', '#111111');
             INSERT INTO rules(name, category_id, pattern, priority) VALUES ('r', 1, 'lidl', 10);
             PRAGMA user_version = 7;",
        )
        .unwrap();
    }
    a.delete_category(food).unwrap();
    a.merge_other_vault(path.clone(), vec![7u8; 32]).unwrap();
    assert_eq!(
        n(
            &a,
            "SELECT count(*) FROM categories WHERE deleted_ms IS NULL"
        ),
        0
    );
    assert_eq!(
        n(&a, "SELECT count(*) FROM rules WHERE deleted_ms IS NULL"),
        0
    );
    // the old device updates and syncs: nothing comes back on either side
    let b = Vault::open(path, vec![7u8; 32]).unwrap();
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert!(v.list_categories(None, None).unwrap().is_empty());
        assert!(v.list_rules().unwrap().is_empty());
    }
}

/// X and Y at the top level on A, B and a third vault C (pre-move state);
/// Y has the lower uuid, so cutting the cycle by uuid alone would drop the
/// newer move.
fn crossing_setup(tag: &str) -> (Arc<Vault>, Arc<Vault>, Arc<Vault>) {
    let dir = temp_dir(tag);
    let (a, b, c) = (open(&dir, "a.db"), open(&dir, "b.db"), open(&dir, "c.db"));
    for (name, uuid) in [("X", "bbbb"), ("Y", "aaaa")] {
        let id = a
            .create_category(name.into(), None, "tag".into(), "#111111".into())
            .unwrap();
        a.db()
            .unwrap()
            .execute(
                "UPDATE categories SET uuid = ?1, name_ms=1, parent_ms=1, symbol_ms=1, color_ms=1,
                        budget_ms=1, order_ms=1 WHERE id = ?2",
                params![uuid, id],
            )
            .unwrap();
    }
    merge(&b, &a);
    merge(&c, &a);
    let id = |v: &Vault, name: &str| {
        n(
            v,
            &format!("SELECT id FROM categories WHERE name = '{name}'"),
        )
    };
    // A moves X under Y (older), B moves Y under X (newer)
    a.update_category(
        id(&a, "X"),
        "X".into(),
        Some(id(&a, "Y")),
        "tag".into(),
        "#111111".into(),
    )
    .unwrap();
    a.db()
        .unwrap()
        .execute("UPDATE categories SET parent_ms = 100 WHERE name = 'X'", [])
        .unwrap();
    b.update_category(
        id(&b, "Y"),
        "Y".into(),
        Some(id(&b, "X")),
        "tag".into(),
        "#111111".into(),
    )
    .unwrap();
    b.db()
        .unwrap()
        .execute("UPDATE categories SET parent_ms = 200 WHERE name = 'Y'", [])
        .unwrap();
    (a, b, c)
}

fn assert_newer_move_kept(v: &Vault) {
    assert_eq!(
        text(
            v,
            "SELECT c.name || '>' || IFNULL(p.name, '-') FROM categories c
             LEFT JOIN categories p ON p.id = c.parent_id ORDER BY c.name LIMIT 1"
        ),
        "X>-"
    );
    assert_eq!(
        text(
            v,
            "SELECT c.name || '>' || IFNULL(p.name, '-') FROM categories c
             LEFT JOIN categories p ON p.id = c.parent_id WHERE c.name = 'Y'"
        ),
        "Y>X"
    );
}

#[test]
fn crossing_moves_do_not_create_a_cycle() {
    for a_first in [true, false] {
        let (a, b, _) = crossing_setup("cycle");
        if a_first {
            both_ways(&a, &b);
        } else {
            both_ways(&b, &a);
        }
        assert_newer_move_kept(&a);
        assert_newer_move_kept(&b);
    }
    // a stale third copy with the pre-move state does not bring the cycle back
    let (a, b, c) = crossing_setup("cycle3");
    both_ways(&a, &b);
    merge(&c, &a);
    merge(&a, &c);
    merge(&b, &c);
    assert_converged(&a, &c);
    assert_converged(&b, &c);
    for v in [&a, &b, &c] {
        assert_newer_move_kept(v);
    }
    // and the other way round: the stale copy merges each mover first
    let (a, b, c) = crossing_setup("cycle3b");
    merge(&c, &a);
    merge(&c, &b);
    merge(&a, &c);
    merge(&b, &c);
    assert_converged(&a, &c);
    assert_converged(&b, &c);
    for v in [&a, &b, &c] {
        assert_newer_move_kept(v);
    }
}

// ------------------------------------------------------------ booking merge

fn exec(v: &Vault, sql: &str) {
    v.db().unwrap().execute_batch(sql).unwrap();
}

fn cat(v: &Vault, name: &str) -> i64 {
    v.db()
        .unwrap()
        .query_row(
            "SELECT id FROM categories WHERE name = ?1 AND deleted_ms IS NULL",
            [name],
            |r| r.get(0),
        )
        .unwrap()
}

/// `<category name>/<source>` of booking `id` ("-" for none).
fn bk_cat(v: &Vault, id: i64) -> String {
    text(
        v,
        &format!(
            "SELECT IFNULL(c.name, '-') || '/' || t.category_source FROM transactions t
             LEFT JOIN categories c ON c.id = t.category_id WHERE t.id = {id}"
        ),
    )
}

/// A and B share account 1 with bookings 1 ("e1", Shop) and 2 ("e2", Kiosk)
/// and the categories Food and Fun (A created them, B got them by a merge).
fn booking_pair(tag: &str) -> (Arc<Vault>, Arc<Vault>) {
    let dir = temp_dir(tag);
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    for v in [&a, &b] {
        shared_account(v);
        exec(
            v,
            "INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents, counterparty)
                 VALUES (1, 1, 'e1', '2026-01-01', -500, 'Shop'), (2, 1, 'e2', '2026-01-02', -300, 'Kiosk');",
        );
    }
    a.create_category("Food".into(), None, String::new(), String::new())
        .unwrap();
    a.create_category("Fun".into(), None, String::new(), String::new())
        .unwrap();
    merge(&b, &a);
    (a, b)
}

/// Runs `setup` on a fresh pair, merges both ways (in both orders) and hands
/// both vaults to `check`.
fn each_order(tag: &str, setup: impl Fn(&Vault, &Vault), check: impl Fn(&Vault)) {
    for a_first in [true, false] {
        let (a, b) = booking_pair(tag);
        setup(&a, &b);
        if a_first {
            both_ways(&a, &b);
        } else {
            both_ways(&b, &a);
        }
        check(&a);
        check(&b);
    }
}

fn split(category_id: Option<i64>, amount_cents: i64) -> crate::models::TransactionSplitInput {
    crate::models::TransactionSplitInput {
        uuid: None,
        category_id,
        amount_cents,
        note: String::new(),
    }
}

/// `<category name>:<amount>` of booking `id`'s splits, sorted.
fn splits_of(v: &Vault, id: i64) -> Vec<String> {
    let db = v.db().unwrap();
    let mut st = db
        .prepare(
            "SELECT IFNULL(c.name, '-') || ':' || s.amount_cents FROM transaction_splits s
             LEFT JOIN categories c ON c.id = s.category_id WHERE s.transaction_id = ?1",
        )
        .unwrap();
    let mut out: Vec<String> = st
        .query_map([id], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    out.sort();
    out
}

#[test]
fn newer_note_wins_including_empty() {
    each_order(
        "bk-note",
        |a, b| {
            a.update_transaction_note(1, "old".into()).unwrap();
            exec(a, "UPDATE transactions SET note_ms = 100 WHERE id = 1");
            // B clears the note later
            exec(
                b,
                "UPDATE transactions SET note = '', note_ms = 200 WHERE id = 1",
            );
            // and writes a note A changed later again
            exec(
                b,
                "UPDATE transactions SET note = 'bbbbbb', note_ms = 100 WHERE id = 2",
            );
            exec(
                a,
                "UPDATE transactions SET note = 'a', note_ms = 300 WHERE id = 2",
            );
        },
        |v| {
            assert_eq!(text(v, "SELECT note FROM transactions WHERE id = 1"), "");
            assert_eq!(text(v, "SELECT note FROM transactions WHERE id = 2"), "a");
        },
    );
    // the merge counts the bookings it changed
    let (a, b) = booking_pair("bk-note-count");
    exec(
        a.as_ref(),
        "UPDATE transactions SET note = 'x', note_ms = 5 WHERE id = 1",
    );
    assert_eq!(merge(&b, &a).bookings_updated, 1);
    assert_eq!(merge(&b, &a).bookings_updated, 0);
}

#[test]
fn newer_manual_category_beats_older_and_rule() {
    each_order(
        "bk-cat",
        |a, b| {
            a.set_transaction_category(1, Some(cat(a, "Food"))).unwrap();
            exec(a, "UPDATE transactions SET category_ms = 100 WHERE id = 1");
            b.set_transaction_category(1, Some(cat(b, "Fun"))).unwrap();
            exec(b, "UPDATE transactions SET category_ms = 200 WHERE id = 1");
            // booking 2: manual (stamped) on A, a rule result on B
            a.set_transaction_category(2, Some(cat(a, "Food"))).unwrap();
            exec(a, "UPDATE transactions SET category_ms = 100 WHERE id = 2");
            b.save_rule(plain_rule(cat(b, "Fun"), "Kiosk")).unwrap();
            b.apply_rules(false).unwrap();
            assert_eq!(bk_cat(b, 2), "Fun/rule");
        },
        |v| {
            assert_eq!(bk_cat(v, 1), "Fun/manual");
            assert_eq!(bk_cat(v, 2), "Food/manual");
        },
    );
}

#[test]
fn explicit_rule_refresh_beats_an_older_manual_edit_in_either_direction() {
    each_order(
        "bk-explicit-rule-refresh",
        |a, b| {
            let mut rule = plain_rule(cat(a, "Food"), "Shop");
            rule.id = a.save_rule(rule.clone()).unwrap();
            assert_eq!(a.apply_rule(rule.id, false).unwrap(), 1);
            exec(a, "UPDATE transactions SET category_ms = 200 WHERE id = 1");
            b.set_transaction_category(1, Some(cat(b, "Food"))).unwrap();
            exec(b, "UPDATE transactions SET category_ms = 250 WHERE id = 1");

            rule.category_id = cat(a, "Fun");
            let id = a.save_rule(rule).unwrap();
            assert_eq!(a.apply_rule(id, false).unwrap(), 1);
        },
        |v| assert_eq!(bk_cat(v, 1), "Fun/rule"),
    );
}

#[test]
fn rule_category_never_overwrites_manual_in_either_direction() {
    each_order(
        "bk-rule",
        |a, b| {
            // unstamped manual values (imported before stamps existed)
            exec(
                a,
                &format!(
                    "UPDATE transactions SET category_id = {}, category_source = 'manual' WHERE id = 2",
                    cat(a, "Food")
                ),
            );
            exec(
                b,
                &format!(
                    "UPDATE transactions SET category_id = {}, category_source = 'manual' WHERE id = 1",
                    cat(b, "Food")
                ),
            );
            for v in [a, b] {
                v.save_rule(plain_rule(cat(v, "Fun"), "Shop")).unwrap();
                v.save_rule(plain_rule(cat(v, "Fun"), "Kiosk")).unwrap();
                v.apply_rules(true).unwrap();
            }
            assert_eq!(bk_cat(a, 1), "Fun/rule");
            assert_eq!(bk_cat(b, 2), "Fun/rule");
        },
        |v| {
            assert_eq!(bk_cat(v, 1), "Food/manual");
            assert_eq!(bk_cat(v, 2), "Food/manual");
        },
    );
}

#[test]
fn manual_clear_converges_with_rules_refilling() {
    each_order(
        "bk-clear",
        |a, b| {
            a.save_rule(plain_rule(cat(a, "Fun"), "Shop")).unwrap();
            merge(b, a);
            for v in [a, b] {
                for id in [1, 2] {
                    v.set_transaction_category(id, Some(cat(v, "Food")))
                        .unwrap();
                }
                exec(v, "UPDATE transactions SET category_ms = 100");
            }
            // A clears both later; its rule refills booking 1 (Shop)
            for id in [1, 2] {
                a.set_transaction_category(id, None).unwrap();
            }
            exec(a, "UPDATE transactions SET category_ms = 200");
            a.apply_rules(true).unwrap();
            assert_eq!(bk_cat(a, 1), "Fun/rule");
        },
        |v| {
            assert_eq!(bk_cat(v, 1), "Fun/rule");
            assert_eq!(bk_cat(v, 2), "-/none");
            assert_eq!(n(v, "SELECT min(category_ms) FROM transactions"), 200);
        },
    );
}

#[test]
fn unstamped_conflict_keeps_longer_note() {
    each_order(
        "bk-longer",
        |a, b| {
            exec(a, "UPDATE transactions SET note = 'kurz' WHERE id = 1");
            exec(
                b,
                "UPDATE transactions SET note = 'viel länger' WHERE id = 1",
            );
            // same length: the larger value
            exec(a, "UPDATE transactions SET note = 'abc' WHERE id = 2");
            exec(b, "UPDATE transactions SET note = 'abd' WHERE id = 2");
        },
        |v| {
            assert_eq!(
                text(v, "SELECT note FROM transactions WHERE id = 1"),
                "viel länger"
            );
            assert_eq!(text(v, "SELECT note FROM transactions WHERE id = 2"), "abd");
        },
    );
}

#[test]
fn checked_syncs_both_ways() {
    each_order(
        "bk-checked",
        |a, b| {
            a.set_transaction_checked(1, true).unwrap();
            exec(a, "UPDATE transactions SET checked_ms = 100 WHERE id = 1");
            for v in [a, b] {
                exec(
                    v,
                    "UPDATE transactions SET checked = 1, checked_ms = 100 WHERE id = 2",
                );
            }
            b.set_transaction_checked(2, false).unwrap();
            exec(b, "UPDATE transactions SET checked_ms = 200 WHERE id = 2");
        },
        |v| {
            assert_eq!(n(v, "SELECT checked FROM transactions WHERE id = 1"), 1);
            assert_eq!(n(v, "SELECT checked FROM transactions WHERE id = 2"), 0);
        },
    );
}

#[test]
fn unstamped_text_prefers_clean_over_broken_text() {
    each_order(
        "bk-text-clean",
        |a, b| {
            exec(
                a,
                "UPDATE transactions SET counterparty = 'Müller', purpose = 'Miete' WHERE id = 1",
            );
            exec(
                b,
                "UPDATE transactions SET counterparty = 'M\u{FFFD}ller', purpose = 'Miete' WHERE id = 1",
            );
            exec(
                a,
                "UPDATE transactions SET purpose = 'Geb\u{FFFD}hr' WHERE id = 2",
            );
            exec(b, "UPDATE transactions SET purpose = 'Gebühr' WHERE id = 2");
            for v in [a, b] {
                assert_eq!(n(v, "SELECT sum(text_ms) FROM transactions"), 0);
            }
        },
        |v| {
            assert_eq!(
                text(v, "SELECT counterparty FROM transactions WHERE id = 1"),
                "Müller"
            );
            assert_eq!(
                text(v, "SELECT purpose FROM transactions WHERE id = 2"),
                "Gebühr"
            );
        },
    );
}

#[test]
fn edited_text_syncs() {
    each_order(
        "bk-text",
        |a, b| {
            a.update_transaction_text(1, "Alpha".into(), "newer".into())
                .unwrap();
            exec(a, "UPDATE transactions SET text_ms = 200 WHERE id = 1");
            b.update_transaction_text(1, "Zulu".into(), "older".into())
                .unwrap();
            exec(b, "UPDATE transactions SET text_ms = 100 WHERE id = 1");
            b.update_transaction_text(2, "Kiosk 2".into(), "x".into())
                .unwrap();
        },
        |v| {
            assert_eq!(
                text(
                    v,
                    "SELECT counterparty || '/' || purpose FROM transactions WHERE id = 1"
                ),
                "Alpha/newer"
            );
            assert_eq!(
                text(
                    v,
                    "SELECT counterparty || '/' || purpose FROM transactions WHERE id = 2"
                ),
                "Kiosk 2/x"
            );
        },
    );
}

/// Saving the text or note a booking already has is no edit: the other device's stays.
#[test]
fn text_and_note_saved_unchanged_are_no_edit() {
    each_order(
        "bk-text-unchanged",
        |a, b| {
            let old = "SELECT counterparty || '/' || purpose || '/' || note FROM transactions WHERE id = 1";
            let old = text(b, old);
            let [counterparty, purpose, note]: [String; 3] = old
                .splitn(3, '/')
                .map(String::from)
                .collect::<Vec<_>>()
                .try_into()
                .unwrap();
            a.update_transaction_text(1, "Alpha".into(), "neu".into())
                .unwrap();
            a.update_transaction_note(1, "Notiz".into()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
            b.update_transaction_text(1, counterparty, purpose).unwrap();
            b.update_transaction_note(1, note).unwrap();
        },
        |v| {
            let sql = "SELECT counterparty || '/' || purpose || '/' || note FROM transactions WHERE id = 1";
            assert_eq!(text(v, sql), "Alpha/neu/Notiz");
        },
    );
}

/// Saving the parts a booking already has is no edit: the other device's stay.
#[test]
fn parts_saved_unchanged_are_no_edit() {
    each_order(
        "bk-splits-unchanged",
        |a, b| {
            a.set_transaction_splits(1, vec![split(None, -200), split(None, -300)])
                .unwrap();
            merge(b, a);
            let stored = |v: &Vault| -> Vec<_> {
                v.list_transaction_splits(1)
                    .unwrap()
                    .into_iter()
                    .map(|p| crate::models::TransactionSplitInput {
                        uuid: Some(p.uuid),
                        category_id: p.category_id,
                        amount_cents: p.amount_cents,
                        note: p.note,
                    })
                    .collect()
            };
            let mut parts = stored(a);
            (parts[0].amount_cents, parts[1].amount_cents) = (-100, -400);
            a.set_transaction_splits(1, parts).unwrap();
            // booking 2 was never split; a form that saves "no parts" changes nothing
            a.set_transaction_splits(2, vec![split(None, -100), split(None, -200)])
                .unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
            b.set_transaction_splits(1, stored(b)).unwrap();
            b.set_transaction_splits(2, vec![]).unwrap();
        },
        |v| {
            assert_eq!(splits_of(v, 1), ["-:-100", "-:-400"]);
            assert_eq!(splits_of(v, 2), ["-:-100", "-:-200"]);
        },
    );
}

#[test]
fn incoming_splits_must_match_the_kept_bank_booking_amount() {
    let dir = temp_dir("split-amount-sync");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let account = a
        .create_offline_account(
            "Wallet".into(),
            crate::models::AccountKind::Cash,
            "EUR".into(),
            0,
        )
        .unwrap();
    let mut setup = ManualBookingSetup {
        booking_date: "2026-01-01".into(),
        amount_cents: -500,
        counterparty: "Shop".into(),
        purpose: String::new(),
        category_id: None,
        note: String::new(),
    };
    let id = a.save_manual_booking(account, None, setup.clone()).unwrap();
    exec(
        &a,
        &format!("UPDATE transactions SET external_id='bank-booking' WHERE id={id}"),
    );
    a.set_transaction_splits(id, vec![split(None, -200), split(None, -300)])
        .unwrap();
    merge(&b, &a);
    let other_id = n(&b, "SELECT id FROM transactions LIMIT 1");
    let before: Vec<_> = b
        .list_transaction_splits(other_id)
        .unwrap()
        .into_iter()
        .map(|p| (p.uuid, p.amount_cents))
        .collect();
    // the first merge carried both parts over unchanged
    assert_eq!(
        before,
        a.list_transaction_splits(id)
            .unwrap()
            .into_iter()
            .map(|p| (p.uuid, p.amount_cents))
            .collect::<Vec<_>>()
    );
    let stamp = n(&b, "SELECT splits_ms FROM transactions LIMIT 1");
    setup.amount_cents = -1000;
    a.save_manual_booking_with_splits(
        account,
        Some(id),
        setup,
        Some(vec![split(None, -400), split(None, -600)]),
    )
    .unwrap();
    merge(&b, &a);
    assert_eq!(n(&b, "SELECT amount_cents FROM transactions LIMIT 1"), -500);
    assert_eq!(n(&b, "SELECT splits_ms FROM transactions LIMIT 1"), stamp);
    assert_eq!(
        b.list_transaction_splits(other_id)
            .unwrap()
            .into_iter()
            .map(|p| (p.uuid, p.amount_cents))
            .collect::<Vec<_>>(),
        before
    );
    a.set_transaction_splits(id, vec![]).unwrap();
    merge(&b, &a);
    assert!(b.list_transaction_splits(other_id).unwrap().is_empty());
}

#[test]
fn split_merge_preserves_uuids_and_winners_order() {
    for a_first in [true, false] {
        let (a, b) = booking_pair("split-identities");
        a.set_transaction_splits(
            1,
            vec![split(None, -200), split(Some(cat(&a, "Food")), -300)],
        )
        .unwrap();
        let parts = a.list_transaction_splits(1).unwrap();
        merge(&b, &a);
        assert_eq!(
            a.list_transaction_splits(1)
                .unwrap()
                .iter()
                .map(|p| &p.uuid)
                .collect::<Vec<_>>(),
            b.list_transaction_splits(1)
                .unwrap()
                .iter()
                .map(|p| &p.uuid)
                .collect::<Vec<_>>()
        );
        let mut retained = split(None, -250);
        retained.uuid = Some(parts[0].uuid.clone());
        let mut moved = split(Some(cat(&b, "Fun")), -250);
        moved.uuid = Some(parts[1].uuid.clone());
        b.set_transaction_splits(1, vec![moved, retained]).unwrap();
        exec(&a, "UPDATE transactions SET splits_ms=100 WHERE id=1");
        exec(&b, "UPDATE transactions SET splits_ms=200 WHERE id=1");
        if a_first {
            both_ways(&a, &b);
        } else {
            both_ways(&b, &a);
        }
        for v in [&a, &b] {
            let result = v.list_transaction_splits(1).unwrap();
            assert_eq!(
                result.iter().map(|p| p.uuid.as_str()).collect::<Vec<_>>(),
                vec![parts[1].uuid.as_str(), parts[0].uuid.as_str()]
            );
            assert!(result.iter().all(|p| p.amount_cents == -250));
        }
        assert_eq!(merge(&b, &a).bookings_updated, 0);
    }
}

#[test]
fn newer_split_set_replaces_older() {
    each_order(
        "bk-splits",
        |a, b| {
            a.set_transaction_splits(
                1,
                vec![split(Some(cat(a, "Food")), -300), split(None, -200)],
            )
            .unwrap();
            exec(a, "UPDATE transactions SET splits_ms = 100 WHERE id = 1");
            b.set_transaction_splits(
                1,
                vec![
                    split(Some(cat(b, "Fun")), -250),
                    split(Some(cat(b, "Food")), -250),
                ],
            )
            .unwrap();
            exec(b, "UPDATE transactions SET splits_ms = 200 WHERE id = 1");
            // booking 2: only A splits it
            a.set_transaction_splits(2, vec![split(Some(cat(a, "Fun")), -100), split(None, -200)])
                .unwrap();
        },
        |v| {
            assert_eq!(splits_of(v, 1), ["Food:-250", "Fun:-250"]);
            assert_eq!(splits_of(v, 2), ["-:-200", "Fun:-100"]);
        },
    );
    // a newer removal of the split wins too
    each_order(
        "bk-splits-rm",
        |a, b| {
            for v in [a, b] {
                v.set_transaction_splits(1, vec![split(None, -300), split(None, -200)])
                    .unwrap();
                exec(v, "UPDATE transactions SET splits_ms = 100 WHERE id = 1");
            }
            b.set_transaction_splits(1, vec![]).unwrap();
        },
        |v| assert!(splits_of(v, 1).is_empty()),
    );
}

#[test]
fn unstamped_amount_conflict_keeps_each_fitting_allocation() {
    // Unstamped amounts may differ on both sides (each import keeps its own
    // contract), so no allocation can sum to both rows: like a bank booking's
    // parts (#714), the incoming allocation is no candidate unless it sums to
    // the amount the row keeps. Each side keeps its own amount with the
    // allocation and stamp that fit it — in both merge orders (#1471). The
    // amounts differ, so the vaults do not converge (no `each_order`).
    for a_first in [true, false] {
        let (a, b) = booking_pair("bk-splits-amt");
        exec(
            &b,
            "UPDATE transactions SET amount_cents = -400 WHERE id = 1",
        );
        b.set_transaction_splits(1, vec![split(None, -300), split(None, -100)])
            .unwrap();
        exec(&b, "UPDATE transactions SET splits_ms = 100 WHERE id = 1");
        a.set_transaction_splits(1, vec![split(None, -350), split(None, -150)])
            .unwrap();
        exec(&a, "UPDATE transactions SET splits_ms = 200 WHERE id = 1");
        if a_first {
            merge(&a, &b);
            merge(&b, &a);
        } else {
            merge(&b, &a);
            merge(&a, &b);
        }
        let check = |v: &Vault, amount: i64, stamp: i64, parts: &[&str]| {
            let (stored, stored_stamp, sum): (i64, i64, i64) = v
                .db()
                .unwrap()
                .query_row(
                    "SELECT amount_cents, splits_ms,
                            (SELECT IFNULL(SUM(amount_cents), 0) FROM transaction_splits
                              WHERE transaction_id = 1)
                     FROM transactions WHERE id = 1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            assert_eq!(
                splits_of(v, 1),
                parts.iter().map(|p| p.to_string()).collect::<Vec<_>>(),
                "the allocation that fits the row's own amount stays"
            );
            assert_eq!(
                (stored, stored_stamp),
                (amount, stamp),
                "the fitting allocation stays, stamp included"
            );
            assert_eq!(
                sum, amount,
                "the stored allocation sums to the row's own amount"
            );
        };
        check(&a, -500, 200, &["-:-150", "-:-350"]);
        check(&b, -400, 100, &["-:-100", "-:-300"]);
    }
}

#[test]
fn corrected_amount_to_zero_leaves_no_parts_of_the_previous_amount() {
    // A corrected its booking to 0 (stamped) and dropped the parts, as
    // `heal_amazon_amounts` does; B still holds the allocation of the previous
    // amount. The clearing allocation of the correcting side is the consistent
    // state: it is not the empty vector of a 0-€ booking that exists only
    // through its parts, so the row ends up at 0 without parts (#1471).
    let dir = temp_dir("bk-splits-zero");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    shared_account(&a);
    exec(
        &a,
        "INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents, counterparty)
         VALUES (1, 1, 'e1', '2026-01-01', -1000, 'Shop')",
    );
    merge(&b, &a);
    let id = n(&b, "SELECT id FROM transactions LIMIT 1");
    b.set_transaction_splits(id, vec![split(None, -600), split(None, -400)])
        .unwrap();
    // A: stamped correction to 0, parts dropped the way the heal does it (by SQL:
    // `set_transaction_splits` refuses to clear a 0-€ booking)
    exec(
        &a,
        "DELETE FROM transaction_splits WHERE transaction_id = 1;
         UPDATE transactions SET amount_cents = 0, amount_ms = 500, splits_ms = 500 WHERE id = 1",
    );
    merge(&b, &a);
    assert_eq!(
        (
            n(&b, "SELECT amount_cents FROM transactions LIMIT 1"),
            n(
                &b,
                "SELECT IFNULL(SUM(amount_cents), 0) FROM transaction_splits"
            ),
        ),
        (0, 0),
        "0 without parts: the old allocation summed to the previous amount"
    );
}

#[test]
fn returning_amount_follows_the_split_stamps() {
    // B keeps the allocation of -1000 (stamp 300) while it is offline. A
    // corrects the amount to -2000 and back to -1000 (stamped 350) with its
    // parts cleared at `clear` before B merges once. The parts follow their own
    // stamps for the amount the row keeps: a fitting allocation that is the
    // newer edit stays, a newer clear wins — in either merge order. A clear
    // never returns over the allocation it replaced: the heal stamps its clear
    // above the parts it drops (review #1471).
    for (clear, keeps) in [(200, true), (400, false)] {
        let dir = temp_dir(&format!("bk-splits-return-{clear}"));
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        shared_account(&a);
        exec(
            &a,
            "INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents, counterparty)
             VALUES (1, 1, 'e1', '2026-01-01', -1000, 'Shop')",
        );
        merge(&b, &a);
        let id = n(&b, "SELECT id FROM transactions LIMIT 1");
        b.set_transaction_splits(id, vec![split(None, -600), split(None, -400)])
            .unwrap();
        exec(
            &b,
            &format!("UPDATE transactions SET splits_ms = 300 WHERE id = {id}"),
        );
        // A: the correction away and back, both stamped, parts cleared at `clear`
        exec(
            &a,
            &format!(
                "UPDATE transactions SET amount_cents = -2000, amount_ms = 250, splits_ms = {clear}
                 WHERE id = 1"
            ),
        );
        exec(
            &a,
            "UPDATE transactions SET amount_cents = -1000, amount_ms = 350 WHERE id = 1",
        );
        merge(&b, &a);
        merge(&a, &b);
        let expected: Vec<String> = if keeps {
            ["-:-400", "-:-600"].iter().map(|p| p.to_string()).collect()
        } else {
            Vec::new()
        };
        assert_eq!(splits_of(&a, 1), expected, "clear at {clear}");
        assert_eq!(splits_of(&b, id), expected, "clear at {clear}");
        for v in [&a, &b] {
            assert_eq!(
                n(v, "SELECT amount_ms FROM transactions LIMIT 1"),
                350,
                "the correction's stamp travels"
            );
        }
    }
}

#[test]
fn rejected_allocation_does_not_become_a_higher_clear() {
    // Three peers (#1471): A corrected the amount to -2000 (stamp 200)
    // and holds the explicit clear at 200, B still has the unstamped old
    // -1000 amount with its fitting allocation at 300, C re-allocated to
    // the corrected amount at 250. Whatever the delivery order, C's
    // fitting allocation must survive — B's rejected allocation must not
    // turn into a synthetic clear above it.
    for order in [0, 1] {
        let dir = temp_dir("bk-splits-3p");
        let (a, b, c) = (open(&dir, "a.db"), open(&dir, "b.db"), open(&dir, "c.db"));
        for v in [&a, &b, &c] {
            shared_account(v);
            exec(
                v,
                "INSERT INTO transactions(id, account_id, external_id, booking_date,
                     amount_cents, counterparty)
                 VALUES (1, 1, 'e1', '2026-01-01', -2000, 'Shop')",
            );
        }
        // A: corrected amount + explicit clear
        exec(&a, "UPDATE transactions SET amount_ms = 200 WHERE id = 1");
        a.set_transaction_splits(1, vec![]).unwrap();
        exec(&a, "UPDATE transactions SET splits_ms = 200 WHERE id = 1");
        // B: unstamped old amount with its fitting allocation
        exec(
            &b,
            "UPDATE transactions SET amount_cents = -1000 WHERE id = 1",
        );
        b.set_transaction_splits(1, vec![split(None, -600), split(None, -400)])
            .unwrap();
        exec(&b, "UPDATE transactions SET splits_ms = 300 WHERE id = 1");
        // C: re-allocated to the corrected amount
        c.set_transaction_splits(1, vec![split(None, -1200), split(None, -800)])
            .unwrap();
        exec(
            &c,
            "UPDATE transactions SET amount_ms = 200, splits_ms = 250 WHERE id = 1",
        );

        if order == 0 {
            merge(&a, &b);
        } else {
            merge(&b, &a);
        }
        both_ways(&a, &c);
        both_ways(&a, &b);
        for v in [&a, &b, &c] {
            assert_eq!(
                splits_of(v, 1),
                ["-:-1200", "-:-800"],
                "C's fitting allocation survives (order {order})"
            );
        }
        // an ordinary newer explicit clear still wins
        b.set_transaction_splits(1, vec![]).unwrap();
        exec(&b, "UPDATE transactions SET splits_ms = 400 WHERE id = 1");
        both_ways(&a, &b);
        both_ways(&a, &c);
        for v in [&a, &b, &c] {
            assert!(
                splits_of(v, 1).is_empty(),
                "the newer clear wins (order {order})"
            );
        }
    }
}

#[test]
fn double_rejection_keeps_a_fitting_allocation() {
    // Two peers hold allocations of a superseded amount while a third
    // re-allocated to the final one with a stamp older than the
    // correction (#1471): a rejection carries no clock, so its clear
    // must not outrank that fitting allocation — whatever the delivery
    // order.
    for order in [0, 1] {
        let dir = temp_dir("bk-splits-2rej");
        let (a, b, c) = (open(&dir, "a.db"), open(&dir, "b.db"), open(&dir, "c.db"));
        for v in [&a, &b, &c] {
            shared_account(v);
            exec(
                v,
                "INSERT INTO transactions(id, account_id, external_id, booking_date,
                     amount_cents, counterparty)
                 VALUES (1, 1, 'e1', '2026-01-01', -1000, 'Shop')",
            );
        }
        // A and B allocate the original -1000 amount…
        a.set_transaction_splits(1, vec![split(None, -600), split(None, -400)])
            .unwrap();
        b.set_transaction_splits(1, vec![split(None, -550), split(None, -450)])
            .unwrap();
        // …then a correction to -2000 supersedes it on every peer
        for v in [&a, &b, &c] {
            exec(
                v,
                "UPDATE transactions SET amount_cents = -2000, amount_ms = 500 WHERE id = 1",
            );
        }
        exec(&a, "UPDATE transactions SET splits_ms = 400 WHERE id = 1");
        exec(&b, "UPDATE transactions SET splits_ms = 300 WHERE id = 1");
        // C re-allocates the corrected amount, stamped before the
        // correction's own stamp
        c.set_transaction_splits(1, vec![split(None, -1200), split(None, -800)])
            .unwrap();
        exec(&c, "UPDATE transactions SET splits_ms = 450 WHERE id = 1");

        if order == 0 {
            // the rejected pair meets first: their clear must stay below
            // C's older fitting allocation
            merge(&a, &b);
            both_ways(&a, &c);
        } else {
            both_ways(&a, &c);
        }
        both_ways(&a, &b);
        for v in [&a, &b, &c] {
            assert_eq!(
                splits_of(v, 1),
                ["-:-1200", "-:-800"],
                "the fitting allocation survives (order {order})"
            );
        }
    }
}

#[test]
fn deleted_booking_stays_deleted() {
    each_order(
        "bk-deleted",
        |a, b| {
            // A deletes booking 1, B edits it later
            soft_delete_booking(&a.db().unwrap(), 1).unwrap();
            exec(a, "UPDATE transactions SET deleted_ms = 100 WHERE id = 1");
            b.update_transaction_note(1, "later".into()).unwrap();
            // a booking A got and deleted before B ever saw it
            exec(
                a,
                "INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents, deleted_ms)
                     VALUES (3, 1, 'e3', '2026-01-03', -1, 50)",
            );
        },
        |v| {
            assert_eq!(
                n(
                    v,
                    "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL"
                ),
                1
            );
            let live: Vec<String> = v
                .list_transactions(crate::models::BookingFilter {
                    limit: 100,
                    ..Default::default()
                })
                .unwrap()
                .transactions
                .into_iter()
                .map(|t| t.counterparty)
                .collect();
            assert_eq!(live, ["Kiosk"]);
        },
    );
}

#[test]
fn twin_tombstone_is_not_revived_by_merge() {
    let dir = temp_dir("bk-twin");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    // A: MoneyMoney import, bank copy, twin merge (bank copy -> tombstone)
    let csv = "Datum;Name;Verwendungszweck;Betrag;Kategorie;Notiz\n10.05.2026;REWE Markt;Einkauf;-12,50;;\n";
    let acc = a
        .import_moneymoney_data(csv.as_bytes().to_vec(), "t.csv".into(), None, true, true)
        .unwrap()
        .account_id;
    {
        let db = a.db().unwrap();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
             VALUES (?1, 'f1', '2026-05-10', -1250, 'REWE', 'Einkauf')",
            [acc],
        )
        .unwrap();
        assert!(
            crate::importers::moneymoney_import::merge_synced_twin(
                &db,
                db.last_insert_rowid(),
                "2026-05-10",
                -1250,
                "",
                "REWE",
                "Einkauf"
            )
            .unwrap()
        );
    }
    // B knows the same account and only the bank's booking
    let ext = text(
        &a,
        &format!("SELECT external_ref FROM accounts WHERE id = {acc}"),
    );
    let created = n(
        &a,
        &format!("SELECT created_ms FROM accounts WHERE id = {acc}"),
    );
    {
        let db = b.db().unwrap();
        db.execute_batch("INSERT INTO account_groups(id, name) VALUES (1, 'G');")
            .unwrap();
        db.execute(
            "INSERT INTO accounts(id, group_id, external_ref, name, created_ms) VALUES (1, 1, ?1, 'A', ?2)",
            params![ext, created],
        )
        .unwrap();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
             VALUES (1, 'f1', '2026-05-10', -1250, 'REWE', 'Einkauf')",
            [],
        )
        .unwrap();
    }
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(
            n(
                v,
                "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL"
            ),
            1
        );
        assert_eq!(
            n(
                v,
                "SELECT count(*) FROM transactions WHERE external_id LIKE 'mm-%' AND deleted_ms IS NOT NULL"
            ),
            1
        );
    }
    assert_eq!(merge(&b, &a).bookings_added, 0);
}

#[test]
fn booking_on_deleted_category_ends_uncategorised() {
    each_order(
        "bk-delcat",
        |a, b| {
            b.set_transaction_category(1, Some(cat(b, "Food"))).unwrap();
            b.set_transaction_splits(
                2,
                vec![split(Some(cat(b, "Food")), -100), split(None, -200)],
            )
            .unwrap();
            exec(
                b,
                "UPDATE transactions SET category_ms = 100, splits_ms = 100",
            );
            exec(
                b,
                "UPDATE categories SET name_ms = 1, parent_ms = 1, symbol_ms = 1, color_ms = 1, budget_ms = 1, order_ms = 1",
            );
            a.delete_category(cat(a, "Food")).unwrap();
        },
        |v| {
            assert_eq!(bk_cat(v, 1), "-/none");
            assert_eq!(splits_of(v, 2), ["-:-100", "-:-200"]);
            assert_eq!(
                n(
                    v,
                    "SELECT (SELECT count(*) FROM transactions t JOIN categories c ON c.id = t.category_id
                              WHERE c.deleted_ms IS NOT NULL)
                          + (SELECT count(*) FROM transaction_splits s JOIN categories c ON c.id = s.category_id
                              WHERE c.deleted_ms IS NOT NULL)"
                ),
                0
            );
        },
    );
}

/// Review of #1833, finding 1, decided: a redirect from an older build's snapshot is followed
/// like any other, so every device converges; this vault's own bookings move to the survivor.
/// Builds before v47 still combine same-named categories by themselves. An older build refuses
/// v47 snapshots (`SchemaTooNew`), so it only gets a same-named pair to combine from another
/// device that is also still on the old version: with three or more devices on mixed
/// versions, an automatic combination can still reach updated devices until all are updated.
#[test]
fn older_snapshot_redirect_is_followed() {
    let dir = temp_dir("old-redirect");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    for v in [&a, &b] {
        shared_account(v);
    }
    exec(
        &a,
        "INSERT INTO categories(id, name, uuid, name_ms) VALUES (101, 'Sparen', 'u-x', 1), (102, 'Sparen', 'u-y', 1);
         INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents, category_id, category_ms)
             VALUES (1, 1, 'e1', '2026-01-01', -500, 101, 100);",
    );
    // b, written by a v45 build that combined `u-x` into `u-y`
    exec(
        &b,
        "INSERT INTO categories(id, name, uuid, name_ms) VALUES (102, 'Sparen', 'u-y', 1);
         INSERT INTO categories(id, name, uuid, name_ms, deleted_ms, merged_into)
             VALUES (101, 'Sparen', 'u-x', 1, 5, 'u-y');
         PRAGMA user_version = 45;",
    );
    merge(&a, &b);
    assert_eq!(
        text(
            &a,
            "SELECT c.uuid FROM transactions t JOIN categories c ON c.id = t.category_id WHERE t.id = 1"
        ),
        "u-y"
    );
    assert_eq!(
        n(
            &a,
            "SELECT count(*) FROM categories WHERE uuid = 'u-x' AND deleted_ms IS NOT NULL"
        ),
        1
    );
}

#[test]
fn v7_snapshot_does_not_override_stamped_note() {
    let dir = temp_dir("bk-v7");
    let a = open(&dir, "a.db");
    shared_account(&a);
    exec(
        &a,
        "INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents, note, note_ms)
             VALUES (1, 1, 'e1', '2026-01-01', -500, 'mine', 100),
                    (2, 1, 'e2', '2026-01-02', -300, '', 0);",
    );
    let path = dir.join("old.db").to_string_lossy().to_string();
    {
        let conn = Connection::open(&path).unwrap();
        Vault::apply_key(&conn, &[7u8; 32]).unwrap();
        conn.execute_batch(crate::vault::SCHEMA).unwrap();
        crate::user_groups::migrate(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO account_groups(id, name) VALUES (1, 'G');
             INSERT INTO accounts(id, group_id, external_ref, name) VALUES (1, 1, 'DE1', 'A');
             INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, note)
                 VALUES (1, 'e1', '2026-01-01', -500, 'a much longer old note'),
                        (1, 'e2', '2026-01-02', -300, 'filled');
             PRAGMA user_version = 7;",
        )
        .unwrap();
    }
    a.merge_other_vault(path.clone(), vec![7u8; 32]).unwrap();
    assert_eq!(
        text(&a, "SELECT note FROM transactions WHERE id = 1"),
        "mine"
    );
    assert_eq!(
        text(&a, "SELECT note FROM transactions WHERE id = 2"),
        "filled"
    );
    let b = Vault::open(path, vec![7u8; 32]).unwrap();
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(
            text(v, "SELECT note FROM transactions WHERE external_id = 'e1'"),
            "mine"
        );
    }
}

#[test]
fn identical_imported_bookings_stay_two() {
    for delete_first in [false, true] {
        let dir = temp_dir("bk-fp");
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        shared_account(&a);
        shared_account(&b);
        // two identical coffees on one day: same fingerprint, two rows
        exec(
            &a,
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, import_fp, note)
                 VALUES (1, 'mm-F-0', '2026-01-01', -300, 'F', 'one'),
                        (1, 'mm-F-1', '2026-01-01', -300, 'F', 'two');",
        );
        if delete_first {
            exec(
                &a,
                "UPDATE transactions SET deleted_ms = 50 WHERE external_id = 'mm-F-0'",
            );
        }
        both_ways(&a, &b);
        let live = if delete_first { 1 } else { 2 };
        for v in [&a, &b] {
            assert_eq!(n(v, "SELECT count(*) FROM transactions"), 2);
            assert_eq!(
                n(
                    v,
                    "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL"
                ),
                live
            );
            assert_eq!(
                text(
                    v,
                    "SELECT note FROM transactions WHERE external_id = 'mm-F-0'"
                ),
                "one"
            );
            assert_eq!(
                text(
                    v,
                    "SELECT note FROM transactions WHERE external_id = 'mm-F-1'"
                ),
                "two"
            );
            assert_eq!(
                n(
                    v,
                    "SELECT count(*) FROM transactions WHERE external_id = 'mm-F-1' AND deleted_ms IS NULL"
                ),
                1
            );
        }
    }
}

/// Runs `setup` on a fresh pair with only the shared account, merges both
/// ways starting with A or with B, and returns the synced state of each run.
fn fp_runs(tag: &str, setup: impl Fn(&Vault, &Vault)) -> Vec<Vec<String>> {
    [true, false]
        .into_iter()
        .map(|a_first| {
            let dir = temp_dir(tag);
            let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
            shared_account(&a);
            shared_account(&b);
            setup(&a, &b);
            if a_first {
                both_ways(&a, &b);
            } else {
                both_ways(&b, &a);
            }
            synced_state(&a)
        })
        .collect()
}

#[test]
fn imported_and_fetched_copy_become_one_booking() {
    let runs = fp_runs("bk-fp-one", |a, b| {
        exec(
            a,
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, import_fp, note, checked)
                 VALUES (1, 'mm-F-0', '2026-01-01', -300, 'F', 'imported', 1);",
        );
        exec(
            b,
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, import_fp)
                 VALUES (1, 'f1', '2026-01-01', -300, 'F');",
        );
    });
    assert_eq!(runs[0], runs[1], "merge order changed the result");
    let bookings: Vec<&String> = runs[0]
        .iter()
        .filter(|l| l.starts_with("booking"))
        .collect();
    assert_eq!(bookings.len(), 1, "{bookings:?}");
    // the bank's id is kept, the note and check mark come along
    assert!(bookings[0].contains("|DE1|f1\""), "{}", bookings[0]);
    assert!(bookings[0].contains("imported"), "{}", bookings[0]);
}

#[test]
fn identical_rows_with_a_deletion_pair_the_same_in_both_orders() {
    let runs = fp_runs("bk-fp-mixed", |a, b| {
        exec(
            a,
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, import_fp, deleted_ms)
                 VALUES (1, 'mm-F-0', '2026-01-01', -300, 'F', 50),
                        (1, 'mm-F-1', '2026-01-01', -300, 'F', NULL);",
        );
        exec(
            b,
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, import_fp)
                 VALUES (1, 'b1', '2026-01-01', -300, 'F'), (1, 'b2', '2026-01-01', -300, 'F');",
        );
    });
    assert_eq!(runs[0], runs[1], "merge order changed the result");
    let bookings: Vec<&String> = runs[0]
        .iter()
        .filter(|l| l.starts_with("booking"))
        .collect();
    assert_eq!(bookings.len(), 2, "{bookings:?}");
    // A's deletion survives: one of the two stays deleted
    assert_eq!(
        bookings.iter().filter(|l| l.ends_with("Null]")).count(),
        1,
        "{bookings:?}"
    );
}

// ------------------------------------------------------------ accounts, connections, convergence

/// The `bank_fixture` on both vaults with the same creation stamps (1).
fn bank_pair(tag: &str) -> (Arc<Vault>, Arc<Vault>) {
    let dir = temp_dir(tag);
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    for v in [&a, &b] {
        bank_fixture(v);
        exec(
            v,
            "UPDATE accounts SET created_ms = 1; UPDATE bank_connections SET created_ms = 1;",
        );
    }
    (a, b)
}

fn assert_zero(st: &crate::vault::MergeStats) {
    assert_eq!(
        format!("{st:?}"),
        format!("{:?}", crate::vault::MergeStats::default()),
        "a repeated merge changed something"
    );
}

/// `deleted_ms` of the account (and its bookings) with this external ref.
fn acc_deleted(v: &Vault, ext: &str) -> (Option<i64>, Vec<Option<i64>>) {
    let db = v.db().unwrap();
    let acc: Option<i64> = db
        .query_row(
            "SELECT deleted_ms FROM accounts WHERE external_ref = ?1",
            [ext],
            |r| r.get(0),
        )
        .unwrap();
    let mut st = db
        .prepare(
            "SELECT t.deleted_ms FROM transactions t JOIN accounts a ON a.id = t.account_id
             WHERE a.external_ref = ?1 ORDER BY t.external_id",
        )
        .unwrap();
    let bk = st
        .query_map([ext], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    (acc, bk)
}

#[test]
fn deleted_account_is_soft_deleted_on_the_other_vault() {
    for a_first in [true, false] {
        let (a, b) = bank_pair("acc-del");
        // B fetched one more booking the deleting side never saw
        exec(
            &b,
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents)
             SELECT id, 'e2', '2026-01-02', -7 FROM accounts WHERE external_ref = 'A1';",
        );
        let a1 = n(&a, "SELECT id FROM accounts WHERE external_ref = 'A1'");
        a.set_account_archived(a1, true).unwrap();
        a.delete_account(a1).unwrap();
        let stamp = n(
            &a,
            &format!("SELECT deleted_ms FROM accounts WHERE id = {a1}"),
        );
        if a_first {
            both_ways(&a, &b);
        } else {
            both_ways(&b, &a);
        }
        for v in [&a, &b] {
            assert_eq!(
                acc_deleted(v, "A1"),
                (Some(stamp), vec![Some(stamp), Some(stamp)])
            );
            assert_eq!(acc_deleted(v, "A2"), (None, vec![None]));
        }
        assert_zero(&merge(&a, &b));
        assert_zero(&merge(&b, &a));
    }
}

/// A deleted the connection at 20 (cascade); B took the deletion over and
/// then added the connection again and fetched account A1 (revive).
fn readded_pair(tag: &str, revive_ms: i64) -> (Arc<Vault>, Arc<Vault>) {
    let (a, b) = bank_pair(tag);
    // both know a booking A deleted on its own before the connection went
    for v in [&a, &b] {
        exec(
            v,
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents)
             SELECT id, 'e0', '2026-01-03', -9 FROM accounts WHERE external_ref = 'A1';",
        );
    }
    exec(
        &a,
        "UPDATE transactions SET deleted_ms = 10 WHERE external_id = 'e0';",
    );
    let c = n(&a, "SELECT id FROM bank_connections");
    a.delete_bank_connection(c).unwrap();
    exec(
        &a,
        "UPDATE transactions SET deleted_ms = 20 WHERE deleted_ms > 10;
         UPDATE accounts SET deleted_ms = 20 WHERE deleted_ms IS NOT NULL;
         UPDATE bank_connections SET deleted_ms = 20;",
    );
    merge(&b, &a);
    let c = n(&b, "SELECT id FROM bank_connections");
    let a1 = n(&b, "SELECT id FROM accounts WHERE external_ref = 'A1'");
    {
        let db = b.db().unwrap();
        revive_connection(&db, c).unwrap();
        revive_account_if_deleted(&db, a1).unwrap();
    }
    exec(
        &b,
        &format!(
            "UPDATE bank_connections SET created_ms = {revive_ms};
             UPDATE accounts SET created_ms = {revive_ms} WHERE deleted_ms IS NULL AND external_ref = 'A1';"
        ),
    );
    (a, b)
}

#[test]
fn readded_connection_beats_older_deletion() {
    for a_first in [true, false] {
        let (a, b) = readded_pair("conn-readd", 30);
        if a_first {
            both_ways(&a, &b);
        } else {
            both_ways(&b, &a);
        }
        for v in [&a, &b] {
            assert_eq!(
                n(
                    v,
                    "SELECT count(*) FROM bank_connections WHERE deleted_ms IS NULL AND created_ms = 30"
                ),
                1
            );
            // the revived account keeps its cascade-deleted bookings back,
            // the one deleted on its own stays deleted
            assert_eq!(acc_deleted(v, "A1"), (None, vec![Some(10), None]));
            assert_eq!(acc_deleted(v, "A2"), (Some(20), vec![Some(20)]));
            assert_eq!(acc_deleted(v, "loose"), (None, vec![None]));
        }
        assert_zero(&merge(&a, &b));
        assert_zero(&merge(&b, &a));
    }
}

#[test]
fn deletion_newer_than_readd_wins() {
    for a_first in [true, false] {
        let (a, b) = readded_pair("conn-readd-old", 15);
        if a_first {
            both_ways(&a, &b);
        } else {
            both_ways(&b, &a);
        }
        for v in [&a, &b] {
            assert_eq!(
                n(
                    v,
                    "SELECT count(*) FROM bank_connections WHERE deleted_ms = 20"
                ),
                1
            );
            assert_eq!(acc_deleted(v, "A1"), (Some(20), vec![Some(10), Some(20)]));
        }
    }
}

#[test]
fn deleted_category_never_returns_via_third_vault() {
    let dir = temp_dir("cat-third");
    let (a, b, c) = (open(&dir, "a.db"), open(&dir, "b.db"), open(&dir, "c.db"));
    a.create_category("Food".into(), None, String::new(), "#111111".into())
        .unwrap();
    exec(
        &a,
        "UPDATE categories SET name_ms=1, parent_ms=1, symbol_ms=1, color_ms=1, order_ms=1;",
    );
    merge(&b, &a);
    merge(&c, &a);
    a.delete_category(cat(&a, "Food")).unwrap();
    merge(&b, &a);
    // C still holds the old live copy and edits it
    let food_c = cat(&c, "Food");
    c.update_category(food_c, "Food".into(), None, String::new(), "#222222".into())
        .unwrap();
    merge(&a, &c);
    merge(&c, &b);
    merge(&b, &c);
    merge(&a, &b);
    for v in [&a, &b, &c] {
        assert_eq!(
            n(
                v,
                "SELECT count(*) FROM categories WHERE deleted_ms IS NULL"
            ),
            0
        );
    }
    assert_converged(&a, &b);
    assert_converged(&b, &c);
}

/// A, B and C start from A's base, then each edits and deletes something.
fn three_vaults(tag: &str) -> [Arc<Vault>; 3] {
    let dir = temp_dir(tag);
    let (a, b, c) = (open(&dir, "a.db"), open(&dir, "b.db"), open(&dir, "c.db"));
    bank_fixture(&a);
    let food = a
        .create_category("Food".into(), None, String::new(), "#111111".into())
        .unwrap();
    a.create_category("Fun".into(), None, String::new(), "#333333".into())
        .unwrap();
    a.save_rule(plain_rule(food, "rewe")).unwrap();
    exec(
        &a,
        "UPDATE categories SET name_ms=1, parent_ms=1, symbol_ms=1, color_ms=1, order_ms=1;
         UPDATE rules SET updated_ms = 1;
         UPDATE accounts SET created_ms = 1; UPDATE bank_connections SET created_ms = 1;",
    );
    merge(&b, &a);
    merge(&c, &a);
    let bk = |v: &Vault, acc: &str| {
        n(
            v,
            &format!(
                "SELECT t.id FROM transactions t JOIN accounts a ON a.id = t.account_id
                 WHERE a.external_ref = '{acc}' AND t.external_id = 'e1'"
            ),
        )
    };
    // A: rename, note, deletes account A2
    a.update_category(
        cat(&a, "Food"),
        "Essen".into(),
        None,
        String::new(),
        "#111111".into(),
    )
    .unwrap();
    a.update_transaction_note(bk(&a, "A1"), "lunch".into())
        .unwrap();
    let a2 = n(&a, "SELECT id FROM accounts WHERE external_ref = 'A2'");
    a.set_account_archived(a2, true).unwrap();
    a.delete_account(a2).unwrap();
    // B: recolour, category, deletes the rule, fetches a booking on A2
    b.update_category(
        cat(&b, "Food"),
        "Food".into(),
        None,
        String::new(),
        "#222222".into(),
    )
    .unwrap();
    b.set_transaction_category(bk(&b, "A1"), Some(cat(&b, "Fun")))
        .unwrap();
    b.delete_rule(n(&b, "SELECT id FROM rules")).unwrap();
    exec(
        &b,
        "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents)
         SELECT id, 'e9', '2026-02-01', -9 FROM accounts WHERE external_ref = 'A2';",
    );
    // C: deletes Fun, checks a booking, adds Travel, deletes a booking
    c.delete_category(cat(&c, "Fun")).unwrap();
    c.set_transaction_checked(bk(&c, "A1"), true).unwrap();
    c.create_category("Travel".into(), None, String::new(), String::new())
        .unwrap();
    let loose = bk(&c, "loose");
    soft_delete_booking(&c.db().unwrap(), loose).unwrap();
    [a, b, c]
}

#[test]
fn three_vaults_converge_in_any_merge_order() {
    let orders: [&[(usize, usize)]; 3] = [
        &[(0, 1), (0, 2), (1, 0), (2, 0)],
        &[(2, 1), (2, 0), (0, 2), (1, 2)],
        &[(1, 2), (0, 1), (2, 0), (1, 2)],
    ];
    for order in orders {
        let v = three_vaults("three");
        for &(into, from) in order {
            merge(&v[into], &v[from]);
        }
        assert_converged(&v[0], &v[1]);
        assert_converged(&v[1], &v[2]);
        for x in &v {
            let x: &Vault = x;
            assert_eq!(
                text(
                    x,
                    "SELECT name || color_hex FROM categories WHERE deleted_ms IS NULL AND name != 'Travel'"
                ),
                "Essen#222222"
            );
            assert_eq!(
                n(
                    x,
                    "SELECT count(*) FROM categories WHERE deleted_ms IS NULL"
                ),
                2
            );
            assert_eq!(
                n(x, "SELECT count(*) FROM rules WHERE deleted_ms IS NULL"),
                0
            );
            let (acc, bks) = acc_deleted(x, "A2");
            assert!(acc.is_some());
            assert_eq!(bks, vec![acc, acc]);
            assert_eq!(acc_deleted(x, "loose").1.iter().flatten().count(), 1);
            assert_eq!(
                text(
                    x,
                    "SELECT t.note || t.checked || t.category_source FROM transactions t
                     JOIN accounts a ON a.id = t.account_id WHERE a.external_ref = 'A1'"
                ),
                "lunch1none"
            );
        }
        // a second round changes nothing
        for into in 0..3 {
            for from in 0..3 {
                if into != from {
                    assert_zero(&merge(&v[into], &v[from]));
                }
            }
        }
        assert_converged(&v[0], &v[1]);
        assert_converged(&v[1], &v[2]);
    }
}

/// Sum of every sync stamp and deletion in the vault.
fn stamp_sum(v: &Vault) -> i64 {
    n(
        v,
        "SELECT (SELECT IFNULL(sum(category_ms + note_ms + checked_ms + text_ms + splits_ms
                                   + IFNULL(deleted_ms, 0)), 0) FROM transactions)
              + (SELECT IFNULL(sum(name_ms + parent_ms + symbol_ms + color_ms + budget_ms + order_ms
                                   + IFNULL(deleted_ms, 0)), 0) FROM categories)
              + (SELECT IFNULL(sum(updated_ms + IFNULL(deleted_ms, 0)), 0) FROM rules)
              + (SELECT IFNULL(sum(created_ms + IFNULL(deleted_ms, 0)), 0) FROM accounts)
              + (SELECT IFNULL(sum(created_ms + IFNULL(deleted_ms, 0)), 0) FROM bank_connections)",
    )
}

/// Every public function from Tasks 2-4 that changes synced state raises a
/// stamp or sets a deletion; otherwise the change would never reach another
/// device. A new mutating function missing from this list is a review finding.
#[test]
fn every_mutating_api_stamps_or_soft_deletes() {
    let v = open(&temp_dir("coverage"), "a.db");
    let (c, a1, a2, _) = bank_fixture(&v);
    let food = v
        .create_category("Food".into(), None, String::new(), String::new())
        .unwrap();
    let fun = v
        .create_category("Fun".into(), None, String::new(), String::new())
        .unwrap();
    let rule = v.save_rule(plain_rule(food, "rewe")).unwrap();
    let t = n(
        &v,
        &format!("SELECT id FROM transactions WHERE account_id = {a1}"),
    );
    type Op = Box<dyn Fn(&Vault)>;
    let ops: Vec<(&str, Op)> = vec![
        (
            "set_transaction_category",
            Box::new(move |v| v.set_transaction_category(t, Some(food)).unwrap()),
        ),
        (
            "set_transaction_category(None)",
            Box::new(move |v| v.set_transaction_category(t, None).unwrap()),
        ),
        (
            "set_transaction_checked",
            Box::new(move |v| v.set_transaction_checked(t, true).unwrap()),
        ),
        (
            "update_transaction_text",
            Box::new(move |v| {
                v.update_transaction_text(t, "X".into(), "Y".into())
                    .unwrap()
            }),
        ),
        (
            "update_transaction_note",
            Box::new(move |v| v.update_transaction_note(t, "n".into()).unwrap()),
        ),
        (
            "set_transaction_splits",
            Box::new(move |v| {
                v.set_transaction_splits(t, vec![split(Some(food), -2), split(None, -3)])
                    .unwrap()
            }),
        ),
        (
            "create_category",
            Box::new(|v| {
                v.create_category("New".into(), None, String::new(), String::new())
                    .unwrap();
            }),
        ),
        (
            "update_category",
            Box::new(move |v| {
                v.update_category(fun, "Fun2".into(), None, String::new(), String::new())
                    .unwrap()
            }),
        ),
        (
            "set_category_budget",
            Box::new(move |v| v.set_category_budget(fun, Some(500)).unwrap()),
        ),
        (
            "save_rule (new)",
            Box::new(move |v| {
                v.save_rule(plain_rule(fun, "kino")).unwrap();
            }),
        ),
        (
            "save_rule (edit)",
            Box::new(move |v| {
                let mut r = plain_rule(food, "lidl");
                r.id = rule;
                v.save_rule(r).unwrap();
            }),
        ),
        (
            "delete_rule",
            Box::new(move |v| v.delete_rule(rule).unwrap()),
        ),
        (
            "delete_category",
            Box::new(move |v| v.delete_category(fun).unwrap()),
        ),
        (
            "add_bank_connection",
            Box::new(|v| {
                v.add_bank_connection(ConnectorKind::Comdirect, String::new(), "me".into())
                    .unwrap();
            }),
        ),
        (
            "delete_account",
            Box::new(move |v| {
                v.set_account_archived(a2, true).unwrap();
                v.delete_account(a2).unwrap();
            }),
        ),
        (
            "delete_bank_connection",
            Box::new(move |v| v.delete_bank_connection(c).unwrap()),
        ),
        (
            "add_bank_connection (revive)",
            Box::new(|v| {
                let id = n(
                    v,
                    "SELECT id FROM bank_connections WHERE connector = 'comdirect'",
                );
                v.delete_bank_connection(id).unwrap();
                exec(
                    v,
                    "UPDATE bank_connections SET deleted_ms = 1, created_ms = 1 WHERE connector = 'comdirect'",
                );
                v.add_bank_connection(ConnectorKind::Comdirect, String::new(), "me".into())
                    .unwrap();
            }),
        ),
        (
            "import_moneymoney_data",
            Box::new(|v| {
                let csv = "Datum;Name;Verwendungszweck;Betrag;Kategorie;Notiz\n10.05.2026;REWE;Einkauf;-12,50;Essen;wichtig\n";
                v.import_moneymoney_data(csv.as_bytes().to_vec(), "t.csv".into(), None, true, true)
                    .unwrap();
            }),
        ),
        (
            "import_moneymoney_database",
            Box::new(|v| {
                use crate::importers::moneymoney_db::tests::{PW, fake_db, options_from};
                let path = fake_db();
                let p = v
                    .preview_moneymoney_database(path.clone(), PW.into(), None)
                    .unwrap();
                v.import_moneymoney_database(path, PW.into(), options_from(&p, false))
                    .unwrap();
            }),
        ),
        (
            "create_manual_loan",
            Box::new(|v| {
                v.create_manual_loan(crate::loans::LoanSetup {
                    name: "Kredit".into(),
                    original_cents: None,
                    anchor_date: "2026-01-01".into(),
                    anchor_balance_cents: 100_000,
                    interest_rate_ppm: None,
                    match_expr: String::new(),
                })
                .unwrap();
            }),
        ),
        (
            "add_fints_connection",
            Box::new(|v| {
                v.add_fints_connection(
                    "87654321".into(),
                    "https://fints.example.com/x".into(),
                    "Bank".into(),
                    "me".into(),
                    String::new(),
                )
                .unwrap();
            }),
        ),
        (
            "add_enable_banking_connection",
            Box::new(|v| {
                v.add_enable_banking_connection(
                    "N26".into(),
                    "DE".into(),
                    "N26".into(),
                    "me".into(),
                )
                .unwrap();
            }),
        ),
    ];
    for (name, op) in ops {
        // older stamps, so that an edit in the same millisecond still counts
        exec(
            &v,
            "UPDATE transactions SET category_ms = min(category_ms, 1), note_ms = min(note_ms, 1),
                 checked_ms = min(checked_ms, 1), text_ms = min(text_ms, 1), splits_ms = min(splits_ms, 1);
             UPDATE categories SET name_ms = min(name_ms, 1), parent_ms = min(parent_ms, 1),
                 symbol_ms = min(symbol_ms, 1), color_ms = min(color_ms, 1),
                 budget_ms = min(budget_ms, 1), order_ms = min(order_ms, 1);
             UPDATE rules SET updated_ms = min(updated_ms, 1);
             UPDATE accounts SET created_ms = min(created_ms, 1);
             UPDATE bank_connections SET created_ms = min(created_ms, 1);",
        );
        let before = stamp_sum(&v);
        op(&v);
        assert!(
            stamp_sum(&v) > before,
            "{name} changed nothing a merge would see"
        );
    }
}

#[test]
fn twin_merge_leaves_a_tombstone_for_the_moneymoney_key() {
    for a_first in [true, false] {
        let dir = temp_dir("twin-key");
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        let csv = "Datum;Name;Verwendungszweck;Betrag;Kategorie;Notiz\n10.05.2026;REWE Markt;Einkauf;-12,50;;wichtig\n";
        let acc = a
            .import_moneymoney_data(csv.as_bytes().to_vec(), "t.csv".into(), None, true, true)
            .unwrap()
            .account_id;
        // B holds the import row, then fetches the bank's copy itself
        merge(&b, &a);
        for v in [&a, &b] {
            exec(
                v,
                "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
                 SELECT id, 'f1', '2026-05-10', -1250, 'REWE', 'Einkauf' FROM accounts;",
            );
        }
        // A repairs the duplicate
        let bank_id = n(
            &a,
            &format!("SELECT id FROM transactions WHERE account_id = {acc} AND external_id = 'f1'"),
        );
        assert!(
            crate::importers::moneymoney_import::merge_synced_twin(
                &a.db().unwrap(),
                bank_id,
                "2026-05-10",
                -1250,
                "",
                "REWE",
                "Einkauf"
            )
            .unwrap()
        );
        if a_first {
            both_ways(&a, &b);
        } else {
            both_ways(&b, &a);
        }
        for v in [&a, &b] {
            assert_eq!(
                text(
                    v,
                    "SELECT external_id || ':' || note FROM transactions WHERE deleted_ms IS NULL"
                ),
                "f1:wichtig"
            );
        }
    }
}

#[test]
fn loan_links_skip_deleted_bookings_and_match_by_key() {
    let dir = temp_dir("loan-links");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    for v in [&a, &b] {
        shared_account(v);
        exec(
            v,
            "INSERT INTO accounts(id, group_id, external_ref, name) VALUES (2, 1, 'L1', 'Loan');
             INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents, import_fp)
                 VALUES (1, 1, 'mm-F-0', '2026-01-01', -300, 'F'),
                        (2, 1, 'mm-F-1', '2026-01-01', -300, 'F'),
                        (3, 1, 'e3', '2026-01-02', -100, '');",
        );
    }
    exec(
        &a,
        "INSERT INTO loan_links(transaction_id, loan_account_id, source)
             VALUES (2, 2, 'manual'), (3, 2, 'manual');",
    );
    exec(&b, "UPDATE transactions SET deleted_ms = 5 WHERE id = 3;");
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(
            text(
                v,
                "SELECT group_concat(t.external_id) FROM loan_links l
                 JOIN transactions t ON t.id = l.transaction_id"
            ),
            "mm-F-1"
        );
    }
}

/// #1591: the #998 mark "state unknown" goes with the archive state. A device that gets a
/// repaired account by merge gets the mark too (its next import gives the account MoneyMoney's
/// state); a choice made there later ends the mark on every device.
#[test]
fn the_repair_mark_travels_with_the_archive_state() {
    use crate::importers::moneymoney_db::archive_unknown;
    let tmp = crate::test_support::TempDir::new("archive-note");
    let dir = tmp.path();
    let (a, b) = (open(dir, "a.db"), open(dir, "b.db"));
    // what step 38 leaves on A: active, stamped just after the import's archive, marked;
    // B has never seen the account
    exec(
        &a,
        "INSERT INTO account_groups(id, name) VALUES (1, 'G');
         INSERT INTO accounts(id, group_id, external_ref, name, archived_ms, archive_unknown)
             VALUES (1, 1, 'moneymoney-db:1:abcd', 'Karte', 1790001000124, 1);",
    );
    fill_missing_uuids(&a.db().unwrap()).unwrap();
    both_ways(&a, &b);
    let karte = n(&b, "SELECT id FROM accounts WHERE name = 'Karte'");
    assert_eq!(archive_unknown(&b.db().unwrap()).unwrap(), vec![karte]);
    // archived and reactivated on B: stays active, A's mark ends too
    b.set_account_archived(karte, true).unwrap();
    b.set_account_archived(karte, false).unwrap();
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert!(archive_unknown(&v.db().unwrap()).unwrap().is_empty());
    }
    assert_eq!(
        n(
            &a,
            "SELECT archived_unix IS NULL FROM accounts WHERE id = 1"
        ),
        1
    );
}

/// #998: step 38 stamps its reactivation one millisecond after the wrong archive, so two devices
/// that repaired the same account carry the same stamp and keep their marks, while a choice made
/// later on another device still wins over the repair.
#[test]
fn repairs_of_one_account_agree_and_a_later_choice_wins() {
    use crate::importers::moneymoney_db::archive_unknown;
    let tmp = crate::test_support::TempDir::new("archive-repair");
    let dir = tmp.path();
    let (a, b) = (open(dir, "a.db"), open(dir, "b.db"));
    for v in [&a, &b] {
        // what step 38 leaves: active, stamped just after the import's archive, marked
        exec(
            v,
            "INSERT INTO account_groups(id, name) VALUES (1, 'G');
             INSERT INTO accounts(id, group_id, external_ref, name, archived_ms, archive_unknown)
                 VALUES (1, 1, 'moneymoney-db:1:abcd', 'Karte', 1790001000124, 1);",
        );
        fill_missing_uuids(&v.db().unwrap()).unwrap();
    }
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(archive_unknown(&v.db().unwrap()).unwrap(), vec![1]);
    }
    // archived on B later: A takes it over, mark included
    b.set_account_archived(1, true).unwrap();
    both_ways(&a, &b);
    assert!(archive_unknown(&a.db().unwrap()).unwrap().is_empty());
    assert_eq!(
        n(
            &a,
            "SELECT archived_unix IS NOT NULL FROM accounts WHERE id = 1"
        ),
        1
    );
}

/// #998 review: two known archive states with one stamp (an explicit choice that happens to
/// carry the stamp of an import's resolution) end alike in both directions: archived wins.
#[test]
fn equal_archive_stamps_end_alike_on_both_devices() {
    let tmp = crate::test_support::TempDir::new("archive-tie");
    let dir = tmp.path();
    let (a, b) = (open(dir, "a.db"), open(dir, "b.db"));
    for (v, unix) in [(&a, "NULL"), (&b, "1790001000")] {
        exec(
            v,
            &format!(
                "INSERT INTO account_groups(id, name) VALUES (1, 'G');
                 INSERT INTO accounts(id, group_id, external_ref, name, archived_unix, archived_ms)
                     VALUES (1, 1, 'moneymoney-db:1:abcd', 'Karte', {unix}, 1790001000125);"
            ),
        );
        fill_missing_uuids(&v.db().unwrap()).unwrap();
    }
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(
            n(
                v,
                "SELECT IFNULL(archived_unix, 0) FROM accounts WHERE id = 1"
            ),
            1790001000
        );
    }
}

/// A archived and deleted account A1; B took that over and then got A1 again
/// from the bank (revive). Both end with A1 live, unarchived and in totals.
#[test]
fn revived_account_is_unarchived_on_both_vaults() {
    for a_first in [true, false] {
        let (a, b) = bank_pair("acc-unarchive");
        let a1 = n(&a, "SELECT id FROM accounts WHERE external_ref = 'A1'");
        a.set_account_archived(a1, true).unwrap();
        a.delete_account(a1).unwrap();
        exec(
            &a,
            "UPDATE accounts SET archived_ms = 5 WHERE external_ref = 'A1';
             UPDATE transactions SET deleted_ms = 20 WHERE deleted_ms IS NOT NULL;
             UPDATE accounts SET deleted_ms = 20 WHERE deleted_ms IS NOT NULL;",
        );
        merge(&b, &a);
        let b1 = n(&b, "SELECT id FROM accounts WHERE external_ref = 'A1'");
        revive_account_if_deleted(&b.db().unwrap(), b1).unwrap();
        if a_first {
            both_ways(&a, &b);
        } else {
            both_ways(&b, &a);
        }
        for v in [&a, &b] {
            assert_eq!(
                n(
                    v,
                    "SELECT count(*) FROM accounts
                     WHERE external_ref = 'A1' AND deleted_ms IS NULL AND archived_unix IS NULL"
                ),
                1
            );
            let acc = v
                .list_accounts()
                .unwrap()
                .into_iter()
                .find(|x| x.name == "A1")
                .expect("A1 listed");
            assert!(acc.in_total);
        }
        assert_zero(&merge(&a, &b));
        assert_zero(&merge(&b, &a));
    }
}

// ------------------------------------------------------- MoneyMoney twins

const MM_GIRO: &str = "moneymoney-db:5:4de55d4e";
const GIRO_IBAN: &str = "DE53200411110102211000";

/// Account `ext` on the bank login `c` with the IBAN above and one booking
/// per external id (`mm-` ids carry their import fingerprint).
fn giro(v: &Vault, c: i64, ext: &str, bookings: &[&str]) -> i64 {
    let db = v.db().unwrap();
    db.execute_batch("INSERT OR IGNORE INTO account_groups(id, name) VALUES (1, 'G')")
        .unwrap();
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, iban, account_number, currency, kind)
         VALUES (?1, 1, ?2, 'Girokonto', ?3, '102211000', 'EUR', 'checking')",
        params![c, ext, GIRO_IBAN],
    )
    .unwrap();
    let id = db.last_insert_rowid();
    for (i, b) in bookings.iter().enumerate() {
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, import_fp)
             VALUES (?1, ?2, '2026-01-01', ?3, ?4)",
            params![id, b, -100 - i as i64, b.strip_prefix("mm-").unwrap_or("")],
        )
        .unwrap();
    }
    id
}

/// #1463 review: a securities transaction paid from the twin's booking
/// points at the bank account's copy once the settlement account is folded.
#[test]
fn folding_a_settlement_twin_moves_the_cash_links() {
    let dir = temp_dir("twin-cash-link");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    let twin = giro(&v, c, MM_GIRO, &["mm-1", "mm-2"]);
    let bank = giro(&v, c, "API1", &["mm-1", "mm-2", "b1"]);
    let paid = n(
        &v,
        &format!("SELECT id FROM transactions WHERE account_id = {twin} AND external_id = 'mm-1'"),
    );
    exec(
        &v,
        &format!(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind)
             VALUES ({c}, 1, 'depot:1', 'Depot', 'EUR', 'brokerage');
             INSERT INTO security_transactions(account_id, external_id, booking_date, cash_transaction_id)
             VALUES (last_insert_rowid(), 'st-1', '2026-01-01', {paid})"
        ),
    );
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        n(
            &v,
            "SELECT t.account_id FROM security_transactions s JOIN transactions t ON t.id = s.cash_transaction_id"
        ),
        bank
    );
}

fn comdirect(v: &Vault) -> i64 {
    v.add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap()
}

/// external_id:note:checked of the live bookings, sorted.
fn live_bookings(v: &Vault) -> String {
    let db = v.db().unwrap();
    let mut st = db
        .prepare(
            "SELECT external_id || ':' || note || ':' || checked FROM transactions
              WHERE deleted_ms IS NULL ORDER BY external_id",
        )
        .unwrap();
    let rows: Vec<String> = st
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    rows.join(" ")
}

/// A MoneyMoney account that a bank fetch took over on one device came back
/// from another device as a second account (same login, IBAN and MoneyMoney
/// bookings). Opening the vault folds it into the bank account: shared
/// bookings once, the newer edit wins, bookings only the twin has move over.
#[test]
fn moneymoney_twin_of_a_bank_account_is_folded_on_open() {
    let dir = temp_dir("twin-fold");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    let bank = giro(&v, c, "API1", &["mm-1", "mm-2", "b1"]);
    let twin = giro(&v, c, MM_GIRO, &["mm-1", "mm-2", "mm-3"]);
    exec(
        &v,
        &format!(
            "UPDATE transactions SET checked = 1, checked_ms = 5 WHERE account_id = {bank} AND external_id = 'mm-1'"
        ),
    );
    exec(
        &v,
        &format!(
            "UPDATE transactions SET note = 'Miete', note_ms = 9 WHERE account_id = {twin} AND external_id = 'mm-2'"
        ),
    );
    exec(
        &v,
        &format!("UPDATE accounts SET note = 'Haushalt', note_ms = 7 WHERE id = {twin}"),
    );
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        n(&v, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
        1
    );
    assert_eq!(
        text(&v, &format!("SELECT note FROM accounts WHERE id = {bank}")),
        "Haushalt",
        "the account note goes with the twin's bookings"
    );
    assert_eq!(
        n(
            &v,
            &format!("SELECT deleted_ms > 0 FROM accounts WHERE id = {twin}")
        ),
        1
    );
    assert_eq!(live_bookings(&v), "b1::0 mm-1::1 mm-2:Miete:0 mm-3::0");
    assert_eq!(
        n(
            &v,
            &format!(
                "SELECT count(DISTINCT account_id) FROM transactions WHERE deleted_ms IS NULL AND account_id = {bank}"
            )
        ),
        1
    );
}

/// #2607 review: an IBAN typed into the bank account (the bank sends none) keeps
/// the MoneyMoney account without IBAN its twin: number, kind and bookings decide.
#[test]
fn a_typed_iban_keeps_the_moneymoney_twin_a_twin() {
    let dir = temp_dir("twin-typed-iban");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    let bank = giro(&v, c, "API1", &["mm-1", "mm-2", "b1"]);
    giro(&v, c, MM_GIRO, &["mm-1", "mm-2", "mm-3"]);
    exec(
        &v,
        &format!(
            "UPDATE accounts SET iban = '';
             UPDATE accounts SET iban = '{GIRO_IBAN}', iban_ms = 5 WHERE id = {bank};"
        ),
    );
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        n(&v, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
        1
    );
    assert_eq!(
        text(
            &v,
            &format!("SELECT iban FROM accounts WHERE id = {bank} AND deleted_ms IS NULL")
        ),
        GIRO_IBAN,
        "the bank account stays, with the IBAN"
    );
}

/// Issue #94: MoneyMoney keeps a closed account with the same IBAN. Without
/// shared bookings it is a different account and stays.
#[test]
fn moneymoney_account_with_same_iban_but_other_bookings_stays() {
    let dir = temp_dir("twin-keep");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    giro(&v, c, "API1", &["b1", "mm-1"]);
    giro(&v, c, "moneymoney-db:7:4de55d4e", &["mm-9"]);
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        n(&v, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
        2
    );
    assert_eq!(live_bookings(&v), "b1::0 mm-1::0 mm-9::0");
}

/// A depot twin has no IBAN and no bookings: same kind, number and name.
#[test]
fn empty_depot_twin_is_folded() {
    let dir = temp_dir("twin-depot");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    exec(&v, "INSERT INTO account_groups(id, name) VALUES (1, 'G')");
    for ext in ["depot:E5AA", "moneymoney-db:22:4de55d4e"] {
        v.db()
            .unwrap()
            .execute(
                "INSERT INTO accounts(connection_id, group_id, external_ref, name, account_number, currency, kind)
                 VALUES (?1, 1, ?2, 'Depot', '102211000', 'EUR', 'brokerage')",
                params![c, ext],
            )
            .unwrap();
    }
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        text(
            &v,
            "SELECT group_concat(external_ref) FROM accounts WHERE deleted_ms IS NULL"
        ),
        "depot:E5AA"
    );
}

/// A depot „Abrufweg umstellen“ marked (REST, number without sub-account)
/// next to the one the first FinTS fetch added (number + `00`).
fn switched_depot_pair(v: &Vault, bank_number: &str) {
    let c = comdirect(v);
    exec(v, "INSERT INTO account_groups(id, name) VALUES (1, 'G')");
    for (ext, number) in [
        ("moneymoney-db:switch:E5AA", "1022110"),
        ("102211000-Depot", bank_number),
    ] {
        v.db()
            .unwrap()
            .execute(
                "INSERT INTO accounts(connection_id, group_id, external_ref, name, account_number, currency, kind)
                 VALUES (?1, 1, ?2, 'Depot', ?3, 'EUR', 'brokerage')",
                params![c, ext, number],
            )
            .unwrap();
    }
}

#[test]
fn switched_depot_is_folded_into_the_fints_depot() {
    let dir = temp_dir("twin-switched-depot");
    let v = open(&dir, "a.db");
    switched_depot_pair(&v, "102211000");
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        text(
            &v,
            "SELECT group_concat(external_ref) FROM accounts WHERE deleted_ms IS NULL"
        ),
        "102211000-Depot"
    );
}

/// The two ways may name the depot differently: with most bookings shared
/// it is still folded.
#[test]
fn switched_depot_with_another_name_and_shared_bookings_is_folded() {
    let dir = temp_dir("twin-switched-depot-name");
    let v = open(&dir, "a.db");
    switched_depot_pair(&v, "102211000");
    exec(
        &v,
        "UPDATE accounts SET name = 'Depot 102211000' WHERE external_ref = '102211000-Depot'",
    );
    exec(
        &v,
        "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
         SELECT id, 'div-1', '2026-11-01', 1200, 'X', 'Dividende' FROM accounts",
    );
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        text(
            &v,
            "SELECT group_concat(external_ref) FROM accounts WHERE deleted_ms IS NULL"
        ),
        "102211000-Depot"
    );
}

/// Without bookings only the name tells: another name stays apart.
#[test]
fn empty_switched_depot_with_another_name_stays() {
    let dir = temp_dir("twin-switched-depot-empty-name");
    let v = open(&dir, "a.db");
    switched_depot_pair(&v, "102211000");
    exec(
        &v,
        "UPDATE accounts SET name = 'Depot 102211000' WHERE external_ref = '102211000-Depot'",
    );
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        n(&v, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
        2
    );
}

#[test]
fn switched_depot_with_another_number_stays() {
    let dir = temp_dir("twin-switched-depot-other");
    let v = open(&dir, "a.db");
    switched_depot_pair(&v, "102211100");
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        n(&v, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
        2
    );
}

fn ffb_login(v: &Vault, login: &str) -> i64 {
    v.add_bank_connection(ConnectorKind::Ffb, String::new(), login.into())
        .unwrap()
}

fn depot(v: &Vault, c: i64, ext: &str, name: &str) {
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, account_number, currency, kind)
             VALUES (?1, 1, ?2, ?3, '1000000001', 'EUR', 'brokerage')",
            params![c, ext, name],
        )
        .unwrap();
}

fn live_refs(v: &Vault) -> String {
    text(
        v,
        "SELECT group_concat(external_ref) FROM accounts WHERE deleted_ms IS NULL",
    )
}

/// MoneyMoney writes "FFB-Fondsdepot", the connector "FFB Fondsdepot", and
/// the import may sit on another login of the same bank.
#[test]
fn depot_twin_with_other_punctuation_or_login_is_folded() {
    for second_login in [false, true] {
        let dir = temp_dir(if second_login { "depot-b" } else { "depot-a" });
        let v = open(&dir, "a.db");
        exec(&v, "INSERT INTO account_groups(id, name) VALUES (1, 'G')");
        let bank = ffb_login(&v, "login-a");
        let imported = if second_login {
            ffb_login(&v, "login-b")
        } else {
            bank
        };
        depot(&v, bank, "ffb:depot:1000000001", "FFB Fondsdepot");
        depot(&v, imported, "moneymoney-db:22:4de55d4e", "FFB-Fondsdepot");
        drop(v);
        let v = open(&dir, "a.db");
        assert_eq!(live_refs(&v), "ffb:depot:1000000001");
    }
}

/// The MoneyMoney depot was imported without a login: number, name and bank
/// identify it, as long as only one bank depot fits.
#[test]
fn unlinked_depot_twin_is_folded_when_unambiguous() {
    for (case, mm_bank, folded) in [
        ("unlinked-a", "FIL Fondsbank GmbH", true),
        ("unlinked-b", "FIL Fondsbank GmbH", false),
        ("unlinked-c", "Andere Bank AG", false),
    ] {
        let second_bank_depot = case == "unlinked-b";
        let dir = temp_dir(case);
        let v = open(&dir, "a.db");
        exec(&v, "INSERT INTO account_groups(id, name) VALUES (1, 'G')");
        let bank = ffb_login(&v, "login-a");
        depot(&v, bank, "ffb:depot:1000000001", "FFB Fondsdepot");
        if second_bank_depot {
            let other = ffb_login(&v, "login-b");
            depot(&v, other, "ffb:depot:x", "FFB Fondsdepot");
        }
        v.db()
            .unwrap()
            .execute(
                "INSERT INTO accounts(connection_id, group_id, external_ref, name, bank_name, account_number, currency, kind)
                 VALUES (NULL, 1, 'moneymoney-db:22:4de55d4e', 'FFB-Fondsdepot', ?1, '1000000001', 'EUR', 'brokerage')",
                [mm_bank],
            )
            .unwrap();
        exec(
            &v,
            "UPDATE accounts SET bank_name = 'FFB (FIL Fondsbank)' WHERE external_ref LIKE 'ffb:%'",
        );
        drop(v);
        let v = open(&dir, "a.db");
        let mm_live = text(
            &v,
            "SELECT CAST(count(*) AS TEXT) FROM accounts
              WHERE external_ref LIKE 'moneymoney-db:%' AND deleted_ms IS NULL",
        );
        assert_eq!(mm_live, if folded { "0" } else { "1" }, "{case}");
    }
}

#[test]
fn depot_with_another_name_or_connector_stays() {
    let dir = temp_dir("depot-other");
    let v = open(&dir, "a.db");
    exec(&v, "INSERT INTO account_groups(id, name) VALUES (1, 'G')");
    let bank = ffb_login(&v, "login-a");
    let other = comdirect(&v);
    depot(&v, bank, "ffb:depot:1000000001", "FFB Fondsdepot");
    depot(&v, bank, "moneymoney-db:22:aaaaaaaa", "Altersvorsorge");
    depot(&v, other, "moneymoney-db:23:bbbbbbbb", "FFB Fondsdepot");
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        text(
            &v,
            "SELECT CAST(count(*) AS TEXT) FROM accounts WHERE deleted_ms IS NULL"
        ),
        "3"
    );
}

/// B never fetched: it still holds the MoneyMoney account that A's fetch
/// took over. The merge maps the two onto each other instead of adding the
/// bank account a second time, and both devices converge on the bank's key.
#[test]
fn merge_matches_the_moneymoney_account_a_fetch_took_over() {
    let dir = temp_dir("twin-merge");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let c = comdirect(&a);
    giro(&a, c, MM_GIRO, &["mm-1", "mm-2"]);
    exec(&a, "UPDATE bank_connections SET created_ms = 1");
    exec(&a, "UPDATE accounts SET created_ms = 1");
    both_ways(&a, &b);
    let mut acc = remote_account("API1");
    acc.iban = GIRO_IBAN.into();
    let fetch = crate::connectors::FetchResult {
        accounts: vec![acc],
        transactions: vec![remote_tx("API1", "b1")],
        ..Default::default()
    };
    crate::connectors::store_fetch(&a, ConnectorKind::Comdirect, c, fetch).unwrap();
    assert_eq!(text(&a, "SELECT external_ref FROM accounts"), "API1");
    exec(
        &b,
        "UPDATE transactions SET note = 'Miete', note_ms = 9 WHERE external_id = 'mm-2'",
    );
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(
            text(
                v,
                "SELECT group_concat(external_ref) FROM accounts WHERE deleted_ms IS NULL"
            ),
            "API1"
        );
        assert_eq!(live_bookings(v), "b1::0 mm-1::0 mm-2:Miete:0");
    }
}

/// A folded first (its twin has the lower id), B still has only the
/// MoneyMoney account with a booking of its own. B takes over the bank key
/// before A's tombstone for the MoneyMoney key arrives, so nothing is lost.
#[test]
fn folded_twin_tombstone_does_not_delete_the_other_devices_account() {
    let dir = temp_dir("twin-tomb");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let ca = comdirect(&a);
    let cb = comdirect(&b);
    giro(&a, ca, MM_GIRO, &["mm-1", "mm-2"]);
    giro(&a, ca, "API1", &["mm-1", "mm-2", "b1"]);
    giro(&b, cb, MM_GIRO, &["mm-1", "mm-2", "mm-4"]);
    for v in [&a, &b] {
        exec(v, "UPDATE bank_connections SET created_ms = 1");
        exec(v, "UPDATE accounts SET created_ms = 1");
    }
    drop(a);
    let a = open(&dir, "a.db");
    assert_eq!(
        n(&a, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
        1
    );
    merge(&b, &a);
    assert_eq!(
        text(
            &b,
            "SELECT group_concat(external_ref) FROM accounts WHERE deleted_ms IS NULL"
        ),
        "API1"
    );
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(live_bookings(v), "b1::0 mm-1::0 mm-2::0 mm-4::0");
    }
}

/// #980 review: a note edited on the twin by a device that hadn't folded it
/// yet reaches the bank account the twin was folded into here.
#[test]
fn note_on_an_already_folded_twin_reaches_the_bank_account() {
    let dir = temp_dir("twin-note");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let ca = comdirect(&a);
    let cb = comdirect(&b);
    giro(&a, ca, MM_GIRO, &["mm-1", "mm-2"]);
    let bank = giro(&a, ca, "API1", &["mm-1", "mm-2", "b1"]);
    let twin = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]);
    for v in [&a, &b] {
        exec(v, "UPDATE bank_connections SET created_ms = 1");
        exec(v, "UPDATE accounts SET created_ms = 1");
    }
    drop(a);
    let a = open(&dir, "a.db");
    b.set_account_note(twin, "Haushalt".into()).unwrap();
    merge(&a, &b);
    assert_eq!(
        text(&a, &format!("SELECT note FROM accounts WHERE id = {bank}")),
        "Haushalt"
    );
}

/// #4314: an unclear standing order sent from the twin goes to the bank account with it, on the
/// device that folds it and from one that hadn't folded it yet.
#[test]
fn an_unclear_standing_order_of_a_twin_goes_to_the_bank_account() {
    let dir = temp_dir("twin-standing-order");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let (ca, cb) = (comdirect(&a), comdirect(&b));
    let twin_a = giro(&a, ca, MM_GIRO, &["mm-1", "mm-2"]);
    let bank = giro(&a, ca, "API1", &["mm-1", "mm-2", "b1"]);
    let twin_b = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]);
    for (v, twin, id) in [(&a, twin_a, "a"), (&b, twin_b, "b")] {
        exec(v, "UPDATE bank_connections SET created_ms = 1");
        exec(v, "UPDATE accounts SET created_ms = 1");
        let note = r#"{"state":"open","order":{"sent_ms":1,"recipient_name":"Muster","recipient_iban":"DE89370400440532013000","amount_cents":100,"purpose":"Miete","first_date":"2099-01-01","last_date":null,"time_unit":"M","interval":1,"exec_day":1}}"#;
        v.set_setting(format!("standing_order.unclear.{twin}.{id}"), note.into())
            .unwrap();
    }
    drop(a);
    let a = open(&dir, "a.db");
    let unclear = |v: &Vault| -> Vec<(i64, String)> {
        let open = v.list_unclear_standing_orders(vec![]).unwrap();
        open.into_iter().map(|o| (o.account_id, o.id)).collect()
    };
    assert_eq!(unclear(&a), [(bank, "a".into())], "folded here");
    merge(&a, &b);
    let both = |account: i64| [(account, "a".to_string()), (account, "b".to_string())];
    assert_eq!(unclear(&a), both(bank));
    merge(&b, &a);
    let live = n(&b, "SELECT id FROM accounts WHERE deleted_ms IS NULL");
    assert_eq!(unclear(&b), both(live));
}

/// #1467 review: like the note, a bank label set on the twin by a device that
/// hadn't folded it yet reaches the bank account the twin was folded into.
#[test]
fn bank_label_on_an_already_folded_twin_reaches_the_bank_account() {
    let dir = temp_dir("twin-label");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let ca = comdirect(&a);
    let cb = comdirect(&b);
    giro(&a, ca, MM_GIRO, &["mm-1", "mm-2"]);
    let bank = giro(&a, ca, "API1", &["mm-1", "mm-2", "b1"]);
    let twin = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]);
    for v in [&a, &b] {
        exec(v, "UPDATE bank_connections SET created_ms = 1");
        exec(v, "UPDATE accounts SET created_ms = 1");
    }
    drop(a);
    let a = open(&dir, "a.db");
    b.set_account_bank_label(twin, Some("Haushalt".into()))
        .unwrap();
    merge(&a, &b);
    assert_eq!(
        text(
            &a,
            &format!("SELECT bank_label FROM accounts WHERE id = {bank}")
        ),
        "Haushalt"
    );
}

/// #1474 review: a label set on a twin that is still live goes with it when
/// it is folded, like its note.
#[test]
fn bank_label_of_a_twin_goes_with_the_fold() {
    let dir = temp_dir("twin-label-fold");
    let a = open(&dir, "a.db");
    let ca = comdirect(&a);
    let twin = giro(&a, ca, MM_GIRO, &["mm-1", "mm-2"]);
    let bank = giro(&a, ca, "API1", &["mm-1", "mm-2", "b1"]);
    a.set_account_bank_label(twin, Some("Haushalt".into()))
        .unwrap();
    drop(a);
    let a = open(&dir, "a.db");
    assert_eq!(
        n(
            &a,
            &format!("SELECT deleted_ms IS NOT NULL FROM accounts WHERE id = {twin}")
        ),
        1,
        "the twin is folded"
    );
    assert_eq!(
        text(
            &a,
            &format!("SELECT bank_label FROM accounts WHERE id = {bank}")
        ),
        "Haushalt"
    );
}

/// Kind, owner and whether both carry a stamp, of account `id`.
fn kind_owner(v: &Vault, id: i64) -> String {
    text(
        v,
        &format!(
            "SELECT kind || ':' || owner || ':' || (kind_ms > 0 AND owner_ms > 0)
               FROM accounts WHERE id = {id}"
        ),
    )
}

/// #2164 review: a kind and owner picked on a twin that is still live go with
/// it when it is folded, like its note.
#[test]
fn kind_and_owner_of_a_twin_go_with_the_fold() {
    let dir = temp_dir("twin-kind-fold");
    let a = open(&dir, "a.db");
    let ca = comdirect(&a);
    let twin = giro(&a, ca, MM_GIRO, &["mm-1", "mm-2"]);
    a.set_account_kind(twin, crate::models::AccountKind::Savings)
        .unwrap();
    a.set_account_owner(twin, "Anna".into()).unwrap();
    let bank = giro(&a, ca, "API1", &["mm-1", "mm-2", "b1"]);
    drop(a);
    let a = open(&dir, "a.db");
    assert_eq!(
        n(
            &a,
            &format!("SELECT deleted_ms IS NOT NULL FROM accounts WHERE id = {twin}")
        ),
        1,
        "the twin is folded"
    );
    assert_eq!(kind_owner(&a, bank), "savings:Anna:1");
}

/// #2164 review: a kind and owner set on the twin by a device that hadn't
/// folded it yet reach the bank account the twin was folded into here; a newer
/// edit on the bank account stays.
#[test]
fn kind_and_owner_on_an_already_folded_twin_reach_the_bank_account() {
    let dir = temp_dir("twin-kind");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let ca = comdirect(&a);
    let cb = comdirect(&b);
    giro(&a, ca, MM_GIRO, &["mm-1", "mm-2"]);
    let bank = giro(&a, ca, "API1", &["mm-1", "mm-2", "b1"]);
    let twin = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]);
    for v in [&a, &b] {
        exec(v, "UPDATE bank_connections SET created_ms = 1");
        exec(v, "UPDATE accounts SET created_ms = 1");
    }
    drop(a);
    let a = open(&dir, "a.db");
    b.set_account_kind(twin, crate::models::AccountKind::Savings)
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    b.set_account_owner(twin, "Anna".into()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    a.set_account_owner(bank, "Ben".into()).unwrap();
    merge(&a, &b);
    assert_eq!(
        text(
            &a,
            &format!("SELECT kind || ':' || owner FROM accounts WHERE id = {bank}")
        ),
        "savings:Ben"
    );
}

/// A twin folded without an IBAN stays with its bank account after another device brought the
/// bank's IBAN for it, whether the field was empty here or typed in.
#[test]
fn an_edit_on_a_folded_twin_reaches_the_bank_account_after_its_iban_arrived() {
    for typed in [false, true] {
        let dir = temp_dir("twin-iban-arrives");
        let [a, b, c] = ["a.db", "b.db", "c.db"].map(|f| open(&dir, f));
        let [ca, cb, cc] = [&a, &b, &c].map(|v| comdirect(v));
        giro(&a, ca, MM_GIRO, &["mm-1", "mm-2"]);
        let bank = giro(&a, ca, "API1", &["mm-1", "mm-2", "b1"]);
        let twin = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]);
        giro(&c, cc, "API1", &["mm-1", "mm-2", "b1"]);
        for v in [&a, &b, &c] {
            exec(v, "UPDATE bank_connections SET created_ms = 1");
            exec(v, "UPDATE accounts SET created_ms = 1");
        }
        for v in [&a, &b] {
            exec(v, "UPDATE accounts SET iban = ''");
        }
        drop(a);
        let a = open(&dir, "a.db");
        if typed {
            a.set_account_iban(bank, "DE89370400440532013000".into())
                .unwrap();
        }
        merge(&a, &c);
        assert_eq!(
            text(&a, &format!("SELECT iban FROM accounts WHERE id = {bank}")),
            GIRO_IBAN,
            "typed: {typed}"
        );
        b.set_account_owner(twin, "Anna".into()).unwrap();
        merge(&a, &b);
        assert_eq!(
            text(&a, &format!("SELECT owner FROM accounts WHERE id = {bank}")),
            "Anna",
            "typed: {typed}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A second login holds an account with the same number: once the folded twin's bank account has
/// its IBAN too, nothing tells the two apart, and the twin's edit must not reach the other one.
#[test]
fn an_edit_on_a_folded_twin_never_reaches_the_account_of_another_login() {
    let dir = temp_dir("twin-iban-two-logins");
    let [a, b, c] = ["a.db", "b.db", "c.db"].map(|f| open(&dir, f));
    let second = a
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "second".into())
        .unwrap();
    let other = giro(&a, second, "API9", &["mm-1", "mm-2", "b1"]);
    let [ca, cb, cc] = [&a, &b, &c].map(|v| comdirect(v));
    giro(&a, ca, MM_GIRO, &["mm-1", "mm-2"]);
    let bank = giro(&a, ca, "API1", &["mm-1", "mm-2", "b1"]);
    let twin = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]);
    giro(&c, cc, "API1", &["mm-1", "mm-2", "b1"]);
    for v in [&a, &b, &c] {
        exec(v, "UPDATE bank_connections SET created_ms = 1");
        exec(v, "UPDATE accounts SET created_ms = 1");
    }
    exec(
        &a,
        &format!("UPDATE accounts SET iban = '' WHERE id <> {other}"),
    );
    exec(&b, "UPDATE accounts SET iban = ''");
    drop(a);
    let a = open(&dir, "a.db");
    merge(&a, &c);
    assert_eq!(
        text(&a, &format!("SELECT iban FROM accounts WHERE id = {bank}")),
        GIRO_IBAN
    );
    b.set_account_owner(twin, "Anna".into()).unwrap();
    merge(&a, &b);
    assert_eq!(
        text(
            &a,
            &format!("SELECT IFNULL(owner, '') FROM accounts WHERE id = {other}")
        ),
        ""
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// #2164 review: without an IBAN a twin matches its bank account by kind and
/// number. After the bank account's kind changed, a later edit of the folded
/// twin from a device that hadn't folded it yet still reaches it.
#[test]
fn an_edit_on_a_folded_twin_reaches_the_bank_account_after_a_kind_change() {
    let dir = temp_dir("twin-kind-twice");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let ca = comdirect(&a);
    let cb = comdirect(&b);
    giro(&a, ca, MM_GIRO, &["mm-1", "mm-2"]);
    let bank = giro(&a, ca, "API1", &["mm-1", "mm-2", "b1"]);
    let twin = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]);
    for v in [&a, &b] {
        exec(v, "UPDATE bank_connections SET created_ms = 1");
        exec(v, "UPDATE accounts SET created_ms = 1, iban = ''");
    }
    drop(a);
    let a = open(&dir, "a.db");
    assert_eq!(
        text(&a, &format!("SELECT iban FROM accounts WHERE id = {bank}")),
        "",
        "matched without an IBAN"
    );
    // first merge: B's kind reaches the bank account
    b.set_account_kind(twin, crate::models::AccountKind::Savings)
        .unwrap();
    merge(&a, &b);
    assert_eq!(
        text(&a, &format!("SELECT kind FROM accounts WHERE id = {bank}")),
        "savings"
    );
    // second merge: a newer owner from B still finds it
    std::thread::sleep(std::time::Duration::from_millis(5));
    b.set_account_owner(twin, "Anna".into()).unwrap();
    merge(&a, &b);
    assert_eq!(
        text(&a, &format!("SELECT owner FROM accounts WHERE id = {bank}")),
        "Anna"
    );
}

/// As above, but the bank changed the kind: the folded twin follows here too.
#[test]
fn an_edit_on_a_folded_twin_reaches_the_bank_account_after_the_bank_changed_its_kind() {
    let dir = temp_dir("twin-kind-bank");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let ca = comdirect(&a);
    let cb = comdirect(&b);
    giro(&a, ca, MM_GIRO, &["mm-1", "mm-2"]);
    let bank = giro(&a, ca, "API1", &["mm-1", "mm-2", "b1"]);
    let twin = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]);
    for v in [&a, &b] {
        exec(v, "UPDATE bank_connections SET created_ms = 1");
        exec(v, "UPDATE accounts SET created_ms = 1, iban = ''");
    }
    drop(a);
    let a = open(&dir, "a.db");
    let data = crate::connectors::FetchResult {
        accounts: vec![crate::connectors::RemoteAccount {
            external_ref: "API1".into(),
            name: "Girokonto".into(),
            owner: String::new(),
            iban: String::new(),
            account_number: "102211000".into(),
            currency: "EUR".into(),
            kind: crate::models::AccountKind::Savings,
            balance_cents: 0,
            balance_date: "2026-01-02".into(),
        }],
        ..Default::default()
    };
    crate::connectors::store_fetch(&a, ConnectorKind::Comdirect, ca, data).unwrap();
    let of_bank = |column: &str| {
        text(
            &a,
            &format!("SELECT {column} FROM accounts WHERE id = {bank}"),
        )
    };
    assert_eq!(of_bank("kind"), "savings");
    b.set_account_owner(twin, "Anna".into()).unwrap();
    merge(&a, &b);
    assert_eq!(of_bank("owner"), "Anna");
}

/// #2164 review: a depot „Abrufweg umstellen“ marked matches its bank depot by
/// the mark and the number with or without the sub-account `00`. After the
/// kind changed away from a depot, a later edit of the folded depot from a
/// device that hadn't folded it yet still reaches the bank account.
#[test]
fn an_edit_on_a_folded_switched_depot_reaches_the_bank_account_after_a_kind_change() {
    let dir = temp_dir("twin-switched-kind");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    switched_depot_pair(&a, "102211000");
    let cb = comdirect(&b);
    exec(&b, "INSERT INTO account_groups(id, name) VALUES (1, 'G')");
    b.db()
        .unwrap()
        .execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, account_number, currency, kind)
             VALUES (?1, 1, 'moneymoney-db:switch:E5AA', 'Depot', '1022110', 'EUR', 'brokerage')",
            params![cb],
        )
        .unwrap();
    let twin = b.db().unwrap().last_insert_rowid();
    for v in [&a, &b] {
        exec(v, "UPDATE bank_connections SET created_ms = 1");
        exec(v, "UPDATE accounts SET created_ms = 1");
    }
    drop(a);
    let a = open(&dir, "a.db");
    let bank = n(
        &a,
        "SELECT id FROM accounts WHERE external_ref = '102211000-Depot' AND deleted_ms IS NULL",
    );
    // first merge: B's kind reaches the bank depot
    b.set_account_kind(twin, crate::models::AccountKind::Savings)
        .unwrap();
    merge(&a, &b);
    assert_eq!(
        text(&a, &format!("SELECT kind FROM accounts WHERE id = {bank}")),
        "savings"
    );
    // second merge: a newer owner from B still finds it
    std::thread::sleep(std::time::Duration::from_millis(5));
    b.set_account_owner(twin, "Anna".into()).unwrap();
    merge(&a, &b);
    assert_eq!(
        text(&a, &format!("SELECT owner FROM accounts WHERE id = {bank}")),
        "Anna"
    );
}

/// #2164 review: a depot twin without an IBAN folded unlinked or from another
/// login of the same bank matches its bank depot only as a depot. After the
/// kind changed away from a depot, a later edit of the folded twin from a
/// device that hadn't folded it yet still reaches the bank depot.
#[test]
fn an_edit_on_an_unlinked_or_other_login_depot_twin_reaches_the_bank_after_a_kind_change() {
    for unlinked in [true, false] {
        let dir = temp_dir(if unlinked {
            "twin-kind-unlinked"
        } else {
            "twin-kind-login"
        });
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        let mut twin = 0;
        for (v, is_a) in [(&a, true), (&b, false)] {
            exec(v, "INSERT INTO account_groups(id, name) VALUES (1, 'G')");
            let bank = ffb_login(v, "login-a");
            let other = ffb_login(v, "login-b");
            if is_a {
                depot(v, bank, "ffb:depot:1000000001", "FFB Fondsdepot");
                exec(
                    v,
                    "UPDATE accounts SET bank_name = 'FFB (FIL Fondsbank)' WHERE external_ref LIKE 'ffb:%'",
                );
            }
            v.db()
                .unwrap()
                .execute(
                    "INSERT INTO accounts(connection_id, group_id, external_ref, name, bank_name, account_number, currency, kind)
                     VALUES (?1, 1, 'moneymoney-db:22:4de55d4e', 'FFB-Fondsdepot', 'FIL Fondsbank GmbH', '1000000001', 'EUR', 'brokerage')",
                    [if unlinked { None } else { Some(other) }],
                )
                .unwrap();
            if !is_a {
                twin = v.db().unwrap().last_insert_rowid();
            }
            exec(v, "UPDATE bank_connections SET created_ms = 1");
            exec(v, "UPDATE accounts SET created_ms = 1");
        }
        drop(a);
        let a = open(&dir, "a.db");
        assert_eq!(
            live_refs(&a),
            "ffb:depot:1000000001",
            "folded, unlinked {unlinked}"
        );
        let bank = n(
            &a,
            "SELECT id FROM accounts WHERE external_ref = 'ffb:depot:1000000001'",
        );
        // first merge: B's kind reaches the bank depot
        b.set_account_kind(twin, crate::models::AccountKind::Savings)
            .unwrap();
        merge(&a, &b);
        assert_eq!(
            text(&a, &format!("SELECT kind FROM accounts WHERE id = {bank}")),
            "savings",
            "unlinked {unlinked}"
        );
        // second merge: a newer owner from B still finds it
        std::thread::sleep(std::time::Duration::from_millis(5));
        b.set_account_owner(twin, "Anna".into()).unwrap();
        merge(&a, &b);
        assert_eq!(
            text(&a, &format!("SELECT owner FROM accounts WHERE id = {bank}")),
            "Anna",
            "unlinked {unlinked}"
        );
    }
}

/// Archive time, stamp and #998 mark of account `id` as `unix:ms:unknown`
/// (`-` = active).
fn archive_state(v: &Vault, id: i64) -> String {
    text(
        v,
        &format!(
            "SELECT IFNULL(archived_unix, '-') || ':' || archived_ms || ':' || archive_unknown
               FROM accounts WHERE id = {id}"
        ),
    )
}

/// #1691: folding a twin carries its archive state to the bank account by the
/// merge's rule (newer stamp; equal stamps: known over marked, then archived
/// over active), in both directions and with the #998 mark.
#[test]
fn twin_fold_passes_the_archive_state_on_like_a_merge() {
    // (case, twin, bank, bank afterwards); a state is (archived_unix, archived_ms, archive_unknown)
    for (case, twin_state, bank_state, expected) in [
        (
            "twin archived later",
            "100, 20, 0",
            "NULL, 10, 0",
            "100:20:0",
        ),
        (
            "bank archived later",
            "NULL, 10, 0",
            "100, 20, 0",
            "100:20:0",
        ),
        (
            "twin reactivated later",
            "NULL, 20, 0",
            "100, 10, 0",
            "-:20:0",
        ),
        (
            "equal stamps, known wins",
            "100, 10, 1",
            "NULL, 10, 0",
            "-:10:0",
        ),
        ("twin marked later", "NULL, 20, 1", "100, 10, 0", "-:20:1"),
    ] {
        let dir = temp_dir("twin-archive");
        let v = open(&dir, "a.db");
        let c = comdirect(&v);
        let twin = giro(&v, c, MM_GIRO, &["mm-1", "mm-2"]);
        let bank = giro(&v, c, "API1", &["mm-1", "mm-2", "b1"]);
        for (id, state) in [(twin, twin_state), (bank, bank_state)] {
            exec(
                &v,
                &format!(
                    "UPDATE accounts SET (archived_unix, archived_ms, archive_unknown) = ({state})
                      WHERE id = {id}"
                ),
            );
        }
        assert_eq!(
            super::twins::fold_twins(&v.db().unwrap()).unwrap(),
            1,
            "{case}"
        );
        assert_eq!(archive_state(&v, bank), expected, "{case}");
    }
}

/// #1691: an archive choice made on the twin by a device that hadn't folded it
/// yet reaches the bank account the twin was folded into, like the note, and
/// both devices end with the same archive state, whichever merges first.
#[test]
fn archive_on_an_already_folded_twin_reaches_the_bank_account() {
    for a_first in [true, false] {
        let dir = temp_dir("twin-archive-merge");
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        let ca = comdirect(&a);
        let cb = comdirect(&b);
        giro(&a, ca, MM_GIRO, &["mm-1", "mm-2"]);
        let bank = giro(&a, ca, "API1", &["mm-1", "mm-2", "b1"]);
        let twin = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]);
        for v in [&a, &b] {
            exec(v, "UPDATE bank_connections SET created_ms = 1");
            exec(v, "UPDATE accounts SET created_ms = 1");
        }
        drop(a);
        let a = open(&dir, "a.db");
        assert_eq!(archive_state(&a, bank), "-:0:0", "folded, still active");
        b.set_account_archived(twin, true).unwrap();
        let chosen = archive_state(&b, twin);
        if a_first {
            merge(&a, &b);
            assert_eq!(archive_state(&a, bank), chosen);
            merge(&b, &a);
        } else {
            merge(&b, &a);
            merge(&a, &b);
        }
        for v in [&a, &b] {
            let live = n(v, "SELECT id FROM accounts WHERE deleted_ms IS NULL");
            assert_eq!(archive_state(v, live), chosen, "a_first: {a_first}");
        }
    }
}

/// #1691 review: a device that gets a folded pair by merge (both accounts new
/// there) passes the twin's archive state on after the bank's own is written,
/// whichever of the two rows comes first; a newer bank state stays.
#[test]
fn folded_pair_new_on_a_device_gets_the_twin_archive_state() {
    for twin_first in [true, false] {
        for (bank_state, expected) in [("NULL, 10, 0", "100:20:0"), ("NULL, 30, 0", "-:30:0")] {
            let dir = temp_dir("twin-archive-new");
            let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
            let cb = comdirect(&b);
            let (twin, bank) = if twin_first {
                let twin = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]);
                (twin, giro(&b, cb, "API1", &["mm-1", "mm-2", "b1"]))
            } else {
                let bank = giro(&b, cb, "API1", &["mm-1", "mm-2", "b1"]);
                (giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]), bank)
            };
            assert_eq!(super::twins::fold_twins(&b.db().unwrap()).unwrap(), 1);
            // what a fold before #1691 left: the twin's archive state stayed behind
            exec(
                &b,
                &format!(
                    "UPDATE accounts SET (archived_unix, archived_ms, archive_unknown) = (100, 20, 0)
                      WHERE id = {twin};
                     UPDATE accounts SET (archived_unix, archived_ms, archive_unknown) = ({bank_state})
                      WHERE id = {bank};"
                ),
            );
            merge(&a, &b);
            merge(&b, &a);
            for v in [&a, &b] {
                let live = n(v, "SELECT id FROM accounts WHERE deleted_ms IS NULL");
                assert_eq!(
                    archive_state(v, live),
                    expected,
                    "twin_first: {twin_first}, bank: {bank_state}"
                );
            }
        }
    }
}

#[test]
fn twin_refund_links_use_the_exact_booking_map_and_full_row_collision_rank() {
    for tombstone_wins in [false, true] {
        let dir = temp_dir("twin-refund");
        let v = open(&dir, "a.db");
        let c = comdirect(&v);
        let twin = giro(&v, c, MM_GIRO, &["mm-1", "mm-2"]);
        let bank = giro(&v, c, "API1", &["mm-1", "mm-2", "bank-only"]);
        let refund = n(
            &v,
            &format!(
                "SELECT id FROM transactions WHERE account_id={bank} AND external_id='bank-only'"
            ),
        );
        let source = n(
            &v,
            &format!("SELECT id FROM transactions WHERE account_id={twin} AND external_id='mm-1'"),
        );
        let destination = n(
            &v,
            &format!("SELECT id FROM transactions WHERE account_id={bank} AND external_id='mm-1'"),
        );
        exec(
            &v,
            &format!("UPDATE transactions SET external_id='bank-stable-id' WHERE id={destination}"),
        );
        exec(
            &v,
            &format!("UPDATE transactions SET amount_cents=100 WHERE id={refund}"),
        );
        v.link_refund(refund, String::new(), source, String::new())
            .unwrap();
        exec(
            &v,
            &format!(
                "UPDATE refund_links SET created_ms=20,changed_ms=50 WHERE original_id={source}"
            ),
        );
        // The destination key loses by rank, not by being the row already on the bank.
        exec(&v,&format!("INSERT INTO refund_links(refund_id,refund_part,original_id,original_part,refund_cents,original_cents,created_ms,changed_ms,deleted_ms)
            VALUES ({refund},'',{destination},'',100,-100,10,50,{})",if tombstone_wins{"50"}else{"NULL"}));
        let cached = {
            let db = v.db().unwrap();
            v.refund_projection(&db).unwrap()
        };
        {
            let db = v.db().unwrap();
            assert_eq!(super::twins::fold_twins(&db).unwrap(), 1);
        }
        let db = v.db().unwrap();
        assert!(!Arc::ptr_eq(&cached, &v.refund_projection(&db).unwrap()));
        drop(db);
        assert_eq!(
            n(
                &v,
                &format!("SELECT COUNT(*) FROM refund_links WHERE original_id={source}")
            ),
            0
        );
        assert_eq!(n(&v, "SELECT COUNT(*) FROM refund_links"), 1);
        assert_eq!(n(&v, "SELECT original_id FROM refund_links"), destination);
        assert_eq!(
            n(&v, "SELECT created_ms FROM refund_links"),
            if tombstone_wins { 10 } else { 20 }
        );
        assert_eq!(
            v.refund_links(refund).unwrap().len(),
            usize::from(!tombstone_wins)
        );
    }
}

/// #1662: a fold merges the twin's category like a device merge; next to the bank copy's
/// parts it goes, the parts stay.
#[test]
fn twin_fold_leaves_a_split_booking_without_its_own_category() {
    let dir = temp_dir("twin-split-category");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    let twin = giro(&v, c, MM_GIRO, &["mm-1"]);
    let bank = giro(&v, c, "API1", &["mm-1"]);
    let id = |account| {
        n(
            &v,
            &format!(
                "SELECT id FROM transactions WHERE account_id={account} AND external_id='mm-1'"
            ),
        )
    };
    let (source, kept) = (id(twin), id(bank));
    let category = v
        .create_category("Hand".into(), None, "tag".into(), "#123456".into())
        .unwrap();
    let part = |amount_cents| crate::models::TransactionSplitInput {
        uuid: None,
        category_id: None,
        amount_cents,
        note: String::new(),
    };
    v.set_transaction_splits(kept, vec![part(-40), part(-60)])
        .unwrap();
    // the twin's category set by hand later than the split (another device)
    exec(
        &v,
        &format!(
            "UPDATE transactions SET category_id={category}, category_source='manual',
                    category_ms=(SELECT splits_ms + 1000 FROM transactions WHERE id={kept})
              WHERE id={source}"
        ),
    );
    assert_eq!(super::twins::fold_twins(&v.db().unwrap()).unwrap(), 1);
    assert_eq!(
        n(
            &v,
            &format!("SELECT COUNT(*) FROM transactions WHERE id={kept} AND category_id IS NULL")
        ),
        1
    );
    assert_eq!(
        n(
            &v,
            &format!("SELECT COUNT(*) FROM transaction_splits WHERE transaction_id={kept}")
        ),
        2
    );
}

#[test]
fn twin_fold_remaps_provenance_even_when_current_link_endpoints_are_on_the_bank() {
    let dir = temp_dir("twin-refund-provenance");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    let twin = giro(&v, c, MM_GIRO, &["mm-1", "mm-2"]);
    let bank = giro(&v, c, "API1", &["mm-1", "mm-2", "bank-only"]);
    let id = |account, ext: &str| {
        n(
            &v,
            &format!(
                "SELECT id FROM transactions WHERE account_id={account} AND external_id='{ext}'"
            ),
        )
    };
    let source = id(twin, "mm-1");
    let canonical = id(bank, "mm-1");
    let target = id(bank, "mm-2");
    let refund = id(bank, "bank-only");
    exec(
        &v,
        &format!("UPDATE transactions SET amount_cents=100 WHERE id={refund}"),
    );
    // a whole-booking link moves only to a booking of the same amount
    exec(
        &v,
        &format!("UPDATE transactions SET amount_cents=-100 WHERE id={target}"),
    );
    v.link_refund(refund, String::new(), source, String::new())
        .unwrap();
    crate::importers::portal_import::hand_over(&v.db().unwrap(), source, target).unwrap();
    let token = n(&v, "SELECT MAX(changed_ms)+1000 FROM refund_links");
    exec(
        &v,
        &format!(
            "UPDATE refund_links SET moved=0,changed_ms={token},deleted_ms={token},unlink_id='peer-unlink' WHERE original_id={source}"
        ),
    );
    assert!(v.refund_links(refund).unwrap()[0].inactive);
    assert_eq!(super::twins::fold_twins(&v.db().unwrap()).unwrap(), 1);
    assert_eq!(
        n(
            &v,
            &format!(
                "SELECT moved_from_original_id FROM refund_links WHERE original_id={target} AND deleted_ms IS NULL"
            )
        ),
        canonical
    );
    assert!(v.refund_links(refund).unwrap()[0].inactive);
    v.restore_refund(
        refund,
        String::new(),
        canonical,
        String::new(),
        "peer-unlink".into(),
    )
    .unwrap();
    assert_eq!(
        v.refund_links(refund)
            .unwrap()
            .iter()
            .filter(|l| !l.inactive)
            .map(|l| l.allocated_cents)
            .sum::<i64>(),
        100
    );
}

#[test]
fn twin_refund_parts_match_unique_amounts_not_winning_vector_positions() {
    let dir = temp_dir("twin-refund-parts");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    let twin = giro(&v, c, MM_GIRO, &["mm-1", "mm-2"]);
    let bank = giro(&v, c, "API1", &["mm-1", "mm-2", "refund"]);
    let source = n(
        &v,
        &format!("SELECT id FROM transactions WHERE account_id={twin} AND external_id='mm-1'"),
    );
    let destination = n(
        &v,
        &format!("SELECT id FROM transactions WHERE account_id={bank} AND external_id='mm-1'"),
    );
    let refund = n(
        &v,
        &format!("SELECT id FROM transactions WHERE account_id={bank} AND external_id='refund'"),
    );
    exec(
        &v,
        &format!("UPDATE transactions SET amount_cents=100 WHERE id={refund}"),
    );
    v.set_transaction_splits(source, vec![split(None, -70), split(None, -30)])
        .unwrap();
    v.set_transaction_splits(destination, vec![split(None, -30), split(None, -70)])
        .unwrap();
    let source_uuid = v.list_transaction_splits(source).unwrap()[0].uuid.clone();
    let winners = v
        .list_transaction_splits(destination)
        .unwrap()
        .into_iter()
        .map(|p| (p.uuid, p.amount_cents))
        .collect::<Vec<_>>();
    exec(
        &v,
        &format!(
            "UPDATE transactions SET splits_ms=1 WHERE id={source};UPDATE transactions SET splits_ms=2 WHERE id={destination}"
        ),
    );
    v.link_refund(refund, String::new(), source, source_uuid.clone())
        .unwrap();
    {
        let db = v.db().unwrap();
        assert_eq!(super::twins::fold_twins(&db).unwrap(), 1);
    }
    assert_eq!(
        v.list_transaction_splits(destination)
            .unwrap()
            .into_iter()
            .map(|p| (p.uuid, p.amount_cents))
            .collect::<Vec<_>>(),
        winners
    );
    let l = v.refund_links(refund).unwrap();
    assert_eq!(l[0].original_id, destination);
    assert_ne!(l[0].original_part, source_uuid);
    assert_eq!(l[0].original_part, winners[1].0);
    assert_eq!(
        l[0].resolved_original_part.as_deref(),
        Some(winners[1].0.as_str())
    );
    assert!(!l[0].inactive);
    assert_eq!(l[0].allocated_cents, 70);
}

/// Issue #94: a closed MoneyMoney account and its successor share the
/// bookings MoneyMoney fetched again for the new one (`mm-` ids are content
/// hashes). A few shared bookings do not make them the same account.
#[test]
fn moneymoney_account_sharing_only_a_few_bookings_stays() {
    let dir = temp_dir("twin-few");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    giro(&v, c, "API1", &["mm-1", "b1"]);
    giro(&v, c, MM_GIRO, &["mm-1", "mm-7", "mm-8", "mm-9"]);
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        n(&v, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
        2
    );
}

/// A depot without IBAN and account number is not told apart by its name.
#[test]
fn empty_depot_without_account_number_stays() {
    let dir = temp_dir("twin-depot-nonum");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    exec(&v, "INSERT INTO account_groups(id, name) VALUES (1, 'G')");
    for ext in ["depot:E5AA", "moneymoney-db:22:4de55d4e"] {
        v.db()
            .unwrap()
            .execute(
                "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind)
                 VALUES (?1, 1, ?2, 'Depot', 'EUR', 'brokerage')",
                params![c, ext],
            )
            .unwrap();
    }
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        n(&v, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
        2
    );
}

/// Rules, documents and loan links of the twin go with it to the bank
/// account; the moved rule is stamped, so a merge does not move it back.
#[test]
fn rule_account_set_merges_across_vaults() {
    let dir = temp_dir("rule-accounts-merge");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    exec(
        &a,
        "INSERT INTO account_groups(id, name) VALUES (1, 'G');
         INSERT INTO accounts(group_id, external_ref, name) VALUES (1, 'A1', 'Eins'), (1, 'A2', 'Zwei'), (1, 'A3', 'Drei');",
    );
    let cat = a
        .create_category("Food".into(), None, "tag".into(), "#111111".into())
        .unwrap();
    let ids: Vec<i64> = (1..=3)
        .map(|i| {
            n(
                &a,
                &format!("SELECT id FROM accounts WHERE external_ref = 'A{i}'"),
            )
        })
        .collect();
    let mut r = plain_rule(cat, "lidl");
    r.account_ids = vec![ids[2], ids[0]];
    a.save_rule(r).unwrap();
    merge(&b, &a);
    let theirs = b.list_rules().unwrap();
    assert_eq!(theirs.len(), 1);
    let refs: Vec<String> = theirs[0]
        .account_ids
        .iter()
        .map(|id| {
            text(
                &b,
                &format!("SELECT external_ref FROM accounts WHERE id = {id}"),
            )
        })
        .collect();
    assert_eq!(refs, vec!["A1", "A3"]);
    both_ways(&a, &b);
    assert_eq!(a.list_rules().unwrap()[0].account_ids, vec![ids[0], ids[2]]);
}

#[test]
fn a_rule_for_two_accounts_that_are_one_here_is_not_added_twice() {
    let dir = temp_dir("rule-accounts-joined");
    let (one, two) = (open(&dir, "one.db"), open(&dir, "two.db"));
    one.create_category("Food".into(), None, "tag".into(), "#111111".into())
        .unwrap();
    merge(&two, &one);
    let (c1, c2) = (comdirect(&one), comdirect(&two));
    let here = giro(&one, c1, "API1", &[]);
    // one bank account under two references: both match the account of the first device
    let there = vec![giro(&two, c2, "API1", &[]), giro(&two, c2, "API2", &[])];
    for (v, accounts) in [(&one, vec![here]), (&two, there)] {
        let cat = n(v, "SELECT id FROM categories WHERE name = 'Food'");
        let mut rule = plain_rule(cat, "lidl");
        rule.account_ids = accounts;
        v.save_rule(rule).unwrap();
    }

    merge(&one, &two);

    assert_eq!(n(&one, "SELECT COUNT(*) FROM accounts"), 1);
    let rules = one.list_rules().unwrap();
    assert_eq!(rules.len(), 1, "{rules:?}");
    assert_eq!(rules[0].account_ids, vec![here]);
}

#[test]
fn folded_twin_preserves_split_uuids() {
    let dir = temp_dir("twin-split-identities");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    let bank = giro(&v, c, "API1", &["mm-1", "mm-2"]);
    let twin = giro(&v, c, MM_GIRO, &["mm-1", "mm-2"]);
    let id = n(
        &v,
        &format!("SELECT id FROM transactions WHERE account_id={twin} AND external_id='mm-1'"),
    );
    let amount = n(
        &v,
        &format!("SELECT amount_cents FROM transactions WHERE id={id}"),
    );
    v.set_transaction_splits(id, vec![split(None, amount - 1), split(None, 1)])
        .unwrap();
    let expected: Vec<_> = v
        .list_transaction_splits(id)
        .unwrap()
        .into_iter()
        .map(|p| p.uuid)
        .collect();
    exec(
        &v,
        &format!("INSERT INTO hidden_part_tags VALUES ({id}, 'old', 5, '[]')"),
    );
    drop(v);
    let v = open(&dir, "a.db");
    let id = n(
        &v,
        &format!("SELECT id FROM transactions WHERE account_id={bank} AND external_id='mm-1'"),
    );
    assert_eq!(
        v.list_transaction_splits(id)
            .unwrap()
            .into_iter()
            .map(|p| p.uuid)
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(n(&v, "SELECT COUNT(*) FROM transaction_splits"), 2);
    assert_eq!(
        n(
            &v,
            &format!(
                "SELECT COUNT(*) FROM hidden_part_tags WHERE transaction_id={id} AND part_uuid='old'"
            ),
        ),
        1,
        "the tags of a part it had before come along (#3974)"
    );
}

#[test]
fn folded_twin_hands_over_rules_documents_and_loan_links() {
    let dir = temp_dir("twin-extras");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    let bank = giro(&v, c, "API1", &["mm-1", "mm-2"]);
    let twin = giro(&v, c, MM_GIRO, &["mm-1", "mm-2"]);
    exec(
        &v,
        &format!(
            "INSERT INTO categories(name) VALUES ('Miete');
             INSERT INTO rules(name, category_id, pattern, account_id, updated_ms)
                 SELECT 'r', id, 'x', {twin}, 1 FROM categories WHERE name = 'Miete';
             INSERT INTO accounts(group_id, external_ref, name, kind) VALUES (1, 'L1', 'Kredit', 'loan');
             INSERT INTO booking_documents(booking_id, account_id, pdf_bytes)
                 SELECT id, {twin}, x'00' FROM transactions WHERE account_id = {twin} AND external_id = 'mm-1';
             INSERT INTO loan_links(transaction_id, loan_account_id)
                 SELECT t.id, a.id FROM transactions t, accounts a
                  WHERE t.account_id = {twin} AND t.external_id = 'mm-2' AND a.external_ref = 'L1';
             INSERT INTO document_links(uuid, booking_id, account_id, url, updated_ms)
                 SELECT 'u1', id, {twin}, 'https://archiv.example/1', 5 FROM transactions
                  WHERE account_id = {twin} AND external_id = 'mm-2';"
        ),
    );
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        n(
            &v,
            &format!("SELECT account_id = {bank} AND updated_ms > 1 FROM rules")
        ),
        1
    );
    let bank_booking = |ext: &str| {
        n(
            &v,
            &format!(
                "SELECT id FROM transactions WHERE account_id = {bank} AND external_id = '{ext}'"
            ),
        )
    };
    assert_eq!(
        text(
            &v,
            "SELECT booking_id || ':' || account_id FROM booking_documents"
        ),
        format!("{}:{bank}", bank_booking("mm-1"))
    );
    assert_eq!(
        n(&v, "SELECT transaction_id FROM loan_links"),
        bank_booking("mm-2")
    );
    // the linked receipt (#590) follows its booking, stamped as a move
    // nobody made (`document_links`, module docs): the time of its edit,
    // and one mark for booking and account together
    assert_eq!(
        text(
            &v,
            "SELECT booking_id || ':' || account_id || ':' || (updated_ms = 5) || ':' ||
                    (rev LIKE '!%' AND length(rev) = 37)
               FROM document_links"
        ),
        format!("{}:{bank}:1:1", bank_booking("mm-2"))
    );
}

/// A vault with a twin and its bank account, both loans; the terms are stored with the given
/// stamps (`None`: no row) and the twin is folded by reopening. Returns the vault and the bank id.
fn fold_loan_twin(
    name: &str,
    twin_ms: Option<i64>,
    bank_ms: Option<i64>,
) -> (Arc<Vault>, i64, std::path::PathBuf) {
    let dir = temp_dir(name);
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    let bank = giro(&v, c, "API1", &["mm-1", "mm-2"]);
    let twin = giro(&v, c, MM_GIRO, &["mm-1", "mm-2"]);
    exec(
        &v,
        &format!("UPDATE accounts SET kind = 'loan' WHERE id IN ({bank}, {twin})"),
    );
    for (id, ms, rate) in [(twin, twin_ms, 20_000), (bank, bank_ms, 40_000)] {
        let Some(ms) = ms else { continue };
        let conditions = crate::loans::LoanConditions {
            interest_rate_ppm: Some(rate),
            payment_cents: Some(90_000),
            ..Default::default()
        };
        v.set_loan_conditions(id, conditions).unwrap();
        exec(
            &v,
            &format!("UPDATE loan_conditions SET updated_ms = {ms} WHERE account_id = {id}"),
        );
    }
    drop(v);
    (open(&dir, "a.db"), bank, dir)
}

#[test]
fn folded_twin_hands_over_its_loan_conditions() {
    let (v, bank, dir) = fold_loan_twin("twin-conditions", Some(7), None);
    let c = v.loan_conditions(bank).unwrap();
    assert_eq!(c.interest_rate_ppm, Some(20_000));
    assert_eq!(c.payment_cents, Some(90_000));
    // the stamp is the edit's, not the fold's
    let rows = "SELECT count(*) FROM loan_conditions";
    assert_eq!(n(&v, rows), 1);
    assert_eq!(
        n(
            &v,
            &format!("SELECT updated_ms FROM loan_conditions WHERE account_id = {bank}")
        ),
        7
    );
    // a second run changes nothing
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(n(&v, rows), 1);
    assert_eq!(
        v.loan_conditions(bank).unwrap().interest_rate_ppm,
        Some(20_000)
    );
}

#[test]
fn folded_twin_hands_over_the_payments_linked_to_the_loan() {
    let dir = temp_dir("twin-loan-payments");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    let bank = giro(&v, c, "API1", &["mm-1", "mm-2"]);
    let twin = giro(&v, c, MM_GIRO, &["mm-1", "mm-2"]);
    let payer = wallet(&v, Some(c), "PAYER", "", "EUR");
    booking(&v, payer, "rate", "rate");
    exec(
        &v,
        &format!("UPDATE accounts SET kind = 'loan' WHERE id IN ({bank}, {twin})"),
    );
    let rate = n(&v, "SELECT id FROM transactions WHERE external_id = 'rate'");
    v.set_booking_loan(rate, Some(twin)).unwrap();
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(n(&v, "SELECT loan_account_id FROM loan_links"), bank);
}

#[test]
fn a_payment_linked_to_a_twin_on_another_device_reaches_the_folded_bank_loan() {
    let dir = temp_dir("twin-loan-payments-merge");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let twin = wallet(&a, None, "moneymoney-db:25:ba5a6b58", FINOM_IBAN, "EUR");
    booking(&a, twin, "mm-1", "one");
    let payer = wallet(&a, None, "PAYER", "", "EUR");
    booking(&a, payer, "rate", "rate");
    exec(
        &a,
        &format!("UPDATE accounts SET kind = 'loan' WHERE id = {twin}"),
    );
    merge(&b, &a);

    let c = comdirect(&a);
    let bank = wallet(&a, Some(c), FINOM_IBAN, FINOM_IBAN, "EUR");
    booking(&a, bank, "bank-1", "one");
    exec(
        &a,
        &format!("UPDATE accounts SET kind = 'loan' WHERE id = {bank}"),
    );
    assert_eq!(super::twins::fold_twins(&a.db().unwrap()).unwrap(), 1);

    // the other device still has the twin and links a payment to it
    let rate = "SELECT id FROM transactions WHERE external_id = 'rate'";
    let old_loan = n(&b, "SELECT id FROM accounts WHERE kind = 'loan'");
    b.set_booking_loan(n(&b, rate), Some(old_loan)).unwrap();
    merge(&a, &b);
    assert_eq!(n(&a, "SELECT loan_account_id FROM loan_links"), bank);
}

#[test]
fn folding_drops_the_links_of_bookings_that_move_onto_a_loan_account() {
    let dir = temp_dir("twin-loan-source");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    let bank = giro(&v, c, "API1", &["mm-1", "mm-2"]);
    let twin = giro(&v, c, MM_GIRO, &["mm-1", "mm-2"]);
    exec(
        &v,
        &format!("UPDATE accounts SET kind = 'loan' WHERE id = {bank}"),
    );
    let paid = n(
        &v,
        &format!("SELECT id FROM transactions WHERE account_id = {twin} AND external_id = 'mm-1'"),
    );
    v.set_booking_loan(paid, Some(bank)).unwrap();
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(n(&v, "SELECT count(*) FROM loan_links"), 0);
}

#[test]
fn newer_loan_conditions_win_when_a_twin_is_folded() {
    let stamp = |v: &Vault, bank: i64| {
        n(
            v,
            &format!("SELECT updated_ms FROM loan_conditions WHERE account_id = {bank}"),
        )
    };
    // twin newer: its values and stamp
    let (v, bank, _) = fold_loan_twin("twin-cond-newer", Some(9), Some(5));
    assert_eq!(
        v.loan_conditions(bank).unwrap().interest_rate_ppm,
        Some(20_000)
    );
    assert_eq!(stamp(&v, bank), 9);
    assert_eq!(n(&v, "SELECT count(*) FROM loan_conditions"), 1);
    // bank account newer: stays
    let (v, bank, _) = fold_loan_twin("twin-cond-older", Some(5), Some(9));
    assert_eq!(
        v.loan_conditions(bank).unwrap().interest_rate_ppm,
        Some(40_000)
    );
    assert_eq!(stamp(&v, bank), 9);
    assert_eq!(n(&v, "SELECT count(*) FROM loan_conditions"), 1);
    // same stamp: the bank account stays
    let (v, bank, _) = fold_loan_twin("twin-cond-tie", Some(5), Some(5));
    assert_eq!(
        v.loan_conditions(bank).unwrap().interest_rate_ppm,
        Some(40_000)
    );
    assert_eq!(n(&v, "SELECT count(*) FROM loan_conditions"), 1);
}

/// Device B has not folded its twin yet and edits the terms there; the merge into the folded
/// device A (bank `bank_ms`, if any) puts them on the bank account.
fn merge_twin_terms(name: &str, b_ms: i64, bank_ms: Option<i64>) -> (Arc<Vault>, Arc<Vault>, i64) {
    let (a, bank, dir) = fold_loan_twin(name, None, bank_ms);
    let b = open(&dir, "b.db");
    let cb = comdirect(&b);
    let twin = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]);
    exec(
        &b,
        &format!("UPDATE accounts SET kind = 'loan' WHERE id = {twin}"),
    );
    let conditions = crate::loans::LoanConditions {
        interest_rate_ppm: Some(20_000),
        ..Default::default()
    };
    b.set_loan_conditions(twin, conditions).unwrap();
    exec(
        &b,
        &format!("UPDATE loan_conditions SET updated_ms = {b_ms}"),
    );
    merge(&a, &b);
    (a, b, bank)
}

#[test]
fn loan_conditions_of_an_unfolded_twin_reach_the_bank_account_in_a_merge() {
    let (v, b, bank) = merge_twin_terms("twin-cond-merge", 7, None);
    assert_eq!(
        v.loan_conditions(bank).unwrap().interest_rate_ppm,
        Some(20_000)
    );
    // no row stays on the invisible twin
    assert_eq!(n(&v, "SELECT count(*) FROM loan_conditions"), 1);
    // merging again changes nothing
    merge(&v, &b);
    assert_eq!(n(&v, "SELECT count(*) FROM loan_conditions"), 1);
    assert_eq!(
        v.loan_conditions(bank).unwrap().interest_rate_ppm,
        Some(20_000)
    );
}

#[test]
fn a_twin_hands_its_loan_search_expression_to_the_bank_account() {
    let (a, bank, dir) = fold_loan_twin("twin-match-rule", None, None);
    let rows = "SELECT count(*) FROM loan_match_rules";
    assert_eq!(n(&a, rows), 0);
    let b = open(&dir, "b.db");
    let twin = giro(&b, comdirect(&b), MM_GIRO, &["mm-1", "mm-2"]);
    exec(
        &b,
        &format!("UPDATE accounts SET kind = 'loan' WHERE id = {twin}"),
    );
    b.set_loan_match_expr(twin, "Autobank".into()).unwrap();
    // merged into the folded device: the row lands on the bank account
    merge(&a, &b);
    assert_eq!(a.loan_match_expr(bank).unwrap(), "Autobank");
    assert_eq!(n(&a, rows), 1);
    // folded on its own device: the twin hands the row over
    let c = open(&dir, "c.db");
    let cc = comdirect(&c);
    let bank_c = giro(&c, cc, "API1", &["mm-1", "mm-2"]);
    let twin = giro(&c, cc, MM_GIRO, &["mm-1", "mm-2"]);
    exec(
        &c,
        &format!("UPDATE accounts SET kind = 'loan' WHERE id IN ({bank_c}, {twin})"),
    );
    c.set_loan_match_expr(twin, "Autobank".into()).unwrap();
    drop(c);
    let c = open(&dir, "c.db");
    assert_eq!(c.loan_match_expr(bank_c).unwrap(), "Autobank");
    assert_eq!(n(&c, rows), 1);
}

#[test]
fn a_newer_bank_row_stays_when_an_unfolded_twin_merges() {
    let (v, _, bank) = merge_twin_terms("twin-cond-merge-older", 5, Some(9));
    assert_eq!(
        v.loan_conditions(bank).unwrap().interest_rate_ppm,
        Some(40_000)
    );
    assert_eq!(n(&v, "SELECT count(*) FROM loan_conditions"), 1);
}

#[test]
fn newer_cleared_loan_conditions_of_a_twin_clear_the_bank_account() {
    let dir = temp_dir("twin-cond-cleared");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    let bank = giro(&v, c, "API1", &["mm-1", "mm-2"]);
    let twin = giro(&v, c, MM_GIRO, &["mm-1", "mm-2"]);
    exec(
        &v,
        &format!("UPDATE accounts SET kind = 'loan' WHERE id IN ({bank}, {twin})"),
    );
    let set = crate::loans::LoanConditions {
        interest_rate_ppm: Some(40_000),
        ..Default::default()
    };
    v.set_loan_conditions(bank, set.clone()).unwrap();
    v.set_loan_conditions(twin, set).unwrap();
    v.set_loan_conditions(twin, Default::default()).unwrap();
    exec(
        &v,
        &format!(
            "UPDATE loan_conditions SET updated_ms = 5 WHERE account_id = {bank};
             UPDATE loan_conditions SET updated_ms = 9 WHERE account_id = {twin};"
        ),
    );
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(v.loan_conditions(bank).unwrap(), Default::default());
}

/// A device that still has the twin links a receipt to one of its bookings
/// (#590). On the device that folded the twin long ago the reference reaches
/// the bank account's copy, and the two converge on it.
#[test]
fn a_reference_on_a_folded_twin_reaches_the_bank_copy() {
    let dir = temp_dir("twin-link");
    let a = open(&dir, "a.db");
    let c = comdirect(&a);
    let bank = giro(&a, c, "API1", &["mm-1", "mm-2"]);
    giro(&a, c, MM_GIRO, &["mm-1", "mm-2"]);
    drop(a);
    let a = open(&dir, "a.db"); // folds the twin
    assert_eq!(
        n(&a, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
        1
    );

    let b = open(&dir, "b.db"); // did not fetch: only the imported account
    let cb = comdirect(&b);
    let twin_b = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]);
    let booking_b = n(
        &b,
        &format!(
            "SELECT id FROM transactions WHERE account_id = {twin_b} AND external_id = 'mm-1'"
        ),
    );
    b.attach_document_link(booking_b, "https://archiv.example/1".into(), "Bon".into())
        .unwrap();

    merge(&a, &b);
    let on_bank = |v: &Vault| {
        text(
            v,
            "SELECT a.external_ref || ':' || t.external_id || ':' || (t.deleted_ms IS NULL)
               FROM document_links l JOIN transactions t ON t.id = l.booking_id
               JOIN accounts a ON a.id = t.account_id",
        )
    };
    assert_eq!(on_bank(&a), "API1:mm-1:1");
    assert_eq!(
        n(&a, "SELECT account_id FROM document_links"),
        bank,
        "the account follows too"
    );
    assert_eq!(
        a.list_documents_for_booking(n(
            &a,
            &format!(
                "SELECT id FROM transactions WHERE account_id = {bank} AND external_id = 'mm-1'"
            ),
        ))
        .unwrap()
        .len(),
        1
    );
    both_ways(&a, &b);
    assert_eq!(on_bank(&b), "API1:mm-1:1");
    assert_eq!(merge(&a, &b).changes, 0);
}

/// A device folded the twin before it ever saw the reference (#590). On
/// another one, which still has the twin, the user linked a receipt to a
/// twin booking and later moved it to another booking. These two states can
/// reach the first device in either order (an older snapshot, then the
/// newer one). The move the fold makes there must never outrank the user's
/// later move: both orders end on the booking the user chose, and a state
/// the user did not touch again still follows its booking to the copy.
#[test]
fn a_move_of_the_user_wins_against_the_folds_move_in_either_arrival_order() {
    for old_first in [true, false] {
        let dir = temp_dir("twin-link-order");
        let a = open(&dir, "a.db");
        let c = comdirect(&a);
        giro(&a, c, "API1", &["mm-1", "mm-2"]);
        giro(&a, c, MM_GIRO, &["mm-1", "mm-2"]);
        drop(a);
        let a = open(&dir, "a.db"); // folds the twin

        // the other device at two points in time: the receipt on mm-1
        // (stamp 1000), then moved by the user to mm-2 (stamp 2000)
        let snapshot = |file: &str, ext: &str, ms: i64, rev: &str| {
            let b = open(&dir, file);
            let cb = comdirect(&b);
            let twin_b = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]);
            exec(
                &b,
                &format!(
                    "INSERT INTO document_links(uuid, booking_id, account_id, url, updated_ms, rev)
                         SELECT 'u1', id, account_id, 'https://archiv.example/1', {ms}, '{rev}'
                           FROM transactions WHERE account_id = {twin_b} AND external_id = '{ext}'"
                ),
            );
            b
        };
        let old = snapshot("b-old.db", "mm-1", 1000, "0a");
        let new = snapshot("b-new.db", "mm-2", 2000, "0b");
        if old_first {
            merge(&a, &old);
            assert_eq!(
                link_target(&a),
                "API1:mm-1:1",
                "untouched: follows the fold"
            );
            merge(&a, &new);
        } else {
            merge(&a, &new);
            merge(&a, &old);
        }
        assert_eq!(link_target(&a), "API1:mm-2:1", "old first: {old_first}");
        both_ways(&a, &new);
        assert_eq!(link_target(&new), "API1:mm-2:1", "old first: {old_first}");
        assert_eq!(merge(&a, &new).changes, 0);
    }
}

/// A fold moves a receipt to the copy and to the bank account (#590): one
/// move, and it keeps the time of the edit it moves. A device whose clock
/// runs behind stamps its own move of the same receipt only one millisecond
/// above that edit; it still wins, whichever device merges first.
#[test]
fn a_fold_never_outranks_a_move_made_with_a_slow_clock() {
    for a_first in [true, false] {
        let dir = temp_dir("twin-link-slow-clock");
        // both devices: the twin with the receipt on mm-1, edit (1000, 0a)
        let device = |file: &str, with_bank: bool| {
            let v = open(&dir, file);
            let c = comdirect(&v);
            if with_bank {
                giro(&v, c, "API1", &["mm-1", "mm-2"]);
            }
            let twin = giro(&v, c, MM_GIRO, &["mm-1", "mm-2"]);
            exec(
                &v,
                &format!(
                    "INSERT INTO document_links(uuid, booking_id, account_id, url, updated_ms, rev)
                         SELECT 'u1', id, account_id, 'https://archiv.example/1', 1000, '0a'
                           FROM transactions WHERE account_id = {twin} AND external_id = 'mm-1'"
                ),
            );
            (v, twin)
        };
        let (a, _) = device("a.db", true);
        drop(a);
        let a = open(&dir, "a.db"); // folds the twin and moves the receipt
        assert_eq!(link_target(&a), "API1:mm-1:1");
        assert_eq!(
            text(
                &a,
                "SELECT updated_ms || ':' || (rev LIKE '0a!%') FROM document_links"
            ),
            "1000:1",
            "one move, at the time of the edit it moves"
        );
        // the other device moved it to mm-2, its clock a millisecond on
        let (b, twin_b) = device("b.db", false);
        exec(
            &b,
            &format!(
                "UPDATE document_links SET updated_ms = 1001, rev = '0b', booking_id =
                     (SELECT id FROM transactions WHERE account_id = {twin_b} AND external_id = 'mm-2')"
            ),
        );
        if a_first {
            merge(&a, &b);
            merge(&b, &a);
        } else {
            merge(&b, &a);
            merge(&a, &b);
        }
        both_ways(&a, &b);
        assert_eq!(link_target(&a), "API1:mm-2:1", "a first: {a_first}");
        assert_eq!(link_target(&b), "API1:mm-2:1", "a first: {a_first}");
        assert_eq!(merge(&a, &b).changes, 0);
    }
}

/// The other device brings the bookings that make an account here a twin:
/// the merge itself changes no receipt, the fold after it moves one. The
/// merge reports it, once (#590).
#[test]
fn a_merge_counts_the_receipts_its_fold_moved() {
    let dir = temp_dir("twin-link-count");
    let a = open(&dir, "a.db");
    let c = comdirect(&a);
    giro(&a, c, "API1", &[]);
    let twin = giro(&a, c, MM_GIRO, &["mm-1", "mm-2"]);
    exec(
        &a,
        &format!(
            "INSERT INTO document_links(uuid, booking_id, account_id, url, updated_ms, rev)
                 SELECT 'u1', id, account_id, 'https://archiv.example/1', 1000, '0a'
                   FROM transactions WHERE account_id = {twin} AND external_id = 'mm-1'"
        ),
    );
    drop(a);
    let a = open(&dir, "a.db");
    assert_eq!(
        n(&a, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
        2,
        "no twin yet: the bank account has none of its bookings"
    );
    let b = open(&dir, "b.db");
    let cb = comdirect(&b);
    giro(&b, cb, "API1", &["mm-1", "mm-2"]);

    let stats = merge(&a, &b);
    assert_eq!(link_target(&a), "API1:mm-1:1", "folded after the merge");
    assert_eq!(stats.documents_updated, 1);
    assert_eq!(merge(&a, &b).documents_updated, 0);
}

/// A twin that came back (another device still had it) is folded a second
/// time, with one more identical booking: by rank its bookings now pair
/// with other copies than the first time. What the first fold recorded
/// stays (#590), for the booking as a whole: its receipt and its newer note
/// both reach the copy that already holds its earlier receipts, and the new
/// booking pairs with a copy that was still free.
#[test]
fn a_second_fold_keeps_the_pairing_the_first_one_recorded() {
    let identical = "UPDATE transactions SET amount_cents = -100, import_fp = 'F'";
    let dir = temp_dir("twin-link-refold");
    let a = open(&dir, "a.db");
    let c = comdirect(&a);
    giro(&a, c, "API1", &["bank-1", "bank-2", "bank-3"]);
    let twin = giro(&a, c, MM_GIRO, &["mm-1", "mm-2"]);
    exec(&a, identical);
    drop(a);
    let a = open(&dir, "a.db"); // folds the twin: mm-1 -> bank-1, mm-2 -> bank-2
    let recorded = |v: &Vault| {
        text(
            v,
            "SELECT group_concat(pair, ' ') FROM
               (SELECT o.external_id || '>' || c.external_id AS pair
                  FROM folded_bookings f JOIN transactions o ON o.id = f.booking_id
                  JOIN transactions c ON c.id = f.copy_id ORDER BY o.external_id)",
        )
    };
    assert_eq!(recorded(&a), "mm-1>bank-1 mm-2>bank-2");

    // the twin is live again, with a third identical booking that sorts
    // between the two, and a receipt on the second
    exec(
        &a,
        &format!(
            "UPDATE accounts SET deleted_ms = NULL, created_ms = 9000000000000 WHERE id = {twin};
             UPDATE transactions SET deleted_ms = NULL WHERE account_id = {twin};
             INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, import_fp)
                 VALUES ({twin}, 'mm-10', '2026-01-01', -100, 'F');
             UPDATE transactions SET note = 'Garantie', note_ms = 9000000000000
              WHERE account_id = {twin} AND external_id = 'mm-2';
             INSERT INTO document_links(uuid, booking_id, account_id, url, updated_ms, rev)
                 SELECT 'u1', id, account_id, 'https://archiv.example/9', 1000, '0a'
                   FROM transactions WHERE account_id = {twin} AND external_id = 'mm-2';"
        ),
    );
    drop(a);
    let a = open(&dir, "a.db"); // folds it again
    assert_eq!(
        n(&a, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
        1,
        "folded again"
    );
    // the new booking takes the copy that was left, no two share one
    assert_eq!(recorded(&a), "mm-1>bank-1 mm-10>bank-3 mm-2>bank-2");
    assert_eq!(link_target(&a), "API1:bank-2:1");
    assert_eq!(
        text(
            &a,
            "SELECT group_concat(external_id, ' ') FROM transactions
              WHERE note = 'Garantie' AND deleted_ms IS NULL"
        ),
        "bank-2",
        "the note of the booking goes where its receipt goes"
    );
}

/// Booking and account of the one linked receipt: `external_ref:external_id:live`.
fn link_target(v: &Vault) -> String {
    text(
        v,
        "SELECT a.external_ref || ':' || t.external_id || ':' || (t.deleted_ms IS NULL)
           FROM document_links l JOIN transactions t ON t.id = l.booking_id
           JOIN accounts a ON a.id = t.account_id AND a.id = l.account_id",
    )
}

/// The same reference was moved on both devices in the same millisecond, on
/// one that folded the twin and on one that still has it (#590). The edit
/// mark decides, and its booking is read after the fold: both merge orders
/// end on the same booking of the bank account.
#[test]
fn a_tie_across_a_folded_twin_ends_the_same_in_both_merge_orders() {
    for (rev_a, rev_b, winner) in [("r1", "r2", "mm-1"), ("r2", "r1", "mm-2")] {
        for a_first in [true, false] {
            let dir = temp_dir("twin-link-tie");
            let a = open(&dir, "a.db");
            let c = comdirect(&a);
            let bank = giro(&a, c, "API1", &["mm-1", "mm-2"]);
            giro(&a, c, MM_GIRO, &["mm-1", "mm-2"]);
            drop(a);
            let a = open(&dir, "a.db"); // folds the twin
            let b = open(&dir, "b.db");
            let cb = comdirect(&b);
            let twin_b = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]);
            let link = |account: i64, ext: &str, rev: &str| {
                format!(
                    "INSERT INTO document_links(uuid, booking_id, account_id, url, updated_ms, rev)
                         SELECT 'u1', id, account_id, 'https://archiv.example/1', 7, '{rev}'
                           FROM transactions WHERE account_id = {account} AND external_id = '{ext}'"
                )
            };
            exec(&a, &link(bank, "mm-2", rev_a));
            exec(&b, &link(twin_b, "mm-1", rev_b));
            if a_first {
                merge(&a, &b);
                merge(&b, &a);
            } else {
                merge(&b, &a);
                merge(&a, &b);
            }
            assert_converged(&a, &b);
            let want = format!("API1:{winner}:1");
            assert_eq!(link_target(&a), want, "{rev_a}/{rev_b}, a first: {a_first}");
            assert_eq!(link_target(&b), want, "{rev_a}/{rev_b}, a first: {a_first}");
        }
    }
}

/// Two identical bookings share a fingerprint, and the fold paired them with
/// the bank's copies in external-id order. A reference another device makes
/// afterwards on the second one reaches the second copy, not none (#590).
#[test]
fn a_late_reference_on_one_of_two_identical_twin_bookings_finds_its_copy() {
    let identical = "UPDATE transactions SET amount_cents = -100, import_fp = 'F'";
    let dir = temp_dir("twin-link-same");
    let a = open(&dir, "a.db");
    let c = comdirect(&a);
    giro(&a, c, "API1", &["bank-1", "bank-2"]);
    giro(&a, c, MM_GIRO, &["mm-1", "mm-2"]);
    exec(&a, identical);
    drop(a);
    let a = open(&dir, "a.db"); // folds the twin: mm-1 -> bank-1, mm-2 -> bank-2
    assert_eq!(
        n(&a, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
        1
    );
    assert_eq!(
        n(
            &a,
            "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL"
        ),
        2
    );

    let b = open(&dir, "b.db");
    let cb = comdirect(&b);
    let twin_b = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]);
    exec(&b, identical);
    let second = n(
        &b,
        &format!(
            "SELECT id FROM transactions WHERE account_id = {twin_b} AND external_id = 'mm-2'"
        ),
    );
    b.attach_document_link(second, "https://archiv.example/2".into(), "Bon 2".into())
        .unwrap();

    merge(&a, &b);
    assert_eq!(link_target(&a), "API1:bank-2:1");
    both_ways(&a, &b);
    assert_eq!(link_target(&b), "API1:bank-2:1");
}

/// A hold and the posted booking of one payment can share a fingerprint. The
/// fold pairs the twin's booking with the posted one (a hold pairs only with
/// a hold, #1134), and a reference another device makes afterwards on the
/// twin's booking reaches that posted booking, not the hold (#590).
#[test]
fn a_late_reference_on_a_twin_booking_never_lands_on_a_hold() {
    let identical = "UPDATE transactions SET amount_cents = -100, import_fp = 'F'";
    let dir = temp_dir("twin-link-hold");
    let a = open(&dir, "a.db");
    let c = comdirect(&a);
    giro(&a, c, "API1", &["pending-hold-0", "z-final"]);
    giro(&a, c, MM_GIRO, &["mm-1"]);
    exec(&a, identical);
    drop(a);
    let a = open(&dir, "a.db"); // folds the twin: mm-1 -> z-final
    assert_eq!(
        n(
            &a,
            "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL"
        ),
        2
    );

    let b = open(&dir, "b.db");
    let cb = comdirect(&b);
    let twin_b = giro(&b, cb, MM_GIRO, &["mm-1"]);
    exec(&b, identical);
    let booking = n(
        &b,
        &format!(
            "SELECT id FROM transactions WHERE account_id = {twin_b} AND external_id = 'mm-1'"
        ),
    );
    b.attach_document_link(booking, "https://archiv.example/2".into(), "Bon".into())
        .unwrap();

    merge(&a, &b);
    assert_eq!(link_target(&a), "API1:z-final:1");
    both_ways(&a, &b);
    assert_eq!(link_target(&b), "API1:z-final:1");
}

/// The fold may take over the twin's newer text. The bank's booking then no
/// longer has the fingerprint they were paired by; a reference made later
/// on the twin's booking still reaches it.
#[test]
fn a_late_reference_finds_the_copy_whose_text_the_fold_changed() {
    let fp = crate::importers::moneymoney_import::fingerprint("2026-01-01", -102, "", "", "");
    let twin_text = format!(
        "UPDATE transactions SET import_fp = '{fp}', purpose = 'Neuer Zweck', text_ms = 99
          WHERE external_id = 'mm-1'"
    );
    let dir = temp_dir("twin-link-text");
    let a = open(&dir, "a.db");
    let c = comdirect(&a);
    giro(&a, c, "API1", &["mm-0", "mm-8", "bank-1"]);
    giro(&a, c, MM_GIRO, &["mm-0", "mm-8", "mm-1"]);
    exec(&a, &twin_text);
    drop(a);
    let a = open(&dir, "a.db"); // folds the twin: mm-1 -> bank-1, with its text

    assert_eq!(
        text(
            &a,
            "SELECT purpose FROM transactions WHERE external_id = 'bank-1'"
        ),
        "Neuer Zweck",
        "folded"
    );

    let b = open(&dir, "b.db");
    let cb = comdirect(&b);
    let twin_b = giro(&b, cb, MM_GIRO, &["mm-0", "mm-8", "mm-1"]);
    exec(&b, &twin_text);
    let booking = n(
        &b,
        &format!(
            "SELECT id FROM transactions WHERE account_id = {twin_b} AND external_id = 'mm-1'"
        ),
    );
    b.attach_document_link(booking, "https://archiv.example/7".into(), "Bon".into())
        .unwrap();

    merge(&a, &b);
    assert_eq!(link_target(&a), "API1:bank-1:1");
}

/// The fold paired two identical bookings in id order. A third one that
/// sorts in between arrives later, with a new reference on the second: that
/// reference still reaches the copy the fold chose.
#[test]
fn a_late_reference_follows_the_folds_pairing_not_todays_rank() {
    let identical = "UPDATE transactions SET amount_cents = -100, import_fp = 'F'";
    for bank in [
        &["bank-1", "bank-2", "bank-3"][..],
        &["bank-1", "bank-2"][..],
    ] {
        let dir = temp_dir("twin-link-rank");
        let a = open(&dir, "a.db");
        let c = comdirect(&a);
        giro(&a, c, "API1", bank);
        giro(&a, c, MM_GIRO, &["mm-1", "mm-2"]);
        exec(&a, identical);
        drop(a);
        let a = open(&dir, "a.db"); // folds the twin: mm-1 -> bank-1, mm-2 -> bank-2

        let b = open(&dir, "b.db");
        let cb = comdirect(&b);
        let twin_b = giro(&b, cb, MM_GIRO, &["mm-1", "mm-10", "mm-2"]);
        exec(&b, identical);
        let second = n(
            &b,
            &format!(
                "SELECT id FROM transactions WHERE account_id = {twin_b} AND external_id = 'mm-2'"
            ),
        );
        b.attach_document_link(second, "https://archiv.example/8".into(), "Bon".into())
            .unwrap();

        merge(&a, &b);
        assert_eq!(link_target(&a), "API1:bank-2:1", "{bank:?}");
    }
}

/// Bookings that reach the twin after the fold can make it stop looking like
/// one (`twin_score` counts them). What the fold recorded still holds: a
/// late reference reaches the copy, and takes its account. An account that
/// is live again keeps its references.
#[test]
fn a_late_reference_follows_the_pairing_when_the_twin_no_longer_looks_like_one() {
    for live_again in [false, true] {
        let dir = temp_dir("twin-link-outgrown");
        let a = open(&dir, "a.db");
        let c = comdirect(&a);
        giro(&a, c, "API1", &["mm-1", "mm-2"]);
        let twin_a = giro(&a, c, MM_GIRO, &["mm-1", "mm-2"]);
        drop(a);
        let a = open(&dir, "a.db"); // folds the twin: 2 of 2 found

        let b = open(&dir, "b.db");
        let cb = comdirect(&b);
        // two more the bank never had: 2 of 4 is not "most"
        let twin_b = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2", "mm-7", "mm-8"]);
        let booking = n(
            &b,
            &format!(
                "SELECT id FROM transactions WHERE account_id = {twin_b} AND external_id = 'mm-1'"
            ),
        );
        b.attach_document_link(booking, "https://archiv.example/3".into(), "Bon".into())
            .unwrap();
        if live_again {
            exec(
                &a,
                // as a merge revives it: its bookings come back with it
                &format!(
                    "UPDATE accounts SET deleted_ms = NULL, created_ms = 9000000000000 WHERE id = {twin_a};
                     UPDATE transactions SET deleted_ms = NULL WHERE account_id = {twin_a}"
                ),
            );
        }

        merge(&a, &b);
        if live_again {
            assert_eq!(
                link_target(&a),
                format!("{MM_GIRO}:mm-1:1"),
                "a live account keeps its references, on its live booking"
            );
            let docs = a
                .list_all_documents(crate::documents::DocumentFilter::default())
                .unwrap();
            assert_eq!(docs.len(), 1);
            assert!(docs[0].booking_id.is_some(), "shown with its booking");
            continue;
        }
        assert_eq!(link_target(&a), "API1:mm-1:1", "with the copy's account");
        both_ways(&a, &b);
        assert_eq!(link_target(&a), "API1:mm-1:1");
    }
}

/// A device without the fold's record of the pairing does not guess between
/// identical bookings: the reference stays with the bank account, without a
/// booking, to be linked again.
#[test]
fn a_late_reference_is_never_guessed_between_identical_bookings() {
    let identical = "UPDATE transactions SET amount_cents = -100, import_fp = 'F'";
    let dir = temp_dir("twin-link-no-guess");
    let a = open(&dir, "a.db");
    let c = comdirect(&a);
    let bank = giro(&a, c, "API1", &["bank-1", "bank-2"]);
    giro(&a, c, MM_GIRO, &["mm-1", "mm-2"]);
    exec(&a, identical);
    drop(a);
    let a = open(&dir, "a.db"); // folds the twin
    exec(&a, "DELETE FROM folded_bookings"); // as if another device had folded

    let b = open(&dir, "b.db");
    let cb = comdirect(&b);
    let twin_b = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2"]);
    exec(&b, identical);
    let second = n(
        &b,
        &format!(
            "SELECT id FROM transactions WHERE account_id = {twin_b} AND external_id = 'mm-2'"
        ),
    );
    b.attach_document_link(second, "https://archiv.example/9".into(), "Bon".into())
        .unwrap();

    merge(&a, &b);
    let docs = a
        .list_all_documents(crate::documents::DocumentFilter::default())
        .unwrap();
    assert_eq!(docs.len(), 1);
    assert_eq!((docs[0].booking_id, docs[0].account_id), (None, Some(bank)));
}

/// The twin's booking and the bank's copy carry the same link when the twin
/// is folded: both references end up on the bank's copy, like two files.
#[test]
fn a_fold_keeps_both_references_where_both_copies_had_the_same_link() {
    let dir = temp_dir("twin-link-double");
    let a = open(&dir, "a.db");
    let c = comdirect(&a);
    giro(&a, c, "API1", &["mm-1"]);
    giro(&a, c, MM_GIRO, &["mm-1"]);
    exec(
        &a,
        "INSERT INTO document_links(uuid, booking_id, account_id, url, updated_ms, rev)
         SELECT 'u' || id, id, account_id, 'https://archiv.example/1', 7, 'r' || id
           FROM transactions WHERE external_id = 'mm-1'",
    );
    assert_eq!(n(&a, "SELECT count(*) FROM document_links"), 2);
    drop(a);
    let a = open(&dir, "a.db"); // folds the twin
    let bank = n(
        &a,
        "SELECT t.id FROM transactions t JOIN accounts a ON a.id = t.account_id
          WHERE a.external_ref = 'API1'",
    );
    assert_eq!(a.list_documents_for_booking(bank).unwrap().len(), 2);
}

/// Both devices hold a reference on the second of two identical twin
/// bookings. One folds the twin (the reference moves to the second bank
/// copy); the other imports a third identical booking whose id sorts in
/// between, so pairing by rank would now land on another copy there. The
/// fold's move is stamped, so both end on the copy the fold chose (#590).
#[test]
fn a_fold_decides_the_copy_even_when_the_other_device_gains_an_identical_booking() {
    let identical = "UPDATE transactions SET amount_cents = -100, import_fp = 'F'";
    let shared = |account: i64| {
        format!(
            "INSERT INTO document_links(uuid, booking_id, account_id, url, updated_ms, rev)
                 SELECT 'u1', id, account_id, 'https://archiv.example/2', 5, 'r'
                   FROM transactions WHERE account_id = {account} AND external_id = 'mm-2'"
        )
    };
    for a_first in [true, false] {
        let dir = temp_dir("twin-link-shift");
        let a = open(&dir, "a.db");
        let c = comdirect(&a);
        giro(&a, c, "API1", &["bank-1", "bank-2"]);
        let twin_a = giro(&a, c, MM_GIRO, &["mm-1", "mm-2"]);
        exec(&a, identical);
        exec(&a, &shared(twin_a));
        drop(a);
        let a = open(&dir, "a.db"); // folds: the reference moves to bank-2
        assert_eq!(link_target(&a), "API1:bank-2:1");

        let b = open(&dir, "b.db");
        let cb = comdirect(&b);
        let twin_b = giro(&b, cb, MM_GIRO, &["mm-1", "mm-2", "mm-10"]);
        exec(&b, identical);
        exec(&b, &shared(twin_b));

        if a_first {
            merge(&a, &b);
            merge(&b, &a);
        } else {
            merge(&b, &a);
            merge(&a, &b);
        }
        merge(&a, &b);
        merge(&b, &a);
        assert_eq!(link_target(&a), "API1:bank-2:1", "a first: {a_first}");
        assert_eq!(link_target(&b), "API1:bank-2:1", "a first: {a_first}");
    }
}

// ------------------------------------- MoneyMoney twins without a bank login

const FINOM_IBAN: &str = "DE69100180000752999428";
const WALLET_IBAN: &str = "GB51TCCL04140405131923";

/// Account `ext` on login `c` (or none) with an IBAN and currency.
fn wallet(v: &Vault, c: Option<i64>, ext: &str, iban: &str, currency: &str) -> i64 {
    let db = v.db().unwrap();
    db.execute_batch("INSERT OR IGNORE INTO account_groups(id, name) VALUES (1, 'G')")
        .unwrap();
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, iban, currency, kind)
         VALUES (?1, 1, ?2, 'Girokonto', ?3, ?4, 'checking')",
        params![c, ext, iban, currency],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn booking(v: &Vault, account: i64, ext: &str, fp: &str) {
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, import_fp)
             VALUES (?1, ?2, '2026-01-01', -100, ?3)",
            params![account, ext, fp],
        )
        .unwrap();
}

#[test]
fn offline_loan_source_links_follow_a_folded_moneymoney_account() {
    let dir = temp_dir("loan-payment-folded-twin");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let twin = wallet(&a, None, "moneymoney-db:25:ba5a6b58", FINOM_IBAN, "EUR");
    booking(&a, twin, "mm-rate-1", "rate-1");
    let loan = a
        .create_offline_loan("Loan".into(), "EUR".into(), 1000, 500)
        .unwrap();
    let source = n(
        &a,
        "SELECT id FROM transactions WHERE external_id = 'mm-rate-1'",
    );
    a.mirror_offline_loan_payment(source, loan, 80).unwrap();
    merge(&b, &a);

    let c = comdirect(&a);
    let bank = wallet(&a, Some(c), FINOM_IBAN, FINOM_IBAN, "EUR");
    booking(&a, bank, "bank-rate-1", "rate-1");
    let new_source = n(
        &a,
        "SELECT id FROM transactions WHERE external_id = 'bank-rate-1'",
    );
    a.mirror_offline_loan_payment(new_source, loan, 80).unwrap();
    assert_eq!(super::twins::fold_twins(&a.db().unwrap()).unwrap(), 1);
    assert!(a.mirror_offline_loan_payment(new_source, loan, 80).is_err());

    both_ways(&a, &b);
    for v in [&a, &b] {
        let loan = n(v, "SELECT id FROM accounts WHERE kind = 'loan'");
        assert_eq!(
            n(
                v,
                &format!("SELECT balance_cents FROM accounts WHERE id = {loan}")
            ),
            -420
        );
        assert_eq!(
            n(
                v,
                &format!(
                    "SELECT count(*) FROM transactions WHERE account_id = {loan} AND deleted_ms IS NULL"
                )
            ),
            1
        );
        let source = n(
            v,
            "SELECT id FROM transactions WHERE external_id = 'bank-rate-1' AND deleted_ms IS NULL",
        );
        assert!(v.mirror_offline_loan_payment(source, loan, 80).is_err());
    }
}

#[test]
fn offline_loan_converges_when_two_devices_fold_the_same_rate_into_different_bank_accounts() {
    for reverse in [false, true] {
        let dir = temp_dir("loan-payment-competing-folds");
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        let imported = wallet(&a, None, "moneymoney-db:25:ba5a6b58", FINOM_IBAN, "EUR");
        booking(&a, imported, "mm-rate-1", "rate-1");
        a.create_offline_loan("Loan".into(), "EUR".into(), 1000, 500)
            .unwrap();
        merge(&b, &a);

        // Two real login identities keep the bank bookings distinct on merge.
        // The same imported booking is the explicit match on each device.
        for (vault, suffix) in [(&a, "a"), (&b, "b")] {
            let connection = vault
                .add_bank_connection(
                    ConnectorKind::Comdirect,
                    String::new(),
                    format!("login-{suffix}"),
                )
                .unwrap();
            let bank = wallet(
                vault,
                Some(connection),
                &format!("bank-{suffix}"),
                FINOM_IBAN,
                "EUR",
            );
            booking(vault, bank, &format!("rate-{suffix}"), "rate-1");
            assert_eq!(super::twins::fold_twins(&vault.db().unwrap()).unwrap(), 1);
            let source = n(
                vault,
                &format!("SELECT id FROM transactions WHERE external_id='rate-{suffix}'"),
            );
            let loan = n(vault, "SELECT id FROM accounts WHERE kind='loan'");
            vault.mirror_offline_loan_payment(source, loan, 80).unwrap();
        }

        if reverse {
            both_ways(&b, &a);
        } else {
            both_ways(&a, &b);
        }
        for vault in [&a, &b] {
            assert_eq!(
                n(
                    vault,
                    "SELECT balance_cents FROM accounts WHERE kind='loan'"
                ),
                -420
            );
            assert_eq!(
                n(
                    vault,
                    "SELECT COUNT(DISTINCT source_id) FROM offline_loan_payments"
                ),
                1
            );
            assert_eq!(
                text(
                    vault,
                    "SELECT DISTINCT t.external_id FROM offline_loan_payments p JOIN transactions t ON t.id=p.source_id"
                ),
                "rate-a"
            );
            let loan = n(vault, "SELECT id FROM accounts WHERE kind='loan'");
            for external_id in ["rate-a", "rate-b"] {
                let source = n(
                    vault,
                    &format!("SELECT id FROM transactions WHERE external_id='{external_id}'"),
                );
                assert!(vault.mirror_offline_loan_payment(source, loan, 80).is_err());
            }
        }

        // The active copy of the source changes if the first bank booking is removed.
        // Keep a second loan with no mirrored copy under the fallback source's key.
        let single_copy = a
            .create_offline_loan("Single copy".into(), "EUR".into(), 1000, 500)
            .unwrap();
        let preferred = n(&a, "SELECT id FROM transactions WHERE external_id='rate-a'");
        a.mirror_offline_loan_payment(preferred, single_copy, 80)
            .unwrap();
        exec(
            &a,
            "UPDATE transactions SET deleted_ms=1 WHERE external_id='rate-a'",
        );
        let fallback = n(&a, "SELECT id FROM transactions WHERE external_id='rate-b'");
        assert!(
            a.mirror_offline_loan_payment(fallback, single_copy, 80)
                .is_err()
        );
        both_ways(&a, &b);
        for vault in [&a, &b] {
            assert_eq!(
                text(
                    vault,
                    "SELECT DISTINCT t.external_id FROM offline_loan_payments p JOIN transactions t ON t.id=p.source_id"
                ),
                "rate-b"
            );
            assert_eq!(
                n(
                    vault,
                    "SELECT COUNT(*) FROM accounts WHERE kind='loan' AND balance_cents=-420"
                ),
                2
            );
        }
    }
}

#[test]
fn physical_account_dedup_preserves_loan_sources_and_incoming_aliases() {
    for (retained_deleted, retained_was_alias) in [(false, false), (true, false), (true, true)] {
        let dir = temp_dir("physical-dedup-loan-sources");
        let (local, stale) = (open(&dir, "local.db"), open(&dir, "stale.db"));
        let imported = wallet(&local, None, "imported", "", "EUR");
        booking(&local, imported, "mm-rate", "rate");
        let loan = local
            .create_offline_loan("Loan".into(), "EUR".into(), 1000, 500)
            .unwrap();
        let original_sql = "SELECT id FROM transactions WHERE external_id='mm-rate'";
        let original = n(&local, original_sql);
        merge(&stale, &local);
        let stale_loan = n(&stale, "SELECT id FROM accounts WHERE kind='loan'");
        stale
            .mirror_offline_loan_payment(n(&stale, original_sql), stale_loan, 80)
            .unwrap();

        let keep_login = comdirect(&local);
        exec(
            &local,
            &format!(
            "INSERT INTO bank_connections(connector, display_name, login_name)
             SELECT connector, display_name, login_name FROM bank_connections WHERE id={keep_login}"
        ),
        );
        let duplicate_login = n(&local, "SELECT MAX(id) FROM bank_connections");
        let add_source = |connection| {
            let account = wallet(&local, Some(connection), "bank-account", "", "EUR");
            booking(&local, account, "bank-rate", "rate");
            n(
                &local,
                &format!("SELECT id FROM transactions WHERE account_id={account}"),
            )
        };
        let retained = add_source(keep_login);
        let duplicate = add_source(duplicate_login);
        if retained_deleted {
            exec(
                &local,
                &format!("UPDATE transactions SET deleted_ms=3 WHERE id={retained}"),
            );
        }
        {
            let db = local.db().unwrap();
            crate::offline::loan_payments::move_source(&db, original, duplicate).unwrap();
            if retained_was_alias {
                crate::offline::loan_payments::move_source(&db, retained, duplicate).unwrap();
            }
        }
        exec(
            &local,
            &format!("UPDATE transactions SET deleted_ms=2 WHERE id={original}"),
        );
        let payment = local
            .mirror_offline_loan_payment(duplicate, loan, 80)
            .unwrap();

        assert_eq!(local.deduplicate_bank_connections().unwrap(), 1);
        assert_eq!(
            n(
                &local,
                &format!("SELECT COUNT(*) FROM transactions WHERE id={duplicate}")
            ),
            0
        );
        assert_eq!(
            n(
                &local,
                &format!("SELECT source_id FROM offline_loan_payments WHERE payment_id={payment}")
            ),
            retained
        );
        assert_eq!(
            n(
                &local,
                &format!("SELECT new_id FROM offline_loan_source_moves WHERE old_id={original}")
            ),
            retained
        );

        // The stale peer supplies a separate mirrored copy using the old ID.
        merge(&local, &stale);
        assert_eq!(
            n(
                &local,
                &format!("SELECT balance_cents FROM accounts WHERE id={loan}")
            ),
            -420
        );
        assert_eq!(n(&local, "SELECT COUNT(*) FROM offline_loan_payments"), 2);
        assert_eq!(
            n(
                &local,
                "SELECT COUNT(DISTINCT source_id) FROM offline_loan_payments"
            ),
            1
        );
    }
}

/// A login set up after the MoneyMoney import (Enable Banking) took over an
/// unlinked MoneyMoney account; another device brought the unlinked copy
/// back. It is a twin by IBAN and bookings: the fetch renamed most of them
/// to its own ids but kept their import fingerprints.
#[test]
fn unlinked_moneymoney_twin_is_folded_into_the_bank_account() {
    let dir = temp_dir("twin-unlinked");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    let bank = wallet(&v, Some(c), FINOM_IBAN, FINOM_IBAN, "EUR");
    booking(&v, bank, "eb-1", "F1");
    booking(&v, bank, "eb-2", "F2");
    booking(&v, bank, "mm-F3-0", "F3");
    let twin = wallet(&v, None, "moneymoney-db:25:ba5a6b58", FINOM_IBAN, "EUR");
    booking(&v, twin, "mm-F1-0", "F1");
    booking(&v, twin, "mm-F2-0", "F2");
    booking(&v, twin, "mm-F3-0", "F3");
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        n(&v, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
        1
    );
    assert_eq!(
        n(
            &v,
            "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL"
        ),
        3
    );
    let db = v.db().unwrap();
    assert_eq!(
        crate::sync_merge::twins::folded_into(&db, twin).unwrap(),
        Some(bank)
    );
}

/// Finom's EUR and USD wallets share one IBAN: each unlinked empty copy goes
/// to the wallet in its own currency.
#[test]
fn unlinked_empty_wallets_fold_by_currency() {
    let dir = temp_dir("twin-wallets");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    let usd = wallet(&v, Some(c), "GB51:USD", WALLET_IBAN, "USD");
    let eur = wallet(&v, Some(c), "GB51:EUR", WALLET_IBAN, "EUR");
    wallet(&v, None, "moneymoney-db:26:ed66cd04", WALLET_IBAN, "USD");
    wallet(&v, None, "moneymoney-db:27:ed66cd04", WALLET_IBAN, "EUR");
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        text(
            &v,
            "SELECT group_concat(id) FROM (SELECT id FROM accounts WHERE deleted_ms IS NULL ORDER BY id)"
        ),
        format!("{usd},{eur}")
    );
}

/// Without IBAN an unlinked account is not tied to any bank account.
#[test]
fn unlinked_moneymoney_account_without_iban_stays() {
    let dir = temp_dir("twin-noiban");
    let v = open(&dir, "a.db");
    let c = comdirect(&v);
    exec(&v, "INSERT INTO account_groups(id, name) VALUES (1, 'G')");
    exec(
        &v,
        &format!(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, account_number, kind)
             VALUES ({c}, 1, 'depot:1', 'Depot', '42', 'brokerage'),
                    (NULL, 1, 'moneymoney-db:9:x', 'Depot', '42', 'brokerage')"
        ),
    );
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        n(&v, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
        2
    );
}

/// B never fetched and holds the unlinked MoneyMoney account that A's fetch
/// took over: the merge maps them onto each other, B links it to the login.
#[test]
fn merge_matches_an_unlinked_moneymoney_account_a_fetch_took_over() {
    let dir = temp_dir("twin-merge-unlinked");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let acc = wallet(&a, None, "moneymoney-db:25:ba5a6b58", FINOM_IBAN, "EUR");
    booking(&a, acc, "mm-F1-0", "F1");
    booking(&a, acc, "mm-F2-0", "F2");
    exec(&a, "UPDATE accounts SET created_ms = 1");
    both_ways(&a, &b);
    let c = comdirect(&a);
    exec(&a, "UPDATE bank_connections SET created_ms = 1");
    let mut remote = remote_account(FINOM_IBAN);
    remote.iban = FINOM_IBAN.into();
    let fetch = crate::connectors::FetchResult {
        accounts: vec![remote],
        transactions: vec![remote_tx(FINOM_IBAN, "b1")],
        ..Default::default()
    };
    crate::connectors::store_fetch(&a, ConnectorKind::Comdirect, c, fetch).unwrap();
    assert_eq!(text(&a, "SELECT external_ref FROM accounts"), FINOM_IBAN);
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(
            text(
                v,
                "SELECT group_concat(external_ref) FROM accounts WHERE deleted_ms IS NULL"
            ),
            FINOM_IBAN
        );
        assert_eq!(
            n(
                v,
                "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL"
            ),
            3
        );
    }
}
#[test]
fn category_role_merge_converges_in_every_order() {
    let roles = [
        None,
        Some("Freizeit"),
        Some("Einnahmen"),
        Some("Umbuchungen"),
        Some("import:transfers"),
    ];
    let merge = |a: Option<&str>, b: Option<&str>| {
        let mut role = a.map(str::to_owned);
        super::categories::merge_category_role(&mut role, b.map(str::to_owned));
        role
    };
    for a in roles {
        assert_eq!(merge(a, a).as_deref(), a);
        for b in roles {
            assert_eq!(merge(a, b), merge(b, a));
            for c in roles {
                assert_eq!(
                    merge(merge(a, b).as_deref(), c),
                    merge(a, merge(b, c).as_deref()),
                    "{a:?}, {b:?}, {c:?}"
                );
            }
        }
    }
}

#[test]
fn deleting_the_last_account_of_a_login_drops_its_portal_cookies() {
    let v = open(&temp_dir("cookiedel"), "a.db");
    let (c, a1, a2, _) = bank_fixture(&v);
    let key = format!("web.secret_cookies.{c}");
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO settings(key, value, is_secret) VALUES (?1, '[]', 1)",
            [&key],
        )
        .unwrap();
    let cookies = format!("SELECT count(*) FROM settings WHERE key = '{key}'");
    v.set_account_archived(a1, true).unwrap();
    v.set_account_archived(a2, true).unwrap();
    v.delete_account(a1).unwrap();
    assert_eq!(n(&v, &cookies), 1, "login still has an account");
    v.delete_account(a2).unwrap();
    assert_eq!(n(&v, &cookies), 0);
}

/// The browser data store of a portal login (#3001) goes with the login, whichever path
/// deleted it: its identifier moves to the list the app removes the stores from, so a
/// later login never reuses the session.
#[test]
fn deleting_a_login_hands_its_portal_store_to_the_app() {
    let dir = temp_dir("portalstore");
    let v = open(&dir, "a.db");
    let (c, a1, a2, _) = bank_fixture(&v);
    exec(
        &v,
        "INSERT INTO bank_connections(connector, display_name, login_name, bank_code)
         VALUES ('enablebanking:amex', 'Amex 2', '', '')",
    );
    let other = n(&v, "SELECT max(id) FROM bank_connections");
    let key = |id: i64| format!("web.portal_store.{id}");
    let removed = || v.get_setting("web.portal_store.removed".into()).unwrap();
    let (store_c, store_other) = (
        "7A3C9E2B-1D4F-4A8B-9C6E-5F2D8B1A3E70",
        "0B6D2F81-9E3A-4C57-8D1B-2A4F6E9C0D35",
    );
    v.set_setting(key(c), store_c.into()).unwrap();
    v.set_setting(key(other), store_other.into()).unwrap();

    // deleting the last (archived) account deletes the login as well
    v.set_account_archived(a1, true).unwrap();
    v.set_account_archived(a2, true).unwrap();
    v.delete_account(a1).unwrap();
    assert_eq!(removed(), None, "login still has an account");
    v.delete_account(a2).unwrap();
    assert_eq!(v.get_setting(key(c)).unwrap(), None);
    assert_eq!(removed().as_deref(), Some(store_c));
    assert_eq!(
        v.get_setting(key(other)).unwrap().as_deref(),
        Some(store_other)
    );

    v.delete_bank_connection(other).unwrap();
    assert_eq!(
        removed().as_deref(),
        Some(format!("{store_c}\n{store_other}").as_str())
    );
    // the purge on opening runs again for every deleted login: no store twice
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(
        v.get_setting("web.portal_store.removed".into())
            .unwrap()
            .as_deref(),
        Some(format!("{store_c}\n{store_other}").as_str())
    );
}

/// What the app still has to remove belongs to this device: a restore neither drops the
/// list nor brings in the one of the backup.
#[test]
fn a_restore_keeps_the_stores_this_device_still_has_to_remove() {
    let dir = temp_dir("portalrestore");
    let key = || "web.portal_store.removed".to_string();
    let v = open(&dir, "a.db");
    v.set_setting(key(), "store-of-the-backup".into()).unwrap();
    let backup = dir.join("a.bak").to_string_lossy().to_string();
    v.write_backup(backup.clone(), "password-123".into())
        .unwrap();
    v.set_setting(key(), "store-of-this-device".into()).unwrap();
    v.restore_backup(backup, "password-123".into()).unwrap();
    assert_eq!(
        v.get_setting(key()).unwrap().as_deref(),
        Some("store-of-this-device")
    );
}

/// Queueing and forgetting app-removed stores are single core calls on the same
/// list the purge writes, so neither path overwrites an entry of the other.
#[test]
fn portal_store_removals_are_appended_and_forgotten_without_losing_others() {
    let dir = temp_dir("portalstore_queue");
    let v = open(&dir, "a.db");
    let removed = || v.get_setting("web.portal_store.removed".into()).unwrap();
    v.queue_portal_store_removal("store-a".into()).unwrap();
    v.queue_portal_store_removal("store-b".into()).unwrap();
    v.queue_portal_store_removal("store-a".into()).unwrap();
    assert_eq!(removed().as_deref(), Some("store-a\nstore-b"));

    v.forget_portal_store_removals(vec!["store-b".into()])
        .unwrap();
    assert_eq!(removed().as_deref(), Some("store-a"));
    v.queue_portal_store_removal("store-c".into()).unwrap();
    v.forget_portal_store_removals(vec!["store-a".into()])
        .unwrap();
    assert_eq!(removed().as_deref(), Some("store-c"));

    v.forget_portal_store_removals(vec!["store-c".into()])
        .unwrap();
    assert_eq!(removed(), None, "an empty list removes the setting");
}

/// Claiming and confirming a portal store couple liveness and the mapping in one
/// transaction: a live login keeps its UUID, a different store is queued, and a
/// deleted login never gets a new store.
#[test]
fn portal_store_claim_and_confirm_stay_bound_to_the_live_login() {
    let dir = temp_dir("portalstore_claim");
    let v = open(&dir, "a.db");
    let (c, _, _, _) = bank_fixture(&v);
    let first = "11111111-1111-4111-8111-111111111111";
    let second = "22222222-2222-4222-8222-222222222222";
    let other = "33333333-3333-4333-8333-333333333333";
    let store_key = format!("web.portal_store.{c}");
    let removed = || v.get_setting("web.portal_store.removed".into()).unwrap();

    assert_eq!(
        v.claim_portal_store(c, first.into()).unwrap().as_deref(),
        Some(first)
    );
    assert_eq!(
        v.claim_portal_store(c, second.into()).unwrap().as_deref(),
        Some(first),
        "an existing mapping is reused"
    );
    assert!(v.confirm_portal_store(c, first.into()).unwrap());

    // A different store for a live login is not mapped: queue it, keep the mapping.
    assert!(!v.confirm_portal_store(c, other.into()).unwrap());
    assert_eq!(
        v.get_setting(store_key.clone()).unwrap().as_deref(),
        Some(first)
    );
    assert_eq!(removed().as_deref(), Some(other));

    v.delete_bank_connection(c).unwrap();
    assert_eq!(v.claim_portal_store(c, second.into()).unwrap(), None);
    assert_eq!(v.get_setting(store_key.clone()).unwrap(), None);
    // A restored/leftover mapping on a deleted login is retired instead of reused.
    v.set_setting(store_key.clone(), first.into()).unwrap();
    assert_eq!(v.claim_portal_store(c, second.into()).unwrap(), None);
    assert_eq!(v.get_setting(store_key).unwrap(), None);
    let listed = removed().unwrap_or_default();
    assert!(listed.lines().any(|l| l == first));
    assert!(listed.lines().any(|l| l == other));
}

fn connection_settings(v: &Vault, c: i64) -> i64 {
    n(
        v,
        &format!(
            "SELECT count(*) FROM settings WHERE key IN ('pin.conn.{c}', 'pin.conn.{c}.login',
                 'fints.rah10.private.{c}', 'fints.rah10.counter.{c}', 'fints.rah10.bank_keys.{c}')"
        ),
    )
}

fn store_connection_secrets(v: &Vault, c: i64) {
    v.set_connection_pin(c, Some("1234".into())).unwrap();
    let db = v.db().unwrap();
    for key in [
        format!("pin.conn.{c}.login"),
        format!("fints.rah10.private.{c}"),
        format!("fints.rah10.counter.{c}"),
        format!("fints.rah10.bank_keys.{c}"),
    ] {
        db.execute(
            "INSERT INTO settings(key, value, is_secret) VALUES (?1, 'dummy', 1)",
            [key],
        )
        .unwrap();
    }
}

#[test]
fn merged_connection_deletion_purges_the_stored_secrets() {
    let dir = temp_dir("conndel-merge");
    let a = open(&dir, "a.db");
    let b = open(&dir, "b.db");
    let (ca, ..) = bank_fixture(&a);
    let (cb, ..) = bank_fixture(&b);
    store_connection_secrets(&b, cb);
    assert_eq!(connection_settings(&b, cb), 5);

    a.delete_bank_connection(ca).unwrap();
    merge(&b, &a);

    assert_eq!(
        n(
            &b,
            &format!("SELECT count(*) FROM bank_connections WHERE id = {cb} AND deleted_ms > 0")
        ),
        1
    );
    assert_eq!(connection_settings(&b, cb), 0);
}

#[test]
fn opening_purges_secrets_of_connections_deleted_earlier() {
    let dir = temp_dir("conndel-open");
    let v = open(&dir, "a.db");
    let (c, ..) = bank_fixture(&v);
    store_connection_secrets(&v, c);
    // a deletion merged by an older version: tombstone, secrets still there
    v.db()
        .unwrap()
        .execute(
            "UPDATE bank_connections SET deleted_ms = 1 WHERE id = ?1",
            [c],
        )
        .unwrap();
    assert_eq!(connection_settings(&v, c), 5);
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(connection_settings(&v, c), 0);
}

/// A depot from the bank and its imported twin (same account number); the
/// twin holds `positions` and one securities transaction. Returns (bank, twin).
fn depot_pair(v: &Vault, positions: usize) -> (i64, i64) {
    let c = comdirect(v);
    exec(
        v,
        "INSERT OR IGNORE INTO account_groups(id, name) VALUES (1, 'G')",
    );
    let db = v.db().unwrap();
    let add = |ext: &str| -> i64 {
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, account_number, currency, kind)
             VALUES (?1, 1, ?2, 'Depot', '9001', 'EUR', 'brokerage')",
            params![c, ext],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    let bank = add("depot:E5AA");
    let twin = add("moneymoney-db:22:4de55d4e");
    for i in 0..positions {
        db.execute(
            "INSERT INTO holdings(account_id, isin, name, quantity, value_cents) VALUES (?1, ?2, 'Fonds', 1, 100000)",
            params![twin, format!("DE000000000{i}")],
        )
        .unwrap();
    }
    db.execute(
        "INSERT INTO security_transactions(account_id, external_id, booking_date, isin, direction)
         VALUES (?1, 'st-1', '2026-11-01', 'DE0000000000', 'buy')",
        [twin],
    )
    .unwrap();
    (bank, twin)
}

fn positions_of(v: &Vault, account: i64) -> i64 {
    n(
        v,
        &format!("SELECT count(*) FROM holdings WHERE account_id = {account}"),
    )
}

/// Folding a depot twin moves its positions and securities transactions to
/// the bank depot – before, the bank depot showed 0 until its next fetch.
#[test]
fn folded_depot_twin_hands_over_positions() {
    let dir = temp_dir("twin-depot-holdings");
    let v = open(&dir, "a.db");
    let (bank, twin) = depot_pair(&v, 2);
    drop(v);
    let v = open(&dir, "a.db");
    assert!(
        n(
            &v,
            &format!("SELECT deleted_ms IS NOT NULL FROM accounts WHERE id = {twin}")
        ) == 1
    );
    assert_eq!(positions_of(&v, bank), 2);
    assert_eq!(positions_of(&v, twin), 0);
    assert_eq!(
        n(
            &v,
            &format!("SELECT count(*) FROM security_transactions WHERE account_id = {bank}")
        ),
        1
    );
}

/// The bank depot already fetched its inventory, empty (all sold): the
/// twin's older positions are dropped, not handed over, and do not come
/// back on a later open.
#[test]
fn twin_positions_do_not_override_a_fetched_empty_depot() {
    let dir = temp_dir("twin-depot-fetched-empty");
    let v = open(&dir, "a.db");
    let (bank, twin) = depot_pair(&v, 2);
    exec(
        &v,
        &format!(
            "INSERT INTO depot_observations(account_id, kind, position, source, observed_ms, value_date, currency, value_cents, confirmed)
             VALUES ({bank}, 'total', '', 'fetch', 1, '2026-11-10', 'EUR', 0, 1)"
        ),
    );
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(positions_of(&v, bank), 0);
    assert_eq!(positions_of(&v, twin), 0);
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(positions_of(&v, bank), 0);
}

/// A fetch that brought only the balance (no inventory, unconfirmed) is no
/// inventory of the bank's own: the twin's positions still move over.
#[test]
fn twin_positions_move_to_a_depot_that_only_fetched_its_balance() {
    let dir = temp_dir("twin-depot-balance-only");
    let v = open(&dir, "a.db");
    let (bank, twin) = depot_pair(&v, 2);
    exec(
        &v,
        &format!(
            "INSERT INTO depot_observations(account_id, kind, position, source, observed_ms, value_date, currency, value_cents, confirmed)
             VALUES ({bank}, 'total', '', 'fetch', 1, '2026-11-10', 'EUR', 200000, 0)"
        ),
    );
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(positions_of(&v, bank), 2);
    assert_eq!(positions_of(&v, twin), 0);
}

/// The bank depot's own positions (from a fetch) are newer: they stay, the
/// twin's are dropped.
#[test]
fn bank_depot_with_positions_keeps_its_own() {
    let dir = temp_dir("twin-depot-own");
    let v = open(&dir, "a.db");
    let (bank, twin) = depot_pair(&v, 2);
    exec(
        &v,
        &format!(
            "INSERT INTO holdings(account_id, isin, name, quantity, value_cents) VALUES ({bank}, 'DE000BANK001', 'Aktie', 3, 50000)"
        ),
    );
    drop(v);
    let v = open(&dir, "a.db");
    assert_eq!(positions_of(&v, bank), 1);
    assert_eq!(positions_of(&v, twin), 0);
}

/// CodeRabbit (#1852): dates merge by revision only between two manual bookings; a manual
/// booking paired with an incoming statement booking keeps its dates and their stamp.
#[test]
fn incoming_statement_booking_does_not_take_the_manual_date_stamp() {
    let setup = |tag: &str, ext: &str, date: &str, stamp: i64| {
        let v = open(&temp_dir(tag), "d.db");
        v.db()
            .unwrap()
            .execute_batch(&format!(
                "INSERT INTO account_groups(id, name) VALUES (1, 'G');
                 INSERT INTO accounts(id, group_id, external_ref, name) VALUES (1, 1, 'DE1', 'A');
                 INSERT INTO transactions(id, account_id, external_id, import_fp, booking_date, amount_cents, counterparty, date_ms)
                     VALUES (1, 1, '{ext}', 'fp-1', '{date}', -500, 'Shop', {stamp});"
            ))
            .unwrap();
        v
    };
    let manual = setup("dates-manual", "manual-1", "2026-01-01", 100);
    let statement = setup("dates-statement", "csv-1", "2026-01-05", 200);
    manual
        .merge_other_vault(statement.file_path(), vec![7u8; 32])
        .unwrap();
    let db = manual.db().unwrap();
    let rows: Vec<(String, i64)> = db
        .prepare("SELECT booking_date, date_ms FROM transactions WHERE deleted_ms IS NULL")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(rows, [("2026-01-01".to_string(), 100)]);
}

#[test]
fn reopening_an_account_does_not_restore_old_bookings_from_an_offline_vault() {
    for (switched, offline_first) in [(false, true), (true, false), (true, true)] {
        let dir = temp_dir("fresh-account-merge");
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        let c = a
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
            .unwrap();
        let fetch = |booking| {
            let mut target = remote_account("DE1");
            target.iban = "DE89370400440532013000".into();
            target.account_number = "0532013000".into();
            crate::connectors::FetchResult {
                accounts: vec![target, remote_account("DE2")],
                transactions: vec![remote_tx("DE1", booking)],
                ..Default::default()
            }
        };
        crate::connectors::store_fetch(&a, ConnectorKind::Comdirect, c, fetch("old")).unwrap();
        both_ways(&a, &b);
        let old = n(&a, "SELECT id FROM accounts WHERE external_ref = 'DE1'");
        a.set_account_archived(old, true).unwrap();
        a.delete_account(old).unwrap();
        a.clone()
            .set_connection_account_choices(c, vec!["DE1".into(), "DE2".into()])
            .unwrap();
        crate::connectors::store_fetch(&a, ConnectorKind::Comdirect, c, fetch("fresh")).unwrap();
        if switched {
            b.db().unwrap().execute(
            "UPDATE accounts SET external_ref = ?1 || external_ref WHERE external_ref = 'DE1'",
            [crate::vault::connections::SWITCH_MARK],
        ).unwrap();
        }
        if offline_first {
            both_ways(&b, &a);
        } else {
            both_ways(&a, &b);
        }
        for v in [&a, &b] {
            assert_eq!(
                n(v, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
                2
            );
            assert_eq!(
                n(
                    v,
                    "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL"
                ),
                1
            );
            assert_eq!(
                text(
                    v,
                    "SELECT external_id FROM transactions WHERE deleted_ms IS NULL"
                ),
                "fresh"
            );
        }
    }
}

#[test]
fn login_edit_keeps_one_connection_after_sync() {
    let dir = temp_dir("login-edit");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let (connection, account, _, _) = bank_fixture(&a);
    merge(&b, &a);
    let account_identity = account_key(&a.db().unwrap(), account).unwrap();
    let peer = n(
        &b,
        "SELECT id FROM bank_connections WHERE deleted_ms IS NULL",
    );
    b.set_connection_session(peer, "session=synthetic".into())
        .unwrap();

    let check = |v: &Vault, login: &str| {
        assert_eq!(
            uuids(
                v,
                "SELECT login_name FROM bank_connections WHERE deleted_ms IS NULL"
            ),
            [login]
        );
        assert_eq!(
            n(v, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
            3
        );
        assert_eq!(
            n(
                v,
                "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL"
            ),
            3
        );
    };
    check(&a, "me");
    check(&b, "me");
    a.update_bank_connection(connection, "Bank".into(), "other-login".into())
        .unwrap();
    check(&a, "other-login");
    merge(&b, &a);
    check(&b, "other-login");
    assert_eq!(
        n(
            &b,
            "SELECT json_extract(state_json, '$.cookies') IS NULL FROM bank_connections WHERE deleted_ms IS NULL"
        ),
        1
    );
    // Receiving the same edit again must not invalidate a newly acquired session.
    b.set_connection_session(peer, "session=new".into())
        .unwrap();
    both_ways(&a, &b);
    check(&a, "other-login");
    check(&b, "other-login");
    assert_eq!(
        text(
            &b,
            "SELECT json_extract(state_json, '$.cookies') FROM bank_connections WHERE deleted_ms IS NULL"
        ),
        "session=new"
    );
    assert_eq!(
        account_key(&a.db().unwrap(), account).unwrap(),
        account_identity
    );
}

#[test]
fn concurrent_login_edits_converge_and_a_later_edit_wins() {
    for reverse in [false, true] {
        let dir = temp_dir(if reverse {
            "login-tie-ba"
        } else {
            "login-tie-ab"
        });
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        let add = |v: &Vault| {
            v.add_bank_connection(ConnectorKind::Comdirect, "Bank".into(), "original".into())
                .unwrap()
        };
        let (ca, cb) = (add(&a), add(&b));
        // Establish that these independently added logins represent the same
        // access before the two devices edit it offline.
        both_ways(&a, &b);
        a.update_bank_connection(ca, "Bank".into(), "alpha".into())
            .unwrap();
        b.update_bank_connection(cb, "Bank".into(), "zulu".into())
            .unwrap();
        // Pin both edit times in the future to exercise the tie and clock skew.
        let future = crate::dates::now_ms() + 60_000;
        for v in [&a, &b] {
            v.db()
                .unwrap()
                .execute("UPDATE bank_connections SET login_ms = ?1", [future])
                .unwrap();
        }
        if reverse {
            both_ways(&b, &a);
        } else {
            both_ways(&a, &b);
        }
        for v in [&a, &b] {
            assert_eq!(
                uuids(
                    v,
                    "SELECT login_name FROM bank_connections WHERE deleted_ms IS NULL"
                ),
                ["zulu"]
            );
        }
        a.update_bank_connection(ca, "New label".into(), "zulu".into())
            .unwrap();
        assert_eq!(
            n(
                &a,
                "SELECT login_ms FROM bank_connections WHERE deleted_ms IS NULL"
            ),
            future
        );
        a.update_bank_connection(ca, "New label".into(), "alpha".into())
            .unwrap();
        assert!(
            n(
                &a,
                "SELECT login_ms FROM bank_connections WHERE deleted_ms IS NULL"
            ) > future
        );
        both_ways(&a, &b);
        assert_eq!(
            text(
                &b,
                "SELECT login_name FROM bank_connections WHERE deleted_ms IS NULL"
            ),
            "alpha"
        );
    }
}

/// SQLite gives a new login the id of a removed one: nothing stored under that id may
/// reach it, whether it is added here, with a TAN medium of its own, or by a merge.
#[test]
fn a_new_login_starts_without_settings_left_under_its_id() {
    let dir = temp_dir("left-settings");
    let peer = open(&dir, "peer.db");
    add_login_with_booking(&peer, "neu", "N");
    for way in ["added", "with TAN medium", "merged"] {
        let v = open(&dir, &format!("{way}.db"));
        let first = add_login_with_booking(&v, "erste", "E");
        v.set_connection_pin(first, Some("pin-erste".into()))
            .unwrap();
        let id = first + 1;
        for key in [
            "pin.conn.{}",
            "pin.conn.{}.login",
            "fints.tan_medium.{}",
            "fints.tan_function.{}",
            "fints.customer_id.{}",
            "fints.rah10.private.{}",
            "fints.rah10.counter.{}",
            "fints.rah10.bank_keys.{}",
            "paypal.client_id.conn.{}",
            "paypal.client_secret.conn.{}",
            "enablebanking.application_id.{}",
            "enablebanking.private_key_pem.{}",
            "web.secret_cookies.{}",
            "web.portal_store.{}",
            "documents.fetch.{}",
            "documents.fetch.off_since.{}",
            "documents.fetch.catchup.{}",
            "sharinbox.rights.{}",
            "sync.history.{}",
            "comdirect.postbox.{}",
            "comdirect.postbox.last.{}",
            "comdirect.postbox.failed.{}",
            "sync.schedule.{}",
            "sync.all_excluded.{}",
            "sync.all_includes_portal.{}",
            "autoSync.attempt.{}",
            "autoSync.sca_block.{}",
        ] {
            let key = key.replace("{}", &id.to_string());
            v.set_setting(key, "rest".into()).unwrap();
        }
        match way {
            "added" => {
                add_login_with_booking(&v, "neu", "N");
            }
            "merged" => {
                merge(&v, &peer);
            }
            _ => {
                let url = "https://fints.example.com/fints".to_string();
                v.add_fints_connection(
                    "33020000".into(),
                    url,
                    "Bank".into(),
                    "neu".into(),
                    "Handy".into(),
                )
                .unwrap();
            }
        }
        let new = n(
            &v,
            "SELECT id FROM bank_connections WHERE login_name = 'neu'",
        );
        assert_eq!(new, id, "{way}: the id is used again");
        let left = uuids(&v, "SELECT key FROM settings WHERE value = 'rest'");
        // the browser data of the removed login is listed for the app to delete (#3001)
        assert_eq!(left, ["web.portal_store.removed"], "{way}");
        let own = v.get_setting(format!("fints.tan_medium.{id}")).unwrap();
        assert_eq!(own.is_some(), way == "with TAN medium");
        let pin = v.get_setting(format!("pin.conn.{first}")).unwrap();
        assert_eq!(pin.as_deref(), Some("pin-erste"), "{way}");
    }
}

#[test]
fn reusing_a_login_after_an_edit_creates_a_distinct_connection_on_both_devices() {
    let dir = temp_dir("reused-login");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let add = |v: &Vault| {
        v.add_bank_connection(ConnectorKind::Comdirect, "Bank".into(), "first".into())
            .unwrap()
    };
    let first = add(&a);
    a.update_bank_connection(first, "Bank".into(), "second".into())
        .unwrap();
    merge(&b, &a);
    let new_a = add(&a);
    let new_b = add(&b);
    let new_key = connection_key(&a.db().unwrap(), new_a).unwrap();
    assert_ne!(connection_key(&a.db().unwrap(), first).unwrap(), new_key);
    assert_eq!(connection_key(&b.db().unwrap(), new_b).unwrap(), new_key);
    both_ways(&a, &b);
    assert_eq!(
        uuids(
            &b,
            "SELECT login_name FROM bank_connections WHERE deleted_ms IS NULL ORDER BY login_name"
        ),
        ["first", "second"]
    );
}

fn add_login_with_booking(v: &Vault, login: &str, account_ref: &str) -> i64 {
    let c = v
        .add_bank_connection(ConnectorKind::Comdirect, "Bank".into(), login.into())
        .unwrap();
    let db = v.db().unwrap();
    db.execute(
        "INSERT OR IGNORE INTO account_groups(id, name) VALUES (1, 'G')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name) VALUES (?1, 1, ?2, ?2)",
        params![c, account_ref],
    )
    .unwrap();
    let account = db.last_insert_rowid();
    db.execute("INSERT INTO transactions(account_id, external_id, booking_date, amount_cents) VALUES (?1, 'booking', '2026-01-01', -5)", [account]).unwrap();
    c
}

fn live_login_accounts(v: &Vault) -> Vec<String> {
    uuids(
        v,
        "SELECT c.login_name || '/' || a.external_ref FROM accounts a
        JOIN bank_connections c ON c.id = a.connection_id
        WHERE c.deleted_ms IS NULL AND a.deleted_ms IS NULL ORDER BY 1",
    )
}

#[test]
fn independent_login_setup_before_receiving_the_rename_preserves_both_accesses() {
    for reverse in [false, true] {
        let dir = temp_dir(if reverse {
            "reuse-before-ba"
        } else {
            "reuse-before-ab"
        });
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        let original = add_login_with_booking(&a, "old", "A");
        a.update_bank_connection(original, "Bank".into(), "new".into())
            .unwrap();
        add_login_with_booking(&b, "old", "B");
        let (first, second) = if reverse { (&a, &b) } else { (&b, &a) };
        merge(first, second);
        let expected = ["new/A", "old/B"];
        assert_eq!(live_login_accounts(first), expected);
        merge(second, first);
        merge(first, second);
        for v in [&a, &b] {
            assert_eq!(live_login_accounts(v), expected);
            assert_eq!(
                n(
                    v,
                    "SELECT count(*) FROM bank_connections WHERE deleted_ms IS NULL"
                ),
                2
            );
            assert_eq!(
                n(
                    v,
                    "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL"
                ),
                2
            );
        }
    }
}

#[test]
fn independent_login_setup_with_two_unseen_edits_keeps_the_accesses_separate() {
    let dir = temp_dir("unseen-login-edits");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let first = add_login_with_booking(&a, "old", "A");
    a.update_bank_connection(first, "Bank".into(), "alpha".into())
        .unwrap();
    let second = add_login_with_booking(&b, "old", "B");
    b.update_bank_connection(second, "Bank".into(), "zulu".into())
        .unwrap();
    merge(&a, &b);
    merge(&b, &a);
    for v in [&a, &b] {
        assert_eq!(live_login_accounts(v), ["alpha/A", "zulu/B"]);
    }
}

#[test]
fn independent_login_setup_after_a_rename_matches_the_current_login() {
    for reverse in [false, true] {
        let dir = temp_dir(if reverse {
            "current-login-ba"
        } else {
            "current-login-ab"
        });
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        let original = add_login_with_booking(&a, "old", "shared");
        a.update_bank_connection(original, "Bank".into(), "new".into())
            .unwrap();
        add_login_with_booking(&b, "new", "shared");
        let stale = dir.join("before-merge.db").to_string_lossy().into_owned();
        b.write_snapshot(stale.clone()).unwrap();
        let (first, second) = if reverse { (&a, &b) } else { (&b, &a) };
        merge(first, second);
        assert_eq!(live_login_accounts(first), ["new/shared"]);
        merge(second, first);
        a.update_bank_connection(original, "Bank".into(), "latest".into())
            .unwrap();
        merge(&b, &a);
        // A never created B's original row. Only the learned alias can match
        // B's old snapshot now that the current logins also differ.
        a.merge_other_vault(stale.clone(), vec![7; 32]).unwrap();
        b.merge_other_vault(stale, vec![7; 32]).unwrap();
        merge(&a, &b);
        for v in [&a, &b] {
            assert_eq!(live_login_accounts(v), ["latest/shared"]);
            assert_eq!(
                n(
                    v,
                    "SELECT count(*) FROM bank_connections WHERE deleted_ms IS NULL"
                ),
                1
            );
            assert_eq!(
                n(
                    v,
                    "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL"
                ),
                1
            );
        }
    }
}

#[test]
fn v63_login_reuse_during_upgrade_distinguishes_copies_and_separate_creations() {
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vault-v63.girocrab");
    let key = vec![0x47; 32];
    for same_creation in [false, true] {
        let dir = temp_dir(if same_creation {
            "v63-copy"
        } else {
            "v63-reuse"
        });
        let (pa, pb) = (dir.join("a.db"), dir.join("b.db"));
        for (path, created) in [(&pa, 10), (&pb, if same_creation { 10 } else { 30 })] {
            std::fs::copy(&fixture, path).unwrap();
            let db = Connection::open(path).unwrap();
            Vault::apply_key(&db, &key).unwrap();
            db.execute(
                "INSERT INTO bank_connections(connector, display_name, login_name, created_ms)
                 VALUES ('comdirect', 'Fixture', 'old', ?1)",
                [created],
            )
            .unwrap();
        }
        let a = Vault::open(pa.to_string_lossy().into(), key.clone()).unwrap();
        let id = a
            .db()
            .unwrap()
            .query_row(
                "SELECT id FROM bank_connections WHERE display_name = 'Fixture'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        a.update_bank_connection(id, "Fixture".into(), "new".into())
            .unwrap();
        a.merge_other_vault(pb.to_string_lossy().into(), key.clone())
            .unwrap();
        let b = Vault::open(pb.to_string_lossy().into(), key.clone()).unwrap();
        b.merge_other_vault(a.file_path(), key.clone()).unwrap();
        for v in [&a, &b] {
            let logins = uuids(
                v,
                "SELECT login_name FROM bank_connections WHERE display_name = 'Fixture' AND deleted_ms IS NULL ORDER BY login_name",
            );
            if same_creation {
                assert_eq!(logins, ["new"]);
            } else {
                assert_eq!(logins, ["new", "old"]);
            }
        }
    }
}

#[test]
fn login_edit_syncs_with_a_v62_peer_on_its_first_merge() {
    let dir = temp_dir("login-upgrade");
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vault-v62.girocrab");
    let (path_a, path_b) = (dir.join("a.db"), dir.join("b.db"));
    for path in [&path_a, &path_b] {
        std::fs::copy(&fixture, path).unwrap();
    }
    let key = vec![0x47; 32];
    let (id, original_key) = {
        let old = Connection::open(&path_a).unwrap();
        Vault::apply_key(&old, &key).unwrap();
        assert_eq!(
            old.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            62
        );
        old.query_row("SELECT id, connector || '|demo-musterbank|' || bank_code FROM bank_connections WHERE login_name = 'demo-musterbank'", [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))).unwrap()
    };
    let a = Vault::open(path_a.to_string_lossy().into(), key.clone()).unwrap();
    assert_eq!(connection_key(&a.db().unwrap(), id).unwrap(), original_key);
    assert_eq!(
        n(
            &a,
            "SELECT count(*) FROM bank_connections WHERE sync_key IS NULL OR login_ms <> 0"
        ),
        0
    );
    let totals = |v: &Vault| {
        (
            n(
                v,
                "SELECT count(*) FROM bank_connections WHERE deleted_ms IS NULL",
            ),
            n(v, "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
            n(
                v,
                "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL",
            ),
        )
    };
    let before = totals(&a);
    a.update_bank_connection(id, "Bank".into(), "edited".into())
        .unwrap();
    // B is still v62. The merge upgrades it before trying to match connections.
    a.merge_other_vault(path_b.to_string_lossy().into(), key.clone())
        .unwrap();
    let b = Vault::open(path_b.to_string_lossy().into(), key.clone()).unwrap();
    assert_eq!(connection_key(&b.db().unwrap(), id).unwrap(), original_key);
    b.merge_other_vault(a.file_path(), key.clone()).unwrap();
    a.merge_other_vault(b.file_path(), key).unwrap();
    for v in [&a, &b] {
        assert_eq!(totals(v), before);
        assert_eq!(
            v.db()
                .unwrap()
                .query_row(
                    "SELECT login_name FROM bank_connections WHERE sync_key = ?1",
                    [&original_key],
                    |r| r.get::<_, String>(0)
                )
                .unwrap(),
            "edited"
        );
    }
}

#[test]
fn sync_folded_login_into_peer_with_both_origins() {
    check_login_fold(true);
}

#[test]
fn sync_rename_into_peer_with_independent_destination_login() {
    check_login_fold(false);
}

fn check_login_fold(already_folded: bool) {
    for reverse in [false, true] {
        let dir = temp_dir("login-fold");
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        let first = add_login_with_booking(&a, "first", "A");
        if already_folded {
            add_login_with_booking(&a, "second", "B");
        }
        merge(&b, &a);
        if !already_folded {
            add_login_with_booking(&b, "second", "B");
        }
        a.update_bank_connection(first, "Bank".into(), "second".into())
            .unwrap();
        let (into, from) = if reverse { (&a, &b) } else { (&b, &a) };
        merge(into, from);
        merge(from, into);
        both_ways(into, from);
        for vault in [&a, &b] {
            assert_eq!(live_login_accounts(vault), ["second/A", "second/B"]);
            assert_eq!(
                n(
                    vault,
                    "SELECT count(*) FROM bank_connections WHERE deleted_ms IS NULL"
                ),
                1
            );
            assert_eq!(
                uuids(
                    vault,
                    "SELECT a.external_ref || '/' || t.external_id || '/' || t.amount_cents FROM transactions t JOIN accounts a ON a.id=t.account_id WHERE t.deleted_ms IS NULL ORDER BY 1"
                ),
                ["A/booking/-5", "B/booking/-5"]
            );
        }
    }
}

#[test]
fn login_fold_review_deleted_alias_does_not_block_the_live_access() {
    for reverse in [false, true] {
        let dir = temp_dir("fold-deleted-alias");
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        let first = add_login_with_booking(&a, "first", "A");
        add_login_with_booking(&a, "second", "B");
        merge(&b, &a);
        let deleted = n(
            &b,
            "SELECT id FROM bank_connections WHERE login_name='second'",
        );
        b.delete_bank_connection(deleted).unwrap();
        a.update_bank_connection(first, "Bank".into(), "second".into())
            .unwrap();

        let (into, from) = if reverse { (&a, &b) } else { (&b, &a) };
        both_ways(into, from);
        both_ways(from, into);
        for vault in [&a, &b] {
            assert_eq!(live_login_accounts(vault), ["second/A"]);
        }
        a.delete_bank_connection(first).unwrap();
        both_ways(&b, &a);
        assert!(live_login_accounts(&b).is_empty());
    }
}

#[test]
fn login_fold_review_rekey_preserves_local_pending_account_choices() {
    let dir = temp_dir("fold-account-choices");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let edited = add_login_with_booking(&a, "old", "A");
    a.update_bank_connection(edited, "Bank".into(), "new".into())
        .unwrap();
    let local = add_login_with_booking(&b, "new", "A");
    let old_key = crate::connectors::account_selection::key(&b.db().unwrap(), local).unwrap();
    let choices = r#"[{"account_ref":"held","name":"Held","number":"","owner":"","enabled":false,"pending":true,"existing_connection":""}]"#;
    b.db()
        .unwrap()
        .execute(
            "INSERT INTO settings(key,value) VALUES (?1,?2)",
            params![old_key, choices],
        )
        .unwrap();
    merge(&b, &a);
    assert_eq!(b.pending_account_selection_connections().unwrap(), [local]);
    assert!(
        b.connection_account_choices(local)
            .unwrap()
            .iter()
            .any(|c| c.account_ref == "held" && c.pending && !c.enabled)
    );
    assert_ne!(
        old_key,
        crate::connectors::account_selection::key(&b.db().unwrap(), local).unwrap()
    );
    assert_eq!(
        b.db()
            .unwrap()
            .query_row(
                "SELECT count(*) FROM settings WHERE key=?1",
                [old_key],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    merge(&a, &b);
    assert!(
        a.pending_account_selection_connections()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn login_fold_review_keeps_newer_booking_edits_before_deleting_twins() {
    let dir = temp_dir("fold-stamped-booking");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    add_login_with_booking(&a, "a", "shared");
    let z = add_login_with_booking(&a, "z", "shared");
    exec(
        &a,
        "UPDATE transactions SET note='old', note_ms=10, checked=1, checked_ms=10, purpose='old text', text_ms=10",
    );
    merge(&b, &a);
    exec(&b, "UPDATE transactions SET note='new', note_ms=20, checked=0, checked_ms=21, purpose='new text', text_ms=22
              WHERE account_id IN (SELECT a.id FROM accounts a JOIN bank_connections c ON c.id=a.connection_id WHERE c.login_name='a')");
    a.update_bank_connection(z, "Bank".into(), "a".into())
        .unwrap();
    merge(&b, &a);
    merge(&a, &b);
    for v in [&a, &b] {
        assert_eq!(
            uuids(
                v,
                "SELECT note || '/' || note_ms || '/' || checked || '/' || checked_ms || '/' || purpose || '/' || text_ms FROM transactions"
            ),
            ["new/20/0/21/new text/22"]
        );
    }
}

#[test]
fn login_fold_review_rename_into_older_row_survives_a_stale_peer() {
    let dir = temp_dir("fold-login-stamp");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    add_login_with_booking(&a, "a", "A");
    let renamed = add_login_with_booking(&a, "z", "Z");
    merge(&b, &a);
    a.update_bank_connection(renamed, "Bank".into(), "a".into())
        .unwrap();
    both_ways(&a, &b);
    for v in [&a, &b] {
        assert_eq!(live_login_accounts(v), ["a/A", "a/Z"]);
        assert!(n(v, "SELECT login_ms FROM bank_connections") > 0);
    }
}

/// Another device renamed "z" to "a", which this one has too: the PIN stored here for "z"
/// is not sent for "a", and the one stored for "a" stays.
#[test]
fn a_rename_from_another_device_leaves_the_pin_of_the_former_login_behind() {
    // `both_known`: the other device had "a" as well and has already folded the two
    for both_known in [false, true] {
        for z_first in [false, true] {
            for own_pin in [None, Some("pin-a")] {
                let dir = temp_dir("fold-pin");
                let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
                if !z_first {
                    add_login_with_booking(&b, "a", "A");
                }
                let z = add_login_with_booking(&a, "z", "Z");
                merge(&b, &a);
                if z_first {
                    add_login_with_booking(&b, "a", "A");
                }
                if both_known {
                    merge(&a, &b);
                }
                for (login, pin) in [("a", own_pin), ("z", Some("pin-z"))] {
                    let id = n(
                        &b,
                        &format!("SELECT id FROM bank_connections WHERE login_name = '{login}'"),
                    );
                    b.set_connection_pin(id, pin.map(str::to_owned)).unwrap();
                }
                a.update_bank_connection(z, "Bank".into(), "a".into())
                    .unwrap();
                merge(&b, &a);
                let case = format!("{both_known} {z_first} {own_pin:?}");
                assert_eq!(live_login_accounts(&b), ["a/A", "a/Z"], "{case}");
                assert_eq!(pins_of(&b), Vec::from_iter(own_pin), "{case}");
            }
        }
    }
}

fn pins_of(v: &Vault) -> Vec<String> {
    uuids(
        v,
        "SELECT value FROM settings WHERE key LIKE 'pin.conn.%' ORDER BY value",
    )
}

/// The other device folded "z" into "a", but "a" is not here (any more) or the result has
/// a third name since: nothing tells whose PIN it is, so none is kept.
#[test]
fn a_folded_login_without_its_owner_here_keeps_no_pin() {
    for [owner, former] in [["a", "z"], ["z", "a"]] {
        for case in ["third name", "owner unknown", "owner deleted"] {
            let dir = temp_dir("fold-pin-owner");
            let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
            let renamed = add_login_with_booking(&a, former, "F");
            if case == "owner unknown" {
                merge(&b, &a);
            }
            let kept = add_login_with_booking(&a, owner, "O");
            if case != "owner unknown" {
                merge(&b, &a);
            }
            for id in b.list_bank_connections().unwrap().iter().map(|c| c.id) {
                b.set_connection_pin(id, Some("pin".into())).unwrap();
            }
            if case == "owner deleted" {
                let id = format!("SELECT id FROM bank_connections WHERE login_name = '{owner}'");
                b.delete_bank_connection(n(&b, &id)).unwrap();
            }
            let rename = |id: i64, to: &str| a.update_bank_connection(id, "Bank".into(), to.into());
            rename(renamed, owner).unwrap();
            if case == "third name" {
                rename(renamed.min(kept), "m").unwrap();
            }
            merge(&b, &a);
            assert_eq!(b.list_bank_connections().unwrap().len(), 1, "{case}");
            assert_eq!(pins_of(&b), Vec::<String>::new(), "{owner} {case}");
        }
    }
}

/// The same login set up on both devices, and one simply renamed: the PIN stays.
#[test]
fn ordinary_merges_keep_the_pin() {
    let dir = temp_dir("merge-pin");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    let id = add_login_with_booking(&a, "a", "A");
    let here = add_login_with_booking(&b, "a", "A");
    b.set_connection_pin(here, Some("pin".into())).unwrap();
    both_ways(&a, &b);
    assert_eq!(pins_of(&b), ["pin"]);
    a.update_bank_connection(id, "Bank".into(), "b".into())
        .unwrap();
    both_ways(&a, &b);
    assert_eq!(live_login_accounts(&b), ["b/A"]);
    assert_eq!(pins_of(&b), ["pin"]);
}

#[test]
fn sync_bank_code_change_keeps_accounts_and_bookings_in_their_bank() {
    for reverse in [false, true] {
        let dir = temp_dir("bank-code-change-with-preserved-key");
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        let id = a
            .add_bank_connection(ConnectorKind::Direkt1822, "Bank".into(), "login".into())
            .unwrap();
        merge(&b, &a);
        for (vault, bank, amount) in [(&a, "00000001", -5), (&b, "00000002", -8)] {
            let db = vault.db().unwrap();
            db.execute(
                "UPDATE bank_connections SET bank_code = ?1 WHERE login_name = 'login'",
                [bank],
            )
            .unwrap();
            db.execute("INSERT INTO account_groups(id, name) VALUES (1, 'G')", [])
                .unwrap();
            db.execute("INSERT INTO accounts(connection_id, group_id, external_ref, name)
                        SELECT id, 1, 'shared-ref', 'Account' FROM bank_connections WHERE login_name = 'login'", []).unwrap();
            let account = db.last_insert_rowid();
            db.execute(
                "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents)
                        VALUES (?1, 'booking', '2026-01-01', ?2)",
                params![account, amount],
            )
            .unwrap();
        }
        let (into, from) = if reverse { (&a, &b) } else { (&b, &a) };
        both_ways(into, from);
        both_ways(into, from);
        let associations = "SELECT c.bank_code || '/' || a.external_ref || '/' || t.amount_cents
                            FROM transactions t JOIN accounts a ON a.id=t.account_id
                            JOIN bank_connections c ON c.id=a.connection_id
                            WHERE c.deleted_ms IS NULL AND a.deleted_ms IS NULL AND t.deleted_ms IS NULL ORDER BY 1";
        for vault in [&a, &b] {
            assert_eq!(
                uuids(vault, associations),
                ["00000001/shared-ref/-5", "00000002/shared-ref/-8"]
            );
            assert_eq!(
                n(
                    vault,
                    "SELECT count(DISTINCT sync_key) FROM bank_connections"
                ),
                2
            );
        }
        a.update_bank_connection(id, "Renamed Bank".into(), "login".into())
            .unwrap();
        both_ways(&a, &b);
        assert_eq!(uuids(&a, associations), uuids(&b, associations));
        assert_eq!(
            n(
                &a,
                "SELECT count(*) FROM bank_connections WHERE deleted_ms IS NULL"
            ),
            2
        );
    }
}

#[test]
fn dab_creation_key_is_independent_even_for_demo_label() {
    let dir = temp_dir("dab-creation-demo-key");
    let v = open(&dir, "a.db");
    let db = v.db().unwrap();
    for label in ["demo", " Demo ", "DAB"] {
        let a = new_connection_key(&db, "dab", label, "70120400").unwrap();
        let b = new_connection_key(&db, "dab", label, "70120400").unwrap();
        assert_ne!(a, b);
    }
}

#[test]
fn dab_independent_accesses_with_same_label_stay_separate() {
    // Includes legacy experimental rows with identical label-derived keys,
    // and both blank and nonempty labels. A copied origin still matches.
    for (tag, label) in [
        ("named", "Same label"),
        ("blank", ""),
        ("magic", "demo"),
        ("magic-spaced", " Demo "),
    ] {
        let dir = temp_dir(&format!("dab-label-{tag}"));
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        let add = |v: &Vault, reference: &str| {
            let db = v.db().unwrap();
            let key = key_of_connection("dab", label, "70120400");
            db.execute(
                "INSERT INTO bank_connections(connector,display_name,login_name,bank_code,created_ms,sync_key,sync_origins)
                 VALUES ('dab','DAB',?1,'70120400',1,?2,json_array(lower(hex(randomblob(16)))))",
                params![label,key],
            ).unwrap();
            let id = db.last_insert_rowid();
            db.execute(
                "INSERT OR IGNORE INTO account_groups(id,name) VALUES (1,'G')",
                [],
            )
            .unwrap();
            db.execute("INSERT INTO accounts(connection_id,group_id,external_ref,name) VALUES (?1,1,?2,?2)", params![id,reference]).unwrap();
        };
        add(&a, "cash:1234567890");
        add(&b, "cash:2345678901");
        both_ways(&a, &b);
        let count = |v: &Vault| {
            n(
                v,
                "SELECT COUNT(*) FROM bank_connections WHERE connector='dab' AND deleted_ms IS NULL",
            )
        };
        assert_eq!(count(&a), 2);
        assert_eq!(count(&b), 2);
        assert_eq!(
            n(
                &a,
                "SELECT COUNT(DISTINCT connection_id) FROM accounts WHERE deleted_ms IS NULL"
            ),
            2
        );
        assert_eq!(
            crate::vault::connections::deduplicate(&a.db().unwrap()).unwrap(),
            0
        );
        both_ways(&a, &b);
        assert_eq!(count(&a), 2);
        assert_eq!(count(&b), 2);
    }
}

#[test]
fn dab_same_label_after_sync_can_edit_display_name() {
    let dir = temp_dir("dab-rename-same-label");
    let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
    for v in [&a, &b] {
        let id = v
            .add_bank_connection(
                crate::models::ConnectorKind::Dab,
                "DAB".into(),
                "demo".into(),
            )
            .unwrap();
        v.update_bank_connection(id, "DAB".into(), "Übung".into())
            .unwrap();
    }
    both_ways(&a, &b);
    let connections = a.list_bank_connections().unwrap();
    assert_eq!(connections.len(), 2);
    let first = connections[0].id;
    let second = connections[1].id;
    a.update_bank_connection(first, "Renamed".into(), "Übung".into())
        .unwrap();
    a.update_bank_connection(first, "Renamed again".into(), " üBUNG ".into())
        .unwrap();
    let connections = a.list_bank_connections().unwrap();
    assert_eq!(connections.len(), 2);
    assert_eq!(connections[0].display_name, "Renamed again");
    assert_eq!(connections[0].login_name, "üBUNG");
    assert_eq!(connections[1].display_name, "DAB");
    assert_eq!(connections[1].login_name, "Übung");

    a.update_bank_connection(second, "Other".into(), "Other label".into())
        .unwrap();
    assert!(
        a.update_bank_connection(second, "Rejected".into(), " ÜBUNG ".into())
            .is_err()
    );
    let connections = a.list_bank_connections().unwrap();
    assert_eq!(connections.len(), 2);
    assert_eq!(connections[1].display_name, "Other");
    assert_eq!(connections[1].login_name, "Other label");
    both_ways(&a, &b);
    assert_eq!(a.list_bank_connections().unwrap().len(), 2);
    assert_eq!(b.list_bank_connections().unwrap().len(), 2);
}
