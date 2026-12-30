//! The tags of entries a booking does not show at the moment (#3974).
use std::sync::Arc;

use super::*;

/// What a merge must leave the same on every device: parts, tags, stamps and hidden entries.
fn state(v: &Vault) -> Vec<String> {
    let db = v.db().unwrap();
    let mut out = Vec::new();
    for sql in [
        "SELECT 'booking ' || splits_ms FROM transactions WHERE id = 70001",
        "SELECT 'part ' || position || ' ' || uuid || ' ' || amount_cents || ' '
                || COALESCE(tags_ms, (SELECT tags_ms FROM transactions WHERE id = 70001))
           FROM transaction_splits WHERE transaction_id = 70001 ORDER BY 1",
        "SELECT 'tag ' || x.part_uuid || ' ' || g.uuid FROM transaction_tags x JOIN tags g ON g.id = x.tag_id
          WHERE x.transaction_id = 70001 ORDER BY 1",
        "SELECT 'hidden ' || part_uuid || ' ' || tags_ms || ' ' || tag_uuids FROM hidden_part_tags
          WHERE transaction_id = 70001 ORDER BY 1",
    ] {
        let mut stmt = db.prepare(sql).unwrap();
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).unwrap();
        out.extend(rows.map(Result::unwrap));
    }
    out
}

fn hidden(v: &Vault) -> Vec<String> {
    let mut rows = state(v);
    rows.retain(|r| r.starts_with("hidden"));
    rows
}

fn merge_into(v: &Vault, other: &Vault) -> u32 {
    v.merge_other_vault(other.file_path(), KEY.to_vec())
        .unwrap()
        .bookings_updated
}

const NEW_FIRST: [(Option<&str>, i64); 2] = [(None, -7000), (Some("second"), -3000)];
const RESIZED: [(Option<&str>, i64); 2] = [(Some("first"), -6000), (Some("second"), -4000)];

#[test]
fn removed_tags_stay_removed_when_the_part_comes_back() {
    three_devices(
        [""; 3],
        |v| {
            v[0].set_part_tags(BOOKING, "first".into(), vec![]).unwrap();
            pin(&v[0], "first", 400);
            resplit(&v[1], 200, &NEW_FIRST);
            resplit(&v[2], 300, &RESIZED);
        },
        |v| check(v, [vec![], vec!["Sync-Urlaub"]], &[(TRIP, -4000)]),
    );
}

#[test]
fn the_newest_of_two_edits_of_a_hidden_part_wins() {
    three_devices(
        [""; 3],
        |v| {
            v[0].set_part_tags(BOOKING, "first".into(), vec![WORK])
                .unwrap();
            pin(&v[0], "first", 400);
            // edited before the part went
            v[1].set_part_tags(BOOKING, "first".into(), vec![TRIP, WORK])
                .unwrap();
            pin(&v[1], "first", 500);
            resplit(&v[1], 200, &NEW_FIRST);
            resplit(&v[2], 300, &RESIZED);
        },
        |v| {
            check(
                v,
                [vec!["Sync-Arbeit", "Sync-Urlaub"], vec!["Sync-Urlaub"]],
                &[(TRIP, -10000), (WORK, -6000)],
            )
        },
    );
}

