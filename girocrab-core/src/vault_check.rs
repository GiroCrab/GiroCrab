//! Tests only: rules every vault keeps, checked after each write in every core test.
//!
//! A write by app code that breaks one more row fails the test, naming the rule and the `db()`
//! call. Tests may write broken rows themselves (old vaults, peers): only their own lines may.
//! No rules on purpose: a refund link to a deleted booking (inactive when read, ADR 0004) and
//! two accounts with one IBAN (e.g. one per currency).
use rusqlite::Connection;
use rusqlite::types::Value;
use std::panic::Location;

/// What must not exist, and the keys of the rows that break it. Only live rows count: a deleted row may
/// keep what it pointed to.
const RULES: &[(&str, &str)] = &[
    (
        "loan link of a deleted booking",
        "SELECT l.transaction_id || ':' || l.part_uuid FROM loan_links l JOIN transactions t ON t.id = l.transaction_id
          WHERE t.deleted_ms IS NOT NULL",
    ),
    (
        "loan link to a deleted loan",
        "SELECT l.transaction_id || ':' || l.part_uuid FROM loan_links l JOIN accounts a ON a.id = l.loan_account_id
          WHERE a.deleted_ms IS NOT NULL",
    ),
    (
        "booking of a deleted account",
        "SELECT t.id FROM transactions t JOIN accounts a ON a.id = t.account_id
          WHERE t.deleted_ms IS NULL AND a.deleted_ms IS NOT NULL",
    ),
    (
        "booking with a deleted category",
        "SELECT t.id FROM transactions t JOIN categories c ON c.id = t.category_id
          WHERE t.deleted_ms IS NULL AND c.deleted_ms IS NOT NULL",
    ),
    (
        "booking categorised by a deleted rule",
        "SELECT t.id FROM transactions t JOIN rules r ON r.id = t.rule_id
          WHERE t.deleted_ms IS NULL AND r.deleted_ms IS NOT NULL",
    ),
    (
        "booking with a deleted tag",
        "SELECT x.transaction_id || ':' || x.part_uuid || ':' || x.tag_id FROM transaction_tags x JOIN transactions t ON t.id = x.transaction_id
           JOIN tags g ON g.id = x.tag_id
          WHERE t.deleted_ms IS NULL AND g.deleted_ms IS NOT NULL",
    ),
    (
        "part with a deleted category",
        "SELECT s.id FROM transaction_splits s JOIN transactions t ON t.id = s.transaction_id
           JOIN categories c ON c.id = s.category_id
          WHERE t.deleted_ms IS NULL AND c.deleted_ms IS NOT NULL",
    ),
    (
        "rule for a deleted category",
        "SELECT r.id FROM rules r JOIN categories c ON c.id = r.category_id
          WHERE r.deleted_ms IS NULL AND c.deleted_ms IS NOT NULL",
    ),
    (
        "rule for a deleted account",
        "SELECT x.rule_id || ':' || x.account_id FROM rule_accounts x JOIN rules r ON r.id = x.rule_id
           JOIN accounts a ON a.id = x.account_id
          WHERE r.deleted_ms IS NULL AND a.deleted_ms IS NOT NULL",
    ),
    (
        "category below a deleted one",
        "SELECT c.id FROM categories c JOIN categories p ON p.id = c.parent_id
          WHERE c.deleted_ms IS NULL AND p.deleted_ms IS NOT NULL",
    ),
    (
        "account in a deleted group",
        "SELECT a.id FROM accounts a JOIN user_groups g ON g.uuid = a.user_group_uuid
          WHERE a.deleted_ms IS NULL AND g.deleted_ms IS NOT NULL",
    ),
    (
        "account of a deleted bank login",
        "SELECT a.id FROM accounts a JOIN bank_connections b ON b.id = a.connection_id
          WHERE a.deleted_ms IS NULL AND b.deleted_ms IS NOT NULL",
    ),
    (
        "split booking with a category of its own",
        "SELECT t.id FROM transactions t WHERE t.deleted_ms IS NULL AND t.category_id IS NOT NULL
            AND EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)",
    ),
    (
        "split booking linked to a loan as a whole",
        "SELECT l.transaction_id || ':' || l.part_uuid FROM loan_links l JOIN transactions t ON t.id = l.transaction_id
          WHERE t.deleted_ms IS NULL AND l.part_uuid = '' AND l.source <> 'excluded'
            AND EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)",
    ),
    (
        "parts that do not add up to the booking",
        "SELECT t.id FROM transactions t JOIN transaction_splits s ON s.transaction_id = t.id
          WHERE t.deleted_ms IS NULL
          GROUP BY t.id HAVING sum(s.amount_cents) <> t.amount_cents",
    ),
    (
        "booking without a category that names who set it",
        "SELECT id FROM transactions WHERE deleted_ms IS NULL AND category_id IS NULL
            AND (category_source <> 'none' OR rule_id IS NOT NULL)",
    ),
    (
        "booking with a category nobody set",
        "SELECT id FROM transactions WHERE deleted_ms IS NULL AND category_id IS NOT NULL
            AND category_source = 'none'",
    ),
    (
        "category set by hand that names a rule",
        "SELECT id FROM transactions WHERE deleted_ms IS NULL AND category_source = 'manual'
            AND rule_id IS NOT NULL",
    ),
];

