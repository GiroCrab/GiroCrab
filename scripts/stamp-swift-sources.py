#!/usr/bin/env python3
"""Sets the modification time of every input of the Swift build from its content.

SwiftPM and the Swift compiler decide by modification time what to compile again. A checkout
gives every file a new one, so a build folder restored from the CI cache would be useless.
With a time derived from the content, an unchanged file looks unchanged and a changed one
never does. For CI (`swift` job of ci.yml, macos-rust-cache.yml); do not run it in a working
copy with a build of your own: that build starts anew.
"""
import hashlib
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
INPUTS = ["GiroCrabApp/Package.swift", "GiroCrabApp/Sources", "GiroCrabApp/Tests", "generated/GiroCrabCorePackage"]
FIRST = 978307200  # 2001-01-01; 28 bits from there end in 2009: always in the past


def files(path):
    if os.path.isfile(path):
        yield path
    for folder, _, names in os.walk(path):
        for name in names:
            yield os.path.join(folder, name)


def stamp(root, inputs=INPUTS):
    count = 0
    for entry in inputs:
        path = os.path.join(root, entry)
        if not os.path.exists(path):
            raise FileNotFoundError(path)
        for file in files(path):
            if os.path.islink(file):
                continue
            with open(file, "rb") as f:
                digest = hashlib.sha256(f.read()).digest()
            # nanoseconds too: two versions of a file never share a time in practice
            seconds = FIRST + int.from_bytes(digest[:4], "big") % 2**28
            nanos = int.from_bytes(digest[4:8], "big") % 1_000_000_000
            os.utime(file, ns=(seconds * 10**9 + nanos,) * 2)
            count += 1
    return count


if __name__ == "__main__":
    print(f"{stamp(ROOT)} files stamped", file=sys.stderr)
