#!/usr/bin/env bash
# Tests touching UserDefaults.standard must be marked serial; suites need a unique name
# that leaves no file in ~/Library/Preferences (testDefaultsSuite).
set -euo pipefail
cd "$(dirname "$0")/.."
fail=0
for f in $(grep -rlE 'UserDefaults\.standard|UserDefaults\(\)' GiroCrabApp/Tests || true); do
  grep -q '^// test: serial-defaults' "$f" || { echo "$f: uses UserDefaults.standard without '// test: serial-defaults'"; fail=1; }
done
if grep -rnE 'suiteName: *"[^"]' GiroCrabApp/Tests; then
  echo "suite literal above: use testDefaultsSuite(\"<label>\")"; fail=1
fi
if grep -rnE '(suite|suiteName|domain)(: *String)? = "[^"]' GiroCrabApp/Tests; then
  echo "suite name above leaves a plist behind: use testDefaultsSuite(\"<label>\")"; fail=1
fi
exit $fail
