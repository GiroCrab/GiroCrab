#!/usr/bin/env bash
# Tests touching UserDefaults.standard must be marked serial. Every other class keeps its settings
# in memory (AppDefaults) and runs in parallel, unless its marker names a timing reason:
# `// test: serial-defaults (timing: <why>)`. Suites need a unique name that leaves no file in
# ~/Library/Preferences (testDefaultsSuite).
set -euo pipefail
cd "$(dirname "$0")/.."
fail=0
# a use in code; a line that is only a comment does not count
use='^[[:space:]]*([^/*[:space:]].*)?(UserDefaults\.standard|UserDefaults\(\))'
for f in $(grep -rlE "$use" GiroCrabApp/Tests || true); do
  grep -q '^// test: serial-defaults' "$f" || { echo "$f: uses UserDefaults.standard without '// test: serial-defaults'"; fail=1; }
done
for f in $(grep -rl '^// test: serial-defaults' GiroCrabApp/Tests || true); do
  grep -qE "^// test: serial-defaults \(timing: .+\)|$use" "$f" \
    || { echo "$f: '// test: serial-defaults' without UserDefaults.standard: remove the marker (the class runs in parallel) or name the reason: (timing: <why>)"; fail=1; }
done
if grep -rnE 'suiteName: *"[^"]' GiroCrabApp/Tests; then
  echo "suite literal above: use testDefaultsSuite(\"<label>\")"; fail=1
fi
if grep -rnE '(suite|suiteName|domain)(: *String)? = "[^"]' GiroCrabApp/Tests; then
  echo "suite name above leaves a plist behind: use testDefaultsSuite(\"<label>\")"; fail=1
fi
exit $fail
