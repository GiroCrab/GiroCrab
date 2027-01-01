#!/usr/bin/env bash
# Checks pick.sh against a fake `gh`. Run: scripts/ci-mac-runner/test-pick.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
cat > "$tmp/gh" <<'GH'
#!/usr/bin/env bash
[ "$FAKE" != error ] || exit 1
case "$*" in *"/labels?"*) echo bug; [ "$FAKE" != off ] || echo mac-runner-aus; exit ;; esac
case "$2" in
  */workflows/*status=in_progress*) echo 1 ;;
  */workflows/*status=queued*) [ "$FAKE" != both ] || echo 1 ;;
  */workflows/*) ;;
  */runs/1/jobs*) case "$FAKE" in
    busy) echo "42 in_progress 60" ;;
    nearly|both) echo "42 in_progress 700" ;;
    waiting) echo "42 queued 700" ;;
    taken) printf '42 in_progress 700\n43 queued 30\n' ;;
  esac ;;
esac
GH
chmod +x "$tmp/gh"
fail=0
check() { # expected, fake state, event, association, actor
  got=$(PATH="$tmp:$PATH" FAKE=$2 EVENT=$3 ASSOCIATION=$4 GITHUB_ACTOR=${5:-someone} REPO=o/r "$here/pick.sh")
  [ "$got" = "$1" ] || { echo "FAIL $*: got $got"; fail=1; }
}
check macmini-ci   free  pull_request COLLABORATOR
check macmini-ci   free  merge_group  ""
check macos-latest busy  pull_request MEMBER
check macmini-ci   nearly  pull_request MEMBER   # one job may wait for a nearly finished one
check macmini-ci   both    pull_request MEMBER   # the same job in both lists counts once
check macos-latest waiting pull_request MEMBER   # nothing runs: the Mac may be gone
check macos-latest taken   pull_request MEMBER   # one already waits
check macos-latest error pull_request MEMBER
check macos-latest off   pull_request OWNER
check macos-latest free  pull_request CONTRIBUTOR
check macmini-ci   free  workflow_dispatch ""
check macos-latest free  workflow_dispatch "" 'github-actions[bot]'
GITHUB_RUN_ATTEMPT=2 check macos-latest free merge_group ""
[ $fail = 0 ] && echo "pick.sh: ok"
exit $fail
