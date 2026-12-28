#!/usr/bin/env bash
# Watches one CI run (mac-runner-watch.yml). pick.sh cannot see whether the Mac is online, so a
# Swift job can wait for it forever: cancel such a run and start it again, pick.sh then sends the
# second attempt to GitHub. Needs GH_TOKEN (actions: write), REPO and RUN_ID.
set -euo pipefail
label=macmini-ci
pause=${PAUSE:-30}
limit=${LIMIT:-20}   # checks in a row with the job waiting: 10 min
waited=0

run_field() { gh api "repos/$REPO/actions/runs/$RUN_ID" --jq ".$1"; }

# `changes` has to finish before the Swift job exists, hence more checks than the limit.
for _ in $(seq 1 $((limit * 3))); do
  job=$(gh api "repos/$REPO/actions/runs/$RUN_ID/jobs?per_page=100" \
    --jq ".jobs[] | select(.name == \"swift\") | \"\(.status) \(.labels | join(\",\"))\"")
  case "$job" in
    "queued $label") waited=$((waited + 1)) ;;
    "") [ "$(run_field status)" != completed ] || exit 0 ;;
    *) exit 0 ;;   # running, done, or on GitHub's runner
  esac
  [ "$waited" -lt "$limit" ] || break
  sleep "$pause"
done
[ "$waited" -ge "$limit" ] || exit 0

# The re-run joins the concurrency group of ci.yml: never cancel a newer run of the branch.
newest=$(gh api --method GET "repos/$REPO/actions/workflows/ci.yml/runs" \
  -f branch="$(run_field head_branch)" -f per_page=1 --jq '.workflow_runs[0].id')
[ "$newest" = "$RUN_ID" ] || exit 0

echo "No Mac runner for run $RUN_ID; running it again on GitHub."
gh run cancel "$RUN_ID" -R "$REPO"
for _ in $(seq 1 30); do
  [ "$(run_field status)" != completed ] || break
  sleep "$pause"
done
gh run rerun "$RUN_ID" -R "$REPO"
