#!/usr/bin/env bash
# Checks pick.sh against a fake `gh` and `curl`. Needs jq. Run: scripts/ci-linux-runner/test-pick.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
cat > "$tmp/gh" <<'GH'
#!/usr/bin/env bash
[ "$FAKE" != error ] || exit 1
echo bug; [ "$FAKE" != off ] || echo linux-runner-aus
GH
cat > "$tmp/curl" <<'CURL'
#!/usr/bin/env bash
age=5; a=2; b=1; e=0
case "$FAKE" in down) exit 22 ;; old) age=600 ;; future) age=-900 ;; full) a=0; b=0 ;; half) b=0 ;; one) a=1 ;; room) a=1; b=0; e=1 ;;
  garbage) echo '<html>'; exit ;; evil) printf '{"time":%s,"ready":{"a":"x=y"},"empty":"9"}' "$(date +%s)"; exit ;; esac
printf '{"time":%s,"ready":{"a":%s,"b":%s},"empty":%s,"failed":0}' "$(($(date +%s) - age))" "$a" "$b" "$e"
CURL
chmod +x "$tmp/gh" "$tmp/curl"
export STATUS_URL=https://status.example/ci.json JOBS='
rust         a  own-a  ci.yml       yes
qt-minimum   b  own-b  ci.yml       yes
debian       b  own-b  ci.yml       no
android-apk  a  own-a  android.yml  yes
'
fail=0
check() { # expected, fake state, event, fork
  code=0
  got=$(PATH="$tmp:$PATH" FAKE=$2 EVENT=$3 FORK=${4:-true} REPO=o/r "$here/pick.sh" 2>/dev/null) || code=$?
  got=${got//$'\n'/ }
  [ "$got $code" = "$1 0" ] || { echo "FAIL $*: got '$got', exit $code"; fail=1; }
}
check "rust=own-a qt-minimum=own-b android-apk=own-a" free pull_request
check "rust=own-a qt-minimum=own-b" free pull_request false
check "rust=own-a android-apk=own-a" half pull_request
check "rust=own-a qt-minimum=own-b" one pull_request        # android-apk finds no second place
check "rust=own-a qt-minimum=own-b" room pull_request       # the empty slot goes to the first in need
for state in off error down old future full garbage evil; do check "" $state pull_request; done
for event in merge_group push workflow_dispatch schedule pull_request_target; do check "" free $event; done
GITHUB_RUN_ATTEMPT=2 check "" free pull_request
STATUS_URL='' check "" free pull_request
got=$("$here/pick.sh" --watch | tr '\n' ',')
[ "$got" = "own-a android.yml,own-a ci.yml,own-b ci.yml," ] || { echo "FAIL --watch: $got"; fail=1; }
# As committed: nothing goes to own servers
[ -z "$(env -u STATUS_URL -u JOBS "$here/pick.sh" --watch)" ] || echo "note: own servers are switched on"
[ $fail = 0 ] && echo "pick.sh: ok"
exit $fail
