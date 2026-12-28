#!/usr/bin/env bash
# The category of a stored booking is written only in girocrab-core/src/booking_category.rs:
# category_id, category_source, rule_id and category_ms belong together, and a statement of its
# own that forgets one loses the user's category later (a rule left behind, a missing stamp).
#
# Checked: UPDATE statements on `transactions` outside tests and schema.rs (finished migrations).
# vault_check.rs is compiled for tests only and breaks rows on purpose.
# Not checked: INSERT, which writes a new row as a whole.
set -euo pipefail
cd "$(dirname "$0")/.."
git ls-files -z --cached --others --exclude-standard 'girocrab-core/src/*.rs' | python3 -I -c '
import re, sys
# comments, raw strings and quote characters first, so that a quote in them opens no string
TOKEN = re.compile(r"//[^\n]*|/\*.*?\*/|\br(#*)\"(?P<raw>.*?)\"\1|\x27(?:\\.|[^\\\x27])\x27|\"(?P<text>(?:[^\"\\]|\\.)*)\"", re.S)
UPDATE = re.compile(r"\bUPDATE\s+(?:OR\s+\w+\s+)?(?:[\w{}]+\.)?transactions\b(?:\s+(?:AS\s+)?(?!SET\b)\w+)?\s+SET\b(.*)", re.S | re.I)
NAME = r"\b(?:category_id|category_source|rule_id|category_ms)\b"
# one column, or several as `(a, b) = (...)`
COLUMN = re.compile(rf"{NAME}\s*=|\([\w\s,]*{NAME}[\w\s,]*\)\s*=", re.I)
TESTS = re.compile(r"^#\[cfg\(test\)\]\n(?:#\[[^\n]*\]\n)*mod \w+ \{\n.*?^\}\n", re.M | re.S)
bad = 0
for path in filter(None, sys.stdin.read().split("\0")):
    if re.search(r"(^|/)(tests|[a-z_]*_tests)(\.rs$|/)", path) or path.endswith(
        ("/src/schema.rs", "/src/booking_category.rs", "/src/vault_check.rs")
    ):
        continue
    text = open(path, encoding="utf-8").read()
    # test modules in the file, blanked so that line numbers stay
    text = TESTS.sub(lambda m: "\n" * m[0].count("\n"), text)
    for s in TOKEN.finditer(text):
        for part in (s["raw"] or s["text"] or "").split(";"):
            u = UPDATE.search(part)
            # only what is set: up to the WHERE or FROM of the statement itself
            depth, end = 0, 0
            for w in re.finditer(r"[()]|\b(WHERE|FROM)\b", u[1], re.I) if u else ():
                depth += {"(": 1, ")": -1}.get(w[0], 0)
                if w[1] and depth == 0:
                    end = w.start()
                    break
            if u and COLUMN.search(re.sub(r"\bCASE\b.*?\bEND\b", "", u[1][: end or None], flags=re.S | re.I)):
                print(f"{path}:{text.count(chr(10), 0, s.start()) + 1}: writes the category of a booking")
                bad = 1
if bad:
    print("Use girocrab-core/src/booking_category.rs (write_category, clear_categories, ...).", file=sys.stderr)
sys.exit(bad)
'
