import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import lint_sql_owners as linter  # noqa: E402


class LintSqlOwnersTests(unittest.TestCase):
    def setUp(self) -> None:
        self.rules = linter.load_rules(
            pathlib.Path(__file__).resolve().parent / "sql-owners.tsv"
        )

    def test_catches_direct_and_tuple_updates(self) -> None:
        src = '''
fn bad(conn: &Connection) {
    conn.execute("UPDATE transactions SET category_id = ?1 WHERE id = ?2", []);
    conn.execute("UPDATE main.transactions SET (purpose, category_ms) = (?1, ?2) WHERE id = ?3", []);
    conn.execute(r#"UPDATE {schema}.transactions AS t SET rule_id = NULL WHERE t.id = ?1"#, []);
    conn.execute("UPDATE transactions SET note = ?1, checked = ?2 WHERE id = ?3", []);
}
'''
        hits = linter.check_text("girocrab-core/src/other.rs", src, self.rules)
        self.assertEqual(len(hits), 4)
        self.assertTrue(all("transactions" in msg for _, msg, _ in hits))

    def test_ignores_owner_schema_tests_comments_and_case(self) -> None:
        src = '''
// "UPDATE transactions SET category_id = 1 WHERE id = 1"
/* "UPDATE transactions SET rule_id = NULL" */
fn ok(conn: &Connection) {
    conn.execute("UPDATE transactions SET purpose = CASE WHEN category_id = 1 THEN 'a' ELSE 'b' END WHERE id = 1", []);
}
#[cfg(test)]
mod tests {
    fn t() {
        let _ = "UPDATE transactions SET category_id = 1 WHERE id = 1";
    }
}
'''
        self.assertEqual(linter.check_text("girocrab-core/src/other.rs", src, self.rules), [])
        owner_src = 'fn ok() { let _ = "UPDATE transactions SET category_id = 1 WHERE id = 1"; }'
        for exempt in [
            "girocrab-core/src/booking_category.rs",
            "girocrab-core/src/schema.rs",
            "girocrab-core/src/connectors/advanzia/tests.rs",
            "girocrab-core/src/connectors/tests/mod.rs",
            "girocrab-core/src/sync_merge/edit_stamp_tests.rs",
        ]:
            self.assertEqual(linter.check_text(exempt, owner_src, self.rules), [])
        edits_src = 'fn ok() { let _ = "UPDATE transactions SET note = ?1, checked = 1 WHERE id = 1"; }'
        self.assertEqual(linter.check_text("girocrab-core/src/booking_edits.rs", edits_src, self.rules), [])

    def test_catches_upserts_and_column_names_filled_in_by_the_code(self) -> None:
        for sql in [
            "INSERT INTO transactions(id, purpose) VALUES (1, 'a') ON CONFLICT(id) DO UPDATE SET note = excluded.purpose",
            "REPLACE INTO transactions(id) VALUES (1) ON CONFLICT(id) DO UPDATE SET note = 'a'",
            "UPDATE transactions SET {column} = ?1 WHERE id = ?2",
        ]:
            src = f'fn bad() {{ let _ = "{sql}"; }}'
            self.assertNotEqual(linter.check_text("girocrab-core/src/other.rs", src, self.rules), [], sql)
        for sql in [
            "INSERT INTO transactions(id, purpose) VALUES (1, 'a') ON CONFLICT(id) DO UPDATE SET purpose = excluded.note",
            "INSERT INTO other(id, note) VALUES (1, 'a') ON CONFLICT(id) DO UPDATE SET note = excluded.note",
            "UPDATE transactions SET purpose = {value} WHERE note = ''",
        ]:
            src = f'fn ok() {{ let _ = "{sql}"; }}'
            self.assertEqual(linter.check_text("girocrab-core/src/other.rs", src, self.rules), [], sql)

    def test_reads_only_what_a_statement_sets(self) -> None:
        def hits(sql: str) -> int:
            src = f'fn f() {{ let _ = r#"{sql}"#; }}'
            return len(linter.check_text("girocrab-core/src/other.rs", src, self.rules))

        for sql in [
            'UPDATE "transactions" SET "category_id" = 2 WHERE id = 1',
            "UPDATE [transactions] SET gvc = 1, [rule_id] = 2",
            "UPDATE transactions SET gvc = 'WHERE; a', category_id = 2 WHERE id = 1",
            "-- don't touch\nUPDATE transactions SET category_id = 5 WHERE gvc = 'a'",
            "UPDATE transactions SET gvc = 1, /* WHERE */ category_id /* the new one */ = 2",
            "UPDATE transactions SET gvc = a IS DISTINCT FROM b, category_id = 2",
            "UPDATE transactions AS t INDEXED BY tx_date SET category_id = 2",
            "UPDATE transactions SET gvc = (SELECT 1 WHERE a = b), category_ms = 2",
            "UPDATE transactions SET ({columns}) = (SELECT {columns} FROM transactions WHERE id = 1)",
            "UPDATE transactions SET {assignments} WHERE id = 1",
            "UPDATE transactions SET gvc = :returning, category_id = 2 WHERE id = 1",
            "UPDATE transactions SET gvc = @where, category_id = 2 WHERE id = 1",
            "UPDATE transactions SET gvc = $from, category_id = 2 WHERE id = 1",
            'UPDATE transactions SET gvc = x."returning", category_id = 2 FROM x',
            "UPDATE transactions SET gvc = [from], category_id = 2, rule_id = `where`",
            "UPDATE transactions SET gvc = {returning}, category_id = 2 WHERE id = 1",
        ]:
            self.assertGreater(hits(sql), 0, sql)
        for sql in [
            "UPDATE transactions SET gvc = 'category_id = 1' WHERE id = 1",
            "UPDATE transactions SET gvc = (SELECT gvc FROM transactions WHERE category_id = 2 LIMIT 1)",
            "UPDATE transactions SET gvc = category_id = 2, salary_flag = max(rule_id, {n})",
            "UPDATE transactions SET gvc = o.gvc FROM other o WHERE category_id = 1",
            "UPDATE transactions SET external_id = ?2, {}, {}, salary_flag = 1",
        ]:
            self.assertEqual(hits(sql), 0, sql)

    def test_reads_a_wrapped_plain_string(self) -> None:
        src = 'fn f() { let _ = "UPDATE transactions \\\n    SET \\"category_id\\" \\\n    = 2"; }'
        self.assertEqual(len(linter.check_text("girocrab-core/src/other.rs", src, self.rules)), 1)

    def test_multiple_update_rules_in_tsv(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tsv = pathlib.Path(tmp) / "rules.tsv"
            tsv.write_text(
                "update\ttransactions\tcategory_id\tgirocrab-core/src/a.rs\thint-a\n"
                "update\taccounts\tbalance_derived\tgirocrab-core/src/b.rs,girocrab-core/src/c.rs\thint-b\n",
                encoding="utf-8",
            )
            rules = linter.load_rules(tsv)
            src = 'fn f() { let _ = "UPDATE accounts SET balance_derived = 1 WHERE id = 1"; }'
            hits = linter.check_text("girocrab-core/src/a.rs", src, rules)
            self.assertEqual(len(hits), 1)
            self.assertIn("accounts", hits[0][1])
            self.assertEqual(linter.check_text("girocrab-core/src/b.rs", src, rules), [])
            self.assertEqual(linter.check_text("girocrab-core/src/c.rs", src, rules), [])

    def test_insert_stamp_allowlist(self) -> None:
        src = 'fn f() { let _ = "INSERT INTO transactions(account_id, note_ms) VALUES (1, 2)"; }'
        self.assertEqual(len(linter.check_text("girocrab-core/src/other.rs", src, self.rules)), 1)
        replace = src.replace("INSERT INTO", "REPLACE INTO")
        self.assertEqual(len(linter.check_text("girocrab-core/src/other.rs", replace, self.rules)), 1)
        alias = src.replace("transactions(", "transactions AS t(")
        self.assertEqual(len(linter.check_text("girocrab-core/src/other.rs", alias, self.rules)), 1)
        self.assertEqual(linter.check_text("girocrab-core/src/offline.rs", src, self.rules), [])
        self.assertEqual(
            linter.check_text("girocrab-core/src/sync_merge/bookings.rs", src, self.rules),
            [],
        )


if __name__ == "__main__":
    unittest.main()
