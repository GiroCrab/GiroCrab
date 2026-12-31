#!/usr/bin/env bash
# Has the commit HEAD passed the full iPhone/iPad check (.github/workflows/ios-release-check.yml)?
# `scripts/notarize.sh --upload` asks this before it changes, builds, tags or uploads anything.
# It only asks and never starts the check: that takes a scarce Mac runner for more than an hour.
# Exit code: 0 = passed, or skipped on purpose with ALLOW_UNCHECKED_IOS=1; 1 = not passed;
#   2 = GitHub could not be asked.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
WORKFLOW=ios-release-check.yml

if [ "${ALLOW_UNCHECKED_IOS:-0}" = "1" ]; then
  {
    echo "warning: ############################################################"
    echo "warning: ALLOW_UNCHECKED_IOS=1: releasing WITHOUT asking for the iPhone/iPad check."
    echo "warning: Nobody has confirmed that the iOS app works on this commit."
    echo "warning: ############################################################"
  } >&2
  exit 0
fi

override="Emergency only: ALLOW_UNCHECKED_IOS=1 skips this check."
cannot_ask() {
  echo "error: could not ask GitHub $1. Not releasing: network, \`gh auth status\`?" >&2
  echo "       $override" >&2
  exit 2
}

sha="$(git rev-parse HEAD)"

# The app is built from the working tree, the check ran on the commit. Left out is what notarize.sh
# itself writes, also in a run that failed later: the TestFlight texts, and in project.pbxproj the
# version and build number.
project=GiroCrabApp/Xcode/GiroCrab.xcodeproj/project.pbxproj
changed="$(git status --porcelain --untracked-files=all -- GiroCrabApp girocrab-core uniffi-bindgen .cargo Cargo.toml Cargo.lock \
  rust-toolchain.toml build-xcframework.sh ':!GiroCrabApp/TestFlight' ":!$project")"
settings="$(git diff --no-ext-diff --no-color -U0 HEAD -- "$project" | grep -E '^[-+]' | grep -vE '^(---|\+\+\+) |^[-+][[:space:]]*(MARKETING_VERSION|CURRENT_PROJECT_VERSION) = [0-9.]+;$' || true)"
[ -z "$settings" ] || changed="$changed${changed:+$'\n'} $project:"$'\n'"$settings"
if [ -n "$changed" ]; then
  echo "error: uncommitted changes would be built, but no iPhone/iPad check has seen them:" >&2
  echo "$changed" >&2
  echo "       Commit or remove them first. $override" >&2
  exit 1
fi

repo="$(gh repo view --json nameWithOwner -q .nameWithOwner)" || cannot_ask "for the repository"
runs="$(gh api "repos/$repo/actions/workflows/$WORKFLOW/runs?head_sha=$sha&per_page=100" \
  --jq ".workflow_runs[] | select(.head_sha == \"$sha\") | \"\(.status) \(.conclusion) \(.html_url)\"")" \
  || cannot_ask "for the runs of $WORKFLOW"

# Newest run first. One that passed is enough: it tested this very commit.
passed="" running="" failed=""
while read -r status conclusion url; do
  case "$status $conclusion" in
    " ") ;;
    "completed success") passed="${passed:-$url}" ;;
    "completed "*) failed="${failed:-$url ($conclusion)}" ;;
    *) running="${running:-$url ($status)}" ;;
  esac
done <<<"$runs"

if [ -n "$passed" ]; then
  echo "==> iPhone/iPad check passed for ${sha:0:12}: $passed"
  exit 0
fi
if [ -n "$running" ]; then
  echo "error: the iPhone/iPad check for ${sha:0:12} is not finished yet: $running" >&2
  echo "       Start the release again once it is green. $override" >&2
  exit 1
fi

# A run starts from a branch, not from a commit: name one that points at HEAD, or how to make one.
on_github=1
if ! branches="$(gh api "repos/$repo/commits/$sha/branches-where-head" --jq '.[].name' 2>&1)"; then
  case "$branches" in
    *"No commit found"*) on_github=0 branches="" ;;
    *) echo "$branches" >&2; cannot_ask "for the branches of ${sha:0:12}" ;;
  esac
fi
if [ "$on_github" -eq 0 ]; then
  echo "error: the commit ${sha:0:12} is not on GitHub yet, so nothing has checked it." >&2
elif [ -n "$failed" ]; then
  echo "error: the iPhone/iPad check for ${sha:0:12} did NOT pass: $failed" >&2
else
  echo "error: the iPhone/iPad check has not run for ${sha:0:12} yet." >&2
fi
{
  echo "       Start it, about 1.5 to 2 hours plus the wait for a free Mac:"
  if grep -qxF main <<<"$branches"; then branch=main; else branch="$(head -n 1 <<<"$branches")"; fi
  if [ -z "$branch" ]; then
    branch="ios-check-${sha:0:12}"
    echo "         git push origin $sha:refs/heads/$branch"
  fi
  echo "         gh workflow run $WORKFLOW -R $repo --ref $branch"
  echo "       Start the release again on the same commit once it is green. $override"
} >&2
exit 1
