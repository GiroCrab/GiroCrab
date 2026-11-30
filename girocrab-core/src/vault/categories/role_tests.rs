use super::*;
use crate::i18n::{Lang, with_language};

fn vault(dir: &crate::test_support::TempDir) -> std::sync::Arc<Vault> {
    Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7; 32]).unwrap()
}

#[test]
fn cached_booking_names_follow_language_without_a_write() {
    let dir = crate::test_support::TempDir::new("roles-language-cache");
    let v = vault(&dir);
    v.seed_demo_data().unwrap();
    let read = || {
        v.list_transactions(BookingFilter::default())
            .unwrap()
            .transactions
    };
    let german = with_language(Lang::De, read)
        .into_iter()
        .find(|t| t.category_name == "Supermarkt")
        .unwrap();
    let english = with_language(Lang::En, read)
        .into_iter()
        .find(|t| t.id == german.id)
        .unwrap();
    assert_eq!(english.category_name, "Supermarket");
    assert_eq!(english.category_path, "Food › Supermarket");
    assert_eq!(english.flow, german.flow);
    let german_again = with_language(Lang::De, read)
        .into_iter()
        .find(|t| t.id == german.id)
        .unwrap();
    assert_eq!(german_again.category_path, german.category_path);
}

#[test]
fn custom_names_paths_budgets_and_imports_stay_literal() {
    let dir = crate::test_support::TempDir::new("roles-custom");
    let v = vault(&dir);
    v.seed_starter_categories().unwrap();
    let cats = v.list_categories(None, None).unwrap();
    let leisure = cats.iter().find(|c| c.name == "Freizeit").unwrap().id;
    let custom = v
        .create_category("Freizeit".into(), Some(leisure), "tag".into(), "".into())
        .unwrap();
    v.set_category_budget(custom, Some(10000)).unwrap();
    with_language(Lang::En, || {
        let cats = v.list_categories(None, None).unwrap();
        let c = cats.iter().find(|c| c.id == custom).unwrap();
        assert_eq!(c.name, "Freizeit");
        assert_eq!(c.path, "Leisure › Freizeit");
        let budgets = v.list_category_budget_progress(2026, 11).unwrap();
        let b = budgets.iter().find(|b| b.category_id == custom).unwrap();
        assert_eq!(b.path, c.path);
        // Saving a user name matching a translated default is a real rename.
        v.update_category(
            custom,
            "Leisure".into(),
            Some(leisure),
            "tag".into(),
            "".into(),
        )
        .unwrap();
    });
    assert_eq!(
        v.list_categories(None, None)
            .unwrap()
            .iter()
            .find(|c| c.id == custom)
            .unwrap()
            .name,
        "Leisure"
    );
    // Reusing a starter row for an import transfers ownership of its name.
    let db = v.db().unwrap();
    let mut cache = HashMap::new();
    let mut created = 0;
    let imported = crate::importers::moneymoney_import::find_or_create_category(
        &db,
        &["Freizeit".into()],
        &mut cache,
        &mut created,
    )
    .unwrap();
    assert_eq!(imported, leisure);
    drop(db);
    with_language(Lang::En, || {
        assert_eq!(
            v.list_categories(None, None)
                .unwrap()
                .iter()
                .find(|c| c.id == leisure)
                .unwrap()
                .name,
            "Freizeit"
        );
    });
}

