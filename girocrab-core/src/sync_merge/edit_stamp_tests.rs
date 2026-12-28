//! An edit made on top of what another device wrote has to win over it, also when that
//! device's clock runs ahead (#1840).
use crate::vault::Vault;
use std::sync::Arc;

type Edit = Box<dyn Fn(&Vault, i64)>;

fn open(dir: &crate::test_support::TempDir, file: &str) -> Arc<Vault> {
    Vault::open(dir.join(file).to_string_lossy().into(), vec![7u8; 32]).unwrap()
}

fn group_uuid(v: &Vault, rowid: i64) -> String {
    let sql = "SELECT uuid FROM user_groups WHERE rowid = ?1";
    v.db()
        .unwrap()
        .query_row(sql, [rowid], |r| r.get(0))
        .unwrap()
}

fn category(v: &Vault, id: i64) -> crate::models::Category {
    let all = v.list_categories(None, None).unwrap();
    all.into_iter().find(|c| c.id == id).unwrap()
}

fn mandate_input(v: &Vault, id: i64, note: &str) -> crate::mandates::MandateInput {
    let m = v.mandate(id).unwrap().unwrap();
    crate::mandates::MandateInput {
        account_id: m.account_id,
        debtor_name: m.debtor_name,
        debtor_iban: m.debtor_iban,
        debtor_bic: m.debtor_bic,
        reference: m.reference,
        signed_date: m.signed_date,
        scheme: m.scheme,
        one_off: m.one_off,
        default_amount_cents: m.default_amount_cents,
        default_purpose: m.default_purpose,
        note: note.into(),
        active: m.active,
    }
}