/// A folds both parts into the booking without knowing B's tag edit. B's later
/// split keeps both parts. C can still have the original split (#4343).
#[test]
fn undoing_a_split_does_not_stamp_the_union_as_a_tag_edit() {
    const REFUND: i64 = 70003;
    let prepare = |v: &Vault| {
        v.db().unwrap().execute(
            "INSERT INTO tags(id,uuid,name,updated_ms) VALUES (70003,'refund','Sync-Erstattung',100)",
            [],
        ).unwrap();
        v.set_part_tags(BOOKING, "first".into(), vec![WORK])
            .unwrap();
        pin(v, "first", 150);
    };
    let edit = |a: &Vault, b: &Vault| {
        prepare(a);
        prepare(b);
        b.set_part_tags(BOOKING, "first".into(), vec![WORK, REFUND])
            .unwrap();
        pin(b, "first", 200);
        resplit(a, 300, &[]);
        resplit(b, 400, &RESIZED);
    };
    let verify = |v: &Vault| {
        check(
            v,
            [vec!["Sync-Arbeit", "Sync-Erstattung"], vec!["Sync-Urlaub"]],
            &[(TRIP, -4000), (WORK, -6000)],
        );
        assert!(
            totals(v, BookingFilter::default())
                .iter()
                .any(|&(id, _, amount)| id == Some(REFUND) && amount == -6000)
        );
    };
    both_orders("", edit, verify);
    three_devices(
        [""; 3],
        |v| {
            prepare(&v[2]);
            edit(&v[0], &v[1]);
        },
        verify,
    );
}

/// Even an empty union is not a deletion of all tags at the last part's stamp.
#[test]
fn undoing_a_tagless_split_does_not_clear_another_parts_edit() {
    both_orders(
        "",
        |a, b| {
            for v in [a, b] {
                v.set_part_tags(BOOKING, "second".into(), vec![]).unwrap();
                pin(v, "second", 150);
            }
            a.set_part_tags(BOOKING, "first".into(), vec![]).unwrap();
            pin(a, "first", 500);
            b.set_part_tags(BOOKING, "second".into(), vec![WORK])
                .unwrap();
            pin(b, "second", 300);
            resplit(a, 600, &[]);
            resplit(b, 700, &RESIZED);
        },
        |v| check(v, [vec![], vec!["Sync-Arbeit"]], &[(WORK, -4000)]),
    );
}

#[test]
fn two_undone_splits_show_the_union_of_the_later_one() {
    both_orders(
        "",
        |a, b| {
            a.set_part_tags(BOOKING, "first".into(), vec![WORK])
                .unwrap();
            pin(a, "first", 150);
            resplit(a, 200, &[]);
            b.set_part_tags(BOOKING, "first".into(), vec![]).unwrap();
            pin(b, "first", 250);
            resplit(b, 300, &[]);
        },
        |v| {
            let booking = super::super::booking(v, BookingFilter::default(), BOOKING).unwrap();
            assert!(booking.parts.is_empty());
            assert_eq!(super::super::names(&booking.tags), ["Sync-Urlaub"]);
        },
    );
}

#[test]
fn an_untouched_copy_cannot_clear_the_union_of_an_undone_split() {
    both_orders(
        "",
        |a, b| {
            a.set_part_tags(BOOKING, "first".into(), vec![WORK])
                .unwrap();
            pin(a, "first", 150);
            resplit(a, 200, &[]);
            // An old copy from before the booking got any parts or tags.
            b.db()
                .unwrap()
                .execute_batch(
                    "DELETE FROM transaction_tags WHERE transaction_id=70001;
                 DELETE FROM transaction_splits WHERE transaction_id=70001;
                 UPDATE transactions SET tags_ms=0, splits_ms=0 WHERE id=70001;",
                )
                .unwrap();
        },
        |v| {
            let booking = super::super::booking(v, BookingFilter::default(), BOOKING).unwrap();
            assert!(booking.parts.is_empty());
            assert_eq!(
                super::super::names(&booking.tags),
                ["Sync-Arbeit", "Sync-Urlaub"]
            );
        },
    );
}

#[test]
fn a_new_split_of_an_empty_union_does_not_revive_the_old_whole_tag() {
    both_orders(
        "",
        |a, _| {
            a.db()
                .unwrap()
                .execute(
                    r#"INSERT INTO hidden_part_tags VALUES (70001, '', 50, '["trip"]')"#,
                    [],
                )
                .unwrap();
            for part in ["first", "second"] {
                a.set_part_tags(BOOKING, part.into(), vec![]).unwrap();
            }
            resplit(a, 200, &[]);
            resplit(a, 300, &[(None, -6000), (None, -4000)]);
        },
        |v| check(v, [vec![], vec![]], &[]),
    );
}