#[test]
fn renamed_builtin_keeps_role_and_custom_name_does_not_classify() {
    let dir = crate::test_support::TempDir::new("roles-flow");
    let v = vault(&dir);
    v.seed_demo_data().unwrap();
    let category = v
        .list_categories(None, None)
        .unwrap()
        .into_iter()
        .find(|c| c.name == "Sparen & Investieren")
        .unwrap();
    v.update_category(
        category.id,
        "Mein Sparen".into(),
        None,
        category.sf_symbol,
        category.color_hex,
    )
    .unwrap();
    let custom = v
        .create_category("Sparen & Investieren".into(), None, "tag".into(), "".into())
        .unwrap();
    let booking = v
        .list_transactions(BookingFilter::default())
        .unwrap()
        .transactions
        .into_iter()
        .find(|t| t.amount_cents < 0 && t.flow == crate::merchants::FlowKind::Consumption)
        .unwrap();
    // Neutralise independent merchant/text signals; isolate category identity.
    v.db().unwrap().execute("UPDATE transactions SET counterparty='Test',purpose='',booking_text='',counterparty_iban='' WHERE id=?1", [booking.id]).unwrap();
    v.set_transaction_category(booking.id, Some(category.id))
        .unwrap();
    let read = || {
        v.list_transactions(BookingFilter::default())
            .unwrap()
            .transactions
            .into_iter()
            .find(|t| t.id == booking.id)
            .unwrap()
    };
    assert_eq!(read().flow, crate::merchants::FlowKind::Investment);
    assert_eq!(read().category_name, "Mein Sparen");
    v.set_transaction_category(booking.id, Some(custom))
        .unwrap();
    with_language(Lang::En, || {
        let t = read();
        assert_eq!(t.flow, crate::merchants::FlowKind::Consumption);
        assert_eq!(t.category_name, "Sparen & Investieren");
    });
}

#[test]
fn merging_preserves_roles_and_custom_provenance() {
    let a_dir = crate::test_support::TempDir::new("roles-merge-a");
    let b_dir = crate::test_support::TempDir::new("roles-merge-b");
    let a = vault(&a_dir);
    let b = vault(&b_dir);
    a.seed_starter_categories().unwrap();
    b.create_category("Freizeit".into(), None, "tag".into(), "".into())
        .unwrap();
    crate::importers::moneymoney_import::find_or_create_category(
        &b.db().unwrap(),
        &["Umbuchungen".into()],
        &mut HashMap::new(),
        &mut 0,
    )
    .unwrap();
    for v in [&a, &b] {
        let db = v.db().unwrap();
        let id = Vault::ensure_group(&db, "Kreditkarten", "creditcard", 2).unwrap();
        if std::sync::Arc::ptr_eq(v, &a) {
            db.execute(
                "UPDATE account_groups SET name='Meine Karten' WHERE id=?1",
                [id],
            )
            .unwrap();
        }
        db.execute(
            "INSERT INTO account_groups(name) VALUES ('Kreditkarten')",
            [],
        )
        .unwrap();
    }
    a.merge_other_vault(b_dir.join("v.db").to_string_lossy().into(), vec![7; 32])
        .unwrap();
    with_language(Lang::En, || {
        let cats = a.list_categories(None, None).unwrap();
        assert!(cats.iter().any(|c| c.name == "Freizeit"));
        assert!(cats.iter().any(|c| c.name == "Leisure"));
        assert!(cats.iter().any(|c| c.name == "Income"));
        assert!(cats.iter().any(|c| c.name == "Transfers"));
        assert!(cats.iter().any(|c| c.name == "Umbuchungen"));
    });
    let db = a.db().unwrap();
    let transfer_provenance = db
        .prepare(
            "SELECT builtin_role FROM categories
             WHERE name = 'Umbuchungen' AND deleted_ms IS NULL ORDER BY builtin_role",
        )
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(transfer_provenance, ["Umbuchungen", "import:transfers"]);
    let groups: Vec<(String, Option<String>)> = db
        .prepare("SELECT name,builtin_role FROM account_groups ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        groups,
        vec![
            ("Meine Karten".into(), Some("Kreditkarten".into())),
            ("Kreditkarten".into(), None)
        ]
    );
}

#[test]
fn builtin_groups_do_not_capture_custom_names() {
    let dir = crate::test_support::TempDir::new("roles-groups");
    let v = vault(&dir);
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO account_groups(name) VALUES ('Darlehen & Kredite')",
        [],
    )
    .unwrap();
    let custom = db.last_insert_rowid();
    let builtin = Vault::ensure_group(&db, "Darlehen & Kredite", "house", 4).unwrap();
    assert_ne!(custom, builtin);
    db.execute(
        "UPDATE account_groups SET name='Meine Kredite' WHERE id=?1",
        [builtin],
    )
    .unwrap();
    assert_eq!(
        Vault::ensure_group(&db, "Darlehen & Kredite", "house", 4).unwrap(),
        builtin
    );
}

