#!/usr/bin/env bash
# Watches one CI run (mac-runner-watch.yml). pick.sh cannot see whether the Mac is online, so a
# Swift job can wait for it forever: cancel such a run and start it again, pick.sh then sends the
# second attempt to GitHub. Needs GH_TOKEN (actions: write), REPO and RUN_ID.
set -euo pipefail
label=macmini-ci
pause=${PAUSE:-30}
limit=${LIMIT:-20}   # checks in a row with the job waiting and the Mac idle: 10 min
polls=${POLLS:-200}  # over 100 min: the job may stand in line behind others
waited=0
failed=0
other=""             # run whose job the Mac was last seen working on

run_field() { gh api "repos/$REPO/actions/runs/$RUN_ID" --jq ".$1"; }
swift_job() {
  gh api "repos/$REPO/actions/runs/$RUN_ID/jobs?per_page=100" \
    --jq ".jobs[] | select(.name == \"swift\") | \"\(.status) \(.labels | join(\",\"))\""
}
running_on_mac() {
  gh api "repos/$REPO/actions/runs/$1/jobs?per_page=100" \
    --jq ".jobs[] | select(.status == \"in_progress\" and (.labels | index(\"$label\"))) | .id"
}
# 0: the Mac works on another run's job (so it is alive), 1: it does not, 2: we could not look.
mac_busy() {
  local run runs jobs
  if [ -n "$other" ]; then   # one call while the same job keeps running
    jobs=$(running_on_mac "$other") || return 2
    [ -z "$jobs" ] || return 0
    other=""
  fi
  runs=$(gh api --method GET "repos/$REPO/actions/workflows/ci.yml/runs" \
    -f status=in_progress -f per_page=50 --jq '.workflow_runs[].id') || return 2
  for run in $runs; do
    [ "$run" != "$RUN_ID" ] || continue
    jobs=$(running_on_mac "$run") || return 2
    [ -z "$jobs" ] || { other=$run; return 0; }
  done
  return 1
}
# A failed query must not look like a reason to stop: callers assign the result and check it.
newest_run() {
  gh api --method GET "repos/$REPO/actions/workflows/ci.yml/runs" \
    -f branch="$branch" -f per_page=1 --jq '.workflow_runs[0].id'
}
branch=$(run_field head_branch)

for _ in $(seq 1 "$polls"); do
  job=$(swift_job) || { failed=1; sleep "$pause"; continue; }
  failed=0
  case "$job" in
    "queued $label")
      busy=0; mac_busy || busy=$?
      case "$busy" in
        0) waited=0 ;;   # normal waiting in line
        1) waited=$((waited + 1)) ;;
        *) failed=1 ;;
      esac ;;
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
