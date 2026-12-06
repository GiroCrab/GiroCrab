#!/usr/bin/env python3
"""Tests for generate_macos_notes() in scripts/notarize.sh.

Only the function is extracted and run in a throw-away git repository:
no signing, notarization or upload is involved.
Run: python3 -I scripts/test_notarize_macos_notes.py
"""
import os
import re
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().with_name("notarize.sh")
GIT = [
    "git",
    "-c", "user.name=Test",
    "-c", "user.email=test@example.invalid",
    "-c", "commit.gpgsign=false",
    "-c", "tag.gpgsign=false",
]
ENV = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_SYSTEM": os.devnull}


def extract_function() -> str:
    src = SCRIPT.read_text(encoding="utf-8")
    m = re.search(r"^generate_macos_notes\(\) \{\n.*?^\}\n", src, re.S | re.M)
    if not m:
        raise AssertionError("generate_macos_notes not found in notarize.sh")
    return m.group(0)


def git(repo: Path, *args: str) -> None:
    subprocess.run(GIT + list(args), cwd=repo, env=ENV, check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def commit(repo: Path, subject: str, files: list[str]) -> None:
    for name in files:
        path = repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(subject + "\n", encoding="utf-8")
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "-m", subject)


def init_repo(path: Path) -> None:
    git(path, "init", "-q")


def run_notes(repo: Path, fn_dir: Path) -> str:
    fn_file = fn_dir / "fn.sh"
    fn_file.write_text(extract_function(), encoding="utf-8")
    res = subprocess.run(
        ["bash", "-c",
         'set -euo pipefail; source "$1"; generate_macos_notes "$2"',
         "bash", str(fn_file), "v9.9.9"],
        cwd=repo, env=ENV, capture_output=True, text=True, check=True,
    )
    return res.stdout


class MacosNotesTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls._tmp = tempfile.TemporaryDirectory()
        base = Path(cls._tmp.name)
        cls.fn_dir = base / "fn"
        cls.fn_dir.mkdir()
        repo = base / "repo"
        repo.mkdir()
        init_repo(repo)
        commit(repo, "chore: start", ["README.md"])
        git(repo, "tag", "v0.1.0")

        # > 64 KiB of paths (pipe buffer); Mac files sort first, so grep -q exits early.
        big = [f"GiroCrabApp/Sources/GiroCrabUI/Generated/File_{i:05d}_with_a_long_name_for_padding.swift"
               for i in range(3000)]
        commit(repo, "feat: grosse Mac-Liste", big)
        commit(repo, "FIX: Grossgeschrieben", ["GiroCrabApp/Sources/a.swift"])
        commit(repo, "fix(linux,macos): gemischt vorwaerts",
               ["GiroCrabLinux/a.rs", "GiroCrabApp/Sources/b.swift"])
        commit(repo, "fix(macos,linux): gemischt rueckwaerts",
               ["GiroCrabLinux/b.rs", "GiroCrabApp/Sources/c.swift"])
        commit(repo, "fix(linux): nur Linux-Scope", ["GiroCrabApp/Sources/d.swift"])
        commit(repo, "fix(linux, windows): nur fremde Scopes", ["GiroCrabApp/Sources/e.swift"])
        commit(repo, "fix: nur Linux-Dateien", ["GiroCrabLinux/c.rs"])
        commit(repo, "chore: kein fix", ["GiroCrabApp/Sources/f.swift"])
        cls.notes = run_notes(repo, cls.fn_dir)

    @classmethod
    def tearDownClass(cls):
        cls._tmp.cleanup()

    def test_large_file_list_is_kept(self):
        self.assertIn("feat: grosse Mac-Liste", self.notes)
        self.assertIn("#### ✨ Neue Funktionen", self.notes)

    def test_uppercase_fix_is_kept(self):
        self.assertIn("FIX: Grossgeschrieben", self.notes)
        self.assertIn("#### 🐛 Fehlerbehebungen", self.notes)

    def test_mixed_scope_order_is_kept(self):
        self.assertIn("fix(linux,macos): gemischt vorwaerts", self.notes)
        self.assertIn("fix(macos,linux): gemischt rueckwaerts", self.notes)

    def test_other_platform_only_scopes_are_skipped(self):
        self.assertNotIn("nur Linux-Scope", self.notes)
        self.assertNotIn("nur fremde Scopes", self.notes)

    def test_unscoped_commit_with_only_other_platform_files_is_skipped(self):
        self.assertNotIn("nur Linux-Dateien", self.notes)

    def test_non_release_prefix_is_ignored(self):
        self.assertNotIn("kein fix", self.notes)

    def test_root_commit_with_only_other_platform_files_is_skipped(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            repo = base / "repo"
            fn_dir = base / "fn"
            repo.mkdir()
            fn_dir.mkdir()
            init_repo(repo)
            commit(repo, "feat: nur Linux im Root-Commit", ["GiroCrabLinux/a.rs"])
            notes = run_notes(repo, fn_dir)
        self.assertNotIn("nur Linux im Root-Commit", notes)


if __name__ == "__main__":
    unittest.main()
