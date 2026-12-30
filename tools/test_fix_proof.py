"""Tests for tools/fix_proof.py (run: python3 -m unittest tools/test_fix_proof.py).

The end-to-end class builds a tiny cargo workspace in a temporary git repository: a base commit
with a bug, a head commit with the fix and new tests. It runs the real `plan` / `run` / `verdict`
path and checks that a regression test is reported red before the fix and green after it.
"""
import importlib.util
import json
import os
import pathlib
import shutil
import subprocess
import tempfile
import textwrap
import unittest

spec = importlib.util.spec_from_file_location("fix_proof", pathlib.Path(__file__).with_name("fix_proof.py"))
fp = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fp)


class FakeTree:
    def __init__(self, files):
        self.files = files

    def read(self, path):
        return self.files.get(path)


class RustLexer(unittest.TestCase):
    def test_braces_in_strings_chars_and_comments_do_not_count(self):
        src = textwrap.dedent('''
            fn a() { let s = "}{"; let r = r#"a "} b"#; let c = '{'; /* } /* nested { */ */ }
            // }
            fn b<'a>(x: &'a str) -> &'a str { x }
        ''')
        items = fp.rust_items(src)
        self.assertEqual([i["key"].split(" (")[0] for i in items], ["fn a", "fn b < 'a >"])

    def test_raw_identifier_and_byte_strings(self):
        toks = fp.lex_rust('let r#type = b"x}"; let y = br#"{"#; let z = b\'}\';')
        self.assertIn(("ident", "type"), [(k, t) for k, t, *_ in toks])
        self.assertFalse(any(k == "punct" and t in "{}" for k, t, *_ in toks))


BASE = textwrap.dedent('''
    //! crate docs
    #![allow(dead_code)]
    pub fn add(a: i32, b: i32) -> i32 { a - b }

    #[cfg(test)]
    fn helper() -> i32 { 1 }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn old() { assert_eq!(add(0, 0), 0); }
    }

    #[cfg(test)]
    mod gone_tests {
        #[test]
        fn removed() {}
    }
''')

HEAD = textwrap.dedent('''
    //! crate docs
    #![allow(dead_code)]
    pub fn add(a: i32, b: i32) -> i32 { a + b }
    pub fn new_api() -> i32 { 7 }

    #[cfg(test)]
    fn helper() -> i32 { 2 }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn old() { assert_eq!(add(0, 0), 0); }
        #[test]
        fn adds() { assert_eq!(add(2, 2), 4); }
    }

    #[cfg(test)]
    #[allow(unused)]
    mod extra_tests {
        #[tokio::test(start_paused = true)]
        async fn later() {}
    }
''')


class Splice(unittest.TestCase):
    def test_base_production_code_with_head_tests(self):
        out = fp.splice_tests(BASE, HEAD)
        self.assertIn("a - b", out)            # production code stays at base
        self.assertNotIn("a + b", out)
        self.assertNotIn("new_api", out)
        self.assertIn("fn adds()", out)        # head's test module
        self.assertIn("fn helper() -> i32 { 2 }", out)
        self.assertNotIn("gone_tests", out)    # deleted in head
        self.assertIn("mod extra_tests", out)  # new in head, appended
        self.assertIn("#![allow(dead_code)]", out)

    def test_no_test_items_leaves_source_alone(self):
        src = "fn main() {}\n"
        self.assertEqual(fp.splice_tests(src, "fn main() { changed() }\n"), src)

    def test_tests_inside_production_modules_and_impls_are_spliced(self):
        base = ("mod parser {\n    pub fn parse() -> i32 { 1 }\n    #[cfg(test)]\n    mod tests {\n"
                "        #[test]\n        fn p() { assert_eq!(super::parse(), 1); }\n    }\n}\n"
                "impl S {\n    fn f(&self) {}\n    #[cfg(test)]\n    fn probe() -> i32 { 0 }\n}\n"
                "fn g() -> impl Iterator { std::iter::empty() }\n")
        head = (base.replace("{ 1 }", "{ 2 }").replace("parse(), 1)", "parse(), 2)")
                .replace("{ 0 }", "{ 5 }").replace("fn f(&self) {}", "fn f(&self) { g(); }"))
        out = fp.splice_tests(base, head)
        self.assertIn("pub fn parse() -> i32 { 1 }", out)      # production code stays at base
        self.assertNotIn("pub fn parse() -> i32 { 2 }", out)
        self.assertIn("assert_eq!(super::parse(), 2)", out)    # the PR's nested test module
        self.assertIn("fn f(&self) {}", out)
        self.assertIn("fn probe() -> i32 { 5 }", out)          # cfg(test) helper in an impl
        self.assertEqual(fp.splice_tests(base, base), base)

    def test_cfg_any_test_is_production_code(self):
        items = fp.rust_items('#[cfg(any(test, feature = "x"))]\nfn f() {}\n#[cfg(all(test, unix))]\nfn g() {}\n'
                              '#[cfg(all(unix, any(test, feature = "x")))]\nfn h() {}\n#[cfg(not(test))]\nfn i() {}\n'
                              '#[cfg(all(not(unix), test))]\nfn j() {}\n')
        # test-only means: false in every build without `test`
        self.assertEqual([i["test"] for i in items], [False, True, False, False, True])

    def test_cfg_is_read_as_tokens(self):
        # a comment between the terms; an escaped quote that does not end the string
        items = fp.rust_items('#[cfg(all(test, /* platform */ unix))]\nmod tests {}\n'
                              '#[cfg(all(foo = "x\\",test)"))]\nfn f() {}\n#[cfg(test, unix)]\nfn g() {}\n')
        self.assertEqual([i["test"] for i in items], [True, False, False])

    def test_external_test_module_declaration(self):
        items = fp.rust_items("#[cfg(test)]\nmod tests;\npub(crate) fn x() {}\n")
        self.assertEqual([(i["key"], i["test"]) for i in items], [("mod tests", True), ("pub ( crate ) fn x ( )", False)])


class ProductionCode(unittest.TestCase):
    def test_comments_whitespace_and_test_items_are_not_production(self):
        base = "pub fn f() -> i32 { 1 }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n"
        same = ("// explained\npub fn f()  ->  i32 {\n    1\n}\n#[cfg(test)]\nmod tests {\n"
                "    #[test]\n    fn t() { assert!(true); }\n    #[test]\n    fn u() {}\n}\n#[cfg(test)]\nmod more;\n")
        self.assertEqual(fp.production_tokens(base), fp.production_tokens(same))
        self.assertNotEqual(fp.production_tokens(base), fp.production_tokens(base.replace("{ 1 }", "{ 2 }")))
        # cfg(any(test, ...)) is compiled into production builds too
        self.assertNotEqual(fp.production_tokens(base),
                            fp.production_tokens(base + "#[cfg(any(test, feature = \"x\"))]\nfn g() {}\n"))