/// (name, table, value (SQL), stamp column, edit)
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
        (
            "booking text",
            "transactions",
            "purpose",
            "text_ms",
            Box::new(|v, id| {
                v.update_transaction_text(id, "neu".into(), "neu".into())
                    .unwrap();
            }),
        ),
        (
            "rule applied to a booking",
            "transactions",
            "category_source || category_id",
            "category_ms",
            Box::new(|v, id| {
                v.update_transaction_text(id, "Regeltest".into(), String::new())
                    .unwrap();
                let own: i64 = v
                    .db()
                    .unwrap()
                    .query_row(
                        "SELECT IFNULL(category_id, 0) FROM transactions WHERE id = ?1",
                        [id],
                        |r| r.get(0),
                    )
                    .unwrap();
                let mut rule = v.list_rules().unwrap().remove(0);
                rule.id = 0;
                rule.field = crate::models::RuleField::Counterparty;
                rule.match_kind = crate::models::MatchKind::Keyword;
                rule.pattern = "Regeltest".into();
                rule.priority = -1000;
                rule.account_ids = Vec::new();
                rule.min_amount_cents = None;
                rule.max_amount_cents = None;
                rule.category_id = v
                    .list_categories(None, None)
                    .unwrap()
                    .iter()
                    .map(|c| c.id)
                    .find(|c| *c != own)
                    .unwrap();
                let rule = v.save_rule(rule).unwrap();
                assert_eq!(v.apply_rule(rule, false).unwrap(), 1);
            }),
        ),
        (
            "rule",
            "rules",
            "pattern",
            "updated_ms",
            Box::new(|v, id| {
                let rules = v.list_rules().unwrap();
                let mut rule = rules.into_iter().find(|r| r.id == id).unwrap();
                rule.pattern = "neu".into();
                v.save_rule(rule).unwrap();
            }),
        ),
        (
            "category name",
            "categories",
            "name",
            "name_ms",
            Box::new(|v, id| {
                let c = category(v, id);
                v.update_category(id, "neu".into(), c.parent_id, c.sf_symbol, c.color_hex)
                    .unwrap();
            }),
        ),
        (
            "category colour",
            "categories",
            "color_hex",
            "color_ms",
            Box::new(|v, id| {
                let c = category(v, id);
                v.update_category(id, c.name, c.parent_id, c.sf_symbol, "#123456".into())
                    .unwrap();
            }),
        ),
        (
            "category order",
            "categories",
            "sort_order",
            "order_ms",
            Box::new(|v, id| {
                let c = category(v, id);
                let first =
                    v.create_category("davor".into(), c.parent_id, c.sf_symbol, c.color_hex);
                v.reorder_categories(c.parent_id, vec![first.unwrap(), id])
                    .unwrap();
            }),
        ),
        (
            "account placement",
            "accounts",
            "user_group_uuid",
            "placement_ms",
            Box::new(|v, id| {
                let group = v.create_user_group("neu".into(), "folder".into()).unwrap();
                v.move_account_to_group(id, Some(group), None).unwrap();
            }),
        ),
        (
            "account archived",
            "accounts",
            "archived_unix IS NOT NULL",
            "archived_ms",
            Box::new(|v, id| v.set_account_archived(id, true).unwrap()),
        ),
        (
            "group name",
            "user_groups",
            "name",
            "name_ms",
            Box::new(|v, id| {
                v.update_user_group(group_uuid(v, id), "neu".into(), "folder".into(), true)
                    .unwrap();
            }),
        ),
        (
            "group colour",
            "user_groups",
            "color_hex",
            "color_ms",
            Box::new(|v, id| {
                v.set_user_group_color(group_uuid(v, id), Some("#123456".into()))
                    .unwrap();
            }),
        ),
        (
            "group order",
            "user_groups",
            "sort_order",
            "order_ms",
            Box::new(|v, id| {
                let first = v.create_user_group("davor".into(), "folder".into());
                v.reorder_user_groups(vec![first.unwrap(), group_uuid(v, id)])
                    .unwrap();
            }),
        ),
        (
            "group moved into another",
            "user_groups",
            "parent_uuid",
            "parent_ms",
            Box::new(|v, id| {
                let parent = v.create_user_group("neu".into(), "folder".into()).unwrap();
                v.set_user_group_parent(group_uuid(v, id), Some(parent))
                    .unwrap();
            }),
        ),
        (
            "mandate",
            "mandates",
            "note",
            "updated_ms",
            Box::new(|v, id| {
                v.save_mandate(Some(id), mandate_input(v, id, "neu"))
                    .unwrap();
            }),
        ),
        (
            "creditor ID removed",
            "creditor_ids",
            "creditor_id",
            "updated_ms",
            Box::new(|v, id| v.set_creditor_id(id, String::new()).unwrap()),
        ),
        (
            "opening balance",
            "opening_balances",
            "opening_cents",
            "updated_ms",
            Box::new(|v, id| {
                v.set_account_opening_balance(id, Some(12_34), String::new())
                    .unwrap();
            }),
        ),
        (
            "asset deleted",
            "asset_items",
            "deleted_ms IS NOT NULL",
            "changed_ms",
            Box::new(|v, id| v.delete_asset_item(id).unwrap()),
        ),
        (
            "asset quantity",
            "asset_quantities",
            "quantity",
            "changed_ms",
            Box::new(|v, id| {
                let (item, date): (i64, String) = v
                    .db()
                    .unwrap()
                    .query_row(
                        "SELECT item_id, date FROM asset_quantities WHERE rowid = ?1",
                        [id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .unwrap();
                v.set_asset_quantity(item, date, 7.0).unwrap();
            }),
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
        let id: i64 = {
            let db = mine.db().unwrap();
            let live = if crate::schema::has_column(&db, "main", table, "deleted_ms").unwrap() {
                "deleted_ms IS NULL"
            } else {
                "true"
            };
            db.query_row(
                &format!("SELECT min(rowid) FROM {table} WHERE {live}"),
                [],
                |r| r.get(0),
            )
            .unwrap()
        };
        // a state every edit below changes
        mine.db()
            .unwrap()
            .execute_batch(
                "UPDATE transactions SET checked = 0;
                 UPDATE transactions SET category_source = 'manual', rule_id = NULL
                  WHERE category_id IS NOT NULL;
                 UPDATE accounts SET sf_symbol = 'flag';
                 UPDATE tags SET sort_order = 5",
            )
            .unwrap();
        // the other device wrote this row with a clock ten minutes ahead, and this one merged it
        let ahead = crate::dates::now_ms() + 600_000;
        mine.db()
            .unwrap()
            .execute(
                &format!("UPDATE {table} SET {stamp} = ?1 WHERE rowid = ?2"),
                rusqlite::params![ahead, id],
            )
            .unwrap();
        let peer: String = dir.join("peer.db").to_string_lossy().into();
        mine.write_snapshot(peer.clone()).unwrap();

        let read = || -> Option<String> {
            mine.db()
                .unwrap()
                .query_row(
                    &format!("SELECT CAST({value} AS TEXT) FROM {table} WHERE rowid = ?1"),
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

/// Edits on two devices, both made after the stamp `ahead` of a third one, then a sync in both
/// directions: what `shown` reads must be the same on both.
fn converges(
    ahead_sql: &str,
    edit: impl Fn(&Vault, &str),
    shown: &str,
) -> (Option<String>, Option<String>) {
    let dir = crate::test_support::TempDir::new("edit-stamp");
    let a = open(&dir, "a.db");
    a.seed_demo_data().unwrap();
    a.db()
        .unwrap()
        .execute(ahead_sql, [crate::dates::now_ms() + 600_000])
        .unwrap();
    a.write_snapshot(dir.join("b.db").to_string_lossy().into())
        .unwrap();
    let b = open(&dir, "b.db");
    edit(&a, "a");
    edit(&b, "b");
    let from_a: String = dir.join("from-a.db").to_string_lossy().into();
    let from_b: String = dir.join("from-b.db").to_string_lossy().into();
    a.write_snapshot(from_a.clone()).unwrap();
    b.write_snapshot(from_b.clone()).unwrap();
    a.merge_other_vault(from_b, vec![7u8; 32]).unwrap();
    b.merge_other_vault(from_a, vec![7u8; 32]).unwrap();
    let read = |v: &Vault| {
        let sql = format!("SELECT CAST(({shown}) AS TEXT)");
        v.db().unwrap().query_row(&sql, [], |r| r.get(0)).unwrap()
    };
    (read(&a), read(&b))
}

#[test]
fn different_edits_of_one_mandate_end_alike() {
    let (a, b) = converges(
        "UPDATE mandates SET updated_ms = ?1",
        |v, who| {
            v.save_mandate(Some(1), mandate_input(v, 1, who)).unwrap();
        },
        "SELECT note FROM mandates WHERE id = 1",
    );
    assert_eq!((a.as_deref(), b.as_deref()), (Some("b"), Some("b")));
}

/// Coming back, it could be collected again: the deleting device may know of a collection
/// the other one has not heard of.
#[test]
fn a_mandate_edited_here_and_deleted_there_is_gone_on_both() {
    let (a, b) = converges(
        "UPDATE mandates SET updated_ms = ?1",
        |v, who| {
            if who == "a" {
                v.save_mandate(Some(1), mandate_input(v, 1, who)).unwrap();
            } else {
                v.delete_mandate(1).unwrap();
            }
        },
        "SELECT count(*) FROM mandates WHERE note = 'a'",
    );
    assert_eq!((a.as_deref(), b.as_deref()), (Some("0"), Some("0")));
}

#[test]
fn a_mandate_given_a_new_reference_here_and_edited_there_is_not_doubled() {
    let (a, b) = converges(
        "UPDATE mandates SET updated_ms = ?1",
        |v, who| {
            let mut input = mandate_input(v, 1, "doppelt?");
            if who == "a" {
                input.reference = "NEU-1".into();
            }
            v.save_mandate(Some(1), input).unwrap();
        },
        "SELECT group_concat(reference) FROM mandates WHERE note = 'doppelt?'",
    );
    assert_eq!((a.as_deref(), b.as_deref()), (Some("NEU-1"), Some("NEU-1")));
}

/// A peer that still has an account in a group combined into another since, at the same stamp.
#[test]
fn an_old_place_in_a_combined_group_changes_nothing() {
    for flip in [false, true] {
        let dir = crate::test_support::TempDir::new("edit-stamp");
        let v = open(&dir, "a.db");
        v.seed_demo_data().unwrap();
        let sql = "SELECT uuid FROM user_groups WHERE deleted_ms IS NULL AND parent_uuid IS NULL
                    ORDER BY uuid LIMIT 1 OFFSET ?1";
        let group = |n: i64| -> String {
            let db = v.db().unwrap();
            db.query_row(sql, [n], |r| r.get(0)).unwrap()
        };
        let (from, into) = (group(i64::from(flip)), group(i64::from(!flip)));
        v.move_account_to_group(1, Some(from.clone()), None)
            .unwrap();
        let peer: String = dir.join("peer.db").to_string_lossy().into();
        v.write_snapshot(peer.clone()).unwrap();
        v.merge_user_groups(from, into.clone()).unwrap();
        v.merge_other_vault(peer.clone(), vec![7u8; 32]).unwrap();
        let again = v.merge_other_vault(peer, vec![7u8; 32]).unwrap();
        assert_eq!(again.groups_updated, 0, "flip: {flip}");
        let place = "SELECT user_group_uuid FROM accounts WHERE id = 1";
        let place: String = v.db().unwrap().query_row(place, [], |r| r.get(0)).unwrap();
        assert_eq!(place, into);
    }
}

#[test]
fn different_creditor_ids_and_opening_balances_end_alike() {
    let creditor = "SELECT min(account_id) FROM creditor_ids";
    let (a, b) = converges(
        "UPDATE creditor_ids SET updated_ms = ?1",
        |v, who| {
            let id = v.db().unwrap().query_row(creditor, [], |r| r.get(0));
            let new = if who == "a" { "" } else { "DE98ZZZ09999999999" };
            v.set_creditor_id(id.unwrap(), new.into()).unwrap();
        },
        "SELECT creditor_id FROM creditor_ids ORDER BY account_id LIMIT 1",
    );
    // removed on one device: no collection until it is entered again
    assert_eq!((a.as_deref(), b.as_deref()), (Some(""), Some("")));
    let (a, b) = converges(
        "UPDATE opening_balances SET updated_ms = ?1",
        |v, who| {
            let first = "SELECT min(account_id) FROM opening_balances";
            let id = v.db().unwrap().query_row(first, [], |r| r.get(0));
            let cents = if who == "a" { 100 } else { 200 };
            v.set_account_opening_balance(id.unwrap(), Some(cents), String::new())
                .unwrap();
        },
        "SELECT opening_cents FROM opening_balances ORDER BY account_id LIMIT 1",
    );
    assert_eq!((a.as_deref(), b.as_deref()), (Some("200"), Some("200")));
}

#[test]
fn an_asset_edited_here_and_deleted_there_ends_alike() {
    let (a, b) = converges(
        "UPDATE asset_quantities SET changed_ms = ?1",
        |v, who| {
            let day = "SELECT date FROM asset_quantities WHERE item_id = 1 ORDER BY date LIMIT 1";
            let day: String = v.db().unwrap().query_row(day, [], |r| r.get(0)).unwrap();
            let pieces = if who == "a" { 3.0 } else { 5.0 };
            v.set_asset_quantity(1, day, pieces).unwrap();
        },
        "SELECT quantity FROM asset_quantities WHERE item_id = 1 ORDER BY date LIMIT 1",
    );
    assert_eq!((a.as_deref(), b.as_deref()), (Some("5.0"), Some("5.0")));
    let (a, b) = converges(
        "UPDATE asset_items SET changed_ms = ?1",
        |v, who| {
            if who == "a" {
                v.delete_asset_item(1).unwrap();
            } else {
                let sql = "UPDATE asset_items SET note = 'b', changed_ms = next_version_stamp(changed_ms) WHERE id = 1";
                v.db().unwrap().execute(sql, []).unwrap();
            }
        },
        "SELECT deleted_ms IS NOT NULL FROM asset_items WHERE id = 1",
    );
    assert_eq!((a.as_deref(), b.as_deref()), (Some("1"), Some("1")));
}

#[test]
fn an_account_put_into_different_groups_ends_in_one_place() {
    let (a, b) = converges(
        "UPDATE accounts SET placement_ms = ?1",
        |v, who| {
            let sql = "SELECT uuid FROM user_groups WHERE deleted_ms IS NULL ORDER BY uuid LIMIT 1 OFFSET ?1";
            let nth = i64::from(who == "b");
            let group: String = v.db().unwrap().query_row(sql, [nth], |r| r.get(0)).unwrap();
            v.move_account_to_group(1, Some(group), None).unwrap();
        },
        "SELECT user_group_uuid FROM accounts WHERE id = 1",
    );
    assert!(a.is_some());
    assert_eq!(a, b);
}

/// A mandate deleted by a device whose clock is ahead, then entered again here.
#[test]
fn a_mandate_entered_again_outlives_the_deletion_it_follows() {
    let dir = crate::test_support::TempDir::new("edit-stamp");
    let mine = open(&dir, "mine.db");
    mine.seed_demo_data().unwrap();
    let input = mandate_input(&mine, 1, "neu");
    mine.delete_mandate(1).unwrap();
    mine.db()
        .unwrap()
        .execute(
            "UPDATE mandate_deletions SET deleted_ms = ?1",
            [crate::dates::now_ms() + 600_000],
        )
        .unwrap();
    let peer: String = dir.join("peer.db").to_string_lossy().into();
    mine.write_snapshot(peer.clone()).unwrap();
    let id = mine.save_mandate(None, input).unwrap().id;
    mine.merge_other_vault(peer, vec![7u8; 32]).unwrap();
    assert!(mine.mandate(id).unwrap().is_some());
}
