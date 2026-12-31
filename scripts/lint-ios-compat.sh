#!/usr/bin/env bash
# GiroCrabUI is also built for iOS. CI has no iOS Simulator job (too slow), so macOS-only
# APIs are caught here by grep instead: a use outside `#if os(macOS)` fails. The second part
# does the same for the tests and the names GiroCrabUI itself declares only for the Mac.
#
#   scripts/lint-ios-compat.sh      exits 1 and lists offending lines
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
fail=0

# macOS-only APIs (unavailable on iOS). Extend when another one bites.
PATTERN='homeDirectoryForCurrentUser|NSWorkspace\.shared|NSOpenPanel|NSSavePanel|toggleStyle[(][[:space:]]*[.]checkbox[[:space:]]*[)]|buttonStyle[(][[:space:]]*[.]link[[:space:]]*[)]'

# A branch counts as macOS-only if its condition is exactly os(macOS) or !os(iOS). GiroCrabUI
# builds for macOS and iOS only, so a branch after an iOS-only one (exactly `#if os(iOS)` /
# `#if !os(macOS)`, then `#elseif` / `#else`) is macOS-only too, and the `#else` of `#if os(macOS)`
# is checked. Any other condition (`&&`, `||`, parentheses) leaves its branches checked.
bad=$(find GiroCrabApp/Sources/GiroCrabUI -name '*.swift' -print0 | xargs -0 awk -v pat="$PATTERN" '
    function cond(l) {
        sub(/^[[:space:]]*#(else)?if[[:space:]]+/, "", l); sub(/[[:space:]]*\/\/.*$/, "", l); gsub(/[[:space:]]/, "", l)
        return l
    }
    function maconly(c) { c = cond(c); return c == "os(macOS)" || c == "!os(iOS)" }
    function iosonly(c) { c = cond(c); return c == "os(iOS)" || c == "!os(macOS)" }
    FNR == 1 { depth = 0 }
    /^[[:space:]]*#if[[:space:]]/ { depth++; m[depth] = maconly($0); ios[depth] = iosonly($0); next }
    /^[[:space:]]*#elseif[[:space:]]/ { m[depth] = ios[depth] || maconly($0); ios[depth] = ios[depth] || iosonly($0); next }
    /^[[:space:]]*#else/ { m[depth] = ios[depth]; next }
    /^[[:space:]]*#endif/ { depth--; next }
    {
        mac = 0
        for (i = 1; i <= depth; i++) if (m[i]) mac = 1
        if (!mac && $0 !~ /^[[:space:]]*\/\// && $0 ~ pat) print FILENAME ":" FNR ": " $0
    }
')
if [[ -n "$bad" ]]; then
    echo "macOS-only API outside #if os(macOS) (breaks the iOS build):" >&2
    echo "$bad" >&2
    fail=1
fi

# Tests: the package tests are built for iOS too, but only in the daily iOS check. Reports names that
# GiroCrabUI declares only for the Mac (files' own types and members, indented by at most 4 spaces)
# and a test uses outside `#if os(macOS)`. Compares names, not types, so it stays silent about a name
# that also exists elsewhere in GiroCrabUI, in the core or in the tests, and about Apple's own APIs.
python3 -I - <<'PY' || fail=1
import re, sys
from pathlib import Path

DIRECTIVE = re.compile(r"\s*#(if|elseif|else|endif)\b([^/]*)")
DECLARED = re.compile(r"\b(?:func|var|let|class|struct|enum|protocol|typealias|actor)\s+(\w+)|^\s*(?:indirect\s+)?case\s+(\w+)")
NOT_CODE = re.compile(r'"(?:\\.|[^"\\])*"|//.*')
PRIVATE = re.compile(r"\b(?:file)?private\b(?!\()")


def lines(path):
    """(number, code, whether only the Mac compiles it); branches count as in the check above."""
    branches = []
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if match := DIRECTIVE.match(line):
            kind, condition = match[1], re.sub(r"\s", "", match[2])
            if kind == "if":
                branches.append((False, False))
            mac, ios = branches.pop()
            if kind != "endif":  # after an iOS-only branch only the Mac is left
                branches.append((ios or condition in ("os(macOS)", "!os(iOS)"),
                                 kind != "else" and (ios or condition in ("os(iOS)", "!os(macOS)"))))
            continue
        yield number, NOT_CODE.sub('""', line), any(mac for mac, _ in branches)


def camel(name):
    return re.sub(r"_(\w)", lambda m: m[1].upper(), name)


mac, everywhere = set(), set()
for path in Path("GiroCrabApp/Sources/GiroCrabUI").rglob("*.swift"):
    for _, code, mac_only in lines(path):
        names = {a or b for a, b in DECLARED.findall(code)}
        if not mac_only:
            everywhere |= names
        elif re.match(r" {0,4}\S", code) and not PRIVATE.search(code):
            mac |= names
# What the core exports exists on both, e.g. `is_pending` of a booking as `isPending`.
for path in Path("girocrab-core/src").rglob("*.rs"):
    everywhere |= {camel(n) for n in re.findall(r"\bpub (?:async )?(?:fn |struct |enum )?(\w+)", path.read_text(encoding="utf-8"))}
tests = [(path, *line) for path in sorted(Path("GiroCrabApp/Tests").rglob("*.swift")) for line in lines(path)]
for _, _, code, mac_only in tests:
    if not mac_only:
        everywhere |= {a or b for a, b in DECLARED.findall(code)}

found = [(path, number, name) for path, number, code, mac_only in tests if not mac_only
         for name in sorted(set(re.findall(r"\w+", code)) & (mac - everywhere))]
for path, number, name in found:
    print(f"{path}:{number}: `{name}` ist nur auf dem Mac vorhanden, mit #if os(macOS) einklammern", file=sys.stderr)
sys.exit(bool(found))
PY
exit $fail
