#!/usr/bin/env bash
# Jeder Hauptbereich (MainColumn) steht in docs/ui-screens.tsv.
set -euo pipefail
cd "$(dirname "$0")/.."
exec python3 -I scripts/ui-screens.py check
