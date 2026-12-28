#!/bin/bash
# One throwaway Tart VM per CI job on a self-hosted Mac. See README.md.
#   run.sh prepare   build the job image from runner-base
#   run.sh           serve jobs until stopped
set -euo pipefail
export PATH=/opt/softnet-root:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin

CONFIG=${CONFIG:-$HOME/.config/ci-mac-runner}
# shellcheck disable=SC1091
[ ! -f "$CONFIG/env" ] || . "$CONFIG/env"   # APP_ID=...
ORG=${ORG:-GiroCrab}
LABEL=${LABEL:-macmini-ci}
RUNNER_GROUP=${RUNNER_GROUP:-1}
BASE=${BASE:-runner-base}
IMAGE=${IMAGE:-ci-image}
RUNNER_VERSION=${RUNNER_VERSION:-2.339.1}
vm=""

log() { echo "$(date '+%F %T') $*"; }

cleanup() {
  [ -n "$vm" ] || return 0
  tart stop "$vm" >/dev/null 2>&1 || true
  tart delete "$vm" >/dev/null 2>&1 || true
  vm=""
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# Softnet keeps the VM off the networks; the pf rule keeps it off this Mac.
boot() {
  tart run "$vm" --no-graphics --no-audio --no-clipboard \
    --net-softnet --net-softnet-block=100.64.0.0/10 >/dev/null &
  for _ in $(seq 1 60); do
    tart exec "$vm" true >/dev/null 2>&1 && return 0
    sleep 5
  done
  log "VM did not come up"; return 1
}

b64() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }

# GitHub App token, valid 9 minutes.
jwt() {
  local now head body
  now=$(date +%s)
  head=$(printf '{"alg":"RS256","typ":"JWT"}' | b64)
  body=$(printf '{"iat":%d,"exp":%d,"iss":"%s"}' $((now - 60)) $((now + 540)) "$APP_ID" | b64)
  echo "$head.$body.$(printf '%s.%s' "$head" "$body" | openssl dgst -sha256 -sign "$CONFIG/app.pem" | b64)"
}

# api METHOD TOKEN PATH [BODY] – the token goes through stdin, not the command line.
api() {
  printf 'header = "Authorization: Bearer %s"\n' "$2" |
    curl -sSf --max-time 30 -K - -X "$1" -H 'Accept: application/vnd.github+json' \
      ${4:+--data "$4"} "https://api.github.com$3"
}

field() { /usr/bin/python3 -I -c 'import sys,json; print(json.load(sys.stdin)[sys.argv[1]])' "$1"; }

# One-time runner registration: takes one job, then GitHub removes it.
jitconfig() {
  local app inst token
  app=$(jwt) || return 1
  inst=$(api GET "$app" "/orgs/$ORG/installation" | field id) || return 1
  token=$(api POST "$app" "/app/installations/$inst/access_tokens" | field token) || return 1
  api POST "$token" "/orgs/$ORG/actions/runners/generate-jitconfig" \
    "{\"name\":\"$1\",\"runner_group_id\":$RUNNER_GROUP,\"labels\":[\"$LABEL\"],\"work_folder\":\"_work\"}" |
    field encoded_jit_config
}

one_job() {
  local jit
  vm="ci-job-$(openssl rand -hex 4)"
  tart clone "$IMAGE" "$vm" && tart set "$vm" --cpu 8 --memory 5120 || return 1
  boot || return 1
  jit=$(jitconfig "$vm") || { log "registration failed"; return 1; }
  log "$vm waits for a job"
  # shellcheck disable=SC2016
  printf '%s\n' "$jit" | tart exec -i "$vm" bash -lc \
    'read -r J; export PATH="$HOME/.cargo/bin:$PATH"; cd ~/actions-runner && ./run.sh --jitconfig "$J"'
}

prepare() {
  vm=$IMAGE
  tart delete "$vm" >/dev/null 2>&1 || true
  tart clone "$BASE" "$vm"
  boot
  tart exec -i "$vm" bash -ls <<VM
set -euo pipefail
mkdir -p ~/actions-runner && cd ~/actions-runner
curl -sSfL https://github.com/actions/runner/releases/download/v$RUNNER_VERSION/actions-runner-osx-arm64-$RUNNER_VERSION.tar.gz | tar xz
command -v rustup >/dev/null || curl -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain none
VM
  tart stop "$vm"
  vm=""   # keep the image
  log "$IMAGE is ready"
}

grep -q 'anchor "ci-runner"' /etc/pf.conf || { log "pf rule missing, see README.md"; exit 1; }
case "${1:-serve}" in
  prepare) prepare ;;
  serve)
    [ -n "${APP_ID:-}" ] && [ -r "$CONFIG/app.pem" ] || { log "APP_ID or $CONFIG/app.pem missing"; exit 1; }
    for old in $(tart list --source local --quiet | grep '^ci-job-' || true); do tart delete "$old" || true; done
    while true; do
      one_job || { log "job failed, retry in 60 s"; sleep 60; }
      cleanup
    done
    ;;
  *) echo "usage: run.sh [prepare]" >&2; exit 2 ;;
esac
