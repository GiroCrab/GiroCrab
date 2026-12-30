#!/usr/bin/env bash
# Checks swift-tested.sh against a fake `gh`. Run: scripts/ci-mac-runner/test-swift-tested.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
# Answers like GitHub and applies the real --jq filter.
cat > "$tmp/gh" <<'GH'
#!/usr/bin/env bash
filter="${@: -1}"
case "$2" in
  */workflows/*) [ "$RUNS" != error ] || exit 1; json=$RUNS ;;
  */runs/7/jobs*) [ "$SWIFT" != error ] || exit 1
    json='{"jobs":[{"id":1,"name":"rust","conclusion":"success"},{"id":2,"name":"swift","conclusion":'$SWIFT',
      "steps":[{"name":"Core tests of macOS-specific code (local API)","conclusion":"'${LOCAL:-skipped}'"}]}]}' ;;
esac
jq -r "$filter" <<<"$json"
GH
chmod +x "$tmp/gh"
run() { echo '{"workflow_runs":[{"id":7,"event":"'"$1"'","head_sha":"'"$2"'"}]}'; }
fail=0
check() { # expected, event, attempt, answer for the runs, conclusion of the Swift job
  got=$(PATH="$tmp:$PATH" EVENT=$2 GITHUB_RUN_ATTEMPT=$3 RUNS=$4 SWIFT=$5 GITHUB_SHA=abc REPO=o/r "$here/swift-tested.sh")
  [ "$got" = "$1" ] || { echo "FAIL $*: got $got"; fail=1; }
}
queue=$(run merge_group abc)
check true  push 1 "$queue" '"success"'
check false push 1 "$queue" '"skipped"'
check false push 1 "$queue" '"failure"'
check false push 1 "$queue" '"cancelled"'
check false push 1 "$queue" null
check false push 1 "$queue" error
check false push 1 error '"success"'
check false push 1 '{"workflow_runs":[]}' '"success"'
check false push 1 "$(run merge_group def)" '"success"'
check false push 1 "$(run pull_request abc)" '"success"'
check false push 2 "$queue" '"success"'
LOCAL_API=true check false push 1 "$queue" '"success"'
LOCAL_API=true LOCAL=success check true push 1 "$queue" '"success"'
LOCAL_API=false check true push 1 "$queue" '"success"'
grep -q 'name: Core tests of macOS' "$here/../../.github/workflows/ci.yml" || { echo "FAIL: step renamed in ci.yml"; fail=1; }
for event in merge_group pull_request workflow_dispatch; do check false $event 1 "$queue" '"success"'; done
[ $fail = 0 ] && echo "swift-tested.sh: ok"
exit $fail