class RustTestDiscovery(unittest.TestCase):
    def test_paths_and_changes(self):
        before, after = fp.rust_tests_in(BASE), fp.rust_tests_in(HEAD)
        self.assertEqual(sorted(before), ["gone_tests::removed", "tests::old"])
        self.assertEqual(sorted(after), ["extra_tests::later", "tests::adds", "tests::old"])
        self.assertEqual(before["tests::old"], after["tests::old"])

    def test_a_test_changes_with_its_tokens_not_its_formatting(self):
        old = fp.rust_tests_in('#[test]\nfn t() { assert_eq!(f(), "a b"); }\n')["t"]
        self.assertNotEqual(old, fp.rust_tests_in('#[test]\nfn t() { assert_eq!(f(), "a  b"); }\n')["t"])
        self.assertEqual(old, fp.rust_tests_in('#[test]\nfn t() {\n    // why\n    assert_eq!( f(), "a b" );\n}\n')["t"])

    def test_nested_modules_and_attributes(self):
        src = textwrap.dedent('''
            mod a {
                mod b {
                    #[test]
                    #[should_panic(expected = "boom")]
                    fn panics() { panic!("boom") }
                    fn not_a_test() {}
                }
                #[tokio::test]
                pub async fn top() {}
            }
            #[test] fn root() {}
        ''')
        self.assertEqual(sorted(fp.rust_tests_in(src)), ["a::b::panics", "a::top", "root"])

    def test_module_location(self):
        self.assertEqual(fp.rust_location("girocrab-core/src/lib.rs", "girocrab-core"), ("lib", ""))
        self.assertEqual(fp.rust_location("girocrab-core/src/vault/rules.rs", "girocrab-core"), ("lib", "vault::rules"))
        self.assertEqual(fp.rust_location("girocrab-core/src/connectors/tests/mod.rs", "girocrab-core"),
                         ("lib", "connectors::tests"))
        self.assertEqual(fp.rust_location("girocrab-mcp/src/main.rs", "girocrab-mcp"), ("bin", ""))
        self.assertEqual(fp.rust_location("girocrab-mcp/src/bin/probe.rs", "girocrab-mcp"), ("bin:probe", ""))
        self.assertEqual(fp.rust_location("girocrab-mcp/src/bin/probe/main.rs", "girocrab-mcp"), ("bin:probe", ""))
        self.assertEqual(fp.rust_location("girocrab-mcp/src/bin/probe/args.rs", "girocrab-mcp"),
                         ("bin:probe", "args"))
        self.assertEqual(fp.cargo_cmd([{"target": "bin:probe", "path": "tests::a"}], "girocrab-mcp", True)[3:6],
                         ["girocrab-mcp", "--bin", "probe"])
        self.assertEqual(fp.rust_location("girocrab-core/tests/schema_fixtures.rs", "girocrab-core"),
                         ("test:schema_fixtures", ""))
        self.assertIsNone(fp.rust_location("girocrab-core/tests/common/mod.rs", "girocrab-core"))
        self.assertIsNone(fp.rust_location("girocrab-core/examples/x.rs", "girocrab-core"))

    def test_test_only_files(self):
        tree = FakeTree({
            "c/src/lib.rs": "#[cfg(test)]\npub(crate) mod helpers;\nmod real;\n",
            "c/src/vault.rs": "#[cfg(test)]\nmod checks;\n",
        })
        self.assertTrue(fp.rust_test_only("c/src/helpers.rs", tree))
        self.assertTrue(fp.rust_test_only("c/src/helpers/deep.rs", tree))   # transitively
        self.assertFalse(fp.rust_test_only("c/src/real.rs", tree))
        self.assertTrue(fp.rust_test_only("c/src/vault/checks.rs", tree))
        self.assertTrue(fp.rust_test_only("c/src/loans/tests.rs", tree))   # by name
        self.assertTrue(fp.rust_test_only("c/tests/fixtures/a.json", tree))

    def test_workspace_globs_and_the_root_manifest(self):
        root = pathlib.Path(tempfile.mkdtemp(prefix="fix-proof-ws-"))
        self.addCleanup(shutil.rmtree, root, ignore_errors=True)
        files = {"Cargo.toml": '[workspace]\nmembers = ["crates/*", "tool"]\n\n[package]\nname = "app"\n',
                 "crates/a/Cargo.toml": '[package]\nname = "a"\n', "crates/b/Cargo.toml": '[package]\nname = "b"\n',
                 "crates/notes/README.md": "", "tool/Cargo.toml": '[package]\nname = "tool"\n'}
        for path, text in files.items():
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(text, encoding="utf-8")
        self.assertEqual(fp.workspace_members(str(root)), {".", "crates/a", "crates/b", "tool"})
        self.assertEqual(fp.workspace_packages(root), ["app", "a", "b", "tool"])
        tree = FakeTree({"Cargo.toml": files["Cargo.toml"]})
        changed = {p: fp.rust_production_change("M", p, p, tree, tree, root)
                   for p in ("Cargo.toml", "crates/b/Cargo.toml", "README.md")}
        self.assertEqual(changed, {"Cargo.toml": True, "crates/b/Cargo.toml": True, "README.md": False})

    def test_workspace_exclude(self):
        root = pathlib.Path(tempfile.mkdtemp(prefix="fix-proof-ws-"))
        self.addCleanup(shutil.rmtree, root, ignore_errors=True)
        files = {"Cargo.toml": '[workspace]\nmembers = ["crates/*"]\nexclude = ["crates/old"]\n\n'
                               '[package]\nname = "app"\nexclude = ["crates/a"]\n',
                 "crates/a/Cargo.toml": '[package]\nname = "a"\n',
                 "crates/old/Cargo.toml": '[package]\nname = "old"\n'}
        for path, text in files.items():
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(text, encoding="utf-8")
        # only [workspace] excludes members; the package's `exclude` is about publishing
        self.assertEqual(fp.workspace_members(str(root)), {".", "crates/a"})


CARGO_OUT = textwrap.dedent('''
       Compiling calc v0.1.0 (/tmp/x/calc)
        Finished `test` profile [unoptimized + debuginfo] target(s) in 0.50s
         Running unittests src/lib.rs (target/debug/deps/calc-1234)

    running 2 tests
    test tests::adds ... FAILED
    test tests::panics - should panic ... ok
    test tests::skipped ... ignored

    failures:
         Running tests/it.rs (target/debug/deps/it-5678)

    running 1 test
    test integration ... ok
''')


