#!/usr/bin/env bash
# Watches one CI run (mac-runner-watch.yml). pick.sh cannot see whether the Mac is online, so a
# Swift job can wait for it forever: cancel such a run and start it again, pick.sh then sends the
# second attempt to GitHub. Needs GH_TOKEN (actions: write), REPO and RUN_ID.
set -euo pipefail
label=macmini-ci
pause=${PAUSE:-30}
limit=${LIMIT:-20}   # checks in a row with the job waiting: 10 min
waited=0
failed=0

run_field() { gh api "repos/$REPO/actions/runs/$RUN_ID" --jq ".$1"; }
swift_job() {
  gh api "repos/$REPO/actions/runs/$RUN_ID/jobs?per_page=100" \
    --jq ".jobs[] | select(.name == \"swift\") | \"\(.status) \(.labels | join(\",\"))\""
}
# A failed query must not look like a reason to stop: callers assign the result and check it.
newest_run() {
  gh api --method GET "repos/$REPO/actions/workflows/ci.yml/runs" \
    -f branch="$branch" -f per_page=1 --jq '.workflow_runs[0].id'
}
branch=$(run_field head_branch)

# `changes` has to finish before the Swift job exists, hence more checks than the limit.
for _ in $(seq 1 $((limit * 3))); do
  job=$(swift_job) || { failed=1; sleep "$pause"; continue; }
  failed=0
  case "$job" in
    "queued $label") waited=$((waited + 1)) ;;
    "") [ "$(run_field status)" != completed ] || exit 0 ;;
    *) exit 0 ;;   # running, done, or on GitHub's runner
  esac
  [ "$waited" -lt "$limit" ] || break
  sleep "$pause"
done
[ "$waited" -ge "$limit" ] || exit "$failed"   # 1: we could not look until the end

# The re-run joins the concurrency group of ci.yml and would cancel a newer run of the branch.
newest=$(newest_run)
[ "$newest" = "$RUN_ID" ] || exit 0
# The Mac may have taken the job in the meantime.
job=$(swift_job)
[ "$job" = "queued $label" ] || exit 0

echo "No Mac runner for run $RUN_ID; running it again on GitHub."
gh run cancel "$RUN_ID" -R "$REPO"
# Nobody else restarts this run (ci-rerun.yml leaves it alone): fail loudly if we cannot.
status=""
for _ in $(seq 1 30); do
  status=$(run_field status) || status=""
  [ "$status" != completed ] || break
  sleep "$pause"
done
if [ "$status" = completed ]; then
  for _ in 1 2 3; do
    newest=$(newest_run) || break
    [ "$newest" = "$RUN_ID" ] || exit 0   # pushed while we waited
    ! gh run rerun "$RUN_ID" -R "$REPO" || exit 0
    sleep "$pause"
  done
fi
echo "::error::Run $RUN_ID was cancelled but not restarted; re-run all its jobs by hand."
exit 1
