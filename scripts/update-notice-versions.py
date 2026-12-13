#!/usr/bin/env python3
"""Follows patch updates of the Cargo lock files in THIRD_PARTY_NOTICES.md.

A crate row whose version is no longer in the section's lock file gets the one newer version
of the same release series (`1.2.x`, `0.10.x`) that the lock file holds. Anything else stays
as it is and is listed for a human: a new minor or major version, several candidates, or a
crate missing from the lock file. The Dependabot workflow
(`.github/workflows/dependabot-patch-automerge.yml`) runs this on Cargo patch updates, so the
notices keep their versions without a manual commit.

Usage: scripts/update-notice-versions.py [ROOT]   (default: the repository of this script)
"""

import re
import sys
from pathlib import Path

# `## ` section of THIRD_PARTY_NOTICES.md -> lock file whose versions its rows name
SECTION_LOCKS = {
    "Core Direct Dependencies": "Cargo.lock",
    "Build Tooling": "Cargo.lock",
    "Linux Direct Dependencies": "GiroCrabLinux/Cargo.lock",
    "Windows Direct Dependencies": "GiroCrabWindows/Cargo.lock",
    "Complete Transitive Dependency Tree": "Cargo.lock",
}

ROW = re.compile(r"^(\| (?:\*\*)?`(?P<name>[A-Za-z0-9_-]+)`(?:\*\*)?[^|]*\| `)(?P<version>[^`]+)(`)")
PACKAGE = re.compile(r'^name = "([^"]+)"\nversion = "([^"]+)"', re.MULTILINE)
# build metadata (`+spec-1.1.0`) is allowed, a pre-release (`-rc.1`) is never a patch update
SEMVER = re.compile(r"^(\d+)\.(\d+)\.(\d+)(?:\+[0-9A-Za-z.-]+)?$")


def lock_versions(path: Path) -> dict[str, set[str]]:
    versions: dict[str, set[str]] = {}
    for name, version in PACKAGE.findall(path.read_text(encoding="utf-8")):
        versions.setdefault(name, set()).add(version)
    return versions


def parse(version: str) -> tuple[int, int, int] | None:
    m = SEMVER.match(version)
    return (int(m[1]), int(m[2]), int(m[3])) if m else None


def series(version: tuple[int, int, int]) -> tuple[int, int] | None:
    """The versions a patch update stays within; none for 0.0.x (every change is breaking)."""
    major, minor, _ = version
    return None if major == 0 and minor == 0 else (major, minor)


def patch_successor(old: str, available: set[str]) -> str | None:
    old_v = parse(old)
    if old_v is None or series(old_v) is None:
        return None
    newer = [v for v in available
             if (p := parse(v)) is not None and series(p) == series(old_v) and p > old_v]
    return newer[0] if len(newer) == 1 else None


def update(notices: str, root: Path) -> tuple[str, list[str], list[str]]:
    locks: dict[str, dict[str, set[str]]] = {}
    lock = None
    changed, unresolved = [], []
    out = []
    for line in notices.splitlines(keepends=True):
        if line.startswith("## "):
            title = line[3:].strip()
            lock = next((f for s, f in SECTION_LOCKS.items() if title.startswith(s)), None)
        elif line.startswith("### "):
            lock = None
        elif lock and (m := ROW.match(line)):
            if lock not in locks:
                locks[lock] = lock_versions(root / lock)
            name, old = m["name"], m["version"]
            available = locks[lock].get(name, set())
            if old not in available:
                new = patch_successor(old, available)
                if new:
                    line = line[:m.start("version")] + new + line[m.end("version"):]
                    changed.append(f"{name} {old} -> {new} ({lock})")
                else:
                    found = ", ".join(sorted(available)) or "missing"
                    unresolved.append(f"{name} {old} ({lock}: {found})")
        out.append(line)
    return "".join(out), changed, unresolved


def main() -> int:
    root = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent.parent
    path = root / "THIRD_PARTY_NOTICES.md"
    text, changed, unresolved = update(path.read_text(encoding="utf-8"), root)
    if changed:
        path.write_text(text, encoding="utf-8")
    for c in changed:
        print(f"updated: {c}")
    for u in unresolved:
        print(f"left for a human: {u}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
