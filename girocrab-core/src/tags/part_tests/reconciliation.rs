//! Two devices independently upgrade a split booking from before schema 68.
use super::{BookingFilter, Connection, TempDir, Vault, part_names, totals};
use crate::tags::merge::{EntryTags, entry_tags, merge_part_tags};
use std::collections::BTreeSet;
use std::path::Path;

const KEY: [u8; 32] = [0x47; 32];
const BOOKING: i64 = 70001;
const TRIP: i64 = 70001;
const WORK: i64 = 70002;

fn legacy_copy(path: &Path, edit: &str) {
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/vault-v67.girocrab"
        ),
        path,
    )
    .unwrap();
    let db = Connection::open(path).unwrap();
    Vault::apply_key(&db, &KEY).unwrap();
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        67
    );
    db.execute_batch("
        INSERT INTO account_groups(id,name) VALUES (70001,'Test');
        INSERT INTO accounts(id,group_id,external_ref,name) VALUES (70001,70001,'split-sync','Test');
        INSERT INTO transactions(id,account_id,external_id,booking_date,amount_cents,counterparty,splits_ms,tags_ms)
          VALUES (70001,70001,'split-sync','2026-01-01',-10000,'Laden',100,100);
        INSERT INTO transaction_splits(transaction_id,amount_cents,uuid,position)
          VALUES (70001,-7000,'first',0),(70001,-3000,'second',1);
        INSERT INTO tags(id,uuid,name,updated_ms)
          VALUES (70001,'trip','Sync-Urlaub',100),(70002,'work','Sync-Arbeit',100);
        INSERT INTO transaction_tags(transaction_id,tag_id) VALUES (70001,70001);
    ").unwrap();
    db.execute_batch(edit).unwrap();
}

fn check(v: &Vault, parts: [Vec<&str>; 2], expected: &[(i64, i64)]) {
    assert_eq!(part_names(v, BOOKING), parts);
    // The booking view would hide links left behind on a missing UUID.
    let links: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM transaction_tags WHERE transaction_id=?1",
            [BOOKING],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(links as usize, parts.iter().map(Vec::len).sum::<usize>());
    let mut amounts = totals(v, BookingFilter::default())
        .into_iter()
        .filter_map(|(id, _, amount)| id.map(|id| (id, amount)))
        .filter(|(id, _)| matches!(*id, TRIP | WORK))
        .collect::<Vec<_>>();
    amounts.sort_unstable();
    assert_eq!(amounts, expected);
}

