#!/usr/bin/env bash
# Looks for CI runs the Mac does not take (mac-runner-watch.yml, every 10 min). pick.sh cannot
# see whether the Mac is online, so a Swift job can wait for it forever: cancel such a run and
# start it again, pick.sh then sends the second attempt to GitHub.
# Needs GH_TOKEN (actions: write) and REPO.
set -euo pipefail
label=${LABEL:-macmini-ci}        # also used for the own Linux servers (ci-linux-runner/watch.sh)
workflow=${WORKFLOW:-ci.yml}
shared=${SHARED:-$workflow}       # all workflows with jobs for this label, separated by white space
age=${AGE:-600}         # a job waiting this long ...
settle=${SETTLE:-180}   # ... while the Mac runs nothing, twice this far apart: the Mac is gone
pause=${PAUSE:-30}

run_field() { gh api "repos/$REPO/actions/runs/$1" --jq ".$2"; }
# The newest run of the same branch of the same repository, i.e. of the same pull request. Another
# fork may use the same branch name. (`pull_requests` of a run is empty for forks.)
newest_run() { # branch, id of its repository (a number or null)
  gh api --method GET "repos/$REPO/actions/workflows/$workflow/runs" \
    -f branch="$1" -f per_page=100 --jq "[.workflow_runs[] | select(.head_repository.id == $2)][0].id"
}

# "<run> <status> <seconds since created>" for every unfinished job of a workflow that asks for the Mac.
# Nothing from a pull request goes into these lines or the jq program.
mac_jobs() { # workflow, statuses of its runs
  local of=$1 status runs run
  shift
  for status; do
    runs=$(gh api --paginate --method GET "repos/$REPO/actions/workflows/$of/runs" \
      -f status="$status" -f per_page=100 --jq '.workflow_runs[].id') || return 1
    for run in $runs; do
      gh api "repos/$REPO/actions/runs/$run/jobs?per_page=100" --jq ".jobs[]
        | select(.status != \"completed\" and (.labels | index(\"$label\")))
        | \"\\(.run_id) \\(.status) \\(now - (.created_at | fromdate) | floor)\"" || return 1
    done
  done
}

# Runs whose job waits too long while the Mac works on nothing.
stuck() {
  local jobs waiting other
  jobs=$(mac_jobs "$workflow" in_progress queued) || return 1
  ! grep -q ' in_progress ' <<<"$jobs" || return 0   # alive: the others stand in line
  waiting=$(awk -v age="$age" '$2 == "queued" && $3 > age { print $1 }' <<<"$jobs" | sort -u)
  [ -n "$waiting" ] || return 0
  # A job of another workflow keeps it busy just as well.
  for other in $shared; do
    [ "$other" != "$workflow" ] || continue
    jobs=$(mac_jobs "$other" in_progress) || return 1
    ! grep -q ' in_progress ' <<<"$jobs" || return 0
  done
  echo "$waiting"
}

# Callers use `||`, so `set -e` is off in here: every step checks its result.
restart() {
  local run=$1 branch fork newest still status=""
  branch=$(run_field "$run" head_branch) || return 1
  fork=$(run_field "$run" head_repository.id) || return 1
  [[ $fork =~ ^[0-9]+$ ]] || fork=null   # the repository is gone
  # The re-run joins the concurrency group of ci.yml and would cancel a newer run of the branch.
  newest=$(newest_run "$branch" "$fork") || return 1
  [ "$newest" = "$run" ] || return 0
  # The Mac may have taken a job since the scan (other restarts take a while).
  still=$(stuck) || return 1
  grep -qx "$run" <<<"$still" || return 0

  echo "No runner ($label) for run $run; running it again on GitHub."
  gh run cancel "$run" -R "$REPO" || return 1
  for _ in $(seq 1 30); do
    status=$(run_field "$run" status) || status=""
    [ "$status" != completed ] || break
    sleep "$pause"
  done
  if [ "$status" = completed ]; then
    for _ in 1 2 3; do
      newest=$(newest_run "$branch" "$fork") || break
      [ "$newest" = "$run" ] || return 0   # pushed while we waited
      ! gh run rerun "$run" -R "$REPO" || return 0
      sleep "$pause"
    done
  fi
  # Nobody else restarts this run (ci-rerun.yml leaves it alone).
  echo "::error::Run $run was cancelled but not restarted; re-run all its jobs by hand."
  return 1
}

first=$(stuck)
[ -n "$first" ] || exit 0
sleep "$settle"   # between two jobs the Mac needs a moment to boot the next VM
second=$(stuck)
fail=0
for run in $second; do
  grep -qx "$run" <<<"$first" || continue
  restart "$run" || fail=1
done
exit "$fail"