#[test]
fn category_role_inheritance_and_override() {
    let dir = crate::test_support::TempDir::new("roles-inherit");
    let v = vault(&dir);
    let root = v
        .create_category("Finanzen".into(), None, "tag".into(), "".into())
        .unwrap();
    let child = v
        .create_category("ETF".into(), Some(root), "tag".into(), "".into())
        .unwrap();
    let grand = v
        .create_category("Kaution".into(), Some(child), "tag".into(), "".into())
        .unwrap();
    let find = |id: i64| {
        v.list_categories(None, None)
            .unwrap()
            .into_iter()
            .find(|c| c.id == id)
            .unwrap()
    };
    // Default at root: Consumption, inherited down the tree.
    assert_eq!(find(root).role, None);
    assert_eq!(find(root).effective_role, CategoryRole::Consumption);
    assert_eq!(find(grand).effective_role, CategoryRole::Consumption);

    // Setting Investment on root propagates to child and grandchild.
    v.set_category_role(root, Some(CategoryRole::Investment))
        .unwrap();
    assert_eq!(find(root).role, Some(CategoryRole::Investment));
    assert_eq!(find(child).role, None);
    assert_eq!(find(child).effective_role, CategoryRole::Investment);
    assert_eq!(find(grand).effective_role, CategoryRole::Investment);

    // Overriding grandchild to Neutral leaves child as Investment.
    v.set_category_role(grand, Some(CategoryRole::Neutral))
        .unwrap();
    assert_eq!(find(child).effective_role, CategoryRole::Investment);
    assert_eq!(find(grand).role, Some(CategoryRole::Neutral));
    assert_eq!(find(grand).effective_role, CategoryRole::Neutral);

    // Clearing grandchild returns it to inheriting Investment.
    v.set_category_role(grand, None).unwrap();
    assert_eq!(find(grand).role, None);
    assert_eq!(find(grand).effective_role, CategoryRole::Investment);

    // Non-existent category returns NotFound.
    assert!(matches!(
        v.set_category_role(999_999, Some(CategoryRole::Neutral)),
        Err(CoreError::NotFound { .. })
    ));
}

