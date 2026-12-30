"""Tests for the full iPhone/iPad check (ios-release-check.yml) and for scripts/check-ios-release.sh, which
asks for it before a release. No network: `gh` is a stand-in.
python3 -m unittest scripts/test_ios_release_check.py"""
import json
import os
import re
import shutil
import subprocess
import tempfile
import textwrap
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RELEASE = ".github/workflows/ios-release-check.yml"
GATE = "scripts/check-ios-release.sh"
NOTARIZE = "scripts/notarize.sh"


def read(path):
    with open(os.path.join(ROOT, path), encoding="utf-8") as file:
        return file.read()


def job(name, text):
    """The lines of the job `name`."""
    lines = text.split(f"\n  {name}:\n", 1)[1].split("\n")
    end = next((i for i, line in enumerate(lines) if line.strip() and not line.startswith("    ")), len(lines))
    return "\n".join(lines[:end])


class ReleaseCheckTests(unittest.TestCase):
    """The answer of ios-release-check.yml (job `result`)."""
    SCRIPT = textwrap.dedent(job("result", read(RELEASE)).split("        run: |\n", 1)[1])

    def green(self, **env):
        base = {"PATH": os.environ["PATH"], "GITHUB_SHA": "abc", "GITHUB_STEP_SUMMARY": os.devnull, "PASSED": "",
                "TESTED": "abc", "NAVIGATION": "success", "PACKAGE": "success", "JOB": "success"}
        done = subprocess.run(["bash", "-e", "-c", self.SCRIPT], env=base | env, capture_output=True, text=True, check=False)
        self.assertIn("Commit: abc", done.stdout)
        return done.returncode == 0

    def test_only_two_passed_checks_on_this_commit_are_green(self):
        self.assertTrue(self.green())
        self.assertFalse(self.green(TESTED="def"))
        for check in ("NAVIGATION", "PACKAGE", "JOB"):
            for outcome in ("skipped", "cancelled", "failure", ""):
                self.assertFalse(self.green(**{check: outcome}), f"{check}={outcome}")

    def test_no_mac_at_all_is_red(self):
        self.assertFalse(self.green(TESTED="", NAVIGATION="", PACKAGE="", JOB="cancelled"))

    def test_a_commit_that_passed_before_stays_green(self):
        self.assertTrue(self.green(PASSED="https://example.invalid/1", TESTED="", NAVIGATION="", PACKAGE="", JOB="skipped"))

    def test_the_answer_comes_always_and_a_missing_mac_is_tried_again(self):
        self.assertIn("\n    if: always()\n", job("result", read(RELEASE)))
        rerun = read(".github/workflows/ci-rerun.yml")
        self.assertIn("workflows: [CI, macOS-Rust-Cache, iOS-Release-Check]", rerun)
        self.assertIn('and .name != "result"', rerun)

    def test_the_tests_cannot_stay_green_and_never_take_the_self_hosted_mac(self):
        tests = job("tests", read(RELEASE))
        self.assertNotIn("continue-on-error", tests)
        self.assertIn("\n    runs-on: macos-latest\n", tests)

    def test_it_runs_daily_and_by_hand_but_not_for_pull_requests(self):
        triggers = read(RELEASE).split("\non:\n", 1)[1].split("\npermissions:", 1)[0]
        self.assertEqual(re.findall(r"(?m)^  (\w+):", triggers), ["workflow_dispatch", "schedule"])
        self.assertNotIn("ui-nav-check.sh", read(".github/workflows/ci.yml"))


# Answers from files; a missing file is a failed request with the text of <file>.error. `--jq` is applied for real.
GH = r'''#!/bin/bash
echo "$*" >> "$FAKE/calls"
filter="${@: -1}"
case "$*" in
  "repo view"*) file=repo ;;
  api*/actions/workflows/ios-release-check.yml/runs?head_sha=*) file=runs ;;
  api*/branches-where-head*) file=branches ;;
  *) echo "unexpected: $*" >&2; exit 99 ;;
esac
[ -f "$FAKE/$file" ] || { cat "$FAKE/$file.error" >&2; exit 1; }
jq -r "$filter" "$FAKE/$file"
'''
PROJECT = "GiroCrabApp/Xcode/GiroCrab.xcodeproj/project.pbxproj"
OFFLINE = "error connecting to api.github.com"
UNKNOWN = "gh: No commit found for SHA: x (HTTP 422)"


