//! Two devices independently upgrade a split booking from before schema 68.
use super::{BookingFilter, Connection, TempDir, Vault, part_names, totals};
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
fn replacing_both_identities_currently_broadcasts_the_orphan_tag() {
    let replace = format!(
        "{RESIZE} UPDATE transaction_splits SET uuid='new-' || uuid WHERE transaction_id=70001;"
    );
    both_orders(&replace, keep_first, |v| {
        assert_eq!(
            v.list_transaction_splits(BOOKING).unwrap()[0].uuid,
            "new-first"
        );
        check(
            v,
            [vec!["Sync-Urlaub"], vec!["Sync-Urlaub"]],
            &[(TRIP, -10000)],
        );
    });
}

#[test]
fn concurrent_part_edits_currently_compete_on_one_booking_clock() {
    both_orders(
        "",
        |a, b| {
            keep_first(a, b);
            b.set_part_tags(BOOKING, "first".into(), vec![WORK])
                .unwrap();
            // Pin the winner independently of wall time and merge direction.
            for (v, stamp) in [(a, 200), (b, 300)] {
                v.db()
                    .unwrap()
                    .execute("UPDATE transactions SET tags_ms=?1 WHERE id=70001", [stamp])
                    .unwrap();
            }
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
