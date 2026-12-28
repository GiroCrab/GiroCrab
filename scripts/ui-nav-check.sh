#!/usr/bin/env bash
# Navigations-UI-Tests (XCUITest) auf iPhone und iPad im Simulator.
# Prüft, dass sich die Hauptansichten und die Seitenleiste öffnen lassen und die Buchungsliste scrollt.
# Verwendung: scripts/ui-nav-check.sh [iphone|ipad|both|package] [Testname …]
#   Testname z. B. NavigationTests/testWealthOpens
#   package: statt der Navigation die Swift-Package-Tests (GiroCrabApp/Tests) auf dem iPhone, z. B. mit GiroCodeTests
# Die App wird einmal gebaut, dann laufen die Tests je Gerät auf der neuesten installierten iOS-Version.
# Ergebnisse in build/ui-nav-check/: <gerät>.xcresult (bei Fehlern mit Screenshot, Video und UI-Hierarchie),
# <gerät>.log und build.log (package: package.xcresult, package.log, package-build.log). Der Build-Ordner (~1 GB) wird danach gelöscht, es sei denn KEEP_BUILD=1 ist gesetzt
# (dann sind Folgeläufe schneller).
# Exit-Code: 0 = Tests liefen, keiner schlug fehl; 1 = Testfehler; 2 = Setup (xcframework, Build oder Teststart);
#   3 = kein Simulator; 4 = kein Test ausgeführt (z. B. falscher Testname). Bei „both“ gilt der kleinste Code über 0;
#   64 = falscher Aufruf.
set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/build/ui-nav-check"
which="${1:-both}"
[ $# -ge 1 ] && shift
case "$which" in iphone|ipad|both|package) ;; *) echo "Verwendung: $0 [iphone|ipad|both|package] [Testname …]" >&2; exit 64 ;; esac
target=GiroCrabNavigationTests
suite=(-project "$ROOT/GiroCrabApp/Xcode/GiroCrab.xcodeproj" -scheme GiroCrabNavigationTests)
testing=() buildlog=build
if [ "$which" = package ]; then # ohne -project nimmt xcodebuild das Package im aktuellen Ordner
  target=GiroCrabUITests
  suite=(-scheme GiroCrabApp-Package) buildlog=package-build
  # nacheinander: einige Tests teilen sich UserDefaults.standard; ein hängender Test endet nach einer Minute
  testing=(-parallel-testing-enabled NO -test-timeouts-enabled YES -default-test-execution-time-allowance 60)
fi
cd "$ROOT/GiroCrabApp" || exit 2
only=()
for t in "$@"; do only+=("-only-testing:$target/$t"); done

"$ROOT/build-xcframework.sh" --check --need-sim || { echo "xcframework passt nicht zum Core oder hat keinen iOS-Simulator-Slice: ./build-xcframework.sh (ohne --macos-only/--no-sim)" >&2; exit 2; }

sdk="$(xcrun --sdk iphonesimulator --show-sdk-version)"
udid() { # Name-Muster -> UDID aus der neuesten iOS-Laufzeit mit passendem Gerät, die dieses Xcode bedienen kann
  xcrun simctl list devices available -j | jq -r --arg name "$1" --arg sdk "$sdk" '
    [ .devices | to_entries[] | select(.key | contains("SimRuntime.iOS-"))
      | {os: (.key | split("iOS-")[1] | split("-") | map(tonumber)), found: [.value[] | select(.name | test($name))]}
      | select(.found != [] and .os <= ($sdk | split(".") | map(tonumber))) ] | sort_by(.os) | last | .found[0].udid // empty'
}

device() { # UDID -> Name und Laufzeit, z. B. "iPhone 17, iOS-27-0"
  xcrun simctl list devices available -j | jq -r --arg id "$1" \
    '.devices | to_entries[] | (.key | split(".") | last) as $os | .value[] | select(.udid == $id) | "\(.name), \($os)"'
}

report() { # Zeile ausgeben, in GitHub Actions auch in die Zusammenfassung
  echo "$1"
  [ -z "${GITHUB_STEP_SUMMARY:-}" ] || printf '%s\n\n' "$1" >> "$GITHUB_STEP_SUMMARY"
}

minutes() { echo "$(( SECONDS / 60 )):$(printf '%02d' $(( SECONDS % 60 ))) min"; } # seit SECONDS=0