#[test]
fn set_category_role_monotonic_stamp_beats_ahead_peer() {
    let dir = crate::test_support::TempDir::new("roles-monotonic-ms");
    let v = vault(&dir);
    let id = v
        .create_category("Ausgelegt".into(), None, "tag".into(), "".into())
        .unwrap();
    let ahead = crate::dates::now_ms() + 60_000;
    v.db()
        .unwrap()
        .execute(
            "UPDATE categories SET role = 'neutral', role_ms = ?2 WHERE id = ?1",
            rusqlite::params![id, ahead],
        )
        .unwrap();

    v.set_category_role(id, None).unwrap();
    let (role, role_ms): (Option<String>, i64) = v
        .db()
        .unwrap()
        .query_row(
            "SELECT role, role_ms FROM categories WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(role, None);
    assert!(role_ms > ahead, "expected role_ms ({role_ms}) > {ahead}");
}

#[test]
fn category_role_sync_merge_prefers_newest_edit() {
    for reverse in [false, true] {
        let a_dir = crate::test_support::TempDir::new("roles-sync-a");
        let b_dir = crate::test_support::TempDir::new("roles-sync-b");
        let a = vault(&a_dir);
        let b = vault(&b_dir);
        a.seed_starter_categories().unwrap();
        b.seed_starter_categories().unwrap();

        let cat_id = |v: &Vault, name: &str| {
            v.list_categories(None, None)
                .unwrap()
                .into_iter()
                .find(|c| c.name == name)
                .unwrap()
                .id
        };
        let a_umb = cat_id(&a, "Umbuchungen");
        let b_umb = cat_id(&b, "Umbuchungen");
        // Vault A keeps the stamp-0 backfill (`Neutral`); Vault B explicitly changes it.
        b.set_category_role(b_umb, Some(CategoryRole::Consumption))
            .unwrap();
        // Both edit `Freizeit` at different times: Vault A is newer. The older edit sorts
        // after the newer one, so only the stamp can make the newer one win.
        let a_frei = cat_id(&a, "Freizeit");
        let b_frei = cat_id(&b, "Freizeit");
        b.set_category_role(b_frei, Some(CategoryRole::Neutral))
            .unwrap();
        b.db()
            .unwrap()
            .execute(
                "UPDATE categories SET role_ms = 100 WHERE id = ?1",
                [b_frei],
            )
            .unwrap();
        a.set_category_role(a_frei, Some(CategoryRole::Investment))
            .unwrap();
        a.db()
            .unwrap()
            .execute(
                "UPDATE categories SET role_ms = 200 WHERE id = ?1",
                [a_frei],
            )
            .unwrap();

        let (dst, src_path) = if reverse {
            (&b, a_dir.join("v.db"))
        } else {
            (&a, b_dir.join("v.db"))
        };
        dst.merge_other_vault(src_path.to_string_lossy().into(), vec![7; 32])
            .unwrap();
        let cats = dst.list_categories(None, None).unwrap();
        let find = |name: &str| cats.iter().find(|c| c.name == name).unwrap();
        // The explicit `Consumption` itself survives, not just its effect at the root.
        assert_eq!(find("Umbuchungen").role, Some(CategoryRole::Consumption));
        assert_eq!(
            find("Umbuchungen").effective_role,
            CategoryRole::Consumption
        );
        assert_eq!(find("Freizeit").role, Some(CategoryRole::Investment));
        assert_eq!(find("Freizeit").effective_role, CategoryRole::Investment);
        let _ = a_umb;
    }
}

/// Device A merges duplicate Y into X (`merged_into = X`) before seeing device B's
/// newer role edit on Y: after the sync Y's newer role counts for survivor X, while
/// ordinary deleted categories (`merged_into = NULL`) never alter live categories.
#[test]
fn merged_duplicate_tombstone_role_counts_for_survivor() {
    let a_dir = crate::test_support::TempDir::new("roles-tombstone-a");
    let b_dir = crate::test_support::TempDir::new("roles-tombstone-b");
    let a = vault(&a_dir);
    let b = vault(&b_dir);

    let ax = a
        .create_category("Kaution".into(), None, "tag".into(), "".into())
        .unwrap();
    let ay = a
        .create_category("Kaution Alt".into(), None, "tag".into(), "".into())
        .unwrap();
    let a_other = a
        .create_category("Sonstiges".into(), None, "tag".into(), "".into())
        .unwrap();
    // Give X an older role (Consumption @ 100) and mark Y merged into X on device A.
    {
        let db = a.db().unwrap();
        db.execute(
            "UPDATE categories SET uuid = 'uuid-x', role = 'consumption', role_ms = 100 WHERE id = ?1",
            [ax],
        )
        .unwrap();
        db.execute(
            "UPDATE categories SET uuid = 'uuid-y', deleted_ms = 200, merged_into = 'uuid-x', role = NULL, role_ms = 0 WHERE id = ?1",
            [ay],
        )
        .unwrap();
        db.execute(
            "UPDATE categories SET uuid = 'uuid-other', role = 'consumption', role_ms = 100 WHERE id = ?1",
            [a_other],
        )
        .unwrap();
    }

    // Device B still has Y live and gives Y a newer role (`Neutral` @ 500), plus
    // an ordinary deleted category `uuid-del` with an even newer role (`Loan` @ 900).
    // It has the name and parent of the live `Sonstiges`, so a merge that matched by name
    // would show up there.
    let bx = b
        .create_category("Kaution".into(), None, "tag".into(), "".into())
        .unwrap();
    let by = b
        .create_category("Kaution Alt".into(), None, "tag".into(), "".into())
        .unwrap();
    let b_del = b
        .create_category("Sonstiges".into(), None, "tag".into(), "".into())
        .unwrap();
    {
        let db = b.db().unwrap();
        db.execute(
            "UPDATE categories SET uuid = 'uuid-x', role = 'consumption', role_ms = 100 WHERE id = ?1",
            [bx],
        )
        .unwrap();
        db.execute(
            "UPDATE categories SET uuid = 'uuid-y', role = 'neutral', role_ms = 500 WHERE id = ?1",
            [by],
        )
        .unwrap();
        db.execute(
            "UPDATE categories SET uuid = 'uuid-del', deleted_ms = 600, merged_into = NULL, role = 'loan', role_ms = 900 WHERE id = ?1",
            [b_del],
        )
        .unwrap();
    }

    a.merge_other_vault(b_dir.join("v.db").to_string_lossy().into(), vec![7; 32])
        .unwrap();
    let cats = a.list_categories(None, None).unwrap();
    let x = cats.iter().find(|c| c.name == "Kaution").unwrap();
    let other = cats.iter().find(|c| c.name == "Sonstiges").unwrap();
    assert_eq!(x.role, Some(CategoryRole::Neutral));
    assert_eq!(x.effective_role, CategoryRole::Neutral);
    assert_eq!(other.role, Some(CategoryRole::Consumption));
}

/// A role on a duplicate combined into a category counts for it when reading; setting the
/// category's own role afterwards wins over it, even when the duplicate's stamp is ahead
/// of the clock.
#[test]
fn own_role_change_beats_role_of_merged_duplicate() {
    let dir = crate::test_support::TempDir::new("roles-merged-dup");
    let v = vault(&dir);
    let id = v
        .create_category("Kaution".into(), None, "tag".into(), "".into())
        .unwrap();
    let dup = v
        .create_category("Kaution alt".into(), None, "tag".into(), "".into())
        .unwrap();
    let ahead = crate::dates::now_ms() + 60_000;
    {
        let db = v.db().unwrap();
        db.execute(
            "UPDATE categories SET uuid = 'u-kaution' WHERE id = ?1",
            [id],
        )
        .unwrap();
        db.execute(
            "UPDATE categories SET uuid = 'u-dup', deleted_ms = 1, merged_into = 'u-kaution',
                    role = 'neutral', role_ms = ?2 WHERE id = ?1",
            rusqlite::params![dup, ahead],
        )
        .unwrap();
    }
    let find = || {
        v.list_categories(None, None)
            .unwrap()
            .into_iter()
            .find(|c| c.id == id)
            .unwrap()
    };
    assert_eq!(find().role, Some(CategoryRole::Neutral));
    assert_eq!(find().effective_role, CategoryRole::Neutral);

    v.set_category_role(id, Some(CategoryRole::Loan)).unwrap();
    assert_eq!(find().role, Some(CategoryRole::Loan));
    v.set_category_role(id, None).unwrap();
    assert_eq!(find().role, None);
    assert_eq!(find().effective_role, CategoryRole::Consumption);
}

/// Device A already combined a duplicate `Sparen & Investieren` into the one it moved under
/// a custom folder; device B still has the duplicate live at the top level, where schema step 48
/// gave it `investment` (stamp 0). After the sync the duplicate is merged and its seeded
/// role stays its own: the survivor keeps `Consumption`, as before roles existed.
#[test]
fn seeded_role_of_a_duplicate_live_on_another_device_does_not_count() {
    for reverse in [false, true] {
        let a_dir = crate::test_support::TempDir::new("roles-seeded-dup-a");
        let b_dir = crate::test_support::TempDir::new("roles-seeded-dup-b");
        let a = vault(&a_dir);
        let b = vault(&b_dir);
        for (v, dup_live) in [(&a, false), (&b, true)] {
            let db = v.db().unwrap();
            db.execute_batch(
                "INSERT INTO categories(id, parent_id, name, uuid, name_ms, parent_ms)
                   VALUES (101, NULL, 'Eigener Ordner', 'u-folder', 1, 1);
                 INSERT INTO categories(id, parent_id, name, uuid, builtin_role, name_ms, parent_ms)
                   VALUES (102, 101, 'Sparen & Investieren', 'u-live', 'Sparen & Investieren', 1, 2);",
            )
            .unwrap();
            if dup_live {
                db.execute(
                    "INSERT INTO categories(id, parent_id, name, uuid, builtin_role, role, role_ms, name_ms)
                       VALUES (103, NULL, 'Sparen & Investieren', 'u-dup', 'Sparen & Investieren', 'investment', 0, 1)",
                    [],
                )
                .unwrap();
            } else {
                db.execute(
                    "INSERT INTO categories(id, parent_id, name, uuid, builtin_role, name_ms, deleted_ms, merged_into)
                       VALUES (103, NULL, 'Sparen & Investieren', 'u-dup', 'Sparen & Investieren', 1, 3, 'u-live')",
                    [],
                )
                .unwrap();
            }
        }
        let (dst, src) = if reverse { (&b, &a_dir) } else { (&a, &b_dir) };
        dst.merge_other_vault(src.join("v.db").to_string_lossy().into(), vec![7; 32])
            .unwrap();
        let cats = dst.list_categories(None, None).unwrap();
        let live: Vec<_> = cats
            .iter()
            .filter(|c| c.name == "Sparen & Investieren")
            .collect();
        assert_eq!(live.len(), 1, "reverse={reverse}: {live:?}");
        assert_eq!(live[0].role, None, "reverse={reverse}");
        assert_eq!(
            live[0].effective_role,
            CategoryRole::Consumption,
            "reverse={reverse}"
        );
    }
}

/// Review of #1833: a seeded role (stamp 0) belongs to the place it was seeded at. A stale
/// snapshot that still has `Sparen & Investieren` at the top level (seeded `investment`)
/// must not attach its default to the newer position below an ordinary folder, where the
/// other device seeded nothing. A default seeded before a later move goes with that move
/// (roles stay with the category).
#[test]
fn seeded_role_follows_the_parent_that_wins_the_merge() {
    // (role the moved copy holds, effective role expected below the folder)
    for (moved_role, expected) in [
        ("NULL", CategoryRole::Consumption),
        ("'investment'", CategoryRole::Investment),
    ] {
        for reverse in [false, true] {
            let a_dir = crate::test_support::TempDir::new("roles-stale-seed-a");
            let b_dir = crate::test_support::TempDir::new("roles-stale-seed-b");
            let a = vault(&a_dir);
            let b = vault(&b_dir);
            for v in [&a, &b] {
                v.db()
                    .unwrap()
                    .execute(
                        "INSERT INTO categories(id, parent_id, name, uuid, name_ms)
                           VALUES (101, NULL, 'Haushalt', 'u-folder', 1)",
                        [],
                    )
                    .unwrap();
            }
            // a: stale, still at the top level with the role schema step 48 seeded there
            a.db()
                .unwrap()
                .execute(
                    "INSERT INTO categories(id, parent_id, name, uuid, builtin_role, role, role_ms, name_ms, parent_ms)
                       VALUES (102, NULL, 'Sparen & Investieren', 'u-inv', 'Sparen & Investieren', 'investment', 0, 1, 1)",
                    [],
                )
                .unwrap();
            // b: moved below the folder later
            b.db()
                .unwrap()
                .execute(
                    &format!(
                        "INSERT INTO categories(id, parent_id, name, uuid, builtin_role, role, role_ms, name_ms, parent_ms)
                           VALUES (102, 101, 'Sparen & Investieren', 'u-inv', 'Sparen & Investieren', {moved_role}, 0, 1, 5)"
                    ),
                    [],
                )
                .unwrap();
            let (dst, src) = if reverse { (&b, &a_dir) } else { (&a, &b_dir) };
            dst.merge_other_vault(src.join("v.db").to_string_lossy().into(), vec![7; 32])
                .unwrap();
            let cats = dst.list_categories(None, None).unwrap();
            let folder = cats.iter().find(|c| c.name == "Haushalt").unwrap();
            let inv = cats
                .iter()
                .find(|c| c.name == "Sparen & Investieren")
                .unwrap();
            let case = format!("moved_role={moved_role}, reverse={reverse}");
            assert_eq!(inv.parent_id, Some(folder.id), "{case}");
            assert_eq!(inv.effective_role, expected, "{case}");
        }
    }
}
