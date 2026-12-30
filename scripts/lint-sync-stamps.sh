#!/usr/bin/env bash
# An edit stamps what it replaces with next_version_stamp (girocrab-core/src/dates.rs), never
# with the plain time: a device whose clock is behind would lose the edit at the next sync (#1840).
#
# Checked per function of girocrab-core: one that reads the clock (now_ms) and sets a stamp column
# of an existing row to a parameter, `x_ms = ?3`, `x_ms = excluded.x_ms`, `THEN ?3 ELSE x_ms` or
# `MAX(x_ms, ?3)`, or works out the later stamp by hand (`MAX(x_ms + 1, ?3)`, `now_ms().max(..)`).
# A merge takes over stamps of other devices and never reads the clock.
# Not versions: when a row was created, deleted or settled.
# Exception: `// stamp: <reason>` on one of the eight lines above.
set -euo pipefail
cd "$(dirname "$0")/.."
git ls-files -z 'girocrab-core/src/*.rs' | python3 -I -c '
import re, sys
FREE = r"(?!created_ms|deleted_ms|settled_ms)"
COL = rf"\b{FREE}[a-z_]+_ms"
PLAIN = re.compile(rf"{COL}\s*=\s*(\?\d+|excluded\.[a-z_]+_ms)\b"
                   rf"|THEN\s+\?\d+\s+ELSE\s+{COL}\b"
                   rf"|{COL}\s*=\s*MAX\(\s*(\w+_ms\s*,\s*\?\d+|\?\d+\s*,\s*\w+_ms)\s*\)"
                   r"|MAX\(\s*(\?\d+\s*,\s*)?(\w+\.)?\w+_ms\s*\+\s*1\s*,\s*(\?\d|excluded)"
                   r"|MAX\(\s*(\?\d+|excluded\.\w+)\s*,\s*(\w+\.)?\w+_ms\s*\+\s*1"
                   r"|now_ms\(\)\s*\.max\(", re.I)
WHERE = re.compile(r"\b(WHERE|AND|OR|SELECT|ON)\b[^=,]*$", re.I)
FN = re.compile(r"^( {0,4})(pub(\([a-z]+\))? )?(const )?(async )?fn \w+")
bad = 0
for path in filter(None, sys.stdin.read().split("\0")):
    if re.search(r"(^|/)(tests|[a-z_]*_tests)(\.rs$|/)", path):
        continue
    lines = open(path, encoding="utf-8").read().split("\n")
    test = next((i for i, l in enumerate(lines) if l.startswith("mod tests {")), len(lines))
    starts = [i for i, l in enumerate(lines) if FN.match(l)] + [len(lines)]
    for a, b in zip(starts, starts[1:]):
        body = lines[a:b]
        if a > test or not any("now_ms()" in l for l in body):
            continue
        # the whole function, so that a line break inside an assignment hides nothing
        text = "\n".join("" if l.lstrip().startswith("//") else l for l in body)
        for m in PLAIN.finditer(text):
            i = a + text.count("\n", 0, m.start())
            # from the start of the SQL string, whose condition may span lines
            before = text[text.rfind(chr(34), 0, m.start()) + 1 : m.start()]
            # only `x_ms = ?3` can be a condition; after `DO UPDATE SET` or `THEN` it is none
            tail = re.split(r"\b(?:SET|THEN)\b", before, flags=re.I)[-1]
            if re.match(COL, m.group(), re.I) and WHERE.search(tail):
                continue
            if any("// stamp: " in p for p in lines[max(0, i - 8) : i]):
                continue
            print(f"{path}:{i + 1}: {lines[i].strip()}")
            bad = 1
if bad:
    print("Use next_version_stamp(<column>) instead of the plain time or a sum by hand (girocrab-core/src/dates.rs).", file=sys.stderr)
sys.exit(bad)
'