#[test]
fn a_later_part_edit_survives_a_whole_edit_unknown_at_split_undo() {
    let edit = |a: &Vault, b: &Vault, whole_ms: i64| {
        // B never saw the split. Its whole edit supersedes the old trip tag.
        b.db()
            .unwrap()
            .execute_batch(
                "DELETE FROM transaction_tags WHERE transaction_id=70001;
                 DELETE FROM transaction_splits WHERE transaction_id=70001;
                 UPDATE transactions SET tags_ms=0, splits_ms=0 WHERE id=70001;
                 INSERT INTO tags(id,uuid,name,updated_ms) VALUES (70003,'refund','Sync-Erstattung',100);",
            )
            .unwrap();
        b.set_booking_tags(BOOKING, vec![70003]).unwrap();
        b.db()
            .unwrap()
            .execute(
                "UPDATE transactions SET tags_ms=?1 WHERE id=70001",
                [whole_ms],
            )
            .unwrap();
        a.set_part_tags(BOOKING, "first".into(), vec![WORK])
            .unwrap();
        pin(a, "first", 300);
        resplit(a, 400, &[]);
    };
    let verify = |v: &Vault| {
        let b = super::super::booking(v, BookingFilter::default(), BOOKING).unwrap();
        assert!(b.parts.is_empty());
        assert_eq!(
            super::super::names(&b.tags),
            ["Sync-Arbeit", "Sync-Erstattung"]
        );
    };
    both_orders("", |a, b| edit(a, b, 200), verify);
    three_devices([""; 3], |v| edit(&v[0], &v[1], 200), verify);
    // A real undo that knew B's edit outranks the combined display, even
    // if A and B have already merged at the higher split stamp of 400.
    three_devices(
        [""; 3],
        |v| {
            edit(&v[0], &v[1], 200);
            v[2].db().unwrap().execute_batch(
                r#"INSERT INTO tags(id,uuid,name,updated_ms) VALUES (70003,'refund','Sync-Erstattung',100);
                   INSERT INTO hidden_part_tags VALUES (70001, '', 200, '["refund"]');"#,
            ).unwrap();
            resplit(&v[2], 350, &[]);
        },
        |v| {
            let b = super::super::booking(v, BookingFilter::default(), BOOKING).unwrap();
            assert_eq!(super::super::names(&b.tags), ["Sync-Urlaub"]);
        },
    );
    // The undo itself is no edit. A newer whole edit still covers both parts.
    both_orders(
        "",
        |a, b| edit(a, b, 350),
        |v| {
            let b = super::super::booking(v, BookingFilter::default(), BOOKING).unwrap();
            assert_eq!(super::super::names(&b.tags), ["Sync-Erstattung"]);
        },
    );
}

