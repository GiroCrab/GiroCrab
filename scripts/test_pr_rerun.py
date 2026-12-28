"""Tests for the /rerun command: python3 -m unittest scripts/test_pr_rerun.py"""
import contextlib
import http.client
import io
import os
import sys
import unittest
import urllib.error
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import pr_rerun  # noqa: E402

PR = {"head": {"sha": "abc", "ref": "fix/x", "repo": {"id": 7}}}


def run(run_id, name, conclusion="failure", **more):
    return {"id": run_id, "name": name, "workflow_id": name, "status": "completed" if conclusion else "in_progress",
            "conclusion": conclusion, "run_attempt": 1, "head_branch": "fix/x", "head_repository": {"id": 7}, **more}


def job(job_id, name, conclusion="failure"):
    return {"id": job_id, "name": name, "conclusion": conclusion}


class CutOff(io.BytesIO):
    def read(self, *_):
        raise http.client.IncompleteRead(b'{"mess')


class Api:
    """Answers the GitHub calls of one command and records what it changes."""

    def __init__(self, runs, jobs=None, refuse=None):
        self.runs, self.jobs, self.refuse = runs, jobs or {}, refuse or {}
        self.reruns, self.comments, self.reactions = [], [], []

    def __call__(self, method, path, payload=None):
        path = path.removeprefix("/repos/o/r/")
        if method == "GET":
            if path.startswith("pulls/"):
                return PR
            if path.startswith("actions/runs?"):
                assert "head_sha=abc" in path and "event=pull_request&" in path
                page = int(path.rsplit("&page=", 1)[1])
                return {"workflow_runs": self.runs[(page - 1) * pr_rerun.PAGE_SIZE:page * pr_rerun.PAGE_SIZE]}
            return {"jobs": self.jobs[int(path.split("/")[2])]}
        if path.startswith("actions/"):
            if error := self.refuse.get(path.split("/")[2]):
                raise error
            self.reruns.append(path.removeprefix("actions/"))
        elif path.endswith("/reactions"):
            self.reactions.append(payload["content"])
        else:
            self.comments.append(payload["body"])
        return {}


