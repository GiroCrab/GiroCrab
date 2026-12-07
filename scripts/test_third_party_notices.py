"""Swift part of scripts/check-third-party-notices.sh (#2646): every `.package(...)` in
GiroCrabApp/Package.swift needs `exact:` and a notices row with that version, also when two
declarations share a line or one spans several lines."""

import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "check-third-party-notices.sh"
NOTICES = "| `Sparkle` | `2.10.1` | MIT |\n| `Other` | `1.2.3` | MIT |\n"


class SwiftPackagePins(unittest.TestCase):
    def check(self, packages: str) -> subprocess.CompletedProcess:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "scripts").mkdir()
            shutil.copy(SCRIPT, root / "scripts" / SCRIPT.name)
            (root / "GiroCrabApp").mkdir()
            (root / "GiroCrabApp" / "Package.swift").write_text(
                "// swift-tools-version:5.10\n"
                "// see https://example.org/.package(url: \"x/NotReal\", from: \"1.0\")\n"
                "let package = Package(\n    dependencies: [\n"
                '        .package(name: "Local", path: "../generated/Local"),\n'
                f"{packages}\n    ]\n)\n"
            )
            (root / "THIRD_PARTY_NOTICES.md").write_text(NOTICES)
            return subprocess.run(["bash", str(root / "scripts" / SCRIPT.name)],
                                  capture_output=True, text=True)

    def test_exact_pin_with_matching_row_passes(self):
        r = self.check('        .package(url: "https://github.com/sparkle-project/Sparkle", exact: "2.10.1"),')
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_version_differing_from_the_row_fails(self):
        r = self.check('        .package(url: "https://github.com/sparkle-project/Sparkle", exact: "2.11.0"),')
        self.assertEqual(r.returncode, 1)
        self.assertIn("Sparkle 2.11.0", r.stderr)

    def test_unlisted_package_before_sparkle_on_one_line_fails(self):
        r = self.check('        .package(url: "https://github.com/x/Unlisted.git", exact: "1.0.0"), '
                       '.package(url: "https://github.com/sparkle-project/Sparkle", exact: "2.10.1"),')
        self.assertEqual(r.returncode, 1)
        self.assertIn("Unlisted 1.0.0", r.stderr)
        self.assertNotIn("Sparkle", r.stderr)

    def test_multiline_declaration_without_exact_fails(self):
        r = self.check('        .package(\n            url: "https://github.com/sparkle-project/Sparkle",\n'
                       '            from: "2.10.1"\n        ),')
        self.assertEqual(r.returncode, 1)
        self.assertIn("Sparkle: pin it with exact:", r.stderr)

    def test_multiline_declaration_with_exact_passes(self):
        r = self.check('        .package(\n            url: "https://github.com/x/Other",\n'
                       '            exact: "1.2.3"\n        ),')
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_range_requirement_fails(self):
        r = self.check('        .package(url: "https://github.com/x/Other", .upToNextMajor(from: "1.2.3")),')
        self.assertEqual(r.returncode, 1)
        self.assertIn("Other: pin it with exact:", r.stderr)


if __name__ == "__main__":
    unittest.main()