class Parsers(unittest.TestCase):
    def test_cargo(self):
        res, failed = fp.parse_cargo(CARGO_OUT)
        self.assertFalse(failed)
        self.assertEqual(res, {"tests::adds": "FAILED", "tests::panics": "ok", "tests::skipped": "ignored",
                               "integration": "ok"})

    def test_compile_error_files_ignore_warnings(self):
        out = textwrap.dedent('''
            warning: unused variable: `x`
              --> calc/src/other.rs:3:9
            error[E0425]: cannot find function `triple` in this scope
               --> calc/src/lib.rs:12:30
            error: cannot find macro `nope` in this scope
             --> calc/src/checks.rs:4:5
            error[E0425]: cannot find function `triple` in this scope
               --> calc/src/lib.rs:14:30
        ''')
        self.assertEqual(fp.compile_error_files(out), ["calc/src/lib.rs", "calc/src/checks.rs"])

    def test_failure_reasons(self):
        out = textwrap.dedent('''
            failures:

            ---- tests::adds stdout ----

            thread 'tests::adds' (4711) panicked at calc/src/lib.rs:9:5:
            assertion `left == right` failed
              left: 0
             right: 4
            note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

            ---- tests::boom stdout ----
            thread 'tests::boom' panicked at calc/src/lib.rs:12:5:
            no fixture at tests/fixtures/x.csv
        ''')
        self.assertEqual(fp.failure_reasons(out), {
            "tests::adds": "assertion `left == right` failed · left: 0 · right: 4",
            "tests::boom": "no fixture at tests/fixtures/x.csv"})

    def test_base_command_gives_every_member_its_own_unit(self):
        tests = [{"target": "lib", "path": "tests::a"}, {"target": "lib", "path": "tests::b"}]
        head = fp.cargo_cmd(tests, "girocrab-mcp", True)
        self.assertEqual(head, ["cargo", "test", "-p", "girocrab-mcp", "--lib", "--no-fail-fast", "--",
                                "--exact", "tests::a", "tests::b"])
        base = fp.cargo_cmd(tests, "girocrab-mcp", True, base_members=["girocrab-core", "girocrab-mcp"])
        self.assertIn('profile.test.package."girocrab-core".codegen-units=255', base)
        self.assertIn('profile.dev.package."girocrab-mcp".codegen-units=255', base)
        self.assertEqual(base[-9:], head[1:])

    def test_cargo_compile_error(self):
        res, failed = fp.parse_cargo("error[E0425]: cannot find function `x` in this scope\n"
                                     "error: could not compile `calc` (lib test) due to 1 previous error\n")
        self.assertEqual(res, {})
        self.assertTrue(failed)

class Classification(unittest.TestCase):
    def test_matrix(self):
        c = fp.classify
        self.assertEqual(c("FAILED", "ok", False, False), "proven")
        self.assertEqual(c("ok", "ok", False, False), "not_red")
        self.assertEqual(c(None, "ok", True, False), "proven_build")
        self.assertEqual(c(None, "ok", False, True), "not_run")          # a hang is no proof
        self.assertEqual(c(None, "ok", False, False), "not_run")        # no base result, no compile error
        self.assertEqual(c(None, "ok", False, False, True), "proven_build")  # its file was taken back
        self.assertEqual(c("FAILED", "FAILED", False, False), "head_failed")
        self.assertEqual(c("ok", None, False, False), "not_run")
        self.assertEqual(c("ok", "ignored", False, False), "not_run")

    def test_fix_detection_and_exemption(self):
        self.assertTrue(fp.is_fix("fix(ci): x"))
        self.assertTrue(fp.is_fix("Fix: x"))
        self.assertTrue(fp.is_fix("fix!: x"))
        self.assertFalse(fp.is_fix("feat: fix-like words"))
        self.assertFalse(fp.is_fix("hotfix: not the repo's prefix"))
        self.assertFalse(fp.is_fix(""))
        self.assertEqual(fp.find_exemption("- **Fix-Proof:** skip – nur Tippfehler in einem Log-Text", ""),
                         "nur Tippfehler in einem Log-Text")
        self.assertIsNone(fp.find_exemption("Fix-Proof: skip", ""))          # a reason is required
        self.assertIsNone(fp.find_exemption("<!-- Dann (mit Grund):\nFix-Proof: skip – <Grund aus der Vorlage>\n-->", ""))
        self.assertIsNone(fp.find_exemption("Fix-Proof: skip – kurz", ""))
        self.assertIsNone(fp.find_exemption("Fix-Proof: skip\n\n## Testergebnisse der Woche", ""))
        self.assertEqual(fp.find_exemption("", "fix: x\n\nFix-Proof: skip: Timing nur auf echter Hardware\x00"),
                         "Timing nur auf echter Hardware")


def plan_with(tests, is_fix=True, exempt=None, production=("src/lib.rs",)):
    return {"is_fix": is_fix, "exempt": exempt, "verifier_changed": False, "base": "b", "head": "h",
            "production": list(production),
            "tests": [{"lang": "rust", "path": p, "file": "f.rs", "change": "added"} for p, _ in tests]}


def results_with(tests):
    return [{"lang": "rust", "status": "ran", "tests": [{"path": p, "file": "f.rs", "status": s} for p, s in tests]}]


class Verdict(unittest.TestCase):
    def verdict(self, tests, **kw):
        s = fp.combine(plan_with(tests, **kw), results_with(tests))
        return s["verdict"], fp.fails(s)

    def test_verdicts(self):
        self.assertEqual(self.verdict([("a", "proven"), ("b", "not_red")]), ("proven", False))
        self.assertEqual(self.verdict([("a", "proven_build")]), ("proven_weak", True))
        self.assertEqual(self.verdict([("a", "proven_build"), ("b", "proven")]), ("proven", False))
        self.assertEqual(self.verdict([("a", "proven_build")], exempt="Test braucht die neue Schnittstelle"),
                         ("skipped", False))
        self.assertEqual(self.verdict([("a", "not_red")]), ("not_red", True))
        self.assertEqual(self.verdict([]), ("missing", True))
        self.assertEqual(self.verdict([], is_fix=False), ("not_applicable", False))
        self.assertEqual(self.verdict([("a", "not_red")], is_fix=False), ("not_applicable", False))
        self.assertEqual(self.verdict([], exempt="Timing nur auf Hardware"), ("skipped", False))
        self.assertEqual(self.verdict([("a", "not_run")]), ("not_run", True))

    def test_fix_without_rust_production_code_is_not_judged(self):
        # a Swift, port, CI or test-only fix: Fix-Proof has nothing to prove, so it must not go red
        self.assertEqual(self.verdict([], production=()), ("not_covered", False))
        self.assertEqual(self.verdict([("a", "not_run")], production=()), ("not_covered", False))
        self.assertEqual(self.verdict([], production=(), exempt="nur Swift-UI"), ("not_covered", False))
        self.assertEqual(self.verdict([], is_fix=False, production=()), ("not_applicable", False))
        s = fp.combine(plan_with([], production=()), [])
        self.assertIn("Nachweis", fp.render_summary(s))

    def test_weak_proof_says_how_to_turn_it_into_a_proof(self):
        md = fp.render_summary(fp.combine(plan_with([("a", None)]), results_with([("a", "proven_build")])))
        self.assertIn("❌ Fix nur schwach belegt", md)
        self.assertIn("Schnittstelle, die es vor dem Fix schon gab", md)

    def test_missing_language_results_count_as_not_run(self):
        s = fp.combine(plan_with([("a", None)]), [])
        self.assertEqual(s["tests"][0]["status"], "not_run")
        self.assertTrue(fp.fails(s))

    def test_summary_mentions_every_test_and_why_it_failed_without_the_fix(self):
        res = results_with([("tests::adds", "proven"), ("tests::same", "not_red")])
        res[0]["tests"][0]["reason"] = "assertion `left == right` failed · left: 0 · right: 4"
        md = fp.render_summary(fp.combine(plan_with([("tests::adds", None), ("tests::same", None)]), res))
        self.assertIn("✅ Fix bewiesen", md)
        self.assertIn("| `tests::adds` | 🟥→🟩 rot → grün | `` assertion `left == right` failed · left: 0 · right: 4 `` |", md)
        self.assertIn("| `tests::same` | 🟩→🟩 grün → grün (beweist den Fix nicht) |  |", md)


