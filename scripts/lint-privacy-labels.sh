#!/usr/bin/env bash
# Also picked up by verify-fast.sh. No Git history needed on shallow CI checkouts.
set -euo pipefail
cd "$(dirname "$0")/.."
python3 -m unittest scripts.test_privacy_labels
exec python3 scripts/privacy_labels.py