#[test]
fn an_amount_edit_before_the_first_sync_does_not_redate_an_undo() {
    both_orders(
        "",
        |a, b| {
            for v in [a, b] {
                v.db()
                    .unwrap()
                    .execute(
                        "UPDATE transactions SET external_id='manual-undo' WHERE id=70001",
                        [],
                    )
                    .unwrap();
            }
            a.set_part_tags(BOOKING, "first".into(), vec![WORK])
                .unwrap();
            pin(a, "first", 150);
            resplit(a, 200, &[]);
            resplit(b, 300, &[]);
            // The offline editor advances splits_ms for the amount, not for a new undo.
            a.save_manual_booking(
                70001,
                Some(BOOKING),
                crate::offline::ManualBookingSetup {
                    booking_date: "2026-01-01".into(),
                    amount_cents: -9900,
                    counterparty: "Laden".into(),
                    purpose: String::new(),
                    category_id: None,
                    note: String::new(),
                },
            )
            .unwrap();
        },
        |v| {
            let b = super::super::booking(v, BookingFilter::default(), BOOKING).unwrap();
            assert!(b.parts.is_empty());
            assert_eq!(super::super::names(&b.tags), ["Sync-Urlaub"]);
            let amount: i64 = v
                .db()
                .unwrap()
                .query_row(
                    "SELECT amount_cents FROM transactions WHERE id=70001",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(amount, -9900);
        },
    );
}

#[test]
fn a_tag_on_another_part_cannot_validate_an_older_undo_tag() {
    check_concurrent_undos(150, 400, None, &["Sync-Erstattung"]);
}

#[test]
fn an_intermediate_combined_display_does_not_replace_the_original_undo() {
    check_concurrent_undos(300, 400, Some(500), &["Sync-Erstattung", "Sync-Hobby"]);
    // Even when the winning undo contributes no tag, it still outranks the other one.
    check_concurrent_undos(150, 500, Some(400), &["Sync-Erstattung"]);
}

fn check_concurrent_undos(first: i64, undo_a: i64, undo_c: Option<i64>, expected: &[&str]) {
    let verify = |v: &Vault| {
        let b = super::super::booking(v, BookingFilter::default(), BOOKING).unwrap();
        assert!(b.parts.is_empty());
        assert_eq!(super::super::names(&b.tags), expected);
    };
    for [i, j, k] in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let dir = TempDir::new("split-tag-undo-order");
        let v = ["a.db", "b.db", "c.db"].map(|name| {
            let path = dir.join(name);
            legacy_copy(&path, "");
            Vault::open(path.to_string_lossy().into(), KEY.to_vec()).unwrap()
        });
        let [a, b, c] = &v;
        a.set_part_tags(BOOKING, "first".into(), vec![WORK])
            .unwrap();
        pin(a, "first", first);
        resplit(a, undo_a, &[]);
        b.db().unwrap().execute_batch(
            "DELETE FROM transaction_tags WHERE transaction_id=70001;
             DELETE FROM transaction_splits WHERE transaction_id=70001;
             UPDATE transactions SET tags_ms=200, splits_ms=0 WHERE id=70001;
             INSERT INTO tags(id,uuid,name,updated_ms) VALUES (70003,'refund','Sync-Erstattung',100);
             INSERT INTO transaction_tags(transaction_id,tag_id) VALUES (70001,70003);"
        ).unwrap();
        if let Some(ms) = undo_c {
            c.db().unwrap().execute(
                "INSERT INTO tags(id,uuid,name,updated_ms) VALUES (70004,'hobby','Sync-Hobby',100)", []
            ).unwrap();
            c.set_part_tags(BOOKING, "second".into(), vec![70004])
                .unwrap();
            pin(c, "second", 310);
            resplit(c, ms, &[]);
        } else {
            c.set_part_tags(BOOKING, "second".into(), vec![WORK])
                .unwrap();
            pin(c, "second", 300);
        }
        // Check the first pass, before a further exchange could hide an order dependency.
        merge_into(&v[i], &v[j]);
        merge_into(&v[i], &v[k]);
        verify(&v[i]);
        for peer in [j, k] {
            merge_into(&v[peer], &v[i]);
            verify(&v[peer]);
            assert_eq!(state(&v[peer]), state(&v[i]));
            assert_eq!(merge_into(&v[i], &v[peer]), 0);
        }
    }
}

#[test]
fn a_folded_union_keeps_its_own_split_stamp_across_intermediate_merges() {
    three_devices(
        [""; 3],
        |v| {
            // A has the newest split but predates the whole edit B and C know.
            // B adds work, C later keeps only trip. B must not borrow A's stamp.
            for (i, prior, split) in [(0, 50, 500), (1, 100, 300), (2, 100, 400)] {
                v[i].db()
                    .unwrap()
                    .execute(
                        r#"INSERT INTO hidden_part_tags VALUES (70001, '', ?1, '["trip"]')"#,
                        [prior],
                    )
                    .unwrap();
                if i != 2 {
                    v[i].set_part_tags(BOOKING, "first".into(), vec![WORK])
                        .unwrap();
                    pin(&v[i], "first", 150);
                }
                resplit(&v[i], split, &[]);
            }
        },
        |v| {
            let b = super::super::booking(v, BookingFilter::default(), BOOKING).unwrap();
            assert!(b.parts.is_empty());
            assert_eq!(super::super::names(&b.tags), ["Sync-Urlaub"]);
        },
    );
}