CASES = "girocrab-core/tests/bankdata"
STORE_BUG = ("pub fn read(s: &str) -> i64 { s.parse().expect(\"unreadable case\") }\n"
             "pub fn store(x: i64) -> i64 { if x > 5 { x } else { x + 1 } }\n")
STORE_FIXED = STORE_BUG.replace("{ if x > 5 { x } else { x + 1 } }", "{ x + 1 }")
# Same path, test name, update switch and message as the real runner.
BANKDATA_RUNNER = '''
use std::{fs, path::{Path, PathBuf}};
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    if dir.join("case.json").is_file() { out.push(dir.to_path_buf()); }
    for e in fs::read_dir(dir).unwrap().flatten() { if e.path().is_dir() { walk(&e.path(), out); } }
}
#[test]
fn bank_data_fixtures_match_their_golden_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bankdata");
    let (mut dirs, mut failed) = (Vec::new(), Vec::new());
    walk(&root, &mut dirs);
    for dir in dirs {
        let actual = crate::store::store(crate::store::read(&fs::read_to_string(dir.join("case.json")).unwrap()));
        if std::env::var("BANKDATA_UPDATE").is_ok() {
            fs::write(dir.join("expected.json"), format!("{actual} updated")).unwrap();
        } else if fs::read_to_string(dir.join("expected.json")).unwrap() != actual.to_string() {
            failed.push(dir.strip_prefix(&root).unwrap().display().to_string());
        }
    }
    assert!(failed.is_empty(), "bank data fixtures differ from expected.json: {failed:?}; if intended, …");
}
'''


