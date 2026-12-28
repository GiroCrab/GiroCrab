"""scripts/update-notice-versions.py: notices rows follow updates of their section's lock file
and leave to a human what needs a decision (another license, several candidates)."""

import importlib.util
import subprocess
import sys
import tempfile
import unittest
import urllib.error
from pathlib import Path
from unittest import mock

SCRIPT = Path(__file__).resolve().parent / "update-notice-versions.py"
spec = importlib.util.spec_from_file_location("update_notice_versions", SCRIPT)
unv = importlib.util.module_from_spec(spec)
spec.loader.exec_module(unv)


def lock(*packages: tuple[str, str]) -> str:
    return "version = 4\n\n" + "".join(
        f'[[package]]\nname = "{n}"\nversion = "{v}"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\n\n'
        for n, v in packages)


NOTICES = """# Third-Party Notices

## Core Direct Dependencies (`girocrab-core`)

| Crate | Version | License | Repository |
|---|---|---|---|
| **`rand`** (random numbers) | `0.10.4` | `MIT OR Apache-2.0` | [x](https://example.org) |
| **`tokio`** | `1.54.1` | `MIT` | [x](https://example.org) |
| **`serde`** | `1.0.230` | `MIT OR Apache-2.0` | [x](https://example.org) |
| **`tiny`** | `0.0.3` | `MIT` | [x](https://example.org) |
| **`twice`** | `2.1.0` | `MIT` | [x](https://example.org) |
| **`gone`** | `1.0.0` | `MIT` | [x](https://example.org) |
| **`toml_parser`** | `1.1.6+spec-1.1.0` | `MIT` | [x](https://example.org) |
| **`pre`** | `1.0.0` | `MIT` | [x](https://example.org) |

## Linux Direct Dependencies (`GiroCrabLinux`)

| **`cxx`** | `1.0.205` | `MIT OR Apache-2.0` | [x](https://example.org) |

### Linux Flatpak Bundle (`GiroCrabLinux/packaging/flatpak`)

| **`cxx`** (mentioned again) | `1.0.205` | `MIT` | [x](https://example.org) |

## Windows Direct Dependencies (`GiroCrabWindows`)

| **`tokio`** | `1.54.1` | `MIT` | [x](https://example.org) |

## Swift Packages (`GiroCrabApp`)

| **`tokio`** | `1.54.1` | `MIT` | [x](https://example.org) |

## Complete Transitive Dependency Tree

| `rand` | `0.9.5` | `MIT OR Apache-2.0` | [Repo](https://example.org) |
| `rand` | `0.10.4` | `MIT OR Apache-2.0` | [Repo](https://example.org) |
"""