class GateTests(unittest.TestCase):
    """scripts/check-ios-release.sh, in a throw-away repository."""

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.repo, self.fake = f"{temp.name}/repo", f"{temp.name}/fake"
        for folder in (f"{self.repo}/scripts", f"{self.repo}/GiroCrabApp/Xcode/GiroCrab.xcodeproj", self.fake):
            os.makedirs(folder)
        shutil.copy(os.path.join(ROOT, GATE), f"{self.repo}/scripts/")
        self.write(f"{self.fake}/gh", GH)
        shutil.copymode(os.path.join(ROOT, GATE), f"{self.fake}/gh")  # runnable like the script itself
        os.makedirs(f"{self.repo}/GiroCrabApp/TestFlight")
        for path in ("GiroCrabApp/a.swift", "GiroCrabApp/TestFlight/WhatToTest.de-DE.txt", "README.md"):
            self.write(f"{self.repo}/{path}", "old")
        self.write(f"{self.repo}/{PROJECT}", "CURRENT_PROJECT_VERSION = 1;\nMARKETING_VERSION = 1.0;\nENABLE_HARDENED_RUNTIME = YES;\n")
        self.env = {"PATH": f"{self.fake}:{os.environ['PATH']}", "HOME": self.repo, "FAKE": self.fake,
                    "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}
        self.git("init", "-q")
        self.git("add", "-A")
        self.git("-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-q", "--no-gpg-sign", "-m", "x")
        self.sha = self.git("rev-parse", "HEAD").strip()

    @staticmethod
    def write(path, text):
        with open(path, "w", encoding="utf-8") as file:
            file.write(text)

    def git(self, *args):
        return subprocess.run(["git", *args], cwd=self.repo, env=self.env, check=True, capture_output=True, text=True).stdout

    def run_of(self, number, status, conclusion=None, sha=None):
        return {"head_sha": sha or self.sha, "status": status, "conclusion": conclusion, "html_url": f"https://example.invalid/{number}"}

    def gate(self, *runs, branches=("main",), errors=None, **env):
        """(exit code, stdout, stderr); `errors`: request -> error text."""
        answers = {"repo": {"nameWithOwner": "o/r"}, "runs": {"workflow_runs": runs}, "branches": [{"name": b} for b in branches]}
        for name, answer in answers.items():
            for old in (name, f"{name}.error"):
                if os.path.exists(f"{self.fake}/{old}"):
                    os.remove(f"{self.fake}/{old}")
            if error := (errors or {}).get(name):
                self.write(f"{self.fake}/{name}.error", error)
            else:
                self.write(f"{self.fake}/{name}", json.dumps(answer))
        done = subprocess.run(["scripts/check-ios-release.sh"], cwd=self.repo, env=self.env | env, capture_output=True, text=True, check=False)
        with open(f"{self.fake}/calls", "a+", encoding="utf-8") as file:
            file.seek(0)
            self.calls = file.read()
        self.assertNotIn("workflow run", self.calls, "the gate must not start a run")
        return done.returncode, done.stdout, done.stderr

    def test_a_passed_run_lets_the_release_go_on(self):
        code, out, err = self.gate(self.run_of(3, "queued"), self.run_of(2, "completed", "failure"), self.run_of(1, "completed", "success"))
        self.assertEqual((code, err), (0, ""))
        self.assertIn("https://example.invalid/1", out)
        self.assertIn(f"head_sha={self.sha}", self.calls)

    def test_a_run_on_another_commit_does_not_count(self):
        self.assertEqual(self.gate(self.run_of(1, "completed", "success", sha="0" * 40))[0], 1)

    def test_an_unfinished_run_stops_the_release(self):
        for status in ("queued", "in_progress", "waiting"):
            code, _, err = self.gate(self.run_of(2, status), self.run_of(1, "completed", "failure"))
            self.assertEqual(code, 1)
            self.assertIn(f"not finished yet: https://example.invalid/2 ({status})", err)
            self.assertNotIn("gh workflow run", err)

    def test_a_run_that_did_not_pass_stops_the_release(self):
        for conclusion in ("failure", "cancelled", "timed_out", "skipped"):
            code, _, err = self.gate(self.run_of(1, "completed", conclusion))
            self.assertEqual(code, 1)
            self.assertIn(f"did NOT pass: https://example.invalid/1 ({conclusion})", err)

    def test_without_a_run_it_names_the_command_and_the_duration(self):
        code, _, err = self.gate(branches=("feature", "main"))
        self.assertEqual(code, 1)
        self.assertIn("has not run", err)
        self.assertIn("1.5 to 2 hours", err)
        self.assertIn("  gh workflow run ios-release-check.yml -R o/r --ref main\n", err)
        self.assertNotIn("git push", err)

    def test_a_commit_no_branch_points_at_needs_a_branch_first(self):
        branch = f"ios-check-{self.sha[:12]}"
        for more, first in (({"branches": ()}, "has not run"), ({"errors": {"branches": UNKNOWN}}, "is not on GitHub yet")):
            code, _, err = self.gate(**more)
            self.assertEqual(code, 1)
            self.assertIn(first, err.split("\n")[0])
            self.assertIn(f"  git push origin {self.sha}:refs/heads/{branch}\n", err)
            self.assertIn(f"  gh workflow run ios-release-check.yml -R o/r --ref {branch}\n", err)

    def test_a_failed_request_stops_the_release(self):
        for name in ("repo", "runs", "branches"):
            code, _, err = self.gate(errors={name: OFFLINE})
            self.assertEqual(code, 2, name)
            self.assertIn("could not ask GitHub", err)

    def test_uncommitted_app_sources_stop_the_release(self):
        passed = self.run_of(1, "completed", "success")
        # what notarize.sh writes itself, e.g. in a run that failed later
        for path in ("GiroCrabApp/TestFlight/WhatToTest.de-DE.txt", "README.md"):
            self.write(f"{self.repo}/{path}", "new")
        self.write(f"{self.repo}/{PROJECT}", "CURRENT_PROJECT_VERSION = 2;\nMARKETING_VERSION = 1.1;\nENABLE_HARDENED_RUNTIME = YES;\n")
        self.assertEqual(self.gate(passed)[0], 0)
        # any other build setting was not checked
        self.write(f"{self.repo}/{PROJECT}", "CURRENT_PROJECT_VERSION = 2;\nMARKETING_VERSION = 1.1;\nENABLE_HARDENED_RUNTIME = NO;\n")
        code, _, err = self.gate(passed)
        self.assertEqual(code, 1)
        self.assertIn("ENABLE_HARDENED_RUNTIME = NO", err)
        # nor was one that only uses a version number
        name = 'INFOPLIST_KEY_CFBundleDisplayName = "GiroCrab $(MARKETING_VERSION)";'
        self.write(f"{self.repo}/{PROJECT}", f"CURRENT_PROJECT_VERSION = 2;\nMARKETING_VERSION = 1.1;\nENABLE_HARDENED_RUNTIME = YES;\n{name}\n")
        code, _, err = self.gate(passed)
        self.assertEqual(code, 1)
        self.assertIn(name, err)
        self.git("checkout", "--", PROJECT)
        # a new file counts, even if this Mac does not show them
        self.git("config", "status.showUntrackedFiles", "no")
        self.write(f"{self.repo}/GiroCrabApp/new.swift", "new")
        code, _, err = self.gate(passed)
        self.assertEqual(code, 1)
        self.assertIn("GiroCrabApp/new.swift", err)
        os.remove(f"{self.repo}/GiroCrabApp/new.swift")
        self.write(f"{self.repo}/GiroCrabApp/a.swift", "new")
        code, _, err = self.gate(passed)
        self.assertEqual(code, 1)
        self.assertIn("GiroCrabApp/a.swift", err)

    def test_the_emergency_exit_warns_and_needs_no_network(self):
        code, _, err = self.gate(errors={"repo": OFFLINE}, ALLOW_UNCHECKED_IOS="1")
        self.assertEqual(code, 0)
        self.assertIn("WITHOUT asking for the iPhone/iPad check", err)
        self.assertEqual(self.calls, "")
        self.assertEqual(self.gate(ALLOW_UNCHECKED_IOS="0")[0], 1)


class NotarizeTests(unittest.TestCase):
    """notarize.sh in a throw-away repository. It never gets further than the search for a signing identity."""

    def notarize(self, *args, gate="exit 1", readme="### ✨ Neu in v1.2.3\n### ✨ What's new in v1.2.3\n", **env):
        """(output, was the gate asked, changed files)"""
        with tempfile.TemporaryDirectory() as temp:
            repo, fake = f"{temp}/repo", f"{temp}/fake"
            project = "GiroCrabApp/Xcode/GiroCrab.xcodeproj/project.pbxproj"
            files = {NOTARIZE: read(NOTARIZE), GATE: f"#!/bin/bash\ntouch '{temp}/asked'\n{gate}\n", "README.md": readme,
                     "Cargo.toml": 'version = "1.2.0"\n', project: "MARKETING_VERSION = 1.0;\n"}
            files = {f"{repo}/{path}": text for path, text in files.items()}
            for name in ("gh", "security", "osascript"):
                files[f"{fake}/{name}"] = "#!/bin/bash\n"
            for path, text in files.items():
                os.makedirs(os.path.dirname(path), exist_ok=True)
                with open(path, "w", encoding="utf-8") as file:
                    file.write(text)
                shutil.copymode(os.path.join(ROOT, GATE), path)
            env = {"PATH": f"{fake}:{os.environ['PATH']}", "HOME": temp, "GIT_CONFIG_GLOBAL": os.devnull,
                   "GIT_CONFIG_NOSYSTEM": "1", "ALLOW_VERSION_MISMATCH": "1"} | env

            def run(*command):
                return subprocess.run(command, cwd=repo, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, check=False)
            run("git", "init", "-q")
            run("git", "add", "-A")
            run("git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-q", "--no-gpg-sign", "-m", "x")
            done = run("bash", NOTARIZE, *args)
            self.assertNotEqual(done.returncode, 0)
            return done.stdout, os.path.exists(f"{temp}/asked"), run("git", "status", "--porcelain").stdout

    def test_a_refused_release_changes_nothing(self):
        """Also with ALLOW_VERSION_MISMATCH=1: a re-uploaded old tag needs the check or its own override."""
        for tag in ("v1.2.3", "v1.2.3-beta.1"):
            output, asked, changed = self.notarize("--upload", tag, "--ios")
            self.assertEqual((asked, changed), (True, ""), tag)
            self.assertNotIn("Developer ID", output)

    def test_a_checked_release_goes_on(self):
        self.assertIn("no 'Developer ID Application' identity", self.notarize("--upload", "v1.2.3-beta.1", gate="exit 0")[0])

    def test_nightly_does_not_ask(self):
        output, asked, _ = self.notarize("--nightly", "--ios")
        self.assertFalse(asked)
        self.assertIn("no 'Developer ID Application' identity", output)

    def test_a_missing_readme_section_is_reported_before_the_long_check(self):
        output, asked, _ = self.notarize("--upload", "v1.2.3", readme="old\n")
        self.assertFalse(asked)
        self.assertIn("README.md has no", output)

    def test_the_tag_gets_the_checked_commit(self):
        text = read(NOTARIZE)
        self.assertIn('\n  scripts/check-ios-release.sh\n  RELEASE_SHA="$(git rev-parse HEAD)"\n', text)
        self.assertRegex(text, r'git tag -a "\$UPLOAD_TAG" -m "[^"]*" "\$RELEASE_SHA"')


if __name__ == "__main__":
    unittest.main()
