#!/usr/bin/env bash
# Moves runs to GitHub whose job waits for an own Linux server that does not come (the same
# procedure as for the Mac). Needs GH_TOKEN (actions: write) and REPO.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
fail=0
list=$("$here/pick.sh" --watch)
while read -r label workflow; do
  [ -n "$label" ] || continue
  shared=$(awk -v l="$label" '$1 == l { print $2 }' <<<"$list")
  LABEL=$label WORKFLOW=$workflow SHARED=$shared "$here/../ci-mac-runner/watch.sh" </dev/null || fail=1
done <<<"$list"
exit $fail
