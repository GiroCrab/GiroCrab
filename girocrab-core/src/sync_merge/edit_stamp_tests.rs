//! An edit made on top of what another device wrote has to win over it, also when that
//! device's clock runs ahead (#1840).
use crate::vault::Vault;
use std::sync::Arc;

type Edit = Box<dyn Fn(&Vault, i64)>;

fn open(dir: &crate::test_support::TempDir, file: &str) -> Arc<Vault> {
    Vault::open(dir.join(file).to_string_lossy().into(), vec![7u8; 32]).unwrap()
}

/// (name, table, value column, stamp column, edit)
fn edits() -> Vec<(&'static str, &'static str, &'static str, &'static str, Edit)> {
    vec![
        (
            "booking note",
            "transactions",
            "note",
            "note_ms",
            Box::new(|v, id| v.update_transaction_note(id, "neu".into()).unwrap()),
        ),
        (
            "booking checked",
            "transactions",
            "checked",
            "checked_ms",
            Box::new(|v, id| v.set_transaction_checked(id, true).unwrap()),
        ),
        (
            "bookings checked together",
            "transactions",
            "checked",
            "checked_ms",
            Box::new(|v, id| {
                v.set_checked_for_ids(vec![id], true).unwrap();
            }),
        ),
        (
            "account symbol reset",
            "accounts",
            "sf_symbol",
            "symbol_ms",
            Box::new(|v, id| v.reset_account_symbol(id).unwrap()),
        ),
        (
            "account name",
            "accounts",
            "name",
            "name_ms",
            Box::new(|v, id| v.rename_account(id, "neu".into()).unwrap()),
        ),
        (
            "account owner",
            "accounts",
            "owner",
            "owner_ms",
            Box::new(|v, id| v.set_account_owner(id, "neu".into()).unwrap()),
        ),
        (
            "account note",
            "accounts",
            "note",
            "note_ms",
            Box::new(|v, id| v.set_account_note(id, "neu".into()).unwrap()),
        ),
        (
            "account symbol",
            "accounts",
            "sf_symbol",
            "symbol_ms",
            Box::new(|v, id| v.set_account_symbol(id, "star".into()).unwrap()),
        ),
        (
            "account colour",
            "accounts",
            "color_hex",
            "color_ms",
            Box::new(|v, id| v.set_account_color(id, Some("#123456".into())).unwrap()),
        ),
        (
            "account bank label",
            "accounts",
            "bank_label",
            "bank_label_ms",
            Box::new(|v, id| v.set_account_bank_label(id, Some("neu".into())).unwrap()),
        ),
        (
            "category budget",
            "categories",
            "budget_cents",
            "budget_ms",
            Box::new(|v, id| v.set_category_budget(id, Some(12_34)).unwrap()),
        ),
        (
            "tag colour",
            "tags",
            "color_hex",
            "updated_ms",
            Box::new(|v, id| v.set_tag_color(id, "#123456".into()).unwrap()),
        ),
        (
            "tag name",
            "tags",
            "name",
            "updated_ms",
            Box::new(|v, id| {
                v.rename_tag(id, "neu".into()).unwrap();
            }),
        ),
        (
            "tag order",
            "tags",
            "sort_order",
            "updated_ms",
            Box::new(|v, id| v.reorder_tags(vec![id]).unwrap()),
        ),
    ]
}

#[test]
fn an_edit_wins_over_the_value_it_replaces() {
    let mut lost = Vec::new();
    for (name, table, value, stamp, edit) in edits() {
        let dir = crate::test_support::TempDir::new("edit-stamp");
        let mine = open(&dir, "mine.db");
        mine.seed_demo_data().unwrap();
        mine.create_tag("Urlaub".into(), String::new()).ok();
        let id: i64 = mine
            .db()
            .unwrap()
            .query_row(
                &format!("SELECT min(id) FROM {table} WHERE deleted_ms IS NULL"),
                [],
                |r| r.get(0),
            )
            .unwrap();
        // a state every edit below changes
        mine.db()
            .unwrap()
            .execute_batch(
                "UPDATE transactions SET checked = 0; UPDATE accounts SET sf_symbol = 'flag';
                 UPDATE tags SET sort_order = 5",
            )
            .unwrap();
        // the other device wrote this row with a clock ten minutes ahead, and this one merged it
        let ahead = crate::dates::now_ms() + 600_000;
        mine.db()
            .unwrap()
            .execute(
                &format!("UPDATE {table} SET {stamp} = ?1 WHERE id = ?2"),
                rusqlite::params![ahead, id],
            )
            .unwrap();
        let peer: String = dir.join("peer.db").to_string_lossy().into();
        mine.write_snapshot(peer.clone()).unwrap();

        let read = || -> Option<String> {
            mine.db()
                .unwrap()
                .query_row(
                    &format!("SELECT CAST({value} AS TEXT) FROM {table} WHERE id = ?1"),
                    [id],
                    |r| r.get(0),
                )
                .unwrap()
        };
        let before = read();
        edit(&mine, id);
        let edited = read();
        assert_ne!(edited, before, "{name}: the edit has to change something");
        mine.merge_other_vault(peer, vec![7u8; 32]).unwrap();
        if read() != edited {
            lost.push(name);
        }
    }
    assert!(lost.is_empty(), "edits undone by the next sync: {lost:?}");
}

