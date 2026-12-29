//! Two logins of one bank put together: the tags of a booking both of them have (#3974).
use std::sync::Arc;

use super::*;

/// The booking of one login: whole or one part, its tag (or none) and the stamp of its tags.
#[derive(Clone, Copy, Debug)]
struct Side {
    part: Option<&'static str>,
    tag: Option<i64>,
    tags_ms: i64,
    /// the part has a stamp of its own, 10 before the booking's
    own_stamp: bool,
    /// it still knows the tag "Entfernt" the whole booking had before its last split
    hidden_ms: Option<i64>,
}

const KEPT: i64 = 901;
const DUPLICATE: i64 = 902;
const REMOVED: i64 = 903;

/// A vault with one login per side, both of the same bank and account.
fn logins(path: &Path, sides: &[Side]) -> Arc<Vault> {
    let v = Vault::open(path.to_string_lossy().into(), KEY.to_vec()).unwrap();
    let db = v.db().unwrap();
    db.execute_batch(
        "INSERT INTO account_groups(id, name) VALUES (900, 'G');
         INSERT INTO tags(id, uuid, name, updated_ms) VALUES
           (901, 'kept', 'Behalten', 1), (902, 'dup', 'Doppelt', 1), (903, 'gone', 'Entfernt', 1);",
    )
    .unwrap();
    for (id, side) in (901i64..).zip(sides) {
        let part = side.part.unwrap_or_default();
        db.execute_batch(&format!(
            "INSERT INTO bank_connections(id, connector, display_name, login_name)
               VALUES ({id}, 'fints:52090000', 'VB', '1234567890');
             INSERT INTO accounts(id, connection_id, group_id, external_ref, name)
               VALUES ({id}, {id}, 900, 'DE1', 'Giro');
             INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents, tags_ms)
               VALUES ({id}, {id}, 'x1', '2026-11-01', -100, {});",
            side.tags_ms
        ))
        .unwrap();
        if side.part.is_some() {
            db.execute(
                "INSERT INTO transaction_splits(transaction_id, amount_cents, uuid, position, tags_ms)
                 VALUES (?1, -100, ?2, 0, ?3)",
                (id, part, side.own_stamp.then_some(side.tags_ms - 10)),
            )
            .unwrap();
        }
        if let Some(tag) = side.tag {
            db.execute(
                "INSERT INTO transaction_tags(transaction_id, part_uuid, tag_id) VALUES (?1, ?2, ?3)",
                (id, part, tag),
            )
            .unwrap();
        }
        if let Some(ms) = side.hidden_ms {
            db.execute(
                "INSERT INTO hidden_part_tags VALUES (?1, '', ?2, '[\"gone\"]')",
                [id, ms],
            )
            .unwrap();
        }
    }
    drop(db);
    v
}

/// The tags the only booking shows, on its part if it has one.
fn shown(v: &Vault) -> Vec<String> {
    let list = v.list_transactions(BookingFilter::default()).unwrap();
    assert_eq!(list.transactions.len(), 1);
    let booking = &list.transactions[0];
    let mut names: Vec<String> = if v.list_transaction_splits(booking.id).unwrap().is_empty() {
        booking.tags.iter().map(|t| t.name.clone()).collect()
    } else {
        let parts = part_names(v, booking.id).concat();
        parts.iter().map(|t| t.to_string()).collect()
    };
    names.sort();
    names
}

/// Whichever of the two bookings is split, remembers a removed tag or has the newer stamps: the
/// booking keeps the tags of both, and a removed tag stays away. Merges with another device
/// change nothing about that: one that put the logins together too, and two that know the
/// removed tag from an older state of the whole booking or of the part.
#[test]
fn two_logins_put_together_keep_the_set_tags_and_only_those() {
    let dir = TempDir::new("split-tag-logins");
    let open = |p: &Path| Vault::open(p.to_string_lossy().into(), KEY.to_vec()).unwrap();
    let mut wrong = Vec::new();
    let mut total = 0;
    for case in 0..256u32 {
        let on = |bit: u32| case >> bit & 1 == 1;
        let side = |split: u32, part, tag: u32, id, hidden: u32, newer: bool| Side {
            part: on(split).then_some(part),
            tag: on(tag).then_some(id),
            tags_ms: if newer { 400 } else { 200 },
            own_stamp: on(7),
            hidden_ms: on(hidden).then_some(if newer { 300 } else { 100 }),
        };
        if on(7) && !on(0) && !on(1) {
            continue; // no part that could have a stamp of its own
        }
        let kept = side(0, "a", 2, KEPT, 4, on(6));
        let duplicate = side(1, "b", 3, DUPLICATE, 5, !on(6));
        let expected: Vec<&str> = [(on(2), "Behalten"), (on(3), "Doppelt")]
            .into_iter()
            .filter_map(|(set, name)| set.then_some(name))
            .collect();
        total += 1;
        let path = |name: &str| dir.join(&format!("{case}-{name}.db"));
        let v = logins(&path("own"), &[kept, duplicate]);
        assert_eq!(v.deduplicate_bank_connections().unwrap(), 1);
        let mut seen = vec![("alone", shown(&v))];
        drop(v);
        let old = Side {
            part: None,
            tag: Some(REMOVED),
            tags_ms: 50,
            own_stamp: false,
            hidden_ms: None,
        };
        let old_part = Side {
            part: duplicate.part,
            tags_ms: duplicate.tags_ms - 20,
            ..old
        };
        for (name, sides) in [
            ("same", vec![kept, duplicate]),
            ("old", vec![old]),
            ("old part", vec![old_part]),
        ] {
            if name == "old part" && (on(0) || !on(1)) {
                continue; // the kept booking does not show that part
            }
            std::fs::copy(path("own"), path("a")).unwrap();
            let (a, b) = (open(&path("a")), logins(&path(name), &sides));
            b.deduplicate_bank_connections().unwrap();
            a.merge_other_vault(b.file_path(), KEY.to_vec()).unwrap();
            b.merge_other_vault(a.file_path(), KEY.to_vec()).unwrap();
            seen.extend([(name, shown(&a)), (name, shown(&b))]);
        }
        seen.retain(|(_, tags)| *tags != expected);
        if !seen.is_empty() {
            wrong.push(format!(
                "{kept:?}\n  {duplicate:?}\n  not {expected:?}: {seen:?}"
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {total}:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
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
        own_stamp: false,
        hidden_ms,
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
