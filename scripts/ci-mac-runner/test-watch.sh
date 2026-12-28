#!/usr/bin/env bash
# Checks watch.sh against a fake `gh`. Run: scripts/ci-mac-runner/test-watch.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
cat > "$tmp/gh" <<'GH'
#!/usr/bin/env bash
case "$*" in
  "run "*) echo "$2" >> "$LOG" ;;
  */jobs*) echo "$JOB" ;;
  */workflows/*) echo "$NEWEST" ;;
  *.head_branch) echo some-branch ;;
  *.status) echo completed ;;
esac
GH
chmod +x "$tmp/gh"
fail=0
check() { # expected gh calls, swift job, newest run id
  : > "$tmp/log"
  PATH="$tmp:$PATH" LOG="$tmp/log" JOB=$2 NEWEST=$3 PAUSE=0 LIMIT=2 REPO=o/r RUN_ID=7 "$here/watch.sh" >/dev/null
  got=$(echo $(cat "$tmp/log"))
  [ "$got" = "$1" ] || { echo "FAIL $*: got '$got'"; fail=1; }
}
check "cancel rerun" "queued macmini-ci"      7
check ""             "queued macmini-ci"      8
check ""             "queued macos-latest"    7
check ""             "in_progress macmini-ci" 7
check ""             ""                       7
[ $fail = 0 ] && echo "watch.sh: ok"
exit $fail
