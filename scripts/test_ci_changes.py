"""Tests for the job selection in ci.yml (job `changes`), run on real commits in a throw-away repository:
python3 -m unittest scripts/test_ci_changes.py"""
import os
import re
import subprocess
import tempfile
import textwrap
import unittest
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CI = ".github/workflows/ci.yml"
RELEASE = ".github/workflows/ios-release-check.yml"
UI = "GiroCrabApp/Sources/GiroCrabUI/"


def read(path):
    with open(os.path.join(ROOT, path), encoding="utf-8") as file:
        return file.read()


def block(text, start, indent):
    """The lines below the line `start` that are indented at least `indent` spaces."""
    lines = text.split(start + "\n", 1)[1].split("\n")
    end = next((i for i, line in enumerate(lines) if line.strip() and not line.startswith(" " * indent)), len(lines))
    return "\n".join(lines[:end])


def job(name, text=None):
    return block(text or read(CI), f"  {name}:", 4)


SCRIPT = textwrap.dedent(block(block(job("changes"), "      - id: f", 8), "        run: |", 10))


def flags(changes, event="pull_request"):
    """What the script answers for one commit on top of main; `changes`: path -> new text."""
    with tempfile.TemporaryDirectory() as repo:
        env = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GITHUB_OUTPUT": f"{repo}/.git/out",
               "EVENT": event, "BASE_REF": "main", "BEFORE": "", "MERGE_BASE": ""}
        for name in ("AUTHOR", "COMMITTER"):
            env |= {f"GIT_{name}_NAME": "t", f"GIT_{name}_EMAIL": "t@example.invalid"}

        def git(*args):
            subprocess.run(["git", *args], cwd=repo, env=env, check=True, capture_output=True)

        def commit(files):
            for path, text in files.items():
                os.makedirs(os.path.dirname(f"{repo}/{path}") or repo, exist_ok=True)
                with open(f"{repo}/{path}", "w", encoding="utf-8") as file:
                    file.write(text)
            git("add", "-A")
            git("commit", "-q", "--no-gpg-sign", "-m", "x")

        git("init", "-q")
        commit({CI: read(CI)})
        git("update-ref", "refs/remotes/origin/main", "HEAD")
        commit(changes)
        subprocess.run(["bash", "-eo", "pipefail", "-c", SCRIPT], cwd=repo, env=env, check=True, capture_output=True)
        with open(env["GITHUB_OUTPUT"], encoding="utf-8") as file:
            return dict(line.strip().split("=", 1) for line in file)


class SimulatorSelectionTests(unittest.TestCase):
    def assert_devices(self, expected, paths, **more):
        def devices(path):
            answer = flags({path: "x"}, **more)
            return {name for name in ("ios", "ipad") if answer[name] == "true"}
        with ThreadPoolExecutor(8) as pool:
            for path, found in zip(paths, pool.map(devices, paths)):
                self.assertEqual(found, expected, path)

    def test_app_and_framework_build_run_the_iphone(self):
        self.assert_devices({"ios"}, [
            UI + "BookingListView.swift", "GiroCrabApp/Package.swift", "GiroCrabApp/Xcode/GiroCrab.xcodeproj/project.pbxproj",
            "Cargo.lock", "rust-toolchain.toml", "build-xcframework.sh", "scripts/rust-toolchain.sh", ".cargo/config.toml",
            "uniffi-bindgen/src/main.rs", "girocrab-core/Cargo.toml", "girocrab-core/src/lib.rs", "girocrab-core/src/vault.rs",
            "girocrab-core/src/schema.rs", "girocrab-core/src/sys.rs"])

    def test_navigation_runs_the_ipad_too(self):
        self.assert_devices({"ios", "ipad"}, [
            UI + "RootView.swift", UI + "SidebarView.swift", UI + "NavigationToolbar.swift", UI + "AppModel+Navigation.swift",
            UI + "ReportDialogs.swift", "GiroCrabApp/Xcode/UITests/NavigationTests.swift", "scripts/ui-nav-check.sh"])

    def test_the_rest_needs_no_simulator(self):
        self.assert_devices(set(), [
            "README.md", "docs/ARCHITECTURE.md", "girocrab-core/src/connectors/transfer_session.rs",
            "girocrab-core/src/vault/bookings.rs", "GiroCrabApp/Sources/GiroCrabMac/Updater.swift",
            "GiroCrabApp/Tests/GiroCrabUITests/SelectionLoadTests.swift", "GiroCrabLinux/qml/Main.qml",
            "GiroCrabWindows/src/main.rs", "GiroCrabAndroid/app/build.gradle.kts"])

    def test_a_manual_run_takes_both_devices(self):
        self.assert_devices({"ios", "ipad"}, ["README.md"], event="workflow_dispatch")

    def test_only_its_own_job_in_ci_yml_starts_it(self):
        ci = read(CI)
        own = flags({CI: ci.replace("  ios-simulator:\n", "  ios-simulator:\n    # changed\n    env: {}\n")})
        self.assertEqual((own["ios"], own["ipad"], own["swift"]), ("true", "true", "false"))
        other = flags({CI: ci.replace("  debian:\n", "  debian:\n    env: {}\n")})
        self.assertEqual((other["ios"], other["ipad"], other["swift"]), ("false", "false", "false"))


class SimulatorJobTests(unittest.TestCase):
    def test_the_check_is_called_like_the_job(self):
        """`/rerun ios-simulator` and a required check need this name: no `name:`, no matrix, no called workflow."""
        self.assertNotRegex(job("ios-simulator"), r"(?m)^    (name|strategy|uses):")

    def test_swift_goes_first_and_only_a_red_one_stops_the_simulator(self):
        text = job("ios-simulator")
        self.assertIn("needs: [changes, swift]", text)
        self.assertIn("""!cancelled() && contains(fromJSON('["success", "skipped"]'), needs.swift.result) &&""", text)

    def test_it_never_runs_on_the_self_hosted_mac(self):
        self.assertIn("\n    runs-on: macos-latest\n", job("ios-simulator"))

    def test_a_failed_test_cannot_stay_green(self):
        self.assertNotIn("continue-on-error", job("ios-simulator"))

    def test_the_cache_filled_on_main_is_the_one_pull_requests_read(self):
        def cache(text):
            return re.search(r"path: \|\n(.*?)\n\s+key: (xcf-ios-[^\n]*)", text, re.S).groups()
        filled = job("fill-ios", read(".github/workflows/macos-rust-cache.yml"))
        self.assertEqual(cache(job("ios-simulator")), cache(filled))
        self.assertIn("actions/cache/restore@", job("ios-simulator"))
        self.assertEqual(cache(job("tests", read(RELEASE))), cache(filled))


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


if __name__ == "__main__":
    unittest.main()