class BankData(unittest.TestCase):
    def test_only_files_of_a_case_count(self):
        def cases(*rows):
            return fp.bankdata_cases([(s, p, p) for s, p in rows])
        self.assertEqual(cases(("A", f"{CASES}/bank/b/case.json"), ("M", f"{CASES}/bank/b/expected.json"),
                               ("R", f"{CASES}/standard/abruf/a/expected.json")), ["bank/b", "standard/abruf/a"])
        self.assertEqual(cases(("A", f"{CASES}/bank/new.v2/case.json"), ("A", f"{CASES}/bank/zwei Konten/case.json")),
                         ["bank/new.v2", "bank/zwei Konten"])
        self.assertEqual(cases(("D", f"{CASES}/bank/b/case.json"), ("M", f"{CASES}/README.md"),
                               ("A", f"{CASES}/bank/b/raw.txt"), ("A", f"{CASES}/bank/./b/case.json"), ("A", f"{CASES}/../../src/x/case.json"),
                               ("A", "other/girocrab-core/tests/bankdata/bank/b/case.json")), [])

    def test_only_new_content_of_an_existing_golden_file_is_a_rewrite(self):
        class Side:
            def __init__(self, text):
                self.read = text.get
        def e(case):
            return f"{CASES}/bank/{case}/expected.json"
        rows = [("M", e("m"), e("m")), ("A", e("new"), e("new")), ("R", e("same2"), e("same")),
                ("R", e("moved2"), e("moved")), ("D", e("gone"), e("gone")),
                ("R", f"{CASES}/bank/split2/case.json", f"{CASES}/bank/split/case.json"),
                ("A", e("split2"), e("split2")), ("D", e("split"), e("split")),
                ("M", f"{CASES}/bank/input/case.json", f"{CASES}/bank/input/case.json")]
        base = Side({e("m"): "1", e("same"): "1", e("moved"): "1", e("gone"): "1", e("split"): "1"})
        head = Side({e("m"): "2", e("new"): "1", e("same2"): "1", e("moved2"): "2", e("split2"): "long"})
        self.assertEqual(fp.bankdata_rewritten(rows, base, head), ["bank/m", "bank/moved2", "bank/split2"])

    def test_a_renamed_case_is_named_when_git_pairs_its_input_with_another_new_case(self):
        class Side:
            def __init__(self, **cases):
                self.read = {f"{CASES}/bank/{c}/{f}.json": text for c, texts in cases.items()
                             for f, text in zip(("case", "expected"), texts)}.get
        def p(case, file):
            return f"{CASES}/bank/{case}/{file}.json"
        rows = [("R", p("new", "case"), p("old", "case")), ("A", p("renamed", "case"), p("renamed", "case")),
                ("A", p("pure", "case"), p("pure", "case")), ("A", p("other", "case"), p("other", "case")),
                ("D", p("old", "expected"), p("old", "expected"))]
        rows += [("A", p(c, "expected"), p(c, "expected")) for c in ("new", "renamed", "pure", "other")]
        base = Side(old=("X", "2"))
        head = Side(new=("X", "3"), renamed=("X", "3"), pure=("X", "2"), other=("Y", "3"))
        # "other" may be "old" with an edited input, "pure" is a copy with the old result
        self.assertEqual(fp.bankdata_rewritten(rows, base, head), ["bank/new", "bank/other", "bank/renamed"])

    def test_a_new_case_next_to_a_deleted_one_with_another_input_is_named(self):
        class Side:
            def __init__(self, files):
                self.read = files.get
        def p(case, file):
            return f"{CASES}/bank/{case}/{file}.json"
        rows = [(s, p(c, f), p(c, f)) for s, c in (("D", "old"), ("A", "moved"), ("A", "same")) for f in ("case", "expected")]
        base = Side({p("old", "case"): "X", p("old", "expected"): "2"})
        head = Side({p("moved", "case"): "X2", p("moved", "expected"): "3", p("same", "case"): "X3", p("same", "expected"): "2"})
        self.assertEqual(fp.bankdata_rewritten(rows, base, head), ["bank/moved"])
        self.assertEqual(fp.bankdata_rewritten(rows[2:], base, head), [], "nothing deleted: only new cases")

    def test_plan_stops_at_a_folder_name_the_runner_would_escape(self):
        def rows(name, status="A"):
            return [(status, f"{CASES}/bank/{name}/case.json", "")]
        for name in ("a\u115fb", 'a"b', "a\\b", "a\tb", "a\nb", "a];b"):
            with self.assertRaisesRegex(RuntimeError, "please rename"):
                fp.check_bankdata_names(rows(name))
            fp.check_bankdata_names(rows(name, "D"))
        fp.check_bankdata_names(rows("Zwei Konten für März.v2"))

    def test_every_case_in_the_repo_has_a_name_fix_proof_can_match(self):
        root = pathlib.Path(__file__).resolve().parent.parent
        found = [f.relative_to(root).as_posix() for f in (root / CASES).rglob("case.json")]
        self.assertTrue(found)
        self.assertEqual([f for f in found if not fp.BANKDATA_CASE_RE.match(f)], [])
        for name in ("a];b", "a\tb", 'a"b', "a`b", "a\u115fb"):
            self.assertIsNone(fp.BANKDATA_CASE_RE.match(f"{CASES}/bank/{name}/case.json"))

    def test_only_a_difference_in_a_changed_case_counts(self):
        name = fp.BANKDATA_RUNNER["path"]
        msg = 'bank data fixtures differ from expected.json: ["a/one", "a/two"]; if intended, …\n'
        out = f"---- {name} stdout ----\n\nthread '{name}' panicked at x.rs:1:2:\n{msg}\nfailures:\n    {name}\n"
        self.assertTrue(fp.bankdata_differs(out, ["a/two"]))
        self.assertFalse(fp.bankdata_differs(out, ["a/tw"]))
        self.assertFalse(fp.bankdata_differs(out.replace(msg, 'unknown connector "neu"\n'), ["a/two"]))
        # The same text elsewhere in the log is not the runner's result.
        other = f"---- {name} stdout ----\n\nthread '{name}' panicked at x.rs:1:2:\nunreadable\n\n"
        self.assertFalse(fp.bankdata_differs(msg + other + out.replace(name, "other::test"), ["a/two"]))
        self.assertFalse(fp.bankdata_differs(other.replace("\n\nthread", f"\n{msg}\nthread"), ["a/two"]))

    def test_the_real_runner_has_the_name_and_message_fix_proof_looks_for(self):
        root = pathlib.Path(__file__).resolve().parent.parent
        src = (root / fp.BANKDATA_RUNNER["file"]).read_text(encoding="utf-8")
        self.assertIn(fp.BANKDATA_RUNNER["path"].rsplit("::", 1)[1], fp.rust_tests_in(src))
        self.assertIn('"bank data fixtures differ from expected.json: {failed:?}; ', src)
        self.assertIn('"--- {name}/expected.json\\n+++ actual\\n{}"', src)

    def test_the_stored_log_names_a_differing_case_without_its_data(self):
        printed = '--- bank/a/expected.json\n+++ actual\n{\n  "bookings": [\n    {\n      "purpose": "Miete"\n    }\n  ]\n}\n'
        with tempfile.TemporaryDirectory() as d:
            path = pathlib.Path(d) / "run.log"
            rc, text = fp.run_logged(["printf", "%s", printed + printed.replace("bank/a", "bank/b") + "test x ... FAILED\n"],
                                     d, None, path, 30)
            stored = path.read_text(encoding="utf-8")
        self.assertEqual((rc, stored), (0, text))
        for kept in ("--- bank/a/expected.json", "--- bank/b/expected.json", "\ntest x ... FAILED\n", "exit=0"):
            self.assertIn(kept, stored.partition("(cwd:")[2])
        self.assertNotIn("Miete", stored.partition("(cwd:")[2])

    def test_the_stored_log_leaves_out_data_cut_off_by_the_timeout(self):
        script = r'''printf -- '--- bank/a/expected.json\n+++ actual\n{\n  "purpose": "Mi""ete'; exec sleep 60'''
        with tempfile.TemporaryDirectory() as d:
            path = pathlib.Path(d) / "run.log"
            rc, text = fp.run_logged(["sh", "-c", script], d, None, path, 1)
            stored = path.read_text(encoding="utf-8")
        self.assertEqual((rc, stored), (None, text))
        for kept in ("\n--- bank/a/expected.json\n", "\n[fix-proof] exit=None"):
            self.assertIn(kept, stored.partition("(cwd:")[2])
        self.assertNotIn('"purpose"', stored.partition("(cwd:")[2])


