#!/usr/bin/env bash
# Werbe-Screenshots (README + girocrab.de) nach einem stabilen Release neu aufnehmen, wenn sich die Oberfläche
# seit dem vorigen stabilen Tag deutlich geändert hat. Aufruf: scripts/notarize.sh am Ende, oder von Hand.
#
#   scripts/release-site-shots.sh vX.Y.Z [--force] [--no-ios]
#
#   Schwelle: SITE_SHOTS_MIN_LINES (Standard 300) geänderte Zeilen in GiroCrabApp/Sources seit dem vorigen
#   stabilen Tag; --force nimmt immer auf. Ablauf: macOS-App bauen (swift build), Bilder aus
#   docs/screenshots/site-shots.tsv aufnehmen (scripts/site_shots.py), Vergleichsseite öffnen, nachfragen.
#   Bei "j": README-Bilder als PR (Branch chore/screenshots-<tag>), Website-Bilder direkt auf main von
#   girocrab.de (Checkout ../girocrab.de bzw. GIROCRAB_SITE_DIR, muss sauber sein).
#   Ohne Terminal (keine Rückfrage möglich) wird nichts aufgenommen.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

TAG="${1:-}"; shift || true
FORCE=0; IOS=(--ios)
while [ $# -gt 0 ]; do
  case "$1" in
    --force) FORCE=1 ;;
    --no-ios) IOS=() ;;
    *) echo "error: unknown option $1" >&2; exit 2 ;;
  esac
  shift
done
[[ "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "usage: $0 vX.Y.Z [--force] [--no-ios]" >&2; exit 2; }

PREV="$(git tag -l 'v*' --sort=-v:refname | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | grep -vxF "$TAG" | head -1 || true)"
LINES=0
[ -n "$PREV" ] && LINES="$(git diff --numstat "$PREV" HEAD -- GiroCrabApp/Sources | awk '{s += $1 + $2} END {print s + 0}')"
MIN="${SITE_SHOTS_MIN_LINES:-300}"
if [ "$FORCE" -eq 0 ] && [ "$LINES" -lt "$MIN" ]; then
  echo "==> Screenshots: $LINES UI lines changed since ${PREV:-?} (< $MIN) – kept."
  exit 0
fi
if [ ! -t 0 ]; then
  echo "==> Screenshots: $LINES UI lines changed since ${PREV:-?}, but no terminal to confirm. Later: $0 $TAG"
  exit 0
fi

echo "==> Screenshots: $LINES UI lines changed since ${PREV:-?} – re-shooting README + girocrab.de images"
OUT="$ROOT/build/ui-shots/site"
if [ "${#IOS[@]}" -gt 0 ]; then
  ./build-xcframework.sh --check --need-sim \
    || { echo "error: iOS shots need an up-to-date xcframework with an iOS simulator slice: ./build-xcframework.sh (without --macos-only/--no-sim), or use --no-ios." >&2; exit 2; }
fi
(cd GiroCrabApp && swift build -q)
COMPLETE=1
python3 -I scripts/ui-shots.py site "${IOS[@]}" --out "$OUT" \
  || { COMPLETE=0; echo "warning: not every screenshot was taken." >&2; }
open "$OUT/index.html" 2>/dev/null || echo "    Comparison: $OUT/index.html"
if [ "$COMPLETE" -eq 0 ]; then
  read -r -p "    Incomplete set (old images stay for the missing ones, README and site may disagree). Take over only the new ones anyway? [j/N] " ANSWER
else
  read -r -p "    Take over the new screenshots? [j/N] " ANSWER
fi
[[ "$ANSWER" =~ ^[jJyY]$ ]] || { echo "    Kept the old screenshots."; exit 0; }

SITE="${GIROCRAB_SITE_DIR:-$ROOT/../girocrab.de}"
if ! git -C "$SITE" rev-parse --is-inside-work-tree >/dev/null 2>&1 \
  || [ -n "$(git -C "$SITE" status --porcelain --untracked-files=no)" ]; then
  echo "error: $SITE is missing or has local changes – nothing taken over." >&2
  exit 1
fi
git -C "$SITE" pull -q --ff-only

TMP="$(mktemp -d)"
trap 'git worktree remove --force "$TMP/repo" >/dev/null 2>&1 || true; rm -rf "$TMP"' EXIT
BRANCH="chore/screenshots-$TAG"
git fetch -q origin main
git worktree add -q -B "$BRANCH" "$TMP/repo" origin/main
python3 -I scripts/site_shots.py apply "$OUT" --repo "$TMP/repo" --site "$SITE"

if [ -n "$(git -C "$TMP/repo" status --porcelain)" ]; then
  git -C "$TMP/repo" add docs/screenshots
  git -C "$TMP/repo" commit -q -m "docs: Screenshots für $TAG neu aufgenommen (Demo-Daten)"
  git -C "$TMP/repo" push -q --force origin "$BRANCH"
  (cd "$TMP/repo" && gh pr create --base main --head "$BRANCH" \
    --title "docs: Screenshots für $TAG neu aufnehmen" \
    --body "Erzeugt von \`scripts/release-site-shots.sh\` mit \`scripts/ui-shots.py site\` (nur Demo-Daten): $LINES geänderte UI-Zeilen seit $PREV. Vorher/Nachher: die Diff-Ansicht der Bilder." ) \
    || echo "warning: PR for $BRANCH not created (already open?)." >&2
fi
if ! git -C "$SITE" diff --quiet; then
  git -C "$SITE" commit -q -am "chore: Screenshots für $TAG neu aufgenommen"
  git -C "$SITE" push -q origin HEAD:main
  echo "    pushed screenshots to girocrab.de"
fi
