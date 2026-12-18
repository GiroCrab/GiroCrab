#!/usr/bin/env bash
# The Linux port names the release it belongs to in three places besides the workspace version
# ([workspace.package] in Cargo.toml, which the app itself reads): GiroCrabLinux/Cargo.toml,
# its Cargo.lock entry and the newest <release> of the AppStream metainfo (what `flatpak info`
# shows). A version bump has to move them together (#3192); release.yml stamps them again with
# scripts/set-linux-version.sh as a safety net.
# Check the Windows workspace here too (#2867): local and CI builds use its package version
# for the app and installer. Release and nightly jobs stamp their tag separately.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
python3 -I - <<'PY'
import re, sys

def read(path):
    return open(path, encoding="utf-8").read()

ws = re.search(r'^\[workspace\.package\]\n(?:[^\[]*?\n)?version *= *"([^"]+)"', read("Cargo.toml"), re.M)
if not ws:
    sys.exit("lint-linux-version: no version in [workspace.package] of Cargo.toml")
want = ws.group(1)

found = {
    "GiroCrabLinux/Cargo.toml": re.search(r'^version *= *"([^"]+)"', read("GiroCrabLinux/Cargo.toml"), re.M),
    "GiroCrabLinux/Cargo.lock (girocrab-linux)": re.search(
        r'^name = "girocrab-linux"\nversion = "([^"]+)"', read("GiroCrabLinux/Cargo.lock"), re.M),
    "GiroCrabLinux/packaging/de.girocrab.GiroCrab.metainfo.xml (first <release>)": re.search(
        r'<releases>\s*<release version="([^"]+)"', read("GiroCrabLinux/packaging/de.girocrab.GiroCrab.metainfo.xml")),
    "GiroCrabWindows/Cargo.toml": re.search(r'^version *= *"([^"]+)"', read("GiroCrabWindows/Cargo.toml"), re.M),
    "GiroCrabWindows/Cargo.lock (girocrab-windows)": re.search(
        r'^name = "girocrab-windows"\nversion = "([^"]+)"', read("GiroCrabWindows/Cargo.lock"), re.M),
}
bad = {k: m.group(1) if m else 'not found' for k, m in found.items() if not m or m.group(1) != want}
if bad:
    lines = [f"  {path}: {version}" for path, version in bad.items()]
    for port in ("Linux", "Windows"):
        if any(path.startswith(f"GiroCrab{port}/") for path in bad):
            lines.append(f"Run scripts/set-{port.lower()}-version.sh v{want}")
    sys.exit(f"lint-linux-version: expected {want} (workspace version), found:\n" + "\n".join(lines))
PY
