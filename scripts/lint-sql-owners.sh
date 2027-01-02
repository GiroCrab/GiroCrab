#!/usr/bin/env bash
# Structural SQL write-ownership and transaction INSERT stamp allowlist.
# Rules live in scripts/sql-owners.tsv; logic and unit tests in scripts/lint_sql_owners.py.
set -euo pipefail
exec python3 -I "$(dirname "$0")/lint_sql_owners.py"
