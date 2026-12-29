#!/usr/bin/env bash
# Prints the `runs-on` label for the Swift job: the self-hosted Mac while it is free, else
# GitHub's runner. Any doubt means GitHub. Needs GH_TOKEN (actions: read, issues: read),
# REPO, EVENT and ASSOCIATION (pull request author). Off switch: a repository label named
# mac-runner-aus. Not a variable: runs of fork pull requests get no repository variables.
# This only distributes jobs, it protects nothing: a fork can edit the workflow.
set -uo pipefail
label=macmini-ci
hosted() { echo macos-latest; exit 0; }

# A second attempt goes to GitHub: watch.sh re-runs a run the Mac did not take.
[ "${GITHUB_RUN_ATTEMPT:-1}" = 1 ] || hosted
# Triggered by a workflow, not a person: the commit of dependabot-cargo.yml on Dependabot's PRs.
[ "${GITHUB_ACTOR:-}" != 'github-actions[bot]' ] || hosted
if [ "${EVENT:-}" = pull_request ]; then
  case "${ASSOCIATION:-}" in OWNER|MEMBER|COLLABORATOR) ;; *) hosted ;; esac
fi

labels=$(gh api --paginate "repos/$REPO/labels?per_page=100" --jq '.[].name') || hosted
case $'\n'"$labels"$'\n' in *$'\nmac-runner-aus\n'*) hosted ;; esac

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