fn both_orders(legacy_edit: &str, edit: impl Fn(&Vault, &Vault), verify: impl Fn(&Vault)) {
    for reverse in [false, true] {
        let dir = TempDir::new("split-tag-sync");
        let (pa, pb) = (dir.join("a.db"), dir.join("b.db"));
        legacy_copy(&pa, "");
        legacy_copy(&pb, legacy_edit);
        let a = Vault::open(pa.to_string_lossy().into(), KEY.to_vec()).unwrap();
        let b = Vault::open(pb.to_string_lossy().into(), KEY.to_vec()).unwrap();
        check(
            &a,
            [vec!["Sync-Urlaub"], vec!["Sync-Urlaub"]],
            &[(TRIP, -10000)],
        );
        check(
            &b,
            [vec!["Sync-Urlaub"], vec!["Sync-Urlaub"]],
            &[(TRIP, -10000)],
        );
        for v in [&a, &b] {
            let stamp: i64 = v
                .db()
                .unwrap()
                .query_row(
                    "SELECT tags_ms FROM transactions WHERE id=?1",
                    [BOOKING],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(stamp, 100, "migration must not look like a tag edit");
        }
        edit(&a, &b);
        let (x, y) = if reverse { (&b, &a) } else { (&a, &b) };
        for _ in 0..2 {
            x.merge_other_vault(y.file_path(), KEY.to_vec()).unwrap();
            verify(x);
            y.merge_other_vault(x.file_path(), KEY.to_vec()).unwrap();
            verify(y);
        }
    }
}

#[test]
fn independent_upgrades_preserve_the_whole_tag_total() {
    both_orders(
        "",
        |_, _| {},
        |v| {
            check(
                v,
                [vec!["Sync-Urlaub"], vec!["Sync-Urlaub"]],
                &[(TRIP, -10000)],
            )
        },
    );
}

const RESIZE: &str = "
    UPDATE transaction_splits SET amount_cents=CASE position WHEN 0 THEN -6000 ELSE -4000 END
      WHERE transaction_id=70001;
    UPDATE transactions SET splits_ms=200 WHERE id=70001;";

fn keep_first(a: &Vault, _: &Vault) {
    a.set_part_tags(BOOKING, "second".into(), vec![]).unwrap();
}

#[test]
fn tag_follows_stable_identity_across_a_legacy_amount_edit() {
    both_orders(RESIZE, keep_first, |v| {
        check(v, [vec!["Sync-Urlaub"], vec![]], &[(TRIP, -6000)])
    });
}

#[test]
fn new_parts_keep_the_tags_they_got_when_they_replaced_the_old_ones() {
    let replace = format!(
        "{RESIZE} UPDATE transaction_splits SET uuid='new-' || uuid WHERE transaction_id=70001;"
    );
    both_orders(&replace, keep_first, |v| {
        let parts: Vec<_> = v
            .list_transaction_splits(BOOKING)
            .unwrap()
            .into_iter()
            .map(|p| (p.uuid, p.amount_cents))
            .collect();
        assert_eq!(
            parts,
            [("new-first".into(), -6000), ("new-second".into(), -4000)]
        );
        check(
            v,
            [vec!["Sync-Urlaub"], vec!["Sync-Urlaub"]],
            &[(TRIP, -10000)],
        );
    });
}

/// Sets the stamp of the tags of part `part`, independently of the wall clock.
fn pin(v: &Vault, part: &str, stamp: i64) {
    let db = v.db().unwrap();
    let n = db
        .execute(
            "UPDATE transaction_splits SET tags_ms=?2 WHERE uuid=?1",
            (part, stamp),
        )
        .unwrap();
    assert_eq!(n, 1);
    db.execute(
        "UPDATE transactions SET tags_ms=(SELECT MAX(tags_ms) FROM transaction_splits WHERE transaction_id=70001)
          WHERE id=70001",
        [],
    )
    .unwrap();
}

#[test]
fn edits_of_different_parts_on_two_devices_both_stay() {
    for (first, second) in [(200, 300), (300, 200)] {
        both_orders(
            "",
            |a, b| {
                keep_first(a, b);
                b.set_part_tags(BOOKING, "first".into(), vec![WORK])
                    .unwrap();
                pin(a, "second", first);
                pin(b, "first", second);
            },
            |v| check(v, [vec!["Sync-Arbeit"], vec![]], &[(WORK, -7000)]),
        );
    }
}

#[test]
fn the_newest_edit_of_the_same_part_wins() {
    both_orders(
        "",
        |a, b| {
            keep_first(a, b);
            b.set_part_tags(BOOKING, "second".into(), vec![WORK])
                .unwrap();
            pin(a, "second", 200);
            pin(b, "second", 300);
        },
        |v| {
            check(
                v,
                [vec!["Sync-Urlaub"], vec!["Sync-Arbeit"]],
                &[(TRIP, -7000), (WORK, -3000)],
            )
        },
    );
}

#[test]
fn a_part_added_on_one_device_keeps_the_tag_edit_of_the_other() {
    both_orders(
        "",
        |a, b| {
            keep_first(a, b);
            pin(a, "second", 200);
            // later, and without knowing of the edit: 30 € become 20 € and 10 €
            let mut lines: Vec<_> = b
                .list_transaction_splits(BOOKING)
                .unwrap()
                .into_iter()
                .map(|p| crate::models::TransactionSplitInput {
                    uuid: Some(p.uuid),
                    category_id: p.category_id,
                    amount_cents: p.amount_cents,
                    note: p.note,
                })
                .collect();
            lines[1].amount_cents = -2000;
            lines.push(crate::models::TransactionSplitInput {
                uuid: None,
                category_id: None,
                amount_cents: -1000,
                note: String::new(),
            });
            b.set_transaction_splits(BOOKING, lines).unwrap();
        },
        |v| {
            let names = part_names(v, BOOKING);
            assert_eq!(names, [vec!["Sync-Urlaub"], vec![], vec!["Sync-Urlaub"]]);
        },
    );
}

#[test]
fn deleting_a_part_wins_over_a_later_tag_edit_on_that_part() {
    // Replace only the first part at 200. A later edit to the surviving part
    // must still apply, without inheriting the deleted part's tag.
    let replace = format!(
        "{RESIZE} UPDATE transaction_splits SET uuid='new-first' WHERE transaction_id=70001 AND position=0;"
    );
    both_orders(
        &replace,
        |a, _| {
            keep_first(a, a);
            a.set_part_tags(BOOKING, "first".into(), vec![TRIP, WORK])
                .unwrap();
            pin(a, "second", 300);
            pin(a, "first", 400);
        },
        |v| {
            assert_eq!(
                v.list_transaction_splits(BOOKING).unwrap()[0].uuid,
                "new-first"
            );
            check(v, [vec!["Sync-Urlaub"], vec![]], &[(TRIP, -6000)]);
        },
    );
}

/// Three copies, changed by `legacy[i]` before and by `edit` after the upgrade, merged in every
/// order.
fn three_devices(
    legacy: [&str; 3],
    edit: impl Fn(&[std::sync::Arc<Vault>]),
    verify: impl Fn(&Vault),
) {
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for order in orders {
        let dir = TempDir::new("split-tag-sync-three");
        let v: Vec<_> = (0..3)
            .map(|i| {
                let path = dir.join(&format!("{i}.db"));
                legacy_copy(&path, legacy[i]);
                Vault::open(path.to_string_lossy().into(), KEY.to_vec()).unwrap()
            })
            .collect();
        edit(&v);
        for _ in 0..2 {
            for i in order {
                for j in order.into_iter().filter(|&j| j != i) {
                    v[i].merge_other_vault(v[j].file_path(), KEY.to_vec())
                        .unwrap();
                }
            }
        }
        v.iter().for_each(|v| verify(v));
    }
}

#[test]
fn three_devices_agree_in_every_merge_order() {
    three_devices(
        [""; 3],
        |v| {
            keep_first(&v[0], &v[0]);
            pin(&v[0], "second", 200);
            v[1].set_part_tags(BOOKING, "first".into(), vec![WORK])
                .unwrap();
            pin(&v[1], "first", 300);
            v[2].set_part_tags(BOOKING, "second".into(), vec![TRIP, WORK])
                .unwrap();
            pin(&v[2], "second", 150);
        },
        |v| check(v, [vec!["Sync-Arbeit"], vec![]], &[(WORK, -7000)]),
    );
}

#[test]
fn later_edits_of_two_replaced_parts_change_nothing_in_any_merge_order() {
    let replace = format!(
        "{RESIZE} UPDATE transaction_splits SET uuid='new-' || uuid WHERE transaction_id=70001;"
    );
    three_devices(
        [&replace, "", ""],
        |v| {
            v[1].set_part_tags(BOOKING, "first".into(), vec![TRIP, WORK])
                .unwrap();
            pin(&v[1], "first", 300);
            v[2].set_part_tags(BOOKING, "second".into(), vec![WORK])
                .unwrap();
            pin(&v[2], "second", 400);
        },
        |v| {
            check(
                v,
                [vec!["Sync-Urlaub"], vec!["Sync-Urlaub"]],
                &[(TRIP, -10000)],
            )
        },
    );
}

/// Replaces the parts of the booking by `lines` (kept uuid or a new part, amount) at the stamp
/// `splits_ms`.
fn resplit(v: &Vault, splits_ms: i64, lines: &[(Option<&str>, i64)]) {
    let lines = lines
        .iter()
        .map(|&(uuid, amount_cents)| super::part(uuid, None, amount_cents))
        .collect();
    v.set_transaction_splits(BOOKING, lines).unwrap();
    let db = v.db().unwrap();
    db.execute(
        "UPDATE transactions SET splits_ms=?2 WHERE id=?1",
        [BOOKING, splits_ms],
    )
    .unwrap();
}

/// #3974: B replaces the first part, C keeps it in a later split, A changes its tag last. The
/// part is still there in the end, so its newest tag edit must be too.
#[test]
fn a_tag_edit_survives_a_device_that_had_replaced_the_part() {
    three_devices(
        [""; 3],
        |v| {
            v[0].set_part_tags(BOOKING, "first".into(), vec![WORK])
                .unwrap();
            pin(&v[0], "first", 400);
            resplit(&v[1], 200, &[(None, -7000), (Some("second"), -3000)]);
            resplit(
                &v[2],
                300,
                &[(Some("first"), -6000), (Some("second"), -4000)],
            );
        },
        |v| {
            check(
                v,
                [vec!["Sync-Arbeit"], vec!["Sync-Urlaub"]],
                &[(TRIP, -4000), (WORK, -6000)],
            )
        },
    );
}

#[test]
fn equal_stamps_of_a_part_and_the_whole_booking_do_not_depend_on_the_order() {
    let state = |entry: &str, ms: i64, tag: &str| {
        EntryTags::from([(entry.to_string(), (ms, BTreeSet::from([tag.to_string()])))])
    };
    let parts = ["p".to_string()];
    let merge = |a: &EntryTags, b: &EntryTags| {
        let (tags, tags_ms, part_ms) = merge_part_tags(a, b, &parts, 200);
        entry_tags(&parts, &tags, tags_ms, &part_ms)
    };
    let (whole, part, older) = (
        state("", 200, "z"),
        state("p", 200, "a"),
        state("p", 100, "a"),
    );
    let direct = merge(&whole, &part);
    assert_eq!(direct, state("p", 200, "z"));
    assert_eq!(direct, merge(&part, &whole));
    assert_eq!(direct, merge(&merge(&whole, &older), &part));
}
