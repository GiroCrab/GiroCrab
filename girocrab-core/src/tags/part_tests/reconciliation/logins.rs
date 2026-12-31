//! Two logins of one bank put together: the tags of a booking both of them have (#3974).
use std::sync::Arc;

use super::*;

/// The booking of one login: whole or in parts, its tags and their stamp.
#[derive(Clone, Copy, Debug, Default)]
struct Side {
    part: Option<&'static str>,
    tag: Option<i64>,
    tags_ms: i64,
    /// the part has a stamp of its own, 10 before the booking's
    own_stamp: bool,
    /// it still knows the tag "Entfernt" the whole booking had before its last split
    hidden_ms: Option<i64>,
    /// the tag of a second part, if there is one; it has the booking's stamp
    second: Option<i64>,
    /// every entry carries the tag "Gemeinsam"
    shared: bool,
    splits_ms: i64,
}

const KEPT: i64 = 901;
const DUPLICATE: i64 = 902;
const REMOVED: i64 = 903;
const SHARED: i64 = 904;
const SECOND_KEPT: i64 = 905;
const SECOND_DUPLICATE: i64 = 906;

impl Side {
    /// Its entries (part or `""`, the tags), in part order.
    fn entries(&self) -> Vec<(String, Vec<i64>)> {
        let shared = self.shared.then_some(SHARED);
        let entry =
            |part: String, tag: Option<i64>| (part, tag.into_iter().chain(shared).collect());
        let part = self.part.unwrap_or_default();
        let mut entries = vec![entry(part.into(), self.tag)];
        if self.part.is_some() && self.second.is_some() {
            entries.push(entry(format!("{part}2"), self.second));
        }
        entries
    }
}

/// A vault with one login per side, both of the same bank and account.
fn logins(path: &Path, sides: &[Side]) -> Arc<Vault> {
    many_logins(path, &[sides.to_vec()])
}

/// The same with several bookings, each as its sides in the order of the logins.
fn many_logins(path: &Path, bookings: &[Vec<Side>]) -> Arc<Vault> {
    let v = Vault::open(path.to_string_lossy().into(), KEY.to_vec()).unwrap();
    let mut sql = String::from(
        "BEGIN; INSERT INTO account_groups(id, name) VALUES (900, 'G');
         INSERT INTO tags(id, uuid, name, updated_ms) VALUES
           (901, 'kept', 'Behalten', 1), (902, 'dup', 'Doppelt', 1), (903, 'gone', 'Entfernt', 1),
           (904, 'mid', 'Gemeinsam', 1), (905, 'a-second', 'Rest', 1), (906, 'z-second', 'Urlaub', 1);",
    );
    for login in 901..901 + bookings[0].len() {
        sql += &format!(
            "INSERT INTO bank_connections(id, connector, display_name, login_name)
               VALUES ({login}, 'fints:52090000', 'VB', '1234567890');
             INSERT INTO accounts(id, connection_id, group_id, external_ref, name)
               VALUES ({login}, {login}, 900, 'DE1', 'Giro');"
        );
    }
    for (n, sides) in bookings.iter().enumerate() {
        for (login, side) in (901..).zip(sides) {
            let id = n * 10 + login;
            sql += &format!(
                "INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents, tags_ms, splits_ms)
                   VALUES ({id}, {login}, 'x{n:04}', '2026-11-01', -100, {}, {});",
                side.tags_ms, side.splits_ms
            );
            let entries = side.entries();
            for (i, (part, tags)) in entries.iter().enumerate() {
                let uuid = if part.is_empty() {
                    String::new()
                } else {
                    format!("{n}-{part}")
                };
                if side.part.is_some() {
                    let amount = [-100, -70, -30][if entries.len() == 1 { 0 } else { i + 1 }];
                    let ms = if side.own_stamp && i == 0 {
                        (side.tags_ms - 10).to_string()
                    } else {
                        "NULL".into()
                    };
                    sql += &format!(
                        "INSERT INTO transaction_splits(transaction_id, amount_cents, uuid, position, tags_ms)
                           VALUES ({id}, {amount}, '{uuid}', {i}, {ms});"
                    );
                }
                for tag in tags {
                    sql += &format!(
                        "INSERT INTO transaction_tags(transaction_id, part_uuid, tag_id) VALUES ({id}, '{uuid}', {tag});"
                    );
                }
            }
            if let Some(ms) = side.hidden_ms {
                sql +=
                    &format!("INSERT INTO hidden_part_tags VALUES ({id}, '', {ms}, '[\"gone\"]');");
            }
        }
    }
    v.db().unwrap().execute_batch(&(sql + "COMMIT;")).unwrap();
    v
}