/// Each rule reads whole tables after every write: skip the few tests with very many bookings.
const MAX_BOOKINGS: i64 = 3_000;

/// The keys of the rows that break each rule, in the order of `RULES`.
pub(crate) type BrokenRows = Vec<Vec<Value>>;

/// `seen`: the broken rows after the last write to this vault, at first those it was opened with.
pub(crate) fn after_write(conn: &Connection, seen: &mut BrokenRows, caller: &Location) {
    if std::thread::panicking() || !conn.is_autocommit() {
        return;
    }
    let broken = newly_broken(conn, seen);
    assert!(
        broken.is_empty() || is_test_code(caller.file(), caller.line()),
        "vault_check: {caller} left the vault with: {}",
        broken.join(", ")
    );
}

pub(crate) fn broken_rows(conn: &Connection) -> BrokenRows {
    let bookings = conn.query_row("SELECT count(*) FROM transactions", [], |r| {
        r.get::<_, i64>(0)
    });
    if !bookings.is_ok_and(|n| n <= MAX_BOOKINGS) {
        return vec![Vec::new(); RULES.len()];
    }
    let rows = |sql| -> rusqlite::Result<Vec<Value>> {
        conn.prepare_cached(sql)?
            .query_map([], |r| r.get(0))?
            .collect()
    };
    RULES
        .iter()
        // a test may have put back an old schema without the column
        .map(|(_, sql)| rows(sql).unwrap_or_default())
        .collect()
}

fn newly_broken(conn: &Connection, seen: &mut BrokenRows) -> Vec<&'static str> {
    let before = std::mem::replace(seen, broken_rows(conn));
    RULES
        .iter()
        .zip(seen.iter().zip(&before))
        .filter(|(_, (now, before))| now.iter().any(|row| !before.contains(row)))
        .map(|((rule, _), _)| *rule)
        .collect()
}

/// `file!()` starts at the workspace root.
fn source_path(file: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(file)
}

/// Whether a line is in a test file or in a top-level test item of another file.
fn is_test_code(file: &str, line: u32) -> bool {
    let path = file.replace('\\', "/");
    if path.contains("tests/") || path.ends_with("tests.rs") || path.ends_with("test_support.rs") {
        return true;
    }
    let source = std::fs::read_to_string(source_path(file)).unwrap_or_default();
    let mut above = source.lines().take(line as usize).collect::<Vec<_>>();
    // back to the top-level item around the line, then through its attributes
    while above.last().is_some_and(|l| {
        !["mod ", "pub", "impl", "fn ", "async fn "]
            .iter()
            .any(|s| l.starts_with(s))
    }) {
        above.pop();
    }
    above.pop();
    above
        .iter()
        .rev()
        .take_while(|l| l.starts_with("#[") || l.starts_with("//"))
        .any(|l| {
            // also `#[cfg(all(test, unix))]`
            l.starts_with("#[test]")
                || (l.starts_with("#[cfg(") && l.contains("test") && !l.contains("not(test"))
        })
}

