#!/usr/bin/env bash
# Moves runs to GitHub whose job waits for an own Linux server that does not come (the same
# procedure as for the Mac). Needs GH_TOKEN (actions: write) and REPO.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
fail=0
while read -r label workflow; do
  [ -n "$label" ] || continue
  LABEL=$label WORKFLOW=$workflow "$here/../ci-mac-runner/watch.sh" </dev/null || fail=1
done < <("$here/pick.sh" --watch)
exit $fail
