#!/usr/bin/env bash
# Verifies that every direct dependency (all workspace Cargo.toml files and
# GiroCrabApp/Package.swift) is mentioned in THIRD_PARTY_NOTICES.md.
# Swift packages are pinned with `exact:` (Package.resolved is not committed), and their
# notices row names that version: an upgrade changes both in the same PR, on purpose.
# Usage: scripts/check-third-party-notices.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
NOTICES="$ROOT/THIRD_PARTY_NOTICES.md"
missing=()

# --- Rust: names under any [*dependencies] table of the workspace manifests ---
for manifest in "$ROOT/Cargo.toml" "$ROOT/girocrab-core/Cargo.toml" "$ROOT/girocrab-mcp/Cargo.toml" "$ROOT/girocrab-pipe/Cargo.toml" \
  "$ROOT/uniffi-bindgen/Cargo.toml" "$ROOT/tools/gen-bic-directory/Cargo.toml" \
  "$ROOT/tools/gen-fints-directory/Cargo.toml"; do
  [ -f "$manifest" ] || continue
  while IFS= read -r dep; do
    grep -qF "\`$dep\`" "$NOTICES" || missing+=("crate $dep ($(basename "$(dirname "$manifest")")/Cargo.toml)")
  done < <(awk '
    /^\[/ { indeps = ($0 ~ /dependencies\]$/) ; next }
    indeps && /^[A-Za-z0-9_-]+[ \t]*=/ { sub(/[ \t]*=.*/, ""); print }
  ' "$manifest")
done

# --- Swift: every `.package(...)` declaration, one at a time, also over several lines ---
# Local `path:` packages are exempt; every other one needs `url:` and `exact: "X.Y.Z"`.
# Comment lines are dropped first (a URL's `//` stays: only lines that start with `//`).
while IFS= read -r decl; do
  case "$decl" in *'url:'*) ;; *'path:'*) continue ;; esac
  pkg=$(sed -nE 's|.*url: *"[^"]*/([^/"]+)".*|\1|p' <<<"$decl")
  pkg=${pkg%.git}
  version=$(sed -nE 's|.*[(,] *exact: *"([^"]+)".*|\1|p' <<<"$decl")
  if [ -z "$pkg" ]; then
    missing+=("Swift package declaration not understood: $decl (GiroCrabApp/Package.swift)")
  elif [ -z "$version" ]; then
    missing+=("Swift package $pkg: pin it with exact: \"X.Y.Z\" in GiroCrabApp/Package.swift")
  elif ! grep -iF "$pkg" "$NOTICES" | grep -qF "\`$version\`"; then
    missing+=("Swift package $pkg $version (GiroCrabApp/Package.swift; row with \`$version\`)")
  fi
done < <(sed -E 's|^[[:space:]]*//.*||' "$ROOT/GiroCrabApp/Package.swift" | tr '\n' ' ' \
  | grep -oE '\.package\([^)]*\)?')

if [ "${#missing[@]}" -gt 0 ]; then
  echo "THIRD_PARTY_NOTICES.md is out of date. Missing entries:" >&2
  printf '  - %s\n' "${missing[@]}" >&2
  echo "Add them (name, version, license) to THIRD_PARTY_NOTICES.md in the same commit." >&2
  exit 1
fi
echo "THIRD_PARTY_NOTICES.md covers all direct dependencies."