xcode() { # <Logname> <Argumente …>: ganze Ausgabe ins Log, Testergebnisse und Fehler auch auf die Konsole
  local log="$OUT/$1.log"; shift
  xcodebuild "$@" "${suite[@]}" \
    -derivedDataPath "$OUT/dd" CODE_SIGNING_ALLOWED=NO 2>&1 | tee "$log" \
    | grep --line-buffered -E "^Test Case .*(passed|failed|skipped)|error:|^\*\* "
  return "${PIPESTATUS[0]}"
}

verdict() { # <Gerät> <Exit-Code von xcodebuild> -> Exit-Code nach der Liste oben
  local result="$OUT/$1.xcresult" summary total passed failed skipped counts
  summary="$(xcrun xcresulttool get test-results summary --path "$result" --compact 2>/dev/null)"
  read -r total passed failed skipped <<< "$(jq -r '"\(.totalTestCount) \(.passedTests) \(.failedTests) \(.skippedTests)"' <<< "$summary" 2>/dev/null)"
  counts="${total:-0} Tests, ${passed:-0} bestanden, ${failed:-0} fehlgeschlagen, ${skipped:-0} übersprungen, $(minutes)"
  if [ "${skipped:-0}" -gt 0 ]; then # nie stillschweigend: jeder übersprungene Test mit Grund
    xcrun xcresulttool get test-results tests --path "$result" --compact 2>/dev/null | jq -r '
      .. | objects | select(.nodeType? == "Test Case" and .result? == "Skipped")
      | "- übersprungen: \(.nodeIdentifier) (\([.children[]?.name] | join(", ")))"' | while IFS= read -r line; do report "$line"; done
  fi
  if [ "${failed:-0}" -gt 0 ]; then
    report "$1: Testfehler – $counts"
    report "$(jq -r '.testFailures[]? | "- \(.testIdentifierString): \(.failureText)"' <<< "$summary")"
    return 1
  elif [ "$2" -ne 0 ]; then
    report "$1: Teststart gescheitert (xcodebuild: $2) – $counts"; return 2
  elif [ -z "$total" ]; then # kein Nachweis ist nicht „kein Test“
    report "$1: Ergebnis nicht lesbar, siehe $1.log"; return 2
  elif [ $(( ${total:-0} - ${skipped:-0} )) -le 0 ]; then
    report "$1: kein Test ausgeführt – $counts"; return 4
  fi
  report "$1: bestanden – $counts"
}

run() { # <Gerät> <UDID>
  report "$1: $(device "$2")"
  SECONDS=0
  xcode "$1" test-without-building -destination "id=$2" -resultBundlePath "$OUT/$1.xcresult" \
    ${testing[@]+"${testing[@]}"} ${only[@]+"${only[@]}"}
  verdict "$1" "$?"
}

rc=0
worst() { if [ "$1" -ne 0 ] && { [ "$rc" -eq 0 ] || [ "$1" -lt "$rc" ]; }; then rc=$1; fi; }
names=() ids=()
add() { # <Gerät> <Name-Muster …>, das erste mit Treffer gilt
  local device="$1" id="" name; shift
  rm -rf "$OUT/$device.xcresult" "$OUT/$device.log" # auch wenn schon der Build scheitert, bleibt kein altes Ergebnis liegen
  for name in "$@"; do [ -n "$id" ] || id="$(udid "$name")"; done
  if [ -n "$id" ]; then names+=("$device"); ids+=("$id"); else report "$device: kein Simulator gefunden"; worst 3; fi
}
case "$which" in iphone|both) add iphone '^iPhone [0-9]' '^iPhone ' ;; esac
case "$which" in package) add package '^iPhone [0-9]' '^iPhone ' ;; esac
case "$which" in ipad|both) add ipad '^iPad Pro' ;; esac
[ ${#ids[@]} -gt 0 ] || exit "$rc"

mkdir -p "$OUT"
report "$(xcodebuild -version | paste -sd' ' -)"
SECONDS=0
if xcode "$buildlog" build-for-testing -destination "id=${ids[0]}"; then # dasselbe Programm läuft auf iPhone und iPad
  report "Build: $(minutes)"
  for i in "${!ids[@]}"; do run "${names[$i]}" "${ids[$i]}"; worst $?; done
else
  report "Build gescheitert nach $(minutes), siehe $buildlog.log"; worst 2
fi
[ "${KEEP_BUILD:-0}" = 1 ] || rm -rf "$OUT/dd"
exit "$rc"