/// The tags of each booking, in the order of [`many_logins`]: per part, or of the whole booking.
fn all_shown(v: &Vault) -> Vec<Vec<Vec<String>>> {
    let list = v.list_transactions(BookingFilter::default()).unwrap();
    let names = |tags: &[super::super::super::BookingTag]| {
        let mut names: Vec<_> = tags.iter().map(|t| t.name.clone()).collect();
        names.sort();
        names
    };
    let key = |id: i64| -> String {
        let sql = "SELECT external_id FROM transactions WHERE id = ?1";
        v.db().unwrap().query_row(sql, [id], |r| r.get(0)).unwrap()
    };
    let mut bookings: Vec<_> = list
        .transactions
        .iter()
        .map(|b| match b.parts.is_empty() {
            true => (key(b.id), vec![names(&b.tags)]),
            false => (key(b.id), b.parts.iter().map(|p| names(&p.tags)).collect()),
        })
        .collect();
    bookings.sort();
    bookings.into_iter().map(|b| b.1).collect()
}

/// The tags the only booking shows, of all its parts if it has some.
fn shown(v: &Vault) -> Vec<String> {
    let [booking] = &all_shown(v)[..] else {
        panic!("not one booking")
    };
    booking.concat()
}

/// Every stamp a merge compares for tags and parts, and the remembered tags.
fn stamps(v: &Vault) -> Vec<(String, i64, i64, String, String)> {
    v.db()
        .unwrap()
        .prepare(
            "SELECT t.external_id, t.tags_ms, t.splits_ms,
                    (SELECT json_group_array(json_array(uuid, tags_ms)) FROM
                        (SELECT * FROM transaction_splits WHERE transaction_id = t.id ORDER BY uuid)),
                    (SELECT json_group_array(json_array(part_uuid, tags_ms, tag_uuids)) FROM
                        (SELECT * FROM hidden_part_tags WHERE transaction_id = t.id ORDER BY part_uuid))
               FROM transactions t WHERE t.deleted_ms IS NULL ORDER BY t.external_id",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Whichever of the two bookings is split, remembers a removed tag or has the newer stamps: every
/// entry keeps its tags and gets those of the other booking, a part that moves over none of
/// another part, and a removed tag stays away. Merges with another device change nothing about
/// that, whichever merges first: one that put the logins together too, one that still has only the
/// one or the other, and two that know the removed tag from an older state of the whole booking or
/// of the part.
#[test]
fn two_logins_put_together_keep_the_set_tags_and_only_those() {
    let dir = TempDir::new("split-tag-logins");
    let names = [
        "Behalten",
        "Doppelt",
        "Entfernt",
        "Gemeinsam",
        "Rest",
        "Urlaub",
    ];
    let mut cases = Vec::new();
    for case in 0..1024u32 {
        let on = |bit: u32| case >> bit & 1 == 1;
        let side = |split: u32, part, tag: u32, id, hidden: u32, newer: bool, second| Side {
            part: on(split).then_some(part),
            tag: on(tag).then_some(id),
            tags_ms: if newer { 400 } else { 200 },
            own_stamp: on(7),
            hidden_ms: on(hidden).then_some(if newer { 300 } else { 100 }),
            second: on(9).then_some(second),
            shared: on(8),
            splits_ms: 0,
        };
        if (on(7) || on(9)) && !on(0) && !on(1) {
            continue; // no part that could have a stamp of its own or be the second
        }
        let kept = side(0, "a", 2, KEPT, 4, on(6), SECOND_KEPT);
        let duplicate = side(1, "b", 3, DUPLICATE, 5, !on(6), SECOND_DUPLICATE);
        let moves = !on(0) && on(1);
        let (own, other) = if moves {
            (duplicate, kept)
        } else {
            (kept, duplicate)
        };
        let added: Vec<i64> = other.entries().into_iter().flat_map(|e| e.1).collect();
        let expected: Vec<Vec<String>> = own
            .entries()
            .into_iter()
            .map(|(_, tags)| {
                let all: std::collections::BTreeSet<_> = tags.iter().chain(&added).collect();
                all.iter()
                    .map(|&&t| names[(t - KEPT) as usize].to_string())
                    .collect()
            })
            .collect();
        cases.push((kept, duplicate, moves, expected));
    }
    let old = Side {
        tag: Some(REMOVED),
        tags_ms: 50,
        ..Side::default()
    };
    type Peer = (
        &'static str,
        fn(&Side, &Side, Side) -> Vec<Side>,
        fn(&Side, &Side, bool) -> bool,
    );
    let peers: [Peer; 5] = [
        ("same", |k, d, _| vec![*k, *d], |_, _, _| true),
        ("old", |_, _, old| vec![old], |_, _, _| true),
        (
            "old part",
            |_, d, old| {
                vec![Side {
                    part: d.part,
                    tags_ms: d.tags_ms - 20,
                    ..old
                }]
            },
            |_, _, moves| moves, // otherwise the kept booking does not show that part
        ),
        ("only the kept", |k, _, _| vec![*k], |_, _, _| true),
        // both split: whose parts win is another question (#4335)
        (
            "only the duplicate",
            |_, d, _| vec![*d],
            |k, d, _| k.part.is_none() || d.part.is_none(),
        ),
    ];
    let mut wrong = Vec::new();
    let mut check = |label: &str, v: &Vault, cases: &[&(Side, Side, bool, Vec<Vec<String>>)]| {
        let shown = all_shown(v);
        assert_eq!(shown.len(), cases.len());
        for ((kept, duplicate, _, expected), shown) in cases.iter().zip(shown) {
            if shown != *expected {
                wrong.push(format!(
                    "{label}: {kept:?}\n  {duplicate:?}\n  not {expected:?}: {shown:?}"
                ));
            }
        }
    };
    for (name, peer, applies) in peers {
        let cases: Vec<_> = cases
            .iter()
            .filter(|(k, d, moves, _)| applies(k, d, *moves))
            .collect();
        let sides = |f: &dyn Fn(&Side, &Side) -> Vec<Side>| -> Vec<_> {
            cases.iter().map(|(k, d, ..)| f(k, d)).collect()
        };
        for peer_first in [false, true] {
            let path = |v: &str| dir.join(&format!("{name}-{peer_first}-{v}.db"));
            let a = many_logins(&path("a"), &sides(&|k, d| vec![*k, *d]));
            assert_eq!(a.deduplicate_bank_connections().unwrap(), 1);
            check("alone", &a, &cases);
            let b = many_logins(&path("b"), &sides(&|k, d| peer(k, d, old)));
            b.deduplicate_bank_connections().unwrap();
            let (x, y) = if peer_first { (&b, &a) } else { (&a, &b) };
            let round = || {
                x.merge_other_vault(y.file_path(), KEY.to_vec()).unwrap();
                y.merge_other_vault(x.file_path(), KEY.to_vec()).unwrap();
            };
            round();
            check(name, &a, &cases);
            check(name, &b, &cases);
            let settled = stamps(&a);
            assert_eq!(settled, stamps(&b), "{name}");
            round();
            assert_eq!([&settled; 2], [&stamps(&a), &stamps(&b)], "{name}: settled");
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong[..wrong.len().min(20)].join("\n")
    );
}

/// Puts `sides` together on one device and merges it both ways with one that has only `peer`.
fn joined_and_merged(name: &str, sides: [Side; 2], peer: Side) -> [Arc<Vault>; 2] {
    let dir = TempDir::new(name);
    let a = logins(&dir.join("a.db"), &sides);
    assert_eq!(a.deduplicate_bank_connections().unwrap(), 1);
    let b = logins(&dir.join("b.db"), &[peer]);
    a.merge_other_vault(b.file_path(), KEY.to_vec()).unwrap();
    b.merge_other_vault(a.file_path(), KEY.to_vec()).unwrap();
    [a, b]
}

/// The duplicate brings nothing new, but its stamp is the later one: a device that has only the
/// duplicate does not take the other tag away.
#[test]
fn a_tag_both_logins_have_does_not_cost_the_other_one() {
    for part in [None, Some("b")] {
        let side = |tag, tags_ms| Side {
            tag,
            tags_ms,
            shared: true,
            ..Side::default()
        };
        let duplicate = Side {
            part,
            ..side(None, 400)
        };
        for v in joined_and_merged(
            "logins-shared",
            [side(Some(KEPT), 100), duplicate],
            duplicate,
        ) {
            assert_eq!(shown(&v), ["Behalten", "Gemeinsam"], "{part:?}");
        }
    }
}

/// Parts that move to the kept booking keep their own tags, not those of each other.
#[test]
fn parts_that_move_do_not_take_over_the_tags_of_each_other() {
    let kept = Side {
        tag: Some(KEPT),
        tags_ms: 100,
        ..Side::default()
    };
    let duplicate = Side {
        part: Some("b"),
        tag: Some(DUPLICATE),
        second: Some(SECOND_DUPLICATE),
        tags_ms: 400,
        ..Side::default()
    };
    for v in joined_and_merged("logins-parts", [kept, duplicate], duplicate) {
        assert_eq!(
            all_shown(&v),
            [[["Behalten", "Doppelt"], ["Behalten", "Urlaub"]]]
        );
    }
}

/// The kept booking remembers newer tags of a part that comes back with the duplicate: the next
/// merge does not replace the tags the part shows by them.
#[test]
fn remembered_tags_of_a_part_that_moves_do_not_come_back() {
    let dir = TempDir::new("logins-remembered");
    let kept = Side {
        tag: Some(KEPT),
        tags_ms: 500,
        ..Side::default()
    };
    let duplicate = Side {
        part: Some("b"),
        tags_ms: 400,
        ..Side::default()
    };
    let a = logins(&dir.join("a.db"), &[kept, duplicate]);
    a.db()
        .unwrap()
        .execute(
            "INSERT INTO hidden_part_tags VALUES (901, '0-b', 900, '[\"gone\"]')",
            [],
        )
        .unwrap();
    a.deduplicate_bank_connections().unwrap();
    let b = logins(&dir.join("b.db"), &[duplicate]);
    a.merge_other_vault(b.file_path(), KEY.to_vec()).unwrap();
    b.merge_other_vault(a.file_path(), KEY.to_vec()).unwrap();
    assert_eq!([shown(&a), shown(&b)], [["Behalten"]; 2]);
}

/// The remembered tag was merged into the one the part shows: that is the same tag, so the part
/// needs no later stamp, and removing the tag on another device right after stays an edit.
#[test]
fn a_remembered_tag_merged_into_the_shown_one_is_no_difference() {
    let dir = TempDir::new("logins-remembered-merged");
    let kept = Side {
        tags_ms: 100,
        ..Side::default()
    };
    let duplicate = Side {
        part: Some("b"),
        tag: Some(KEPT),
        tags_ms: 400,
        ..Side::default()
    };
    let a = logins(&dir.join("a.db"), &[kept, duplicate]);
    a.db()
        .unwrap()
        .execute_batch(
            "UPDATE tags SET deleted_ms = 2, merged_into = 'kept' WHERE uuid = 'gone';
             INSERT INTO hidden_part_tags VALUES (901, '0-b', 900, '[\"gone\"]');",
        )
        .unwrap();
    a.deduplicate_bank_connections().unwrap();
    assert_eq!(shown(&a), ["Behalten"]);
    let removed = Side {
        tag: None,
        tags_ms: 901,
        ..duplicate
    };
    let b = logins(&dir.join("b.db"), &[removed]);
    a.merge_other_vault(b.file_path(), KEY.to_vec()).unwrap();
    b.merge_other_vault(a.file_path(), KEY.to_vec()).unwrap();
    assert_eq!([shown(&a), shown(&b)], [[""; 0]; 2]);
}

/// Merges like [`joined_and_merged`]; both devices then show the parts `expected`.
fn check_parts(sides: [Side; 2], peer: Side, expected: &str) {
    for v in joined_and_merged("logins-split-stamp", sides, peer) {
        let id = v
            .list_transactions(BookingFilter::default())
            .unwrap()
            .transactions[0]
            .id;
        let parts: Vec<_> = v
            .list_transaction_splits(id)
            .unwrap()
            .into_iter()
            .map(|p| p.uuid)
            .collect();
        assert_eq!(parts, [expected], "{sides:?} {peer:?}");
    }
}

fn whole(splits_ms: i64) -> Side {
    Side {
        splits_ms,
        ..Side::default()
    }
}

fn split(part: &'static str, splits_ms: i64) -> Side {
    Side {
        part: Some(part),
        splits_ms,
        ..Side::default()
    }
}

/// A keeps split "a" when joining two logins. B knows only that split. C brings
/// split "b" back via B, with an old or a new edit of its first part (#4335).
#[test]
fn a_discarded_split_keeps_each_parts_last_tag_edit() {
    let kept = split("a", 200);
    let discarded = Side {
        tags_ms: 400,
        own_stamp: true, // first part: removed its tag at 390
        second: Some(SECOND_DUPLICATE),
        ..split("b", 100)
    };
    for (ms, first) in [(380, vec![]), (395, vec!["Entfernt"])] {
        let expected = vec![vec![first, vec!["Urlaub"]]];
        let dir = TempDir::new("logins-discarded-parts");
        let a = logins(&dir.join("a.db"), &[kept, discarded]);
        let b = logins(&dir.join("b.db"), &[kept]);
        let c = logins(
            &dir.join("c.db"),
            &[Side {
                tag: Some(REMOVED),
                tags_ms: ms,
                second: Some(SECOND_KEPT),
                ..split("b", 300)
            }],
        );
        assert_eq!(a.deduplicate_bank_connections().unwrap(), 1);
        b.merge_other_vault(a.file_path(), KEY.to_vec()).unwrap();
        c.merge_other_vault(b.file_path(), KEY.to_vec()).unwrap();
        a.merge_other_vault(c.file_path(), KEY.to_vec()).unwrap();
        b.merge_other_vault(a.file_path(), KEY.to_vec()).unwrap();
        for v in [&a, &b, &c] {
            assert_eq!(all_shown(v), expected, "edit at {ms}");
            assert_eq!(stamps(v), stamps(&a));
        }
    }
}

/// Parts that move bring their stamp: neither an older split of the duplicate nor the state of
/// the kept booking without parts replaces them.
#[test]
fn the_stamp_of_the_split_comes_along_with_the_parts() {
    check_parts([whole(0), split("b", 200)], split("z", 150), "0-b");
    check_parts([whole(300), split("b", 200)], whole(300), "0-b");
}

/// No parts move: that the split of the duplicate was undone later says nothing about the kept
/// booking, whose newer split on another device stays.
#[test]
fn an_undone_split_of_the_duplicate_does_not_replace_a_newer_split() {
    check_parts([split("b", 100), whole(400)], split("z", 300), "0-z");
    check_parts([whole(0), whole(400)], split("z", 300), "0-z");
}

/// An edit of one part does not make the other part newer: its edit on another device stays,
/// whether that one has only the duplicate or put the logins together too.
#[test]
fn an_edit_of_one_part_leaves_the_edit_of_the_other_one() {
    let kept = Side {
        tag: Some(KEPT),
        tags_ms: 50,
        ..Side::default()
    };
    let duplicate = Side {
        tag: Some(DUPLICATE),
        second: Some(SECOND_DUPLICATE),
        tags_ms: 100,
        ..split("b", 100)
    };
    let edit = |v: &Vault, id: i64, part: &str, ms: i64| {
        v.set_part_tags(id, part.into(), vec![REMOVED]).unwrap();
        let db = v.db().unwrap();
        db.execute(
            "UPDATE transaction_splits SET tags_ms = ?2 WHERE uuid = ?1",
            (part, ms),
        )
        .unwrap();
        db.execute(
            "UPDATE transactions SET tags_ms = ?2 WHERE id = ?1",
            [id, ms],
        )
        .unwrap();
    };
    for joins in [false, true] {
        let dir = TempDir::new("logins-other-part");
        let a = logins(&dir.join("a.db"), &[kept, duplicate]);
        edit(&a, 902, "0-b", 400);
        a.deduplicate_bank_connections().unwrap();
        let sides = [kept, duplicate];
        let b = logins(&dir.join("b.db"), if joins { &sides } else { &sides[1..] });
        edit(&b, if joins { 902 } else { 901 }, "0-b2", 300);
        b.deduplicate_bank_connections().unwrap();
        a.merge_other_vault(b.file_path(), KEY.to_vec()).unwrap();
        b.merge_other_vault(a.file_path(), KEY.to_vec()).unwrap();
        let second = if joins {
            vec!["Behalten", "Entfernt"]
        } else {
            vec!["Entfernt"]
        };
        for v in [&a, &b] {
            assert_eq!(
                all_shown(v),
                [[vec!["Behalten", "Entfernt"], second.clone()]],
                "{joins}"
            );
        }
        assert_eq!(stamps(&a), stamps(&b));
    }
}

/// Putting the logins together is no edit: a device that does it later does not undo a tag set on
/// another one in between.
#[test]
fn putting_logins_together_later_does_not_replace_an_edit() {
    let dir = TempDir::new("logins-later");
    let side = |tag, tags_ms| Side {
        tag: Some(tag),
        tags_ms,
        ..Side::default()
    };
    let sides = [side(KEPT, 100), side(DUPLICATE, 400)];
    let (a, b) = (
        logins(&dir.join("a.db"), &sides),
        logins(&dir.join("b.db"), &sides),
    );
    b.deduplicate_bank_connections().unwrap();
    let id = b
        .list_transactions(BookingFilter::default())
        .unwrap()
        .transactions[0]
        .id;
    b.set_booking_tags(id, vec![REMOVED]).unwrap();
    let edited = stamps(&b)[0].1;
    while crate::dates::now_ms() <= edited {
        std::hint::spin_loop();
    }
    a.deduplicate_bank_connections().unwrap();
    a.merge_other_vault(b.file_path(), KEY.to_vec()).unwrap();
    b.merge_other_vault(a.file_path(), KEY.to_vec()).unwrap();
    assert_eq!([shown(&a), shown(&b)], [["Entfernt"]; 2]);
}

/// The duplicate brings its parts and with them that all tags were removed before the split. A
/// device that undid the split last does not bring back the older tag.
#[test]
fn a_tag_removed_before_the_split_stays_away_when_the_split_is_undone() {
    let dir = TempDir::new("split-tag-logins-undone");
    let side = |part, tag, tags_ms, hidden_ms| Side {
        part,
        tag,
        tags_ms,
        hidden_ms,
        ..Side::default()
    };
    let sides = [
        side(None, None, 100, None),
        side(Some("b"), None, 400, Some(300)),
    ];
    let a = logins(&dir.join("a.db"), &sides);
    let run = |v: &Vault, sql: &str| v.db().unwrap().execute(sql, []).unwrap();
    run(&a, "UPDATE hidden_part_tags SET tag_uuids = '[]'");
    assert_eq!(a.deduplicate_bank_connections().unwrap(), 1);
    let b = logins(&dir.join("b.db"), &[side(None, Some(REMOVED), 250, None)]);
    run(&b, "UPDATE transactions SET splits_ms = 500");
    a.merge_other_vault(b.file_path(), KEY.to_vec()).unwrap();
    b.merge_other_vault(a.file_path(), KEY.to_vec()).unwrap();
    assert_eq!([shown(&a), shown(&b)], [[""; 0]; 2]);
}
