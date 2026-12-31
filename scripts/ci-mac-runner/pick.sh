#!/usr/bin/env bash
# Prints the `runs-on` label for the Swift job: the self-hosted Mac while it is free, or while
# one job may wait for it (the running one is nearly done), else GitHub's runner. Any doubt means GitHub. Needs GH_TOKEN (actions: read, issues: read),
# REPO, EVENT and ASSOCIATION (pull request author). Off switch: a repository label named
# mac-runner-aus. Not a variable: runs of fork pull requests get no repository variables.
# This only distributes jobs, it protects nothing: a fork can edit the workflow.
set -uo pipefail
label=macmini-ci
nearly=480   # seconds the only job must have run before a second one may wait for the Mac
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

# Unfinished jobs that ask for the label, as "<id> <status> <seconds since start>".
mac=""
for status in queued in_progress; do
  runs=$(gh api "repos/$REPO/actions/workflows/ci.yml/runs?status=$status&per_page=50" \
    --jq '.workflow_runs[].id') || hosted
  for run in $runs; do
    jobs=$(gh api "repos/$REPO/actions/runs/$run/jobs?per_page=100" \
      --jq ".jobs[] | select(.status != \"completed\" and (.labels | index(\"$label\")))
        | \"\(.id) \(.status) \(now - ((.started_at // .created_at) | fromdate) | floor)\"") || hosted
    mac+="$jobs"$'\n'
  done
done
# A run that just started can show up in both lists: count each job once.
mac=$(awk 'NF && !seen[$1]++' <<<"$mac")
# Free, or exactly one job that runs long enough: then this one waits. Never two waiting.
if [ -n "$mac" ]; then
  awk -v nearly="$nearly" 'NR > 1 || $2 != "in_progress" || $3 < nearly { exit 1 }' <<<"$mac" || hosted
fi
echo "$label"
