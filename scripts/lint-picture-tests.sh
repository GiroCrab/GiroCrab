#!/usr/bin/env bash
# Catch common ways to read picture bytes. This is a guardrail, not a Swift parser.
set -euo pipefail
cd "$(dirname "$0")/.."
python3 -I - <<'PY'
from pathlib import Path
import re
import sys

member = re.compile(
    r"\.\s*(?:dataProvider\b|bitmapData\b|tiffRepresentation\b|"
    r"(?:pngData|jpegData)\s*\(|representation\s*\(\s*using\s*:)"
)
write = re.compile(r"\s*[?!]?\.write\s*\(\s*to\s*:")
exception = "// picture: written to a file"


def violations(source):
    for hit in member.finditer(source):
        start = source.rfind("\n", 0, hit.start()) + 1
        end = source.find("\n", hit.end())
        line = source[start:end if end >= 0 else None]
        if line.lstrip().startswith("//"):
            continue
        if line.rstrip().endswith(exception) and len(member.findall(line)) == 1:
            continue
        # Only a direct write of this expression, optionally wrapped in XCTUnwrap.
        tail = source[hit.end():]
        depth = hit.group().count("(")
        i = 0
        while depth and i < len(tail):
            depth += (tail[i] == "(") - (tail[i] == ")")
            i += 1
        if depth == 0:
            rest = tail[i:]
            if source[start:hit.start()].lstrip().startswith("try XCTUnwrap("):
                rest = rest.lstrip().removeprefix(")")
            if write.match(rest):
                continue
        yield source.count("\n", 0, hit.start()) + 1


for fixture, blocked in [
    ("let dataProvider = MockBank()", False),
    ("try image.pngData()?.write(to: url)", False),
    ("try image.pngData()!.write(to: url)", False),
    ("try image.pngData()?.write(to: url); compare(other.bitmapData)", True),
    ("compare(image.representation(\n using: .png, properties: [:]))", True),
    ("XCTAssertEqual(a.dataProvider?.data, b.dataProvider?.data)", True),
    ("Data(bytes: image.bitmapData!, count: n)", True),
]:
    if bool(list(violations(fixture))) != blocked:
        sys.exit(f"lint-picture-tests: unexpected result for {fixture}")

root = Path("GiroCrabApp/Tests")
if not root.is_dir():
    sys.exit(f"Missing test directory {root}")
failed = False
for path in sorted(root.rglob("*.swift")):
    for number in violations(path.read_text()):
        print(f"{path}:{number}: picture bytes in a test. Use DrawnContent or drawsColor.")
        failed = True
if failed:
    sys.exit(1)
print("lint-picture-tests: ok")
PY
