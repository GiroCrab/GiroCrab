#!/usr/bin/env bash
# Prints the `runs-on` label for the Swift job: the self-hosted Mac while it is free, else
# GitHub's runner. Any doubt means GitHub. Needs GH_TOKEN (actions: read), REPO, EVENT,
# ASSOCIATION (pull request author) and MAC_RUNNER (repository variable, "on" enables).
# This only distributes jobs, it protects nothing: a fork can edit the workflow.
set -uo pipefail
label=macmini-ci
hosted() { echo macos-latest; exit 0; }

[ "${MAC_RUNNER:-}" = on ] || hosted
if [ "${EVENT:-}" = pull_request ]; then
  case "${ASSOCIATION:-}" in OWNER|MEMBER|COLLABORATOR) ;; *) hosted ;; esac
fi

# Busy: a job of an unfinished run already asks for the label (running or waiting).
for status in queued in_progress; do
  runs=$(gh api "repos/$REPO/actions/workflows/ci.yml/runs?status=$status&per_page=50" \
    --jq '.workflow_runs[].id') || hosted
  for run in $runs; do
    jobs=$(gh api "repos/$REPO/actions/runs/$run/jobs?per_page=100" \
      --jq ".jobs[] | select(.status != \"completed\" and (.labels | index(\"$label\"))) | .id") || hosted
    [ -z "$jobs" ] || hosted
  done
done
echo "$label"
