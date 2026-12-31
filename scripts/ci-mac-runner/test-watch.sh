#!/usr/bin/env bash
# Checks watch.sh against a fake `gh`. Needs jq. Run: scripts/ci-mac-runner/test-watch.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
# Run 7 has a queued job for the Mac. FAKE picks what else happens.
cat > "$tmp/gh" <<'GH'
#!/usr/bin/env bash
job() { # run, status, age in seconds, label
  jq -n --argjson r "$1" --arg s "$2" --argjson a "$3" --arg l "$4" \
    '{run_id: $r, status: $s, labels: [$l], created_at: (now - $a | floor | todate)}'
}
cancelled() { grep -q cancel "$LOG"; }
case "$*" in
  "run "*) echo "$2" >> "$LOG"; [[ "$2 ${FAKE:-}" != "rerun refused" && "$2 ${FAKE:-}" != "rerun latepush" ]] ;;
  */runs/*/jobs*)
    [ "${FAKE:-}" != blind ] || exit 1
    run=${2#*/runs/}; run=${run%%/*}
    if [ "$run" = 7 ]; then
      echo . >> "$LOG.polls"
      age=900; label=macmini-ci; status=queued
      [ "${FAKE:-}" != young ] || age=60
      [ "${FAKE:-}" != hosted ] || label=macos-latest
      if [ "${FAKE:-}" = taken ] && [ "$(wc -l < "$LOG.polls")" -gt 1 ]; then status=in_progress; fi
      if [ "${FAKE:-}" = latetake ] && [ "$(wc -l < "$LOG.polls")" -gt 2 ]; then status=in_progress; fi
      jobs=$(job 7 $status $age $label)
    elif [ "$run" = 2 ]; then   # android.yml
      case "${FAKE:-}" in
        otherbusy) jobs=$(job 2 in_progress 900 macmini-ci) ;;
        otherblind) exit 1 ;;
        *) jobs=$(job 2 queued 900 macmini-ci; job 2 in_progress 900 ubuntu-latest) ;;
      esac
    elif [ "${FAKE:-}" = busy ]; then jobs=$(job 1 in_progress 900 macmini-ci)
    else jobs=""; fi
    jq -rs "{jobs: .} | ${4}" <<<"$jobs" ;;
  *workflows/android.yml/runs*status=in_progress*) echo 2 ;;
  *workflows/ci.yml/runs*status=in_progress*) echo 1 ;;
  *status=queued*) echo 7 ;;
  *branch=some-branch\ *)
    if [ "${FAKE:-}" = apifail ] && cancelled; then exit 1; fi
    if [ "${FAKE:-}" = newer ] || { [ "${FAKE:-}" = pushed ] && cancelled; } ||
       { [ "${FAKE:-}" = latepush ] && grep -q rerun "$LOG"; }; then runs="[8,5],[7,5]"
    elif [ "${FAKE:-}" = otherfork ]; then runs="[9,6],[7,5]"
    elif [ "${FAKE:-}" = forkgone ]; then runs="[9,6],[7,null]"
    else runs="[7,5]"; fi
    jq -r "{workflow_runs: [[$runs][] | {id: .[0], head_repository: (if .[1] then {id: .[1]} else null end)}]} | ${*: -1}" <<<null ;;
  *.head_repository.id) if [ "${FAKE:-}" = forkgone ]; then echo null; else echo 5; fi ;;
  *.head_branch) echo some-branch ;;
  *.status) echo completed ;;
  *) exit 1 ;;
esac
GH
chmod +x "$tmp/gh"
fail=0
check() { # expected gh calls, fake case, exit code
  : > "$tmp/log"; : > "$tmp/log.polls"; code=0
  PATH="$tmp:$PATH" LOG="$tmp/log" FAKE=${2:-} SETTLE=0 PAUSE=0 REPO=o/r "$here/watch.sh" >/dev/null || code=$?
  got=$(echo $(cat "$tmp/log"))
  [ "$got $code" = "$1 ${3:-0}" ] || { echo "FAIL ${2:-offline}: got '$got', exit $code"; fail=1; }
}
check "cancel rerun"
check ""             busy
check ""             young
check ""             hosted
check ""             taken
check ""             latetake
check ""             newer
check "cancel"       pushed
check "cancel rerun" latepush
check "cancel rerun rerun rerun" refused 1
check "cancel"       apifail 1
check ""             blind 1
check "cancel rerun" otherfork   # same branch name in another fork
check "cancel rerun" forkgone
export SHARED="ci.yml android.yml"
check "cancel rerun"             # its waiting job is no candidate of this workflow
check ""             otherbusy
check ""             otherblind 1
[ $fail = 0 ] && echo "watch.sh: ok"
exit $fail
