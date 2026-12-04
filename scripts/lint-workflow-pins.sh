#!/usr/bin/env bash
# Every external `uses: owner/repo@ref` in .github/workflows/*.yml is pinned to a full 40-character
# commit SHA (supply-chain hardening). Keep the readable version as a trailing comment (`# v1.2.3`).
# Local actions (`./…`) are exempt; Dependabot (github-actions) keeps the pins current.
set -euo pipefail
cd "$(dirname "$0")/.."
bad=$(grep -nE '^[[:space:]]*(-[[:space:]]*)?uses:' .github/workflows/*.yml \
    | grep -vE 'uses:[[:space:]]*(\./|"?\./)' \
    | grep -vE 'uses:[[:space:]]*[^[:space:]#@]+@[0-9a-f]{40}([[:space:]]|$)' || true)
if [ -n "$bad" ]; then
    echo "lint-workflow-pins: external actions must be pinned to a 40-character commit SHA:" >&2
    echo "$bad" >&2
    exit 1
fi
