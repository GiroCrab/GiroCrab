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
for manifest in "$ROOT/Cargo.toml" "$ROOT/girocrab-core/Cargo.toml" "$ROOT/girocrab-mcp/Cargo.toml" \
  "$ROOT/uniffi-bindgen/Cargo.toml" "$ROOT/tools/gen-bic-directory/Cargo.toml"; do
  [ -f "$manifest" ] || continue
  while IFS= read -r dep; do
    grep -qF "\`$dep\`" "$NOTICES" || missing+=("crate $dep ($(basename "$(dirname "$manifest")")/Cargo.toml)")
  done < <(awk '
    /^\[/ { indeps = ($0 ~ /dependencies\]$/) ; next }
    indeps && /^[A-Za-z0-9_-]+[ \t]*=/ { sub(/[ \t]*=.*/, ""); print }
  ' "$manifest")
done

# --- Swift: `.package(url: ".../Name", exact: "X.Y.Z")` entries ---
while IFS= read -r line; do
  pkg=$(sed -E 's|.*\.package\(url: *"[^"]*/([^/"]+)".*|\1|; s|\.git$||' <<<"$line")
  version=$(sed -nE 's|.*[(,] *exact: *"([^"]+)".*|\1|p' <<<"$line")
  if [ -z "$version" ]; then
    missing+=("Swift package $pkg: pin it with exact: \"X.Y.Z\" in GiroCrabApp/Package.swift")
  elif ! grep -iF "$pkg" "$NOTICES" | grep -qF "\`$version\`"; then
    missing+=("Swift package $pkg $version (GiroCrabApp/Package.swift; row with \`$version\`)")
  fi
done < <(grep '\.package(url:' "$ROOT/GiroCrabApp/Package.swift")

if [ "${#missing[@]}" -gt 0 ]; then
  echo "THIRD_PARTY_NOTICES.md is out of date. Missing entries:" >&2
  printf '  - %s\n' "${missing[@]}" >&2
  echo "Add them (name, version, license) to THIRD_PARTY_NOTICES.md in the same commit." >&2
  exit 1
fi
echo "THIRD_PARTY_NOTICES.md covers all direct dependencies."