class RerunTests(unittest.TestCase):
    def command(self, body, api):
        env = {"GITHUB_REPOSITORY": "o/r", "PR_NUMBER": "1", "COMMENT_ID": "5", "COMMENT_BODY": body}
        with mock.patch.dict(os.environ, env, clear=True), mock.patch.object(pr_rerun, "gh_api", api), \
                contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(pr_rerun.main(), 0)
        return api

    def ci(self, **more):
        return Api([run(1, "CI"), run(2, "Fix-Proof")], {
            1: [job(11, "swift"), job(12, "windows-core"), job(13, "windows-app", "cancelled"), job(14, "rust", "success")],
            2: [job(21, "fix-proof")]}, **more)

    def test_without_a_name_only_failed_jobs_run_again(self):
        api = self.command("/rerun", Api([run(1, "CI"), run(2, "Semgrep (PR)", "success"), run(3, "Android Build", "cancelled")]))
        self.assertEqual(api.reruns, ["runs/1/rerun-failed-jobs", "runs/3/rerun-failed-jobs"])
        self.assertEqual((api.reactions, api.comments), (["rocket"], []))

    def test_a_name_restarts_only_that_job(self):
        for body in ("/rerun swift", "/rerun `Swift`\r\nwar nur ein Zeitlimit", "/RERUN swi"):
            self.assertEqual(self.command(body, self.ci()).reruns, ["jobs/11/rerun"], body)

    def test_a_failed_simulator_test_restarts_alone(self):
        api = Api([run(1, "CI")], {1: [job(11, "swift"), job(12, "ios-simulator"), job(13, "changes", "success")]})
        for body, started in (("/rerun ios-simulator", "jobs/12/rerun"), ("/rerun ios", "jobs/12/rerun"),
                              ("/rerun swift", "jobs/11/rerun")):
            api.reruns = []
            self.assertEqual(self.command(body, api).reruns, [started], body)

    def test_a_workflow_name_restarts_its_failed_jobs(self):
        self.assertEqual(self.command("/rerun ci", self.ci()).reruns, ["runs/1/rerun-failed-jobs"])
        self.assertEqual(self.command("/rerun fix-proof", self.ci()).reruns, ["jobs/21/rerun"])
        android = Api([run(1, "Android Build")], {1: [job(11, "android-instrumented")]})
        self.assertEqual(self.command("/rerun android", android).reruns, ["jobs/11/rerun"])

    def test_ambiguous_unknown_and_green_names_start_nothing_and_list_the_failed_jobs(self):
        api = self.command("/rerun windows", self.ci())
        self.assertEqual((api.reruns, api.reactions), ([], []))
        self.assertIn("`windows-core`, `windows-app`", api.comments[0])
        self.assertNotIn("swift", api.comments[0])
        for name in ("gibtsnicht", "rust"):
            api = self.command(f"/rerun {name}", self.ci())
            self.assertEqual(api.reruns, [])
            self.assertIn("`swift`", api.comments[0])
            self.assertNotIn("`rust`", api.comments[0])

    def test_other_text_is_no_command(self):
        for body in ("/rerunning", "bitte /rerun", ""):
            api = self.command(body, self.ci())
            self.assertEqual((api.reruns, api.comments), ([], []), body)

    def test_runs_waiting_for_approval_are_never_started(self):
        api = self.command("/rerun", Api([run(1, "CI", "action_required")]))
        self.assertEqual(api.reruns, [])
        self.assertIn("Freigabe", api.comments[0])

    def test_only_the_newest_run_of_this_branch_counts(self):
        api = self.command("/rerun", Api([
            run(5, "CI", "success"), run(1, "CI", "cancelled"),
            run(6, "Android Build", head_repository={"id": 8}), run(7, "Fix-Proof", head_branch="other")]))
        self.assertEqual(api.reruns, [])
        self.assertIn("nichts neu zu starten", api.comments[0])

    def test_a_running_workflow_is_named_and_left_alone(self):
        api = self.command("/rerun", Api([run(1, "CI", None), run(2, "Fix-Proof")]))
        self.assertEqual(api.reruns, ["runs/2/rerun-failed-jobs"])
        self.assertIn("Läuft noch: `CI`", api.comments[0])

    def test_attempts_are_limited(self):
        api = self.command("/rerun", Api([run(1, "CI", run_attempt=pr_rerun.MAX_ATTEMPTS)]))
        self.assertEqual(api.reruns, [])
        self.assertIn("kein weiterer Neustart", api.comments[0])

    def test_a_refusal_is_reported_in_githubs_words(self):
        for body, shown in ((b'{"message": "This workflow is already running"}', "`This workflow is already running`"),
                            (b"", "`HTTP 403`")):
            error = urllib.error.HTTPError("", 403, "refused", {}, io.BytesIO(body))
            api = self.command("/rerun swift", self.ci(refuse={"11": error}))
            self.assertEqual(api.reactions, [])
            self.assertIn(shown, api.comments[0])

    def test_a_lost_connection_does_not_stop_the_other_reruns(self):
        api = self.command("/rerun", self.ci(refuse={"1": urllib.error.URLError("timed out")}))
        self.assertEqual((api.reruns, api.reactions), (["runs/2/rerun-failed-jobs"], ["rocket"]))
        self.assertIn("Neu gestartet: `Fix-Proof`", api.comments[0])
        self.assertIn("timed out", api.comments[0])

    def test_an_answer_that_breaks_off_does_not_stop_the_other_reruns(self):
        for error, shown in ((urllib.error.HTTPError("", 403, "refused", {}, CutOff()), "`HTTP 403`"),
                             (http.client.IncompleteRead(b""), "IncompleteRead")):
            api = self.command("/rerun", self.ci(refuse={"1": error}))
            self.assertEqual((api.reruns, api.reactions), (["runs/2/rerun-failed-jobs"], ["rocket"]))
            self.assertIn(shown, api.comments[0])

    def test_a_failed_run_behind_many_newer_ones_is_found(self):
        edits = [run(1000 - i, "Fix-Proof", "success") for i in range(pr_rerun.PAGE_SIZE)]
        self.assertEqual(self.command("/rerun", Api([*edits, run(1, "CI")])).reruns, ["runs/1/rerun-failed-jobs"])

    def test_job_names_of_the_pr_cannot_mention_anyone(self):
        api = self.command("/rerun x", Api([run(1, "CI")], {1: [job(11, "a` @someone\n# b")]}))
        self.assertIn("`a @someone # b`", api.comments[0])


if __name__ == "__main__":
    unittest.main()