@unittest.skipUnless(shutil.which("cargo") and shutil.which("git"), "needs cargo and git")
class EndToEnd(unittest.TestCase):
    """A real red -> green proof on a throwaway cargo workspace (offline, no dependencies)."""

    @classmethod
    def setUpClass(cls):
        cls.tmp = pathlib.Path(tempfile.mkdtemp(prefix="fix-proof-e2e-"))
        cls.addClassCleanup(shutil.rmtree, cls.tmp, True)
        previous = os.environ.get("CARGO_TARGET_DIR")
        cls.addClassCleanup(lambda: os.environ.pop("CARGO_TARGET_DIR", None) if previous is None
                            else os.environ.update(CARGO_TARGET_DIR=previous))
        cls.repo = cls.tmp / "repo"
        cls.repo.mkdir()
        cls.env = dict(os.environ, CARGO_TARGET_DIR=str(cls.tmp / "target"), GIT_AUTHOR_NAME="t",
                       GIT_AUTHOR_EMAIL="t@example.invalid", GIT_COMMITTER_NAME="t",
                       GIT_COMMITTER_EMAIL="t@example.invalid", CARGO_NET_OFFLINE="true")
        os.environ["CARGO_TARGET_DIR"] = cls.env["CARGO_TARGET_DIR"]
        cls.write({
            "Cargo.toml": '[workspace]\nmembers = ["calc"]\nresolver = "2"\n',
            ".gitignore": "Cargo.lock\n",
            "calc/Cargo.toml": '[package]\nname = "calc"\nversion = "0.1.0"\nedition = "2021"\n',
            "calc/src/lib.rs": textwrap.dedent('''
                pub fn add(a: i32, b: i32) -> i32 { a - b }
                pub fn double(a: i32) -> i32 { a * 2 }
                #[cfg(test)]
                mod tests {
                    use super::*;
                    #[test]
                    fn zero() { assert_eq!(add(0, 0), 0); }
                }
            '''),
            "calc/tests/it.rs": "#[test]\nfn doubles() { assert_eq!(calc::double(2), 4); }\n",
        })
        cls.git("init", "-q", "-b", "main")
        cls.git("add", "-A")
        cls.git("commit", "-q", "-m", "base")
        cls.write({
            "calc/src/lib.rs": textwrap.dedent('''
                pub fn add(a: i32, b: i32) -> i32 { a + b }
                pub fn double(a: i32) -> i32 { a * 2 }
                pub fn triple(a: i32) -> i32 { a * 3 }
                #[cfg(test)]
                mod tests {
                    use super::*;
                    #[test]
                    fn zero() { assert_eq!(add(0, 0), 0); }
                    #[test]
                    fn adds() { assert_eq!(add(2, 2), 4); }
                    #[test]
                    fn doubles_too() { assert_eq!(double(3), 6); }
                    #[test]
                    fn triples() { assert_eq!(triple(1), 3); }
                }
            '''),
            "calc/tests/it.rs": "#[test]\nfn doubles() { assert_eq!(calc::double(2), 4); }\n"
                                "#[test]\nfn adds_from_outside() { assert_eq!(calc::add(1, 1), 2); }\n",
        })
        cls.git("add", "-A")
        cls.git("commit", "-q", "-m", "fix: add adds")
        cls.base = cls.git("rev-parse", "HEAD~1").strip()
        cls.head = cls.git("rev-parse", "HEAD").strip()

    @classmethod
    def write(cls, files):
        for rel, text in files.items():
            p = cls.repo / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text, encoding="utf-8")

    @classmethod
    def git(cls, *args):
        return subprocess.run(["git", "-C", str(cls.repo), *args], check=True, capture_output=True,
                              text=True, env=cls.env).stdout

    def test_red_before_green_after(self):
        plan = fp.build_plan(self.repo, self.base, self.head, "fix: add adds", "")
        self.assertTrue(plan["is_fix"])
        self.assertEqual(sorted(t["path"] for t in plan["tests"]),
                         ["adds_from_outside", "tests::adds", "tests::doubles_too", "tests::triples"])
        logs = self.tmp / "logs"
        logs.mkdir(exist_ok=True)
        res = fp.run_rust(plan, self.repo, logs, timeout=600, log=lambda *_: None)
        status = {t["path"]: t["status"] for t in res["tests"]}
        # the base build fails (triple() is new), so nothing can be red there on its own ...
        self.assertEqual(status["tests::triples"], "proven_build")
        self.assertEqual(status["tests::adds"], "proven_build")
        self.assertEqual(status["adds_from_outside"], "proven")      # integration test: compiled alone
        reason = {t["path"]: t["reason"] for t in res["tests"]}["adds_from_outside"]
        self.assertEqual(reason, "assertion `left == right` failed · left: 0 · right: 2")
        self.assertEqual(json.loads(json.dumps(res))["status"], "ran")
        s = fp.combine(plan, [res])
        self.assertEqual(s["verdict"], "proven")
        self.assertFalse(fp.fails(s))
        # the worktree is gone and the repository is untouched
        self.assertEqual(self.git("worktree", "list").count("\n"), 1)
        self.assertEqual(self.git("status", "--porcelain"), "")

    def test_assertion_red_without_new_api(self):
        """Same fix without the new function: the unit test itself must be red on the base."""
        self.git("checkout", "-q", "-b", "lean", self.base)
        self.addCleanup(self.git, "checkout", "-q", "main")
        self.write({"calc/src/lib.rs": (self.repo / "calc/src/lib.rs").read_text().replace("a - b", "a + b").replace(
            "#[test]\n    fn zero()", "#[test]\n    fn adds() { assert_eq!(add(2, 2), 4); }\n    #[test]\n    fn same() { assert_eq!(double(1), 2); }\n    #[test]\n    fn zero()")})
        self.git("commit", "-qam", "fix: add adds (lean)")
        head = self.git("rev-parse", "HEAD").strip()
        plan = fp.build_plan(self.repo, self.base, head, "fix: add adds", "")
        logs = self.tmp / "logs-lean"
        logs.mkdir(exist_ok=True)
        res = fp.run_rust(plan, self.repo, logs, timeout=600, log=lambda *_: None)
        status = {t["path"]: t["status"] for t in res["tests"]}
        self.assertEqual(status, {"tests::adds": "proven", "tests::same": "not_red"})

    def test_fix_in_a_binary_target(self):
        """A test in src/bin/<name>.rs runs with `--bin <name>`, and its result reaches the verdict."""
        self.git("checkout", "-q", "-b", "probe", self.base)
        self.addCleanup(self.git, "checkout", "-q", "main")
        main = 'fn main() { println!("{}", half(4)); }\n'
        self.write({"calc/src/bin/probe.rs": "fn half(a: i32) -> i32 { a * 2 }\n" + main})
        self.git("add", "-A")
        self.git("commit", "-qm", "feat: probe")
        base = self.git("rev-parse", "HEAD").strip()
        self.write({"calc/src/bin/probe.rs": "fn half(a: i32) -> i32 { a / 2 }\n" + main +
                    "#[cfg(test)]\nmod tests {\n    #[test]\n    fn halves() { assert_eq!(super::half(4), 2); }\n}\n"})
        self.git("commit", "-qam", "fix: probe halves")
        plan = fp.build_plan(self.repo, base, self.git("rev-parse", "HEAD").strip(), "fix: probe halves", "")
        self.assertEqual([(t["target"], t["path"]) for t in plan["tests"]], [("bin:probe", "tests::halves")])
        logs = self.tmp / "logs-bin"
        logs.mkdir(exist_ok=True)
        res = fp.run_rust(plan, self.repo, logs, timeout=600, log=lambda *_: None)
        self.assertEqual({t["path"]: t["status"] for t in res["tests"]}, {"tests::halves": "proven"})

    def test_non_compiling_test_file_does_not_hide_a_real_proof(self):
        """One test file needs the new API (base cannot compile it), another proves the fix with
        an assertion: the first is taken back and counts as weak, the second stays a real proof."""
        self.git("checkout", "-q", "-b", "mixed", self.base)
        self.addCleanup(self.git, "checkout", "-q", "main")
        lib = (self.repo / "calc/src/lib.rs").read_text()
        self.write({"calc/src/lib.rs": lib.replace("#[cfg(test)]\nmod tests {", "#[cfg(test)]\nmod checks;\n#[cfg(test)]\nmod tests {")})
        self.write({"calc/src/checks.rs": "#[test]\nfn old_check() { assert_eq!(super::double(1), 2); }\n"})
        self.git("add", "-A")
        self.git("commit", "-qm", "test: checks module")
        base = self.git("rev-parse", "HEAD").strip()
        fixed = (self.repo / "calc/src/lib.rs").read_text().replace("a - b", "a + b").replace(
            "pub fn double", "pub fn triple(a: i32) -> i32 { a * 3 }\npub fn double").replace(
            "#[test]\n    fn zero()", "#[test]\n    fn triples() { assert_eq!(triple(1), 3); }\n    #[test]\n    fn zero()").replace(
            "fn zero() { assert_eq!(add(0, 0), 0); }", "fn zero() { assert_eq!(add(0, 0), 0); assert_eq!(add(2, 3), 5); }")
        self.write({"calc/src/lib.rs": fixed,
                    "calc/src/checks.rs": "#[test]\nfn old_check() { assert_eq!(super::double(1), 2); }\n"
                                          "#[test]\nfn adds() { assert_eq!(super::add(2, 2), 4); }\n"})
        self.git("commit", "-qam", "fix: add adds, plus triple")
        head = self.git("rev-parse", "HEAD").strip()
        plan = fp.build_plan(self.repo, base, head, "fix: add adds", "")
        logs = self.tmp / "logs-mixed"
        logs.mkdir(exist_ok=True)
        res = fp.run_rust(plan, self.repo, logs, timeout=600, log=lambda *_: None)
        status = {t["path"]: t["status"] for t in res["tests"]}
        # lib.rs is taken back, so its tests ran in their base version: weak, never judged by the old
        # `zero` (which passes on the base and would read as "not red")
        self.assertEqual(status, {"checks::adds": "proven", "tests::triples": "proven_build",
                                  "tests::zero": "proven_build"})
        self.assertEqual(res["reverted"], ["calc/src/lib.rs"])

    def test_paths_with_unusual_characters_reach_the_plan_unquoted(self):
        self.git("checkout", "-q", "-b", "names", self.head)
        self.addCleanup(self.git, "checkout", "-q", "main")
        self.write({"calc/tests/fixtures/Überweisung café.csv": "a;b\n"})
        self.git("add", "-A")
        self.git("commit", "-qm", "test: fixture")
        head = self.git("rev-parse", "HEAD").strip()
        self.assertEqual(fp.changed_files(self.repo, self.head, head),
                         [("A", "calc/tests/fixtures/Überweisung café.csv", "calc/tests/fixtures/Überweisung café.csv")])

    def test_production_files_in_plan(self):
        plan = fp.build_plan(self.repo, self.base, self.head, "fix: add adds", "")
        self.assertEqual(plan["production"], ["calc/src/lib.rs"])

    def test_no_cargo_run_for_a_pr_that_is_not_a_fix(self):
        plan = fp.build_plan(self.repo, self.base, self.head, "feat: triple", "")
        res = fp.run_rust(plan, self.repo, self.tmp, timeout=600, log=lambda *_: None)
        self.assertEqual((res["status"], res["runs"]), ("not_fix", []))
        self.assertEqual(fp.combine(plan, [res])["verdict"], "not_applicable")

    def test_fix_that_changes_no_production_code_is_not_judged(self):
        """Only tests, docs and files outside the workspace crates change: no cargo run, no red."""
        self.git("checkout", "-q", "-b", "tests-only", self.head)
        self.addCleanup(self.git, "checkout", "-q", "main")
        lib = (self.repo / "calc/src/lib.rs").read_text()
        self.write({"calc/src/lib.rs": lib.replace("fn zero() { assert_eq!(add(0, 0), 0); }",
                                                   "fn zero() { assert_eq!(add(0, 1), 1); }  // clearer"),
                    "calc/tests/it.rs": (self.repo / "calc/tests/it.rs").read_text() + "#[test]\nfn more() {}\n",
                    "calc/README.md": "notes\n",
                    "App/View.swift": "// a Swift fix\n"})
        self.git("add", "-A")
        self.git("commit", "-qm", "fix: flaky test and a Swift view")
        head = self.git("rev-parse", "HEAD").strip()
        plan = fp.build_plan(self.repo, self.head, head, "fix: flaky test and a Swift view", "")
        self.assertEqual(plan["production"], [])
        self.assertEqual(sorted(t["path"] for t in plan["tests"]), ["more", "tests::zero"])
        res = fp.run_rust(plan, self.repo, self.tmp, timeout=600, log=lambda *_: None)
        self.assertEqual((res["status"], res["runs"]), ("no_production", []))
        s = fp.combine(plan, [res])
        self.assertEqual(s["verdict"], "not_covered")
        self.assertFalse(fp.fails(s))

    def bankdata(self, branch, files, remove=(), title="fix: store"):
        """A small stand-in for girocrab-core and its fixture runner: the vault content is one number.
        -> (plan, results) of a PR that writes `files` and deletes `remove`."""
        self.git("checkout", "-q", "-b", branch, self.base)
        self.addCleanup(self.git, "checkout", "-q", "main")
        self.write({
            "Cargo.toml": '[workspace]\nmembers = ["calc", "girocrab-core"]\nresolver = "2"\n',
            "girocrab-core/Cargo.toml": '[package]\nname = "girocrab-core"\nversion = "0.1.0"\nedition = "2021"\n',
            "girocrab-core/src/lib.rs": "pub mod connectors;\npub mod store;\n",
            "girocrab-core/src/store.rs": STORE_BUG,
            "girocrab-core/src/connectors/mod.rs": "#[cfg(test)]\nmod tests;\n",
            "girocrab-core/src/connectors/tests/mod.rs": "mod bankdata;\n",
            "girocrab-core/src/connectors/tests/bankdata.rs": BANKDATA_RUNNER,
            f"{CASES}/bank/old/case.json": "1", f"{CASES}/bank/old/expected.json": "2",
        })
        fp.workspace_members.cache_clear()  # this branch has one member more
        self.addCleanup(fp.workspace_members.cache_clear)
        self.git("add", "-A")
        self.git("commit", "-qm", "base with fixtures")
        base = self.git("rev-parse", "HEAD").strip()
        for path in remove:
            self.git("rm", "-q", path)
        self.write(files)
        self.git("add", "-A")
        self.git("commit", "-qm", title)
        plan = fp.build_plan(self.repo, base, self.git("rev-parse", "HEAD").strip(), title, "")
        logs = self.tmp / f"logs-{branch}"
        logs.mkdir()
        return plan, fp.run_rust(plan, self.repo, logs, timeout=600, log=lambda *_: None)

    def test_changed_fixture_proves_a_fix(self):
        """New and renamed cases are replayed on the base; BANKDATA_UPDATE must not reach the runner."""
        os.environ["BANKDATA_UPDATE"] = "1"
        self.addCleanup(os.environ.pop, "BANKDATA_UPDATE", None)
        plan, res = self.bankdata("bd-proven", {
            "girocrab-core/src/store.rs": STORE_FIXED,
            f"{CASES}/bank/renamed/case.json": "1", f"{CASES}/bank/renamed/expected.json": "2",
            f"{CASES}/standard/abruf/new/case.json": "10", f"{CASES}/standard/abruf/new/expected.json": "11",
        }, remove=[f"{CASES}/bank/old/case.json", f"{CASES}/bank/old/expected.json"])
        self.assertEqual([t["cases"] for t in plan["tests"]], [["bank/renamed", "standard/abruf/new"]])
        self.assertEqual([t["status"] for t in res["tests"]], ["proven"])
        self.assertIn('["standard/abruf/new"]', res["tests"][0]["reason"])  # not the renamed case
        s = fp.combine(plan, [res])
        # a pure rename changes no result; the new case could be the old one, moved and edited
        self.assertEqual((s["verdict"], s["rewritten_cases"]), ("proven", ["standard/abruf/new"]))
        self.assertEqual(self.git("status", "--porcelain"), "")  # golden files untouched

    def test_same_test_path_in_another_crate_does_not_replace_the_runner(self):
        plan, res = self.bankdata("bd-twin", {
            "girocrab-core/src/store.rs": STORE_FIXED,
            f"{CASES}/bank/new.v2/case.json": "10", f"{CASES}/bank/new.v2/expected.json": "11",
            "calc/src/lib.rs": "#[cfg(test)]\nmod connectors;\n",
            "calc/src/connectors/mod.rs": "mod tests;\n", "calc/src/connectors/tests/mod.rs": "mod bankdata;\n",
            "calc/src/connectors/tests/bankdata.rs":
                "#[test]\nfn bank_data_fixtures_match_their_golden_files() {}\n"})
        self.assertEqual({t["package"]: t.get("cases") for t in plan["tests"]},
                         {"calc": None, "girocrab-core": ["bank/new.v2"]})
        self.assertEqual({t["package"]: t["status"] for t in res["tests"]}["girocrab-core"], "proven")

    def test_fixture_the_base_cannot_read_is_no_proof(self):
        plan, res = self.bankdata("bd-error", {
            "girocrab-core/src/store.rs": STORE_FIXED.replace("s.parse()", 's.trim_start_matches("new:").parse()'),
            f"{CASES}/bank/new/case.json": "new:10", f"{CASES}/bank/new/expected.json": "11"})
        self.assertEqual([t["status"] for t in res["tests"]], ["base_error"])
        s = fp.combine(plan, [res])
        self.assertEqual(s["verdict"], "base_error")
        self.assertTrue(fp.fails(s))
        md = fp.render_summary(s)
        self.assertIn("unreadable case", md)
        self.assertNotIn("nicht gelaufen", md)
        self.assertNotIn("Bestehendes Ergebnis geändert", md)  # a new case only

    def test_fixture_result_rewritten_by_the_fix_is_named_for_review(self):
        plan, res = self.bankdata("bd-rewritten", {
            "girocrab-core/src/store.rs": STORE_BUG.replace("x + 1 }", "x + 2 }"),
            f"{CASES}/bank/old/expected.json": "3"})
        s = fp.combine(plan, [res])
        self.assertEqual((s["verdict"], s["rewritten_cases"]), ("proven", ["bank/old"]))
        self.assertIn("Bestehendes Ergebnis geändert: `bank/old`", fp.render_summary(s))

    def test_moved_and_edited_case_is_named_when_git_takes_its_copy_for_the_rename(self):
        plan, res = self.bankdata("bd-copy", {
            "girocrab-core/src/store.rs": STORE_FIXED,
            f"{CASES}/bank/moved/case.json": "10", f"{CASES}/bank/moved/expected.json": "11",
            f"{CASES}/bank/new/case.json": "1", f"{CASES}/bank/new/expected.json": "2",
        }, remove=[f"{CASES}/bank/old/case.json", f"{CASES}/bank/old/expected.json"])
        self.assertIn(["R", f"{CASES}/bank/new/case.json", f"{CASES}/bank/old/case.json"], plan["changed"])
        self.assertIn('["bank/moved"]', res["tests"][0]["reason"])  # the unchanged copy proves nothing
        s = fp.combine(plan, [res])
        self.assertEqual((s["verdict"], s["rewritten_cases"]), ("proven", ["bank/moved"]))

    def test_unchanged_copy_of_a_case_is_no_proof(self):
        plan, res = self.bankdata("bd-same", {
            "girocrab-core/src/store.rs": STORE_FIXED,
            f"{CASES}/bank/copy/case.json": "1", f"{CASES}/bank/copy/expected.json": "2"})
        self.assertEqual([(t["cases"], t["status"]) for t in res["tests"]], [(["bank/copy"], "not_red")])
        self.assertTrue(fp.fails(fp.combine(plan, [res])))

    def test_fixture_that_is_green_without_the_fix_is_no_proof(self):
        plan, res = self.bankdata("bd-green", {
            "girocrab-core/src/store.rs": STORE_FIXED,
            f"{CASES}/bank/new/case.json": "3", f"{CASES}/bank/new/expected.json": "4"})
        self.assertEqual([t["status"] for t in res["tests"]], ["not_red"])
        self.assertTrue(fp.fails(fp.combine(plan, [res])))

    def test_golden_file_that_does_not_match_the_fix_fails(self):
        plan, res = self.bankdata("bd-head", {
            "girocrab-core/src/store.rs": STORE_FIXED,
            f"{CASES}/bank/new/case.json": "10", f"{CASES}/bank/new/expected.json": "99"})
        self.assertEqual([t["status"] for t in res["tests"]], ["head_failed"])
        self.assertTrue(fp.fails(fp.combine(plan, [res])))

    def test_fixture_without_production_change_is_not_judged(self):
        plan, res = self.bankdata("bd-only", {f"{CASES}/bank/old/expected.json": "3"})
        self.assertEqual((res["status"], res["runs"]), ("no_production", []))
        self.assertEqual(fp.combine(plan, [res])["verdict"], "not_covered")

    def test_deleted_fixture_is_no_test(self):
        plan, res = self.bankdata("bd-deleted", {"girocrab-core/src/store.rs": STORE_FIXED},
                                  remove=[f"{CASES}/bank/old/case.json", f"{CASES}/bank/old/expected.json"])
        self.assertEqual((plan["tests"], res["runs"]), ([], []))
        self.assertEqual(fp.combine(plan, [res])["verdict"], "missing")

    def test_fix_without_red_test_fails(self):
        self.git("checkout", "-q", "-b", "weak", self.base)
        self.addCleanup(self.git, "checkout", "-q", "main")
        self.write({"calc/src/lib.rs": (self.repo / "calc/src/lib.rs").read_text().replace("a - b", "a + b").replace(
            "#[test]\n    fn zero()", "#[test]\n    fn same() { assert_eq!(double(1), 2); }\n    #[test]\n    fn zero()")})
        self.git("commit", "-qam", "fix: claims a fix, proves nothing")
        head = self.git("rev-parse", "HEAD").strip()
        plan = fp.build_plan(self.repo, self.base, head, "fix: claims a fix", "")
        logs = self.tmp / "logs-weak"
        logs.mkdir(exist_ok=True)
        s = fp.combine(plan, [fp.run_rust(plan, self.repo, logs, timeout=600, log=lambda *_: None)])
        self.assertEqual(s["verdict"], "not_red")
        self.assertTrue(fp.fails(s))


if __name__ == "__main__":
    unittest.main()
