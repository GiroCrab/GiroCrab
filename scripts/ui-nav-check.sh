#!/usr/bin/env bash
# Navigations-UI-Tests (XCUITest) auf iPhone und iPad im Simulator.
# Prüft, dass sich die Hauptansichten und die Seitenleiste öffnen lassen und die Buchungsliste scrollt.
# Verwendung: scripts/ui-nav-check.sh [iphone|ipad|both] [Testname …]
#   Testname z. B. NavigationTests/testWealthOpens
# Ergebnisse (xcresult) liegen unter build/ui-nav-check/; bei Erfolg ohne Anhänge, bei Fehlern mit Screenshot,
# Video und UI-Hierarchie. Der Build-Ordner (~1 GB) wird danach gelöscht, es sei denn KEEP_BUILD=1 gesetzt ist
# (dann sind Folgeläufe schneller).
set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/build/ui-nav-check"
which="${1:-both}"
[ $# -ge 1 ] && shift
case "$which" in iphone|ipad|both) ;; *) echo "Verwendung: $0 [iphone|ipad|both] [Testname …]" >&2; exit 64 ;; esac
only=()
for t in "$@"; do only+=("-only-testing:GiroCrabNavigationTests/$t"); done

"$ROOT/build-xcframework.sh" --check --need-sim || { echo "xcframework passt nicht zum Core oder hat keinen iOS-Simulator-Slice: ./build-xcframework.sh (ohne --macos-only/--no-sim)" >&2; exit 2; }

udid() { # Name-Muster -> erste verfügbare Simulator-UDID
  xcrun simctl list devices available | grep -E "$1" | grep -Eo '[0-9A-F]{8}(-[0-9A-F]{4}){3}-[0-9A-F]{12}' | head -1
}

run() { # <Bezeichnung> <UDID>
  [ -n "$2" ] || { echo "$1: kein Simulator gefunden" >&2; return 2; }
  rm -rf "$OUT/$1.xcresult"
  mkdir -p "$OUT"
  xcodebuild -quiet test -project "$ROOT/GiroCrabApp/Xcode/GiroCrab.xcodeproj" \
    -scheme GiroCrabNavigationTests -destination "id=$2" \
    -derivedDataPath "$OUT/dd" -resultBundlePath "$OUT/$1.xcresult" \
    CODE_SIGNING_ALLOWED=NO ${only[@]+"${only[@]}"} 2>&1 | tail -n 40
  return "${PIPESTATUS[0]}"
}

rc=0
case "$which" in iphone|both) run iphone "$(udid '^ *iPhone ')" || rc=1 ;; esac
case "$which" in ipad|both) run ipad "$(udid '^ *iPad Pro')" || rc=1 ;; esac
[ "${KEEP_BUILD:-0}" = 1 ] || rm -rf "$OUT/dd"
exit $rc
