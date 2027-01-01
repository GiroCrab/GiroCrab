"""Exercise the iOS lint for names only the Mac has on a temporary source tree."""

import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().with_name("lint-ios-compat.sh")
MAC = """#if os(macOS)
enum ViewSets {
    static let activeKey = "x"
}
extension AppModel {
    func offersHeaderItem() -> Bool {
        let local = true
        return local
    }
    private var hidden: Bool { true }
    var isPending: Bool { true }
}
#else
let phoneOnly = 1
#endif
"""


class LintIosCompatTest(unittest.TestCase):
    def lint(self, test, source=MAC):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = {
                "GiroCrabApp/Sources/GiroCrabUI/A.swift": source,
                "GiroCrabApp/Tests/GiroCrabUITests/ATests.swift": test,
                "girocrab-core/src/models.rs": "pub struct Booking {\n    pub is_pending: bool,\n}\n",
            }
            for name, text in files.items():
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).write_text(text, encoding="utf-8")
            (root / "scripts").mkdir()
            script = root / "scripts" / SCRIPT.name
            shutil.copyfile(SCRIPT, script)
            return subprocess.run(["bash", script], capture_output=True, text=True)

    def test_mac_only_names(self):
        for test, line, name in (
            ("\nstore.removeObject(forKey: ViewSets.key)", 2, "ViewSets"),
            ("XCTAssertFalse(model.offersHeaderItem())", 1, "offersHeaderItem"),
            ("#if os(iOS)\nmodel.offersHeaderItem()\n#endif", 2, "offersHeaderItem"),
            ("#if os(macOS)\n#else\nmodel.offersHeaderItem()\n#endif", 3, "offersHeaderItem"),
            # a directive in a comment or text opens no branch, and the code after it counts
            ("/*\n#if os(macOS)\n*/\nmodel.offersHeaderItem()", 4, "offersHeaderItem"),
            ("/* a /* b */\n#if os(macOS)\n*/ model.offersHeaderItem()", 3, "offersHeaderItem"),
            ('let s = """\n#if os(macOS)\n"""\nmodel.offersHeaderItem()', 4, "offersHeaderItem"),
            ('let s = #"""\n"""\n#if os(macOS)\n"""#\nmodel.offersHeaderItem()', 5, "offersHeaderItem"),
            ('let s = """\n\\"""\n#if os(macOS)\n"""\nmodel.offersHeaderItem()', 5, "offersHeaderItem"),
            # these open no comment
            ('let s = "image/*"\nmodel.offersHeaderItem()', 2, "offersHeaderItem"),
            ('let s = "\\(a ? "image/*" : "")"\nmodel.offersHeaderItem()', 2, "offersHeaderItem"),
            ('let s = #"a" /*"#\nmodel.offersHeaderItem()', 2, "offersHeaderItem"),
            ("// /*\nmodel.offersHeaderItem()", 2, "offersHeaderItem"),
        ):
            with self.subTest(test=test):
                result = self.lint(test)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(f"ATests.swift:{line}: `{name}` ist nur auf dem Mac vorhanden", result.stderr)

    def test_allowed(self):
        for test in (
            "#if os(macOS)\nmodel.offersHeaderItem()\n#endif",
            "#if !os(macOS)\n#else\nmodel.offersHeaderItem()\n#endif",
            "// offersHeaderItem\nlet text = \"offersHeaderItem\"",
            "/* a\noffersHeaderItem /* b */\noffersHeaderItem */",
            'let s = """\noffersHeaderItem "offersHeaderItem"\n"""',
            'let s = #"""\n"""\noffersHeaderItem\n"""#',
            "#if os(macOS)\n/*\n#endif\n*/\nmodel.offersHeaderItem()\n#endif",
            "booking.isPending",  # the core has it too
            "func offersHeaderItem() {}\noffersHeaderItem()",
            "_ = local; _ = hidden; _ = phoneOnly",
        ):
            with self.subTest(test=test):
                result = self.lint(test)
                self.assertEqual(result.returncode, 0, result.stderr)

    def test_mac_only_api_in_the_app_still_fails(self):
        result = self.lint("", "NSWorkspace.shared.open(url)")
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("A.swift:1:", result.stderr)


if __name__ == "__main__":
    unittest.main()
