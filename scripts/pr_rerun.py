#!/usr/bin/env python3
"""Re-runs failed checks of a pull request on a `/rerun` comment (.github/workflows/pr-rerun.yml).

/rerun           all failed or cancelled jobs of the PR's current commit
/rerun <name>    only the failed job (or workflow) with this name; a unique part of it is enough

Who may do this is decided by the workflow. Only `pull_request` runs of the current commit count, never
`pull_request_target` and never runs that wait for a maintainer's approval. A re-run has the rights of the
original run: none to secrets for a fork's PR; a branch in this repository (author with write access) keeps its own.
"""

from __future__ import annotations

import http.client
import json
import os
import re
import sys
import urllib.error

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from coderabbit_flow import gh_api  # noqa: E402

FAILED = {"failure", "cancelled", "timed_out"}
# GitHub allows 50; the automatic retries of ci-rerun.yml count too.
MAX_ATTEMPTS = 10
PAGE_SIZE = 100
# HTTPError, no connection, timeout; an answer that breaks off is an HTTPException, not an OSError.
REQUEST_ERRORS = (OSError, http.client.HTTPException)


def parse_command(body: str) -> str | None:
    """The name after `/rerun` ("" = everything that failed), None if the comment is no command."""
    first_line = (body.splitlines() or [""])[0].strip()
    match = re.fullmatch(r"/rerun(?:\s+(.*))?", first_line, re.IGNORECASE)
    return (match.group(1) or "").strip(" `\"'") if match else None


def code(name: str) -> str:
    """Names come from the PR's workflow files: as code they cannot mention anyone or add markup."""
    return "`" + re.sub(r"[`\s]+", " ", name).strip() + "`"


def latest_runs(repo: str, pr: dict) -> list[dict]:
    """The newest `pull_request` run of each workflow for the PR's current commit."""
    head = pr["head"]
    runs: list[dict] = []
    for page in range(1, 11):  # GitHub lists at most 1000 runs; each edit of the PR text adds some
        found = gh_api("GET", f"/repos/{repo}/actions/runs?head_sha={head['sha']}&event=pull_request"
                              f"&per_page={PAGE_SIZE}&page={page}")["workflow_runs"]
        runs += found
        if len(found) < PAGE_SIZE:
            break
    newest: dict[int, dict] = {}
    for run in runs:
        same_pr = run["head_branch"] == head["ref"] and (run["head_repository"] or {}).get("id") == (head["repo"] or {}).get("id")
        if same_pr and run["id"] > newest.get(run["workflow_id"], {"id": 0})["id"]:
            newest[run["workflow_id"]] = run
    return list(newest.values())


def failed_jobs(repo: str, run: dict) -> list[dict]:
    jobs = gh_api("GET", f"/repos/{repo}/actions/runs/{run['id']}/jobs?per_page=100")["jobs"]
    return [job for job in jobs if job["conclusion"] in FAILED]


def select(name: str, runs: list[dict], jobs: dict[int, list[dict]]) -> list[tuple[str, str]]:
    """(label, API path) of what `name` means: exact before partial names, jobs before workflows."""
    by_job = [(job["name"], f"jobs/{job['id']}/rerun") for run in runs for job in jobs[run["id"]]]
    by_workflow = [(run["name"], f"runs/{run['id']}/rerun-failed-jobs") for run in runs]
    wanted = name.casefold()
    for matches in (str.__eq__, str.__contains__):
        for targets in (by_job, by_workflow):
            if found := [target for target in targets if matches(target[0].casefold(), wanted)]:
                return found
    return []


def refusal(error: Exception) -> str:
    """GitHub's own words, e.g. that the workflow is already running or the run is too old."""
    if isinstance(error, urllib.error.HTTPError):
        try:
            with error:
                return str(json.loads(error.read())["message"])
        except (ValueError, KeyError, TypeError, *REQUEST_ERRORS):
            return f"HTTP {error.code}"
    return str(error) or type(error).__name__


def handle(repo: str, pr: dict, name: str) -> tuple[list[str], list[str]]:
    """Starts the re-runs; returns (what was started, what the commenter has to know)."""
    runs = latest_runs(repo, pr)
    notes = []
    running = [run["name"] for run in runs if run["status"] != "completed"]
    if waiting := [run["name"] for run in runs if run["conclusion"] == "action_required"]:
        notes.append(f"Wartet auf die Freigabe durch einen Maintainer: {', '.join(map(code, waiting))}.")
    failed = [run for run in runs if run["status"] == "completed" and run["conclusion"] in FAILED]
    if capped := [run["name"] for run in failed if run["run_attempt"] >= MAX_ATTEMPTS]:
        notes.append(f"Schon {MAX_ATTEMPTS}-mal gelaufen, kein weiterer Neustart: {', '.join(map(code, capped))}.")
        failed = [run for run in failed if run["run_attempt"] < MAX_ATTEMPTS]

    if name:
        jobs = {run["id"]: failed_jobs(repo, run) for run in failed}
        targets = select(name, failed, jobs)
        if len(targets) != 1:
            choice = targets or [(job["name"], "") for run in failed for job in jobs[run["id"]]]
            if choice:
                reason = "Der Name passt auf mehrere Jobs" if targets else "Kein fehlgeschlagener Job heißt so"
                notes.append(f"{reason}. Zur Auswahl: {', '.join(code(label) for label, _ in choice)}.")
            targets = []
    else:
        targets = [(run["name"], f"runs/{run['id']}/rerun-failed-jobs") for run in failed]

    started = []
    for label, path in targets:
        try:
            gh_api("POST", f"/repos/{repo}/actions/{path}")
            started.append(label)
        except REQUEST_ERRORS as error:  # report it and go on with the rest
            reason = code(refusal(error))
            print(f"::warning::Re-run of {path} failed: {reason}")
            notes.append(f"Der Neustart von {code(label)} hat nicht geklappt: {reason}. Läuft der Workflow schon wieder, "
                         "warte, bis er fertig ist. Neu starten geht nur bis 30 Tage nach dem ersten Lauf.")
    if running and not (name and started):
        notes.append(f"Läuft noch: {', '.join(map(code, running))}. GitHub kann Jobs erst neu starten, wenn ihr "
                     "Workflow ganz fertig ist; kommentiere dann noch einmal.")
    if not started and not notes:
        notes.append("Für den aktuellen Commit ist kein Check fehlgeschlagen, es gibt nichts neu zu starten.")
    return started, notes


def main() -> int:
    repo = os.environ["GITHUB_REPOSITORY"]
    number = int(os.environ["PR_NUMBER"])
    name = parse_command(os.environ.get("COMMENT_BODY", ""))
    if name is None:
        print("Not a /rerun command.")
        return 0
    started, notes = handle(repo, gh_api("GET", f"/repos/{repo}/pulls/{number}"), name)
    print(f"Re-run: {started or 'nothing'}")
    if notes:
        if started:
            notes.insert(0, f"Neu gestartet: {', '.join(map(code, started))}.")
        gh_api("POST", f"/repos/{repo}/issues/{number}/comments", {"body": "\n".join(f"- {note}" for note in notes)})
    if started:  # last: if this fails, the answer is already there
        gh_api("POST", f"/repos/{repo}/issues/comments/{int(os.environ['COMMENT_ID'])}/reactions", {"content": "rocket"})
    return 0


if __name__ == "__main__":
    sys.exit(main())