#[test]
fn every_rule_fits_the_current_schema() {
    let (_dir, v) = crate::test_support::open("vault-check-rules");
    let db = v.db().unwrap();
    for (rule, sql) in RULES {
        assert!(!db.prepare(sql).expect(rule).exists([]).unwrap(), "{rule}");
    }
}

#[test]
fn only_newly_broken_rows_are_reported() {
    let dir = crate::test_support::TempDir::new("vault-check-rows");
    let path = dir.join("v.db").to_string_lossy().to_string();
    let open = || crate::vault::Vault::open(path.clone(), vec![9u8; 32]).unwrap();
    let v = open();
    let kind = crate::models::AccountKind::Checking;
    let account =
        crate::test_support::insert_account(&v, "Konto", kind, "EUR", 0, "2026-01-01", None);
    for _ in 0..2 {
        crate::test_support::insert_tx(&v, account, "2026-01-01", -100, "EUR", false);
    }
    let break_only = |db: &Connection, which: &str| {
        db.execute(
            &format!(
                "UPDATE transactions SET category_source =
                    CASE id WHEN (SELECT {which}(id) FROM transactions) THEN 'manual' ELSE 'none' END"
            ),
            [],
        )
        .unwrap();
    };
    let rule = "booking without a category that names who set it";
    {
        let db = v.db().unwrap();
        let mut seen = broken_rows(&db);
        break_only(&db, "min");
        assert_eq!(newly_broken(&db, &mut seen), [rule]);
        assert!(newly_broken(&db, &mut seen).is_empty(), "already known");
        break_only(&db, "max");
        assert_eq!(newly_broken(&db, &mut seen), [rule], "another row");
    }
    // app code may write to a vault that was already broken when it was opened
    drop(v);
    let v = open();
    v.set_setting("probe".into(), "1".into()).unwrap();
}

#[test]
fn a_restore_of_broken_rows_is_reported_at_the_restore() {
    let (dir, v) = crate::test_support::open("vault-check-restore");
    let kind = crate::models::AccountKind::Checking;
    let account =
        crate::test_support::insert_account(&v, "Konto", kind, "EUR", 0, "2026-01-01", None);
    crate::test_support::insert_tx(&v, account, "2026-01-01", -100, "EUR", false);
    let set_source = |source: &str| {
        let sql = "UPDATE transactions SET category_source = ?1";
        v.db().unwrap().execute(sql, [source]).unwrap();
    };
    set_source("manual");
    let backup = dir.join("broken.backup").display().to_string();
    v.write_backup(backup.clone(), "password-123".into())
        .unwrap();
    set_source("none");
    let restore = || v.restore_backup(backup, "password-123".into());
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(restore)).unwrap_err();
    let message = failed.downcast_ref::<String>().unwrap();
    assert!(message.contains("backup.rs"), "{message}");
}

#[test]
fn test_code_is_told_from_app_code() {
    assert!(is_test_code(file!(), line!()));
    assert!(is_test_code("girocrab-core/src/tags/tests.rs", 1));
    let rules = file!().replace("vault_check.rs", "vault/rules.rs");
    let source = std::fs::read_to_string(source_path(&rules)).unwrap();
    let line_of = |text: &str| 1 + source.lines().position(|l| l.contains(text)).unwrap() as u32;
    assert!(!is_test_code(&rules, line_of("pub fn delete_rule(")));
    assert!(is_test_code(
        &rules,
        line_of("fn rules_leave_split_bookings_without_category(")
    ));
}
