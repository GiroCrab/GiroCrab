#!/usr/bin/env bash
# Swift tests in two phases: everything in parallel except the classes marked
# `// test: serial-defaults`, then those serially (they share UserDefaults.standard or depend on timing).
#
# In the parallel phase each test class gets a process of its own. `swift test --parallel` starts one
# per test, and starting over 2000 processes took longer than many of the tests. A class whose tests
# disturb each other in one process is marked `// test: own-process` and gets one process per test.
# So does every class with "--fresh-vault": that vault file exists once per process, and work of
# the previous test may still hold it.
# Arguments go to `swift build` / `swift test` (e.g. -q).
set -euo pipefail
cd "$(dirname "$0")/../GiroCrabApp"

# Names of the XCTestCase classes in files with a line matching $1, one per line.
classes_with() {
  { grep -rlE -e "$1" Tests || true; } \
    | { xargs grep -hoE 'class [A-Za-z0-9_]+ *: *XCTestCase' /dev/null || true; } \
    | sed -E 's/class ([A-Za-z0-9_]+).*/\1/' | sort -u
}
serial=$(classes_with '^// test: serial-defaults' | paste -sd'|' -)
own=$(classes_with '^// test: own-process|"--fresh-vault"' | paste -sd'|' -)
none='^$' # matches no test name
serial_pattern=${serial:+"\\.(${serial})/"}
own_pattern=${own:+"\\.(${own})/"}

swift build --build-tests "$@"
bundles=$(find "$(swift build --show-bin-path "$@")/" -maxdepth 1 -name '*.xctest')
[ "$(grep -c . <<<"$bundles")" = 1 ] || { echo "error: expected one test bundle, found: ${bundles:-none}" >&2; exit 1; }

work=$(mktemp -d "${TMPDIR:-/tmp}/girocrab-swift-tests.XXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir "$work/logs"

# Swift Testing tests end in "()"; xctest does not run them, `swift test` does (below).
swift test list --skip-build "$@" | grep / | grep -v ')$' | grep -vE "${serial_pattern:-$none}" | sort > "$work/expected"
{
  grep -E "${own_pattern:-$none}" "$work/expected" || true
  grep -vE "${own_pattern:-$none}" "$work/expected" | cut -d/ -f1 | sort -u
} > "$work/units"

# `exec`: every test process is a child of the same xargs. The demo vault is seeded once per parent
# process and then copied (AppModel.demoVaultTemplate).
# SWIFT_TESTING_ENABLED=0: those tests run once, below.
WORK=$work BUNDLE=$bundles XCTEST=$(xcrun --find xctest) SWIFT_TESTING_ENABLED=0 \
  xargs -P "$(sysctl -n hw.ncpu)" -I{} bash -c \
  'echo "$1"; exec "$XCTEST" -XCTest "$1" "$BUNDLE" > "$WORK/logs/${1//\//.}.log" 2>&1' _ {} \
  < "$work/units" || touch "$work/not-ok"

while read -r unit; do
  grep -q "^Test Suite 'Selected tests' passed" "$work/logs/${unit//\//.}.log" || echo "$unit" >> "$work/failed"
done < "$work/units"

status=0
if [ -s "$work/failed" ]; then
  while read -r unit; do
    echo "--- $unit"
    cat "$work/logs/${unit//\//.}.log"
  done < "$work/failed"
  echo "error: failed: $(paste -sd' ' "$work/failed")" >&2
  status=1
elif [ -e "$work/not-ok" ]; then
  echo "error: a test process ended with an error although its tests passed" >&2
  status=1
fi
# A crash or a wrong name must not drop tests silently.
cat "$work"/logs/*.log \
  | sed -nE "s/^Test Case '-\[([^ ]+) ([^]]+)\]' (passed|failed|skipped).*/\1\/\2/p" | sort > "$work/ran"
if ! diff "$work/expected" "$work/ran" > "$work/missing"; then
  echo "error: listed but not run (<) or run but not listed (>):" >&2
  cat "$work/missing" >&2
  status=1
fi
echo "Parallel phase: $(grep -c . "$work/ran") of $(grep -c . "$work/expected") tests ran"

swift test --skip-build --disable-xctest "$@" || status=1
if [ -n "$serial" ]; then
  swift test --skip-build --disable-swift-testing --filter "$serial_pattern" "$@" || status=1
fi
exit $status
