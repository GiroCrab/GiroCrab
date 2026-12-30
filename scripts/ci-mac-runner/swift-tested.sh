#!/usr/bin/env bash
# Prints true when the merge queue already ran the Swift job on this very commit, and it passed: a
# merge puts the commit tested there on main, and a second run would only keep a scarce Mac busy.
# Any doubt means false, the job runs. Needs GH_TOKEN (actions: read), REPO, EVENT and GITHUB_SHA.
# LOCAL_API=true: main would also run the macOS-only core tests, so they must have passed there too
# (the queue compares only with the entry before, main with everything merged at once).
set -uo pipefail
again() { echo false; exit 0; }

# By hand or by "Re-run all jobs": someone wants to see it run.
[ "${EVENT:-}" = push ] && [ "${GITHUB_RUN_ATTEMPT:-1}" = 1 ] || again

# Runs of pull requests do not count: they test another commit, and a fork can edit its workflow.
runs=$(gh api "repos/$REPO/actions/workflows/ci.yml/runs?event=merge_group&head_sha=$GITHUB_SHA&per_page=20" \
  --jq ".workflow_runs[] | select(.event == \"merge_group\" and .head_sha == \"$GITHUB_SHA\") | .id") || again
for run in $runs; do
  # skipped is not enough: then an earlier entry of the queue has to have run it
  passed=$(gh api "repos/$REPO/actions/runs/$run/jobs?per_page=100" \
    --jq ".jobs[] | select(.name == \"swift\" and .conclusion == \"success\") | select(\"${LOCAL_API:-}\" != \"true\"
      or any(.steps[]?; (.name | startswith(\"Core tests of macOS\")) and .conclusion == \"success\")) | .id") || again
  [ -z "$passed" ] || { echo true; exit 0; }
done
again
