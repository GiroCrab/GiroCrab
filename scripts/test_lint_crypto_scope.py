"""Exercise the crypto scope lint on a temporary source tree."""

import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().with_name("lint-crypto-scope.sh")


class LintCryptoScopeTest(unittest.TestCase):
    def lint(self, source, file="vault.rs"):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "scripts").mkdir()
            script = root / "scripts" / SCRIPT.name
            shutil.copyfile(SCRIPT, script)
            fixture = root / "girocrab-core" / "src" / file
            fixture.parent.mkdir(parents=True)
            fixture.write_text(source, encoding="utf-8")
            return subprocess.run(["bash", script], capture_output=True, text=True)

    def test_prohibited_imports(self):
        for source, line, crate in (
            ('let url = "https://example.test"; rsa::key();', 1, "rsa"),
            ('let quote = \'"\'; des::key();', 1, "des"),
            ('let s = br##"a "# // text"##; sha1::digest();', 1, "sha1"),
            ("/* outer\n /* inner */ rsa::ignored();\n */ rsa::key();", 3, "rsa"),
            ("use /* note */ {sha1 as digest};", 1, "sha1"),
            ("use rsa::RsaPublicKey;", 1, "rsa"),
            ("fn f() { let _ = des::Des::default(); }", 1, "des"),
            ("use {std::fmt, rsa as r};\nuse r::RsaPublicKey;", 1, "rsa"),
            ("use ::{std::fmt,\n  {sha1 // legacy\n   as digest}};\nuse digest::Sha1;", 2, "sha1"),
            ("extern crate\n  des as cipher;\nuse cipher::Des;", 2, "des"),
        ):
            with self.subTest(source=source):
                result = self.lint(source)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(f"girocrab-core/src/vault.rs:{line}: `{crate}`", result.stderr)

    def test_unrelated_imports_and_existing_exceptions(self):
        for source, file in (
            ("use {crate::crypto::{rsa as r}, rsa_helper as rh};", "vault.rs"),
            ('let s = "quoted \\"rsa::key()\\" // des::key()";', "vault.rs"),
            ('let s = r#"rsa::key()\n/* des::key() */"#;', "vault.rs"),
            ("/* outer /* nested */ use sha1; */", "vault.rs"),
            ("// extern crate des as cipher;", "vault.rs"),
            ("use {sha1 as digest};", "connectors/fin4u.rs"),
            ("extern crate des as cipher;", "vault/tests.rs"),
        ):
            with self.subTest(source=source, file=file):
                result = self.lint(source, file)
                self.assertEqual(result.returncode, 0, result.stderr)
