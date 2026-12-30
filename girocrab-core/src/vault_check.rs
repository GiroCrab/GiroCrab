//! Tests only: rules every vault keeps, checked after each write in every core test.
//!
//! A write by app code that breaks one more row fails the test, naming the rule and the `db()`
//! call. Tests may write broken rows themselves (old vaults, peers): only their own lines may.
//! No rules on purpose: a refund link to a deleted booking (inactive when read, ADR 0004) and
//! two accounts with one IBAN (e.g. one per currency).
use rusqlite::Connection;
use std::panic::Location;

/// What must not exist, and how many rows break it. Only live rows count: a deleted row may
/// keep what it pointed to.
const RULES: &[(&str, &str)] = &[
    (
        "loan link of a deleted booking",
        "SELECT count(*) FROM loan_links l JOIN transactions t ON t.id = l.transaction_id
          WHERE t.deleted_ms IS NOT NULL",
    ),
    (
        "loan link to a deleted loan",
        "SELECT count(*) FROM loan_links l JOIN accounts a ON a.id = l.loan_account_id
          WHERE a.deleted_ms IS NOT NULL",
    ),
    (
        "booking of a deleted account",
        "SELECT count(*) FROM transactions t JOIN accounts a ON a.id = t.account_id
          WHERE t.deleted_ms IS NULL AND a.deleted_ms IS NOT NULL",
    ),
    (
        "booking with a deleted category",
        "SELECT count(*) FROM transactions t JOIN categories c ON c.id = t.category_id
          WHERE t.deleted_ms IS NULL AND c.deleted_ms IS NOT NULL",
    ),
    (
        "booking categorised by a deleted rule",
        "SELECT count(*) FROM transactions t JOIN rules r ON r.id = t.rule_id
          WHERE t.deleted_ms IS NULL AND r.deleted_ms IS NOT NULL",
    ),
    (
        "booking with a deleted tag",
        "SELECT count(*) FROM transaction_tags x JOIN transactions t ON t.id = x.transaction_id
           JOIN tags g ON g.id = x.tag_id
          WHERE t.deleted_ms IS NULL AND g.deleted_ms IS NOT NULL",
    ),
    (
        "part with a deleted category",
        "SELECT count(*) FROM transaction_splits s JOIN transactions t ON t.id = s.transaction_id
           JOIN categories c ON c.id = s.category_id
          WHERE t.deleted_ms IS NULL AND c.deleted_ms IS NOT NULL",
    ),
    (
        "rule for a deleted category",
        "SELECT count(*) FROM rules r JOIN categories c ON c.id = r.category_id
          WHERE r.deleted_ms IS NULL AND c.deleted_ms IS NOT NULL",
    ),
    (
        "rule for a deleted account",
        "SELECT count(*) FROM rule_accounts x JOIN rules r ON r.id = x.rule_id
           JOIN accounts a ON a.id = x.account_id
          WHERE r.deleted_ms IS NULL AND a.deleted_ms IS NOT NULL",
    ),
    (
        "category below a deleted one",
        "SELECT count(*) FROM categories c JOIN categories p ON p.id = c.parent_id
          WHERE c.deleted_ms IS NULL AND p.deleted_ms IS NOT NULL",
    ),
    (
        "account in a deleted group",
        "SELECT count(*) FROM accounts a JOIN user_groups g ON g.uuid = a.user_group_uuid
          WHERE a.deleted_ms IS NULL AND g.deleted_ms IS NOT NULL",
    ),
    (
        "account of a deleted bank login",
        "SELECT count(*) FROM accounts a JOIN bank_connections b ON b.id = a.connection_id
          WHERE a.deleted_ms IS NULL AND b.deleted_ms IS NOT NULL",
    ),
    (
        "split booking with a category of its own",
        "SELECT count(*) FROM transactions t WHERE t.deleted_ms IS NULL AND t.category_id IS NOT NULL
            AND EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)",
    ),
    (
        "split booking linked to a loan as a whole",
        "SELECT count(*) FROM loan_links l JOIN transactions t ON t.id = l.transaction_id
          WHERE t.deleted_ms IS NULL AND l.part_uuid = '' AND l.source <> 'excluded'
            AND EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)",
    ),
    (
        "parts that do not add up to the booking",
        "SELECT count(*) FROM (
            SELECT 1 FROM transactions t JOIN transaction_splits s ON s.transaction_id = t.id
             WHERE t.deleted_ms IS NULL
             GROUP BY t.id HAVING sum(s.amount_cents) <> t.amount_cents)",
    ),
    (
        "booking without a category that names who set it",
        "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL AND category_id IS NULL
            AND (category_source <> 'none' OR rule_id IS NOT NULL)",
    ),
    (
        "booking with a category nobody set",
        "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL AND category_id IS NOT NULL
            AND category_source = 'none'",
    ),
    (
        "category set by hand that names a rule",
        "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL AND category_source = 'manual'
            AND rule_id IS NOT NULL",
    ),
];

/// Each rule reads whole tables after every write: skip the few tests with very many bookings.
const MAX_BOOKINGS: i64 = 3_000;

/// `seen`: the broken rows of each rule after the last write to this vault.
pub(crate) fn after_write(conn: &Connection, seen: &mut Vec<i64>, caller: &Location) {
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

fn newly_broken(conn: &Connection, seen: &mut Vec<i64>) -> Vec<&'static str> {
    let bookings = conn.query_row("SELECT count(*) FROM transactions", [], |r| {
        r.get::<_, i64>(0)
    });
    if !bookings.is_ok_and(|n| n <= MAX_BOOKINGS) {
        return Vec::new();
    }
    seen.resize(RULES.len(), 0);
    let mut broken = Vec::new();
    for ((rule, sql), seen) in RULES.iter().zip(seen) {
        // a test may have put back an old schema without the column
        let Ok(rows) = conn
            .prepare_cached(sql)
            .and_then(|mut s| s.query_row([], |r| r.get::<_, i64>(0)))
        else {
            continue;
        };
        if rows > *seen {
            broken.push(*rule);
        }
        *seen = rows;
    }
    broken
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
        let rows: i64 = db.query_row(sql, [], |r| r.get(0)).expect(rule);
        assert_eq!(rows, 0, "{rule}");
    }
}

#[test]
fn a_broken_row_is_reported_once() {
    let (_dir, v) = crate::test_support::open("vault-check-once");
    let kind = crate::models::AccountKind::Checking;
    let account =
        crate::test_support::insert_account(&v, "Konto", kind, "EUR", 0, "2026-01-01", None);
    crate::test_support::insert_tx(&v, account, "2026-01-01", -100, "EUR", false);
    let db = v.db().unwrap();
    let mut seen = Vec::new();
    assert!(newly_broken(&db, &mut seen).is_empty());
    db.execute("UPDATE transactions SET category_source = 'manual'", [])
        .unwrap();
    let rule = "booking without a category that names who set it";
    assert_eq!(newly_broken(&db, &mut seen), [rule]);
    assert!(newly_broken(&db, &mut seen).is_empty(), "already known");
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
