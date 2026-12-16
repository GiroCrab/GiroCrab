#!/usr/bin/env bash
# Sets the version of GiroCrabLinux (Cargo.toml + the package entry in Cargo.lock) to a release tag's
# version and, for a stable tag, makes the AppStream metainfo (shown by `flatpak info`) list it as the
# newest release (#3192). Run by release.yml before the Flatpak and Debian builds.
#   scripts/set-linux-version.sh <tag>      e.g. v0.9.4 or v0.9.4-nightly.20261216
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
TAG="${1:?usage: $0 <tag>}"
VER="${TAG#v}"
[[ "$VER" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-beta\.[0-9]+|-nightly\.[0-9]{8})?$ ]] \
  || { echo "error: '$TAG' is not vX.Y.Z[-beta.N|-nightly.YYYYMMDD]" >&2; exit 2; }
python3 -I - "$VER" "$(date -u +%Y-%m-%d)" <<'PY'
import re, sys
ver, today = sys.argv[1], sys.argv[2]

def patch(path, pattern, repl):
    s = open(path, encoding="utf-8").read()
    s, n = re.subn(pattern, repl, s, count=1, flags=re.M)
    if n != 1:
        sys.exit(f"error: version line not found in {path}")
    open(path, "w", encoding="utf-8").write(s)

patch("GiroCrabLinux/Cargo.toml", r'^(version = ")[^"]+(")', lambda m: m.group(1) + ver + m.group(2))
patch("GiroCrabLinux/Cargo.lock", r'(^name = "girocrab-linux"\nversion = ")[^"]+(")',
      lambda m: m.group(1) + ver + m.group(2))

# Only a stable release is listed in the metainfo (a pre-release version is not valid there).
if "-" not in ver:
    meta = "GiroCrabLinux/packaging/de.girocrab.GiroCrab.metainfo.xml"
    s = open(meta, encoding="utf-8").read()
    entry = f'<release version="{ver}" date="{today}"/>'
    existing = re.compile(rf'<release version="{re.escape(ver)}" date="[^"]*"/>')
    if existing.search(s):
        s = existing.sub(entry, s, count=1)
    else:
        s, n = re.subn(r'(<releases>\n)', lambda m: m.group(1) + "    " + entry + "\n", s, count=1)
        if n != 1:
            sys.exit(f"error: <releases> not found in {meta}")
    open(meta, "w", encoding="utf-8").write(s)
PY
grep -m1 '^version' GiroCrabLinux/Cargo.toml