#[test]
fn an_edit_of_the_whole_booking_reaches_the_parts_of_a_later_split() {
    three_devices(
        [""; 3],
        |v| {
            v[0].set_part_tags(BOOKING, "first".into(), vec![TRIP, WORK])
                .unwrap();
            pin(&v[0], "first", 400);
            resplit(&v[1], 200, &[]);
            v[1].set_booking_tags(BOOKING, vec![WORK]).unwrap();
            v[1].db()
                .unwrap()
                .execute("UPDATE transactions SET tags_ms=500 WHERE id=70001", [])
                .unwrap();
            resplit(&v[2], 300, &RESIZED);
        },
        |v| {
            check(
                v,
                [vec!["Sync-Arbeit"], vec!["Sync-Arbeit"]],
                &[(WORK, -10000)],
            )
        },
    );
}

/// B's corrected amount drops the parts, C's later one matches its own split again: the first
/// part is there in the end, with the tag A gave it last.
#[test]
fn a_tag_edit_survives_an_amount_correction_on_another_device() {
    three_devices(
        [""; 3],
        |v| {
            v[0].set_part_tags(BOOKING, "first".into(), vec![WORK])
                .unwrap();
            pin(&v[0], "first", 400);
            {
                // as the import of a corrected order does
                let db = v[1].db().unwrap();
                crate::tags::hide_entries(&db, BOOKING, &["first".into(), "second".into()])
                    .unwrap();
                db.execute_batch(
                    "UPDATE transactions SET amount_cents=-9000, amount_ms=200, splits_ms=200 WHERE id=70001;
                     DELETE FROM transaction_splits WHERE transaction_id=70001;",
                )
                .unwrap();
                crate::tags::normalize_part_tags(&db, Some(BOOKING)).unwrap();
            }
            resplit(&v[2], 300, &RESIZED);
            v[2].db()
                .unwrap()
                .execute("UPDATE transactions SET amount_ms=300 WHERE id=70001", [])
                .unwrap();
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

/// A's clock is far ahead. B sees its tag, hides the part, shows it again and edits it last.
#[test]
fn an_edit_of_a_part_that_came_back_wins_over_a_clock_far_ahead() {
    three_devices(
        [""; 3],
        |v| {
            v[0].set_part_tags(BOOKING, "first".into(), vec![WORK])
                .unwrap();
            pin(&v[0], "first", 1 << 50);
            resplit(&v[1], 200, &NEW_FIRST);
            resplit(&v[2], 300, &RESIZED);
            merge_into(&v[1], &v[0]);
            merge_into(&v[1], &v[2]);
            v[1].set_part_tags(BOOKING, "first".into(), vec![TRIP, WORK])
                .unwrap();
        },
        |v| {
            check(
                v,
                [vec!["Sync-Arbeit", "Sync-Urlaub"], vec!["Sync-Urlaub"]],
                &[(TRIP, -10000), (WORK, -6000)],
            )
        },
    );
}

/// A's clock is far ahead when it tags the first part. B, with the right time, knows that edit
/// only as hidden tags and then tags the whole booking; C shows the part again and edits the
/// second one last. Both later edits win: a stamp follows the time, the tags it replaces
/// (#1840) and the hidden ones (#3974).
#[test]
fn edits_with_the_right_time_win_over_hidden_tags_from_a_clock_far_ahead() {
    let ahead = 1i64 << 50;
    three_devices(
        [""; 3],
        |v| {
            v[0].set_part_tags(BOOKING, "first".into(), vec![WORK])
                .unwrap();
            pin(&v[0], "first", ahead);
            resplit(&v[1], 200, &[]);
            merge_into(&v[1], &v[0]);
            assert!(hidden(&v[1]).contains(&format!(r#"hidden first {ahead} ["work"]"#)));
            v[1].set_booking_tags(BOOKING, vec![TRIP, WORK]).unwrap();
            resplit(&v[2], 300, &RESIZED);
            merge_into(&v[2], &v[1]);
            v[2].set_part_tags(BOOKING, "second".into(), vec![])
                .unwrap();
        },
        |v| {
            check(
                v,
                [vec!["Sync-Arbeit", "Sync-Urlaub"], vec![]],
                &[(TRIP, -6000), (WORK, -6000)],
            )
        },
    );
}

/// Two logins put together: the kept booking takes over the hidden tags of the other one, whose
/// clock was ahead. An edit of a part comes after those of the whole booking, too.
#[test]
fn an_edit_of_a_part_wins_over_hidden_tags_of_the_whole_booking() {
    three_devices(
        [""; 3],
        |v| {
            v[0].db()
                .unwrap()
                .execute(
                    "INSERT INTO hidden_part_tags VALUES (70001, '', 1 << 50, '[\"trip\"]')",
                    [],
                )
                .unwrap();
            v[0].set_part_tags(BOOKING, "first".into(), vec![WORK])
                .unwrap();
        },
        |v| {
            check(
                v,
                [vec!["Sync-Arbeit"], vec!["Sync-Urlaub"]],
                &[(TRIP, -3000), (WORK, -7000)],
            )
        },
    );
}

#[test]
fn a_tag_deleted_while_the_part_is_hidden_stays_deleted_on_three_devices() {
    three_devices(
        [""; 3],
        |v| {
            v[0].set_part_tags(BOOKING, "first".into(), vec![WORK])
                .unwrap();
            pin(&v[0], "first", 400);
            resplit(&v[1], 200, &NEW_FIRST);
            resplit(&v[2], 300, &RESIZED);
            merge_into(&v[1], &v[0]);
            v[1].delete_tag(WORK).unwrap();
        },
        |v| check(v, [vec![], vec!["Sync-Urlaub"]], &[(TRIP, -4000)]),
    );
}

#[test]
fn a_part_removed_for_good_changes_nothing_and_further_merges_neither() {
    three_devices(
        [""; 3],
        |v| {
            v[0].set_part_tags(BOOKING, "first".into(), vec![WORK])
                .unwrap();
            pin(&v[0], "first", 400);
            resplit(&v[1], 300, &NEW_FIRST);
            resplit(&v[2], 200, &RESIZED);
        },
        |v| {
            check(
                v,
                [vec!["Sync-Urlaub"], vec!["Sync-Urlaub"]],
                &[(TRIP, -10000)],
            );
            assert_eq!(hidden(v), [r#"hidden first 400 ["work"]"#]);
        },
    );
}

/// Two devices: the part "first" is hidden on the second one, `edit` changes the tags there,
/// then a later split of the first one shows the part again.
fn after_hiding(edit: impl Fn(&Vault), expected: [Vec<&str>; 2]) {
    let dir = TempDir::new("split-tag-hidden");
    let (pa, pb) = (dir.join("a.db"), dir.join("b.db"));
    legacy_copy(&pa, "");
    legacy_copy(&pb, "");
    let open = |p: &Path| Vault::open(p.to_string_lossy().into(), KEY.to_vec()).unwrap();
    let (a, b) = (open(&pa), open(&pb));
    a.set_part_tags(BOOKING, "first".into(), vec![WORK])
        .unwrap();
    pin(&a, "first", 400);
    resplit(&b, 200, &NEW_FIRST);
    merge_into(&b, &a);
    assert_eq!(hidden(&b), [r#"hidden first 400 ["work"]"#]);
    edit(&b);
    resplit(&a, 300, &RESIZED);
    pin(&a, "first", 100);
    merge_into(&b, &a);
    assert_eq!(part_names(&b, BOOKING), expected);
    assert_eq!(hidden(&b).len(), 1, "only the replacement is hidden now");
    merge_into(&a, &b);
    assert_eq!(state(&a), state(&b));
    assert_eq!((merge_into(&a, &b), merge_into(&b, &a)), (0, 0));
}

#[test]
fn a_tag_deleted_or_merged_while_the_part_is_hidden_follows() {
    after_hiding(|_| {}, [vec!["Sync-Arbeit"], vec!["Sync-Urlaub"]]);
    after_hiding(
        |b| b.delete_tag(WORK).unwrap(),
        [vec![], vec!["Sync-Urlaub"]],
    );
    after_hiding(
        |b| b.merge_tag_into(WORK, TRIP).unwrap(),
        [vec!["Sync-Urlaub"], vec!["Sync-Urlaub"]],
    );
}

#[test]
fn an_edit_is_newer_than_the_hidden_tags_it_replaces() {
    let dir = TempDir::new("split-tag-hidden-clock");
    let path = dir.join("a.db");
    legacy_copy(&path, "");
    let v = Vault::open(path.to_string_lossy().into(), KEY.to_vec()).unwrap();
    resplit(&v, 200, &[]);
    // from a device whose clock is far ahead
    let ahead = 1i64 << 50;
    v.db()
        .unwrap()
        .execute(
            "UPDATE hidden_part_tags SET tags_ms=?1 WHERE part_uuid='first'",
            [ahead],
        )
        .unwrap();
    v.set_booking_tags(BOOKING, vec![WORK]).unwrap();
    let stamp: i64 = v
        .db()
        .unwrap()
        .query_row("SELECT tags_ms FROM transactions WHERE id=70001", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(stamp, ahead + 1);
}

/// A peer from before schema 83 has no hidden entries: its parts count as they are.
#[test]
fn a_vault_from_before_the_table_opens_and_merges() {
    let dir = TempDir::new("split-tag-hidden-v82");
    let (own, peer) = (dir.join("own.db"), dir.join("peer.db"));
    legacy_copy(&own, "");
    legacy_copy(&peer, "");
    for path in [&own, &peer] {
        drop(Vault::open(path.to_string_lossy().into(), KEY.to_vec()).unwrap());
        let db = Connection::open(path).unwrap();
        Vault::apply_key(&db, &KEY).unwrap();
        db.execute_batch("DROP TABLE hidden_part_tags; PRAGMA user_version=82;")
            .unwrap();
    }
    let v = Vault::open(own.to_string_lossy().into(), KEY.to_vec()).unwrap();
    assert_eq!(hidden(&v), [""; 0]);
    resplit(&v, 200, &NEW_FIRST);
    v.merge_other_vault(peer.to_string_lossy().into(), KEY.to_vec())
        .unwrap();
    check(
        &v,
        [vec!["Sync-Urlaub"], vec!["Sync-Urlaub"]],
        &[(TRIP, -10000)],
    );
    assert_eq!(hidden(&v), [r#"hidden first 100 ["trip"]"#]);
}

/// A small generator, the same on every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % sides
    }
}

/// One random edit through the API; the wall clock's stamps become small ones, so that the
/// devices' edits interleave and sometimes meet at the same stamp.
fn random_edit(v: &Vault, dice: &mut Dice) {
    let parts: Vec<String> = v
        .list_transaction_splits(BOOKING)
        .unwrap()
        .into_iter()
        .map(|p| p.uuid)
        .collect();
    let mut tags = vec![TRIP, WORK];
    tags.retain(|_| dice.roll(2) == 0);
    match dice.roll(10) {
        0..=4 if parts.is_empty() => v.set_booking_tags(BOOKING, tags).unwrap(),
        0..=4 => {
            let part = parts[dice.roll(parts.len() as u64) as usize].clone();
            v.set_part_tags(BOOKING, part, tags).unwrap();
        }
        5 => resplit(v, 1 << 45, &[]),
        _ => {
            let mut lines: Vec<Option<&str>> = parts.iter().map(|p| Some(p.as_str())).collect();
            lines.retain(|_| dice.roll(5) < 3);
            let fresh = 2usize
                .saturating_sub(lines.len())
                .max(dice.roll(2) as usize);
            lines.extend(vec![None; fresh]);
            let share = 10000 / lines.len() as i64;
            let first = 10000 - share * (lines.len() as i64 - 1);
            let lines: Vec<_> = lines
                .into_iter()
                .enumerate()
                .map(|(i, p)| (p, if i == 0 { -first } else { -share }))
                .collect();
            resplit(v, 1 << 45, &lines);
        }
    }
    let ahead = dice.roll(60) as i64;
    let db = v.db().unwrap();
    let last = |sql: &str| -> i64 { db.query_row(sql, [], |r| r.get(0)).unwrap() };
    let tags_ms = ahead.max(
        1 + last(
            "SELECT MAX(ms) FROM (SELECT 0 AS ms UNION ALL SELECT tags_ms FROM transactions WHERE id=70001
               UNION ALL SELECT tags_ms FROM transaction_splits UNION ALL SELECT tags_ms FROM hidden_part_tags)
              WHERE ms < 1000000",
        ),
    );
    let splits_ms = 100 + dice.roll(60) as i64;
    db.execute(
        "UPDATE hidden_part_tags SET tags_ms=?1 WHERE part_uuid='@folded-split' AND tags_ms >= 1000000",
        [splits_ms],
    )
    .unwrap();
    for table in ["transactions", "transaction_splits", "hidden_part_tags"] {
        db.execute(
            &format!("UPDATE {table} SET tags_ms=?1 WHERE tags_ms >= 1000000"),
            [tags_ms],
        )
        .unwrap();
    }
    db.execute(
        "UPDATE transactions SET splits_ms=?1 WHERE splits_ms >= 1000000",
        [splits_ms],
    )
    .unwrap();
}

/// Random edits on three devices, with a merge in between now and then: every order of the
/// following merges ends in the same parts, tags and hidden entries on every device. These two
/// seeds end with different tags on the parts when the hidden entries are ignored.
#[test]
fn random_edits_on_three_devices_end_the_same_in_every_merge_order() {
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let dir = TempDir::new("split-tag-random");
    let open = |p: &Path| Vault::open(p.to_string_lossy().into(), KEY.to_vec()).unwrap();
    let base = dir.join("base.db");
    legacy_copy(&base, "");
    drop(open(&base));
    for round in [6, 38] {
        let mut dice = Dice(round);
        let paths: Vec<_> = (0..3)
            .map(|i| dir.join(&format!("{round}-{i}.db")))
            .collect();
        let v: Vec<Arc<Vault>> = paths
            .iter()
            .map(|p| {
                std::fs::copy(&base, p).unwrap();
                open(p)
            })
            .collect();
        for _ in 0..1 + dice.roll(3) {
            for v in &v {
                for _ in 0..dice.roll(3) {
                    random_edit(v, &mut dice);
                }
            }
            let (i, j) = (dice.roll(3) as usize, dice.roll(3) as usize);
            if i != j {
                merge_into(&v[i], &v[j]);
            }
        }
        drop(v);
        let mut ends = std::collections::BTreeSet::new();
        for (n, order) in orders.iter().enumerate() {
            let v: Vec<_> = (0..3)
                .map(|i| {
                    let copy = dir.join(&format!("{round}-{n}-{i}.db"));
                    std::fs::copy(&paths[i], &copy).unwrap();
                    open(&copy)
                })
                .collect();
            for _ in 0..2 {
                for &i in order {
                    for &j in order.iter().filter(|&&j| j != i) {
                        merge_into(&v[i], &v[j]);
                    }
                }
            }
            ends.extend(v.iter().map(|v| state(v)));
        }
        assert_eq!(ends.len(), 1, "round {round}: {ends:#?}");
    }
}
