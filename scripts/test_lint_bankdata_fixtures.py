"""Exercise the bank data fixture lint on a temporary fixture tree."""

import json
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().with_name("lint-bankdata-fixtures.sh")
REAL = "DE02120300000000202051"  # valid check digit, real bank code
TEST = "DE84999999990200000001"  # placeholder bank code 99999999
REPORT = "IBAN of a real bank (DE)"


def iban(country, bban):
    """IBAN with valid check digits."""
    digits = "".join(str(int(c, 36)) for c in bban + country + "00")
    return f"{country}{98 - int(digits) % 97:02d}{bban}"


def case(purpose="", iban=TEST, **extra):
    tx = {"account_ref": "a", "purpose": purpose, "counterparty_iban": iban}
    return {"connector": "fints", "description": "d", "fetches": [{"transactions": [tx]}], **extra}


class LintBankdataFixturesTest(unittest.TestCase):
    def lint(self, files):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "scripts").mkdir()
            script = root / "scripts" / SCRIPT.name
            shutil.copyfile(SCRIPT, script)
            base = root / "girocrab-core" / "tests" / "bankdata"
            (base / "README.md").parent.mkdir(parents=True)
            (base / "README.md").write_text(f"Example {REAL}", encoding="utf-8")
            for rel, content in files.items():
                path = base / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                text = content if isinstance(content, str) else json.dumps(content)
                path.write_text(text, encoding="utf-8")
            (root / ".gitignore").write_text(".DS_Store\n*.swp\n", encoding="utf-8")
            subprocess.run(["git", "init", "-q", root], check=True)
            return subprocess.run(["bash", script], capture_output=True, text=True)

    def assertFails(self, files, message):
        result = self.lint(files)
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn(message, result.stderr)
        return result

    def test_real_iban_fails_in_any_field_and_form(self):
        spaced = " ".join(REAL[i:i + 4] for i in range(0, len(REAL), 4))
        for content, field in (
            (case(iban=REAL), "counterparty_iban"),
            (case(purpose=f"SVWZ+Miete IBAN: {REAL}"), "purpose"),
            (case(purpose=f"IBAN {spaced} BIC BYLADEM1001"), "purpose"),
            (case(purpose=f"{REAL}EREF+1"), "purpose"),
            (case(purpose=f"{TEST} {REAL}"), "purpose"),
            (case(purpose=f"iban {REAL.lower()}"), "purpose"),
            (case(purpose=spaced.replace(" ", "\n", 2).replace(" ", "\t", 1)), "purpose"),
        ):
            with self.subTest(content=content):
                result = self.assertFails({"bank/c/case.json": content}, f"transactions[0].{field}: {REPORT}")
                self.assertNotIn(REAL[4:], result.stderr.replace(" ", ""))

    def test_real_iban_of_other_countries_fails(self):
        for value in (iban("LU", "0019400644750000"), iban("TR", "0006100519786457841326")):
            with self.subTest(iban=value):
                self.assertFails({"bank/c/case.json": case(iban=value)}, f"IBAN of a real bank ({value[:2]})")

    def test_expected_json_is_checked_too(self):
        self.assertFails(
            {"bank/c/case.json": case(), "bank/c/expected.json": {"accounts": [{"iban": REAL}]}},
            f"bank/c/expected.json.accounts[0].iban: {REPORT}",
        )

    def test_test_ibans_and_other_ids_pass(self):
        content = case(
            purpose="Example DE89370400440532013000, typo DE03120300000000202051, CRED DE98ZZZ09999999999",
            iban=TEST,
        )
        result = self.lint({"standard/x/c/case.json": content, "standard/x/c/expected.json": {}})
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_credential_keys_fail(self):
        for key in ("pin", "tan_media", "sessionId", "access_token", "Password"):
            with self.subTest(key=key):
                self.assertFails({"bank/c/expected.json": {"login": {key: "x"}}}, f"key `{key}` names credentials")

    def test_harmless_keys_pass(self):
        content = case(balances_unknown=[], end_to_end_id="NOTPROVIDED")
        content["fetches"][0]["accounts"] = [{"external_ref": "a", "account_number": "1", "balance_date": "2026-01-02"}]
        result = self.lint({"bank/c/case.json": content})
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_other_files_fail(self):
        self.assertFails({"bank/c/case.json": case(), "bank/c/response.txt": "HNHBK"}, "only case.json and expected.json")
        self.assertFails({"bank/c/case.json": "{"}, "not valid JSON")

    def test_files_ignored_by_git_pass(self):
        result = self.lint({"bank/c/case.json": case(), "bank/c/.DS_Store": "x", "bank/c/.case.json.swp": "x"})
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_hidden_files_not_ignored_fail(self):
        self.assertFails({"bank/c/case.json": case(), "bank/c/.raw": "HNHBK"}, "bank/c/.raw: only case.json")


if __name__ == "__main__":
    unittest.main()
