#!/usr/bin/env bash
# Tests touching UserDefaults.standard must be marked serial, and only those: every other class
# keeps its settings in memory (AppDefaults) and runs in parallel. Suites need a unique name
# that leaves no file in ~/Library/Preferences (testDefaultsSuite).
set -euo pipefail
cd "$(dirname "$0")/.."
fail=0
for f in $(grep -rlE 'UserDefaults\.standard|UserDefaults\(\)' GiroCrabApp/Tests || true); do
  grep -q '^// test: serial-defaults' "$f" || { echo "$f: uses UserDefaults.standard without '// test: serial-defaults'"; fail=1; }
done
for f in $(grep -rl '^// test: serial-defaults' GiroCrabApp/Tests || true); do
  grep -v '^// test: serial-defaults' "$f" | grep -qE 'UserDefaults\.standard|UserDefaults\(\)' \
    || { echo "$f: '// test: serial-defaults' without UserDefaults.standard: remove the marker, the class runs in parallel"; fail=1; }
done
if grep -rnE 'suiteName: *"[^"]' GiroCrabApp/Tests; then
  echo "suite literal above: use testDefaultsSuite(\"<label>\")"; fail=1
fi
if grep -rnE '(suite|suiteName|domain)(: *String)? = "[^"]' GiroCrabApp/Tests; then
  echo "suite name above leaves a plist behind: use testDefaultsSuite(\"<label>\")"; fail=1
fi
exit $fail
