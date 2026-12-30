#!/usr/bin/env bash
# Decides per job whether it runs on an own Linux server. Prints "<job>=<label>" for each job that
# does; a job without a line runs on GitHub's runner (`needs.….outputs.<job> || 'ubuntu-latest'`).
# Any doubt means GitHub, and this script never fails a run.
# Needs GH_TOKEN (issues: read), REPO, EVENT and FORK (true: the pull request comes from a fork).
# Off switch: a repository label named linux-runner-aus. Not a variable: runs of fork pull requests
# get none. This only distributes jobs, it protects nothing: a fork can edit the workflow.
#   pick.sh --watch   the switched-on jobs as "<label> <workflow>", for watch.sh
set -uo pipefail

# Where the master's status file is published. Empty = everything stays on GitHub.
status_url=${STATUS_URL-https://jaygi-bimobezo.v6node.cloud/status.json}

# job, pool, label, workflow, switched on. Within a run the upper ones get the free places first: big before small.
jobs=${JOBS-'
windows-app           u26     girocrab-u26      ci.yml       yes
rust                  u26     girocrab-u26      ci.yml       yes
qt-minimum            u24     girocrab-u24      ci.yml       yes
debian                deb13   girocrab-deb13    ci.yml       yes
flatpak               deb13   girocrab-deb13    ci.yml       yes
android-apk           u26     girocrab-u26      android.yml  yes
audit                 u26     girocrab-u26      ci.yml       yes
deny                  u26     girocrab-u26      ci.yml       yes
flatpak-cargo-sources u24     girocrab-u24      ci.yml       yes
'}

if [ "${1:-}" = --watch ]; then
  [ -z "$status_url" ] || awk '$5 == "yes" { print $3, $4 }' <<<"$jobs" | sort -u
  exit 0
fi
hosted() { echo "Linux jobs on GitHub's runners: $1" >&2; exit 0; }

[ -n "$status_url" ] || hosted "own servers are not switched on"
# Not the merge queue (needs a decision of its own), not main (writes the caches, has secrets).
[ "${EVENT:-}" = pull_request ] || hosted "event ${EVENT:-unknown}"
# A second attempt goes to GitHub: watch.sh re-runs a run no server took.
[ "${GITHUB_RUN_ATTEMPT:-1}" = 1 ] || hosted "second attempt"

labels=$(gh api --paginate "repos/$REPO/labels?per_page=100" --jq '.[].name') || hosted "labels not readable"
case $'\n'"$labels"$'\n' in *$'\nlinux-runner-aus\n'*) hosted "switched off by label" ;; esac

# Old or missing status: the master is down.
status=$(curl --proto '=https' -fsS --max-time 5 --max-filesize 10000 "$status_url") || hosted "no status"
fresh=$(jq -r '(now - .time) < 180 and (now - .time) > -60' <<<"$status" 2>/dev/null)
[ "$fresh" = true ] || hosted "status too old or not readable"
number() { jq -r --arg p "$1" "$2"' | if type == "number" and . > 0 then floor else 0 end' <<<"$status" 2>/dev/null || echo 0; }

# One job per free place, from the top of the list; the others start on GitHub at once instead of
# waiting here. Other runs may take the same places in the meantime, then a job waits a little.
empty=$(number "" .empty)
taken=" "
while read -r job pool label _ on; do
  [ "$on" = yes ] || continue
  # Runs of this repository's own branches get the FinTS product ID in this job.
  [ "$job" != android-apk ] || [ "${FORK:-}" = true ] || continue
  # shellcheck disable=SC2016  # $p belongs to jq
  ready=$(number "$pool" '.ready[$p]')
  used=$(grep -oF " $pool " <<<"${taken// /  }" | wc -l)
  if [ "$used" -lt "$ready" ]; then taken+="$pool "
  elif [ "$empty" -gt 0 ]; then empty=$((empty - 1))
  else continue; fi
  echo "$job=$label"
done <<<"$jobs"
exit 0