class UpdateNoticeVersions(unittest.TestCase):
    def run_update(self, licenses={}):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "GiroCrabLinux").mkdir()
            (root / "GiroCrabWindows").mkdir()
            (root / "Cargo.lock").write_text(encoding="utf-8", data=lock(
                ("rand", "0.8.8"), ("rand", "0.9.5"), ("rand", "0.10.5"),
                ("tokio", "1.54.2"), ("serde", "1.1.0"), ("tiny", "0.0.4"),
                ("twice", "2.1.1"), ("twice", "2.1.2"),
                ("toml_parser", "1.1.7+spec-1.1.0"), ("pre", "1.0.1-rc.1")))
            (root / "GiroCrabLinux" / "Cargo.lock").write_text(encoding="utf-8", data=lock(("cxx", "1.0.206")))
            (root / "GiroCrabWindows" / "Cargo.lock").write_text(encoding="utf-8", data=lock(("tokio", "1.54.1")))
            (root / "THIRD_PARTY_NOTICES.md").write_text(NOTICES, encoding="utf-8")
            check = subprocess.run([sys.executable, "-I", str(SCRIPT), "--check", str(root)],
                                   capture_output=True, text=True)
            self.assertEqual(check.returncode, 1)
            self.assertIn("rand 0.10.4 (Cargo.lock: 0.10.5, 0.8.8, 0.9.5)", check.stderr)
            self.assertEqual(check.stderr.count("cxx"), 1, check.stderr)  # not the row under `###`
            self.assertEqual(check.stderr.count("tokio"), 1, check.stderr)  # not the Swift row
            self.assertEqual((root / "THIRD_PARTY_NOTICES.md").read_text(encoding="utf-8"), NOTICES)
            return unv.update(NOTICES, root, lambda name, version: licenses.get((name, version), "MIT"))

    def test_patch_update_follows_the_sections_lock_file(self):
        text, changed, _ = self.run_update()
        self.assertIn("| **`rand`** (random numbers) | `0.10.5` |", text)
        self.assertIn("| **`cxx`** | `1.0.206` |", text)
        # core lock has tokio 1.54.2, the Windows lock still 1.54.1
        core, windows = text.split("## Windows")[0], text.split("## Windows")[1].split("## Swift")[0]
        self.assertIn("| **`tokio`** | `1.54.2` |", core)
        self.assertIn("| **`tokio`** | `1.54.1` |", windows)
        self.assertIn("cxx 1.0.205 -> 1.0.206 (GiroCrabLinux/Cargo.lock)", changed)
        self.assertIn("| **`toml_parser`** | `1.1.7+spec-1.1.0` |", text)

    def test_transitive_rows_keep_each_series_apart(self):
        text, _, _ = self.run_update()
        tree = text.split("## Complete Transitive Dependency Tree")[1]
        self.assertIn("| `rand` | `0.9.5` |", tree)
        self.assertIn("| `rand` | `0.10.5` |", tree)

    def test_update_beyond_the_series_needs_the_same_license(self):
        text, changed, _ = self.run_update()
        self.assertIn("| **`serde`** | `1.1.0` |", text)
        self.assertIn("| **`tiny`** | `0.0.4` |", text)
        self.assertIn("serde 1.0.230 -> 1.1.0 (Cargo.lock)", changed)
        for other in ("GPL-3.0-only", None):  # changed, or crates.io did not answer
            text, _, unresolved = self.run_update({("serde", "1.1.0"): other})
            self.assertIn("| **`serde`** | `1.0.230` |", text)
            self.assertIn("serde 1.0.230 (Cargo.lock: 1.1.0)", unresolved)

    def test_what_needs_a_decision_is_left_for_a_human(self):
        text, _, unresolved = self.run_update()
        self.assertIn("| **`twice`** | `2.1.0` |", text)     # two candidates
        self.assertIn("| **`gone`** | `1.0.0` |", text)      # not in the lock file
        self.assertIn("| **`pre`** | `1.0.0` |", text)       # a pre-release is no patch
        self.assertEqual(len(unresolved), 3, unresolved)
        self.assertIn("gone 1.0.0 (Cargo.lock: missing)", unresolved)

    def test_two_rows_never_end_up_on_the_same_version(self):
        def update(old, versions):
            notices = "## Complete Transitive Dependency Tree\n\n" + "".join(
                f"| `syn` | `{v}` | `MIT` | [Repo](https://example.org) |\n" for v in old)
            with tempfile.TemporaryDirectory() as tmp:
                (Path(tmp) / "Cargo.lock").write_text(lock(*(("syn", v) for v in versions)), encoding="utf-8")
                text, _, unresolved = unv.update(notices, Path(tmp), lambda name, version: "MIT")
            return [m["version"] for _, m in unv.rows(text)], unresolved

        # syn 2 is gone, syn 3 gets a patch: the row of syn 2 must not follow to it
        self.assertEqual(update(["2.0.119", "3.0.10"], ["3.0.11"]),
                         (["2.0.119", "3.0.11"], ["syn 2.0.119 (Cargo.lock: 3.0.11)"]))
        self.assertEqual(update(["1.0.0", "2.0.0"], ["3.0.0"]),
                         (["3.0.0", "2.0.0"], ["syn 2.0.0 (Cargo.lock: 3.0.0)"]))

    def test_license_lookup(self):
        def look_up(version, **answer):
            with mock.patch.object(unv.urllib.request, "urlopen", **answer) as urlopen:
                return unv.crates_io_license("openssl-src", version), urlopen
        reply = mock.MagicMock()
        reply.__enter__.return_value.read.return_value = b'{"version": {"license": "MIT/Apache-2.0"}}'
        found, urlopen = look_up("400.1.0+4.1.0", return_value=reply)
        self.assertEqual(found, "MIT/Apache-2.0")
        self.assertTrue(urlopen.call_args[0][0].full_url.endswith("/openssl-src/400.1.0%2B4.1.0"))
        with mock.patch("sys.stderr"):
            self.assertIsNone(look_up("1.0.0", side_effect=urllib.error.URLError("offline"))[0])

    def test_sections_without_a_lock_file_stay_untouched(self):
        text, _, _ = self.run_update()
        self.assertIn("| **`cxx`** (mentioned again) | `1.0.205` |", text)
        swift = text.split("## Swift Packages")[1].split("## Complete")[0]
        self.assertIn("`1.54.1`", swift)


class RealNoticesFile(unittest.TestCase):
    def test_every_mapped_section_exists_in_the_notices(self):
        notices = (SCRIPT.parent.parent / "THIRD_PARTY_NOTICES.md").read_text(encoding="utf-8")
        headings = [l[3:] for l in notices.splitlines() if l.startswith("## ")]
        for section in unv.SECTION_LOCKS:
            self.assertTrue(any(h.startswith(section) for h in headings), section)

    def test_rows_of_the_notices_are_recognised(self):
        root = SCRIPT.parent.parent
        rows = sum(1 for l in (root / "THIRD_PARTY_NOTICES.md").read_text(encoding="utf-8").splitlines() if unv.ROW.match(l))
        self.assertGreater(rows, 300)  # direct crates + transitive tree
        self.assertEqual(unv.outdated((root / "THIRD_PARTY_NOTICES.md").read_text(encoding="utf-8"), root), [])


if __name__ == "__main__":
    unittest.main()