#[test]
fn a_loan_renamed_in_its_editor_keeps_the_new_name() {
    let dir = crate::test_support::TempDir::new("edit-stamp");
    let mine = open(&dir, "mine.db");
    let setup = crate::loans::LoanSetup {
        name: "alt".into(),
        original_cents: None,
        anchor_date: "2026-01-01".into(),
        anchor_balance_cents: 100_000,
        interest_rate_ppm: None,
        match_expr: String::new(),
    };
    let id = mine.create_manual_loan(setup.clone()).unwrap();
    // named on another device whose clock is ten minutes ahead
    let ahead = crate::dates::now_ms() + 600_000;
    mine.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET name_ms = ?1 WHERE id = ?2",
            [ahead, id],
        )
        .unwrap();
    let peer: String = dir.join("peer.db").to_string_lossy().into();
    mine.write_snapshot(peer.clone()).unwrap();

    let renamed = crate::loans::LoanSetup {
        name: "neu".into(),
        ..setup
    };
    mine.update_manual_loan(id, renamed).unwrap();
    mine.merge_other_vault(peer, vec![7u8; 32]).unwrap();
    assert_eq!(mine.list_manual_loans().unwrap()[0].setup.name, "neu");
}

#[test]
fn a_new_loan_balance_does_not_count_as_a_rename() {
    let dir = crate::test_support::TempDir::new("edit-stamp");
    let mine = open(&dir, "mine.db");
    let setup = crate::loans::LoanSetup {
        name: "Autokredit".into(),
        original_cents: None,
        anchor_date: "2026-01-01".into(),
        anchor_balance_cents: 100_000,
        interest_rate_ppm: None,
        match_expr: String::new(),
    };
    let id = mine.create_manual_loan(setup).unwrap();
    let stamp = || -> i64 {
        mine.db()
            .unwrap()
            .query_row("SELECT name_ms FROM accounts WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .unwrap()
    };
    let named = stamp();
    assert!(named > 0, "the name of a new loan is the user's");
    mine.set_loan_anchor(id, "2026-02-01".into(), 90_000)
        .unwrap();
    assert_eq!(stamp(), named);
}

/// Both devices have merged the stamp of a third one whose clock is ahead, then each edits.
#[test]
fn different_edits_after_the_same_stamp_end_alike_on_both_devices() {
    let dir = crate::test_support::TempDir::new("edit-stamp");
    let a = open(&dir, "a.db");
    a.seed_demo_data().unwrap();
    let id: i64 = {
        let db = a.db().unwrap();
        let id = db
            .query_row("SELECT min(id) FROM accounts", [], |r| r.get(0))
            .unwrap();
        db.execute(
            "UPDATE accounts SET name_ms = ?1, color_ms = ?1, symbol_ms = ?1 WHERE id = ?2",
            [crate::dates::now_ms() + 600_000, id],
        )
        .unwrap();
        id
    };
    let copy: String = dir.join("b.db").to_string_lossy().into();
    a.write_snapshot(copy).unwrap();
    let b = open(&dir, "b.db");
    for (v, name, color, symbol) in [
        (&a, "Alt", "#111111", "flag"),
        (&b, "Neu", "#222222", "star"),
    ] {
        v.rename_account(id, name.into()).unwrap();
        v.set_account_color(id, Some(color.into())).unwrap();
        v.set_account_symbol(id, symbol.into()).unwrap();
    }
    let from_a: String = dir.join("from-a.db").to_string_lossy().into();
    let from_b: String = dir.join("from-b.db").to_string_lossy().into();
    a.write_snapshot(from_a.clone()).unwrap();
    b.write_snapshot(from_b.clone()).unwrap();
    a.merge_other_vault(from_b, vec![7u8; 32]).unwrap();
    b.merge_other_vault(from_a, vec![7u8; 32]).unwrap();
    super::assert_converged(&a, &b);
    for v in [&a, &b] {
        let shown: (String, String, String) = v
            .db()
            .unwrap()
            .query_row(
                "SELECT name, color_hex, sf_symbol FROM accounts WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(shown, ("Neu".into(), "#222222".into(), "star".into()));
    }
}
