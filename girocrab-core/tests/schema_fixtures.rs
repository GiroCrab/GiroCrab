//! Schema upgrade tests against real vault files.
//!
//! - `fixtures/schema-v{N}.sql`: normalised `sqlite_master` of a fresh vault at
//!   schema N. Written when missing (review it in the diff), compared after.
//!   `schema-v9.sql` was captured from the last probe-based build (schema 8):
//!   the baseline plus repair step must rebuild exactly that.
//! - `fixtures/vault-v{N}.girocrab`: vaults written by schema version N
//!   (`examples/make_fixture_vault.rs`, key = 32 × 0x47). Never edited.

use std::path::{Path, PathBuf};

use girocrab_core::error::CoreError;
use girocrab_core::models::BookingFilter;
use girocrab_core::vault::Vault;
use rusqlite::Connection;

const KEY: [u8; 32] = [0x47; 32];

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// Own directory per test, removed on drop.
struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir()
            .join("girocrab-tests")
            .join(format!("{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn raw(path: &str, key: &[u8]) -> Connection {
    let c = Connection::open(path).unwrap();
    c.execute_batch(&format!("PRAGMA key = \"x'{}'\";", hex::encode(key)))
        .unwrap();
    c
}

fn user_version(path: &str) -> i64 {
    raw(path, &KEY)
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap()
}

/// `sqlite_master` with whitespace collapsed, one object per line.
fn schema_dump(path: &str) -> String {
    let c = raw(path, &KEY);
    let mut st = c
        .prepare(
            "SELECT type, name, tbl_name, sql FROM sqlite_master
             WHERE sql IS NOT NULL ORDER BY type, name",
        )
        .unwrap();
    let rows = st
        .query_map([], |r| {
            Ok(format!(
                "{} {} {}: {}",
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?
            ))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    rows.iter()
        .map(|r| normalize(r))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

/// Drops `--` comments and layout, so a column added by `ALTER TABLE` (SQLite
/// splices its text into the stored `CREATE TABLE`) compares equal to the
/// same column written inline in the baseline.
fn normalize(sql: &str) -> String {
    let no_comments = sql
        .lines()
        .map(|l| l.split("--").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join(" ");
    let mut out = no_comments.split_whitespace().collect::<Vec<_>>().join(" ");
    for p in ["(", ")", ","] {
        out = out
            .replace(&format!(" {p}"), p)
            .replace(&format!("{p} "), p);
    }
    out
}

fn fresh_vault(tmp: &Tmp) -> String {
    let path = tmp.path("fresh.girocrab");
    drop(Vault::open(path.clone(), KEY.to_vec()).unwrap());
    path
}

#[test]
fn split_uuid_backfill_agrees_between_legacy_vaults() {
    let tmp = Tmp::new("split-identities");
    let mut results = Vec::new();
    for reverse in [false, true] {
        let path = tmp.path(if reverse { "b.girocrab" } else { "a.girocrab" });
        std::fs::copy(fixtures().join("vault-v37.girocrab"), &path).unwrap();
        let id = if reverse { 92001 } else { 91001 };
        {
            let db = raw(&path, &KEY);
            db.execute("INSERT INTO accounts(id,group_id,external_ref,name) VALUES (?1,(SELECT id FROM account_groups LIMIT 1),'backfill-account','Backfill')",[id]).unwrap();
            db.execute("INSERT INTO categories(id,name,uuid) VALUES (?1,'Backfill category','backfill-category')",[id]).unwrap();
            db.execute("INSERT INTO transactions(id,account_id,external_id,booking_date,amount_cents) VALUES (?1,?1,'backfill-booking','2026-01-01',-100)",[id]).unwrap();
            let mut parts = vec![
                (Some(id), -20, "same"),
                (None, -30, "none"),
                (Some(id), -20, "same"),
                (Some(id), -30, "other"),
            ];
            if reverse {
                parts.reverse();
            }
            for (category, amount, note) in parts {
                db.execute("INSERT INTO transaction_splits(transaction_id,category_id,amount_cents,note) VALUES (?1,?2,?3,?4)",rusqlite::params![id,category,amount,note]).unwrap();
            }
        }
        let v = Vault::open(path, KEY.to_vec()).unwrap();
        let mut identities: Vec<_> = v
            .list_transaction_splits(id)
            .unwrap()
            .into_iter()
            .map(|p| (p.category_id.is_some(), p.amount_cents, p.note, p.uuid))
            .collect();
        identities.sort();
        assert_eq!(identities.len(), 4);
        results.push(identities);
    }
    assert_eq!(results[0], results[1]);
}

#[test]
fn fresh_vault_matches_golden_schema() {
    let tmp = Tmp::new("golden");
    let fresh = fresh_vault(&tmp);
    let dump = schema_dump(&fresh);
    let golden = fixtures().join(format!("schema-v{}.sql", user_version(&fresh)));
    if !golden.exists() {
        std::fs::write(&golden, &dump).unwrap();
    }
    let expected = std::fs::read_to_string(golden)
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(
        dump, expected,
        "fresh vault schema differs from the golden file"
    );
}

/// Columns (sorted by name, with type/NOT NULL/default/pk) and normalised
/// index SQL per table: equal for vaults whose columns were added in a
/// different order.
fn schema_facts(path: &str) -> Vec<String> {
    let c = raw(path, &KEY);
    let tables: Vec<String> = c
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let mut out = Vec::new();
    for t in tables {
        let mut cols: Vec<String> = c
            .prepare("SELECT name, type, \"notnull\", dflt_value, pk FROM pragma_table_info(?1)")
            .unwrap()
            .query_map([&t], |r| {
                Ok(format!(
                    "{t}.{} {} nn={} d={:?} pk={}",
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, i64>(4)?
                ))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        cols.sort();
        out.extend(cols);
    }
    let idx: Vec<String> = c
        .prepare(
            "SELECT sql FROM sqlite_master WHERE type = 'index' AND sql IS NOT NULL ORDER BY name",
        )
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    out.extend(idx.iter().map(|s| normalize(s)));
    out
}

fn fixture_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(fixtures())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy();
            n.starts_with("vault-v") && n.ends_with(".girocrab")
        })
        .collect();
    files.sort();
    files
}

fn count(path: &str, sql: &str) -> i64 {
    raw(path, &KEY).query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn migration_recovers_the_source_of_a_version_44_loan_payment() {
    let tmp = Tmp::new("loan-payment-v44");
    let path = tmp.path("v44.girocrab");
    std::fs::copy(fixtures().join("vault-v44.girocrab"), &path).unwrap();
    let vault = Vault::open(path.clone(), KEY.to_vec()).unwrap();
    let db = raw(&path, &KEY);
    let (source, loan): (i64, i64) = db
        .query_row(
            "SELECT l.source_id, p.account_id FROM offline_loan_payments l
          JOIN transactions p ON p.id = l.payment_id
          JOIN transactions s ON s.id = l.source_id
          WHERE s.counterparty = 'Fixture-Bank'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    db.execute(
        "UPDATE transactions SET external_id='canonical-fixture-rate' WHERE id=?1",
        [source],
    )
    .unwrap();
    assert!(
        vault
            .mirror_offline_loan_payment(source, loan, 800)
            .is_err()
    );
}

#[test]
fn fixture_vaults_open_and_match_a_fresh_vault() {
    let files = fixture_files();
    assert!(!files.is_empty(), "no fixture vaults in tests/fixtures");
    let tmp = Tmp::new("fixtures");
    let fresh = fresh_vault(&tmp);
    let fresh_version = user_version(&fresh);
    for file in files {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let path = tmp.path(&name);
        std::fs::copy(&file, &path).unwrap();
        let bookings = count(
            &path,
            "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL",
        );
        assert!(bookings > 0, "{name}: fixture without bookings");

        let v = Vault::open(path.clone(), KEY.to_vec()).unwrap();
        let page = v.list_transactions(BookingFilter::default()).unwrap();
        assert_eq!(page.total_count as i64, bookings, "{name}: bookings");
        assert!(
            v.list_user_groups()
                .unwrap()
                .iter()
                .any(|g| g.name == "Fixture-Gruppe"),
            "{name}: user group"
        );
        assert!(
            v.list_manual_loans()
                .unwrap()
                .iter()
                .any(|l| l.setup.name == "Fixture-Kredit"),
            "{name}: manual loan"
        );
        assert!(!v.list_rules().unwrap().is_empty(), "{name}: rules");
        drop(v);

        assert_eq!(user_version(&path), fresh_version, "{name}: user_version");
        assert_eq!(schema_dump(&path), schema_dump(&fresh), "{name}: schema");
    }
}

#[test]
fn half_migrated_v8_vault_is_repaired() {
    let tmp = Tmp::new("half-v8");
    let fresh = fresh_vault(&tmp);
    let path = tmp.path("half.girocrab");
    drop(Vault::open(path.clone(), KEY.to_vec()).unwrap());
    // what a probe-based build could leave behind: steps of several features
    // missing, indexes in their old form, `user_version` already 8
    raw(&path, &KEY)
        .execute_batch(
            "DROP INDEX tx_salary_marked;
             ALTER TABLE transactions DROP COLUMN salary_flag;
             DROP INDEX tx_rule;
             CREATE INDEX tx_rule ON transactions(rule_id);
             DROP INDEX categories_sibling_name;
             CREATE UNIQUE INDEX categories_unique_name ON categories(IFNULL(parent_id, 0), name);
             ALTER TABLE user_groups DROP COLUMN color_hex;
             ALTER TABLE user_groups DROP COLUMN color_ms;
             ALTER TABLE accounts DROP COLUMN archived_ms;
             ALTER TABLE booking_documents DROP COLUMN exported_at;
             DROP TABLE loan_links;
             DROP TABLE loan_terms;
             DROP TABLE merchant_logo_cache;
             DROP TABLE opening_balances;
             DROP TABLE sync_log;
             ALTER TABLE accounts DROP COLUMN balance_derived;
             PRAGMA user_version = 8;",
        )
        .unwrap();
    assert_ne!(schema_facts(&path), schema_facts(&fresh));
    drop(Vault::open(path.clone(), KEY.to_vec()).unwrap());
    assert_eq!(user_version(&path), user_version(&fresh));
    assert_eq!(schema_facts(&path), schema_facts(&fresh));
}

fn set_user_version(path: &str, v: i64) {
    raw(path, &KEY)
        .execute_batch(&format!("PRAGMA user_version = {v};"))
        .unwrap();
}

#[test]
fn newer_vault_is_refused_and_left_untouched() {
    let tmp = Tmp::new("newer");
    let path = fresh_vault(&tmp);
    set_user_version(&path, 99);
    let before = std::fs::read(&path).unwrap();
    match Vault::open(path.clone(), KEY.to_vec()) {
        Err(CoreError::SchemaTooNew {
            vault_version: 99,
            app_version,
        }) => assert!(app_version < 99),
        Err(e) => panic!("expected SchemaTooNew, got {e:?}"),
        Ok(_) => panic!("a vault from a newer build must not open"),
    }
    assert_eq!(std::fs::read(&path).unwrap(), before, "file was changed");
    assert_eq!(user_version(&path), 99);
}

#[test]
fn wrong_key_is_still_reported_as_wrong_key() {
    let tmp = Tmp::new("wrong-key");
    let path = fresh_vault(&tmp);
    assert!(matches!(
        Vault::open(path, vec![0x48; 32]),
        Err(CoreError::WrongKey)
    ));
}

#[test]
fn snapshot_merge_refuses_newer_file() {
    let tmp = Tmp::new("merge-newer");
    let local = Vault::open(tmp.path("local.girocrab"), KEY.to_vec()).unwrap();
    local.seed_starter_categories().unwrap();
    let other = tmp.path("other.girocrab");
    {
        let o = Vault::open(other.clone(), KEY.to_vec()).unwrap();
        o.seed_demo_data().unwrap();
    }
    set_user_version(&other, 99);
    let other_before = std::fs::read(&other).unwrap();
    let changes = local.change_count();
    let categories = local.list_categories(None, None).unwrap().len();
    assert!(matches!(
        local.merge_other_vault(other.clone(), KEY.to_vec()),
        Err(CoreError::SchemaTooNew {
            vault_version: 99,
            ..
        })
    ));
    assert!(matches!(
        local.merge_peer_snapshot(other.clone()),
        Err(CoreError::SchemaTooNew { .. })
    ));
    assert_eq!(local.change_count(), changes);
    assert_eq!(local.list_categories(None, None).unwrap().len(), categories);
    assert_eq!(std::fs::read(&other).unwrap(), other_before);
}

/// #2345: upgrading a pre-57 vault to 57 keeps existing whole-booking loan links with
/// `part_uuid = ''`, allows multiple part-level links for the same booking, and lets a v57
/// vault merge a pre-57 vault whose `loan_links` lacks `part_uuid`.
#[test]
fn pre_v57_upgrade_and_merge_preserve_loan_links_and_allow_multiple_parts() {
    let tmp = Tmp::new("v55-loan-parts");
    let seed_v55 = |name: &str| -> (String, i64, i64, String, String) {
        let path = tmp.path(name);
        std::fs::copy(fixtures().join("vault-v55.girocrab"), &path).unwrap();
        let c = raw(&path, &KEY);
        let (tx_id, acc_ext, tx_ext): (i64, String, String) = c
            .query_row(
                "SELECT t.id, a.external_ref, t.external_id
                   FROM transactions t JOIN accounts a ON a.id = t.account_id
                  WHERE a.kind != 'loan' AND t.deleted_ms IS NULL
                    AND NOT EXISTS (SELECT 1 FROM loan_links l WHERE l.transaction_id = t.id)
                  LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        let loan_id: i64 = c
            .query_row(
                "SELECT id FROM accounts WHERE kind = 'loan' AND deleted_ms IS NULL LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        c.execute(
            "INSERT OR REPLACE INTO loan_links(transaction_id, loan_account_id, source)
             VALUES (?1, ?2, 'manual')",
            rusqlite::params![tx_id, loan_id],
        )
        .unwrap();
        (path, tx_id, loan_id, acc_ext, tx_ext)
    };

    // 1. Separate v55 copy for `merge_other_vault` (never pre-upgraded)
    let (merge_path, _, _, acc_ext, tx_ext) = seed_v55("merge-src.girocrab");
    assert_eq!(user_version(&merge_path), 55);
    let target_path = tmp.path("target.girocrab");
    let target = Vault::open(target_path.clone(), KEY.to_vec()).unwrap();
    target.merge_other_vault(merge_path, KEY.to_vec()).unwrap();
    let merged_tx_id: i64 = raw(&target_path, &KEY)
        .query_row(
            "SELECT t.id FROM transactions t JOIN accounts a ON a.id = t.account_id
              WHERE a.external_ref = ?1 AND t.external_id = ?2 AND t.deleted_ms IS NULL",
            rusqlite::params![acc_ext, tx_ext],
            |r| r.get(0),
        )
        .unwrap();
    let merged_link = target
        .list_loan_links()
        .unwrap()
        .into_iter()
        .find(|l| l.transaction_id == merged_tx_id)
        .expect("seeded manual loan link transferred by merge");
    assert_eq!(merged_link.part_uuid, "");
    assert!(!merged_link.by_rule);
    drop(target);

    // 2. Separate un-upgraded v55 copy for direct `Vault::open` upgrade to v57
    let (upgrade_path, tx_id, loan_id, _, _) = seed_v55("upgrade-src.girocrab");
    assert_eq!(user_version(&upgrade_path), 55);
    let v = Vault::open(upgrade_path.clone(), KEY.to_vec()).unwrap();
    let links = v.list_loan_links().unwrap();
    let kept = links
        .iter()
        .find(|l| l.transaction_id == tx_id && l.loan_account_id == loan_id)
        .expect("pre-upgrade whole-booking link preserved");
    assert_eq!(kept.part_uuid, "");
    assert!(!kept.by_rule);
    drop(v);
    // composite PK (transaction_id, part_uuid) allows multiple parts on the same booking
    let c = raw(&upgrade_path, &KEY);
    c.execute(
        "INSERT INTO loan_links(transaction_id, part_uuid, loan_account_id, source)
         VALUES (?1, 'part-a', ?2, 'manual'), (?1, 'part-b', ?2, 'manual')",
        rusqlite::params![tx_id, loan_id],
    )
    .unwrap();
    let count: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM loan_links WHERE transaction_id = ?1",
            [tx_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 3);
}
