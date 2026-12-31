#!/usr/bin/env bash
# The category of a stored booking is written only in girocrab-core/src/booking_category.rs:
# category_id, category_source, rule_id and category_ms belong together, and a statement of its
# own that forgets one loses the user's category later (a rule left behind, a missing stamp).
#
# Checked: UPDATE statements on `transactions`, also as an upsert (ON CONFLICT ... DO UPDATE) or
# with column names filled in by the code, outside tests and finished migrations (schema.rs;
# switch_repair.rs is run by the schema steps 50, 58 and 65 only).
# vault_check.rs is compiled for tests only and breaks rows on purpose.
# Not checked: INSERT, which writes a new row as a whole. The check is for slips in ordinary
# code; it does not parse SQL.
set -euo pipefail
cd "$(dirname "$0")/.."
git ls-files -z --cached --others --exclude-standard 'girocrab-core/src/*.rs' | python3 -I -c '
import re, sys
# comments, raw strings and quote characters first, so that a quote in them opens no string
TOKEN = re.compile(r"//[^\n]*|/\*.*?\*/|\br(#*)\"(?P<raw>.*?)\"\1|\x27(?:\\.|[^\\\x27])\x27|\"(?P<text>(?:[^\"\\]|\\.)*)\"", re.S)
UPDATE = re.compile(
    r"(?:\bUPDATE\s+(?:OR\s+\w+\s+)?(?:[\w{}]+\.)?transactions\b(?:\s+(?:AS\s+)?(?!SET\b|INDEXED\b|NOT\b)\w+)?"
    r"(?:\s+INDEXED\s+BY\s+\w+|\s+NOT\s+INDEXED)?"
    r"|\bINSERT\s+(?:OR\s+\w+\s+)?INTO\s+(?:[\w{}]+\.)?transactions\b.*?\bDO\s+UPDATE)\s+SET\b(.*)",
    re.S | re.I,
)
# SQL comments and literals (a WHERE or ; in them ends nothing) and the quotes around names
LITERAL = re.compile(r"--[^\n]*|/\*.*?\*/|\x27(?:[^\x27]|\x27\x27)*\x27", re.S)
# compares, starts no FROM clause
DISTINCT = re.compile(r"\bDISTINCT\s+FROM\b", re.I)
QUOTES = re.compile(r"\\?\"|`|\[(?=\w+\])|(?<=\w)\]")
# also a column name or the whole list filled in by the code
NAME = re.compile(r"\b(?:category_id|category_source|rule_id|category_ms)\b|\{\w*\}\s*\)?\s*=|^\s*\{\w*\}", re.I)

def targets(assignments):
    """What `a = 1, (b, c) = (2, 3)` sets: only the left sides, so that no comparison in a value counts."""
    left, depth, target = "", 0, True
    for c in assignments:
        depth += {"(": 1, ")": -1}.get(c, 0)
        if depth == 0 and c in "=,":
            target = c == ","
            left += c
        elif target:
            left += c
    return left


TESTS = re.compile(r"^#\[cfg\(test\)\]\n(?:#\[[^\n]*\]\n)*mod \w+ \{\n.*?^\}\n", re.M | re.S)
bad = 0
for path in filter(None, sys.stdin.read().split("\0")):
    if re.search(r"(^|/)(tests|[a-z_]*_tests)(\.rs$|/)", path) or path.endswith(
        ("/src/schema.rs", "/src/booking_category.rs", "/src/vault_check.rs", "/persist/switch_repair.rs")
    ):
        continue
    text = open(path, encoding="utf-8").read()
    # test modules in the file, blanked so that line numbers stay
    text = TESTS.sub(lambda m: "\n" * m[0].count("\n"), text)
    for s in TOKEN.finditer(text):
        # a plain string may be wrapped with a backslash at the end of the line
        sql = s["raw"] or re.sub(r"\\\n\s*", "", s["text"] or "").replace(r"\n", "\n")
        sql = LITERAL.sub(lambda m: " 0 " if m[0][0] == "\x27" else " ", sql)
        sql = DISTINCT.sub(" 0 ", QUOTES.sub("", sql))
        for part in sql.split(";"):
            u = UPDATE.search(part)
            # only what is set: up to the WHERE or FROM of the statement itself
            depth, end = 0, 0
            for w in re.finditer(r"[()]|\b(WHERE|FROM)\b", u[1], re.I) if u else ():
                depth += {"(": 1, ")": -1}.get(w[0], 0)
                if w[1] and depth == 0:
                    end = w.start()
                    break
            if u and NAME.search(targets(u[1][: end or None])):
                print(f"{path}:{text.count(chr(10), 0, s.start()) + 1}: writes the category of a booking")
                bad = 1
if bad:
    print("Use girocrab-core/src/booking_category.rs (write_category, clear_categories, ...).", file=sys.stderr)
sys.exit(bad)
'
