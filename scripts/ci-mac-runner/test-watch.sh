#!/usr/bin/env bash
# Checks watch.sh against a fake `gh`. Run: scripts/ci-mac-runner/test-watch.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
cat > "$tmp/gh" <<'GH'
#!/usr/bin/env bash
case "$*" in
  "run "*) echo "$2" >> "$LOG"; [[ "$2 ${FAKE:-}" != "rerun refused" && "$2 ${FAKE:-}" != "rerun latepush" ]] ;;
  */jobs*)   # FAKE=taken: the Mac takes the job after the two checks of the loop
    [ "${FAKE:-}" != blind ] || exit 1
    echo . >> "$LOG.jobs"
    if [ "${FAKE:-}" = taken ] && [ "$(wc -l < "$LOG.jobs")" -gt 2 ]; then echo "in_progress macmini-ci"
    else echo "$JOB"; fi ;;
  */workflows/*)   # FAKE=pushed: a newer run appears once this one is cancelled
    [[ "$*" == *"branch=some-branch "* ]] || exit 1
    if [ "${FAKE:-}" = apifail ] && grep -q cancel "$LOG"; then exit 1; fi
    if { [ "${FAKE:-}" = pushed ] && grep -q cancel "$LOG"; } || { [ "${FAKE:-}" = latepush ] && grep -q rerun "$LOG"; }; then echo 8; else echo "$NEWEST"; fi ;;
  *.head_branch) echo some-branch ;;
  *.status) echo completed ;;
esac
GH
chmod +x "$tmp/gh"
fail=0
check() { # expected gh calls, swift job, newest run id, fake case, exit code
  : > "$tmp/log"; : > "$tmp/log.jobs"; code=0
  PATH="$tmp:$PATH" LOG="$tmp/log" JOB=$2 NEWEST=$3 PAUSE=0 LIMIT=2 REPO=o/r RUN_ID=7 FAKE=${4:-} "$here/watch.sh" >/dev/null || code=$?
  got=$(echo $(cat "$tmp/log"))
  [ "$got $code" = "$1 ${5:-0}" ] || { echo "FAIL $*: got '$got', exit $code"; fail=1; }
}
check "cancel rerun" "queued macmini-ci"      7
check ""             "queued macmini-ci"      8
check ""             "queued macos-latest"    7
check ""             "in_progress macmini-ci" 7
check ""             ""                       7
check ""             "queued macmini-ci"      7 taken
check "cancel"       "queued macmini-ci"      7 pushed
check "cancel rerun rerun rerun" "queued macmini-ci" 7 refused 1
check "cancel"       "queued macmini-ci"      7 apifail 1
check ""             "queued macmini-ci"      7 blind 1
check "cancel rerun" "queued macmini-ci"      7 latepush
[ $fail = 0 ] && echo "watch.sh: ok"
exit $fail
