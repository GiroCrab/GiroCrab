#!/usr/bin/env python3
"""Follows updates of the Cargo lock files in THIRD_PARTY_NOTICES.md.

A crate row whose version is no longer in the section's lock file gets the newer version the lock
file holds instead: within a release series (`1.2.x`, `0.10.x`) directly, beyond it only if
crates.io names the same license for both versions. Anything else stays as it is and is listed for
a human: another license, several candidates, or a crate missing from the lock file. The
Dependabot workflow (`.github/workflows/dependabot-cargo.yml`) runs this on Cargo updates.

Usage: scripts/update-notice-versions.py [--check] [ROOT]   (default: the repository of this script)
  --check  changes nothing and fails if a row names a version that is not in the lock file (CI)
"""

from __future__ import annotations

import functools
import json
import re
import subprocess
import sys
import urllib.parse
from collections.abc import Callable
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


def section_lock(title: str) -> str | None:
    return next((f for s, f in SECTION_LOCKS.items() if title.startswith(s)), None)


def rows(notices: str) -> list[tuple[str, re.Match]]:
    """Every crate row with its `## ` section; those under a `### ` heading name no lock file."""
    found, title = [], None
    for line in notices.splitlines():
        if line.startswith("## "):
            title = line[3:].strip()
        elif line.startswith("### "):
            title = None
        elif title and (m := ROW.match(line)):
            found.append((title, m))
    return found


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


def successor(old: str, available: set[str]) -> str | None:
    """The only newer release in the lock file, of whatever series."""
    old_v = parse(old)
    newer = [v for v in available if old_v and (p := parse(v)) is not None and p > old_v]
    return newer[0] if len(newer) == 1 else None


@functools.cache
def crates_io_license(name: str, version: str) -> str | None:
    url = f"https://crates.io/api/v1/crates/{name}/{urllib.parse.quote(version, safe='')}"
    curl = ["curl", "-sSf", "--proto", "=https", "--max-time", "20", "-A", "update-notice-versions", url]
    try:
        reply = subprocess.run(curl, stdout=subprocess.PIPE, check=True).stdout
        return json.loads(reply)["version"]["license"]
    except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError) as e:
        print(f"license of {name} {version} unknown: {e}", file=sys.stderr)
        return None


def same_license(name: str, old: str, new: str, license_of: Callable[[str, str], str | None]) -> bool:
    known = license_of(name, old)
    return known is not None and known == license_of(name, new)


def update(notices: str, root: Path,
           license_of: Callable[[str, str], str | None] = crates_io_license) -> tuple[str, list[str], list[str]]:
    locks: dict[str, dict[str, set[str]]] = {}
    lock = None
    changed, unresolved = [], []
    out = []
    # Versions that have a row of their own, also after a patch update, are no successor of another
    # row (`rand` 0.9 and 0.10).
    listed: dict[str | None, set[tuple[str, str]]] = {}
    for title, row in rows(notices):
        name, version = row["name"], row["version"]
        taken = listed.setdefault(title, set())
        taken.add((name, version))
        if file := section_lock(title):
            available = locks.setdefault(file, lock_versions(root / file)).get(name, set())
            if version not in available and (new := patch_successor(version, available)):
                taken.add((name, new))
    for line in notices.splitlines(keepends=True):
        if line.startswith("## "):
            title = line[3:].strip()
            lock = section_lock(title)
        elif line.startswith("### "):
            lock = None
        elif lock and (m := ROW.match(line)):
            if lock not in locks:
                locks[lock] = lock_versions(root / lock)
            name, old = m["name"], m["version"]
            available = locks[lock].get(name, set())
            if old not in available:
                new = patch_successor(old, available)
                if new is None:
                    new = successor(old, {v for v in available if (name, v) not in listed[title]})
                    if new and not same_license(name, old, new, license_of):
                        new = None
                if new:
                    listed[title].add((name, new))
                    line = line[:m.start("version")] + new + line[m.end("version"):]
                    changed.append(f"{name} {old} -> {new} ({lock})")
                else:
                    found = ", ".join(sorted(available)) or "missing"
                    unresolved.append(f"{name} {old} ({lock}: {found})")
        out.append(line)
    return "".join(out), changed, unresolved


def outdated(notices: str, root: Path) -> list[str]:
    locks = {lock: lock_versions(root / lock) for lock in set(SECTION_LOCKS.values())}
    return [f"{row['name']} {row['version']} ({lock}: "
            f"{', '.join(sorted(locks[lock].get(row['name'], set()))) or 'missing'})"
            for title, row in rows(notices)
            if (lock := section_lock(title)) and row["version"] not in locks[lock].get(row["name"], set())]


def main() -> int:
    args = sys.argv[1:]
    check = "--check" in args
    args = [a for a in args if a != "--check"]
    root = Path(args[0]) if args else Path(__file__).resolve().parent.parent
    path = root / "THIRD_PARTY_NOTICES.md"
    if check:
        old = outdated(path.read_text(encoding="utf-8"), root)
        if old:
            print("THIRD_PARTY_NOTICES.md names versions that are not in the lock files. Run "
                  "scripts/update-notice-versions.py; correct by hand what it leaves (check the license):",
                  *old, sep="\n  - ", file=sys.stderr)
            return 1
        print("The crate versions in THIRD_PARTY_NOTICES.md match the lock files.")
        return 0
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
