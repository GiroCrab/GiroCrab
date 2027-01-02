#!/usr/bin/env python3
"""Enforce declarative SQL rules from scripts/sql-owners.tsv across girocrab-core/src/*.rs
(invoked by scripts/lint-sql-owners.sh):
  - update: owned table columns may only be UPDATEd in their owner file, also by an upsert
    (`ON CONFLICT ... DO UPDATE`) or with a column name filled in by the code (`SET {column} =`)
  - insert_stamps: INSERT or REPLACE INTO <table> may only list synced *_ms columns in
    allowlisted files
It is meant to find slips in ordinary code and does not parse SQL completely: it does not see a
statement put together with `concat!`, for example.
"""

from __future__ import annotations

import pathlib
import re
import subprocess
import sys
from dataclasses import dataclass

# Comments, raw strings and character literals first so a quote inside them never opens a string.
TOKEN = re.compile(
    r"//[^\n]*|/\*.*?\*/|\br(#*)\"(?P<raw>.*?)\"\1|'(?:\\.|[^'\\])'|\"(?P<text>(?:[^\"\\]|\\.)*)\"",
    re.S,
)
# SQL comments and literals, and the quotes SQL allows around names
SKIPPED = re.compile(r"--[^\n]*|/\*.*?\*/|'(?:[^']|'')*'", re.S)
NAME_QUOTES = re.compile(r"\\?\"|`|\[(?=\w+\])|(?<=\w)\]")
CLAUSE = r"(?:WHERE|FROM|RETURNING)"
# a name that reads like a clause once its quotes are gone
QUOTED_CLAUSE = re.compile(rf"\\?[\"`\[]{CLAUSE}\\?[\"`\]]", re.I)
TESTS = re.compile(
    r"^#\[cfg\(test\)\]\n(?:#\[[^\n]*\]\n)*mod \w+ \{\n.*?^\}\n",
    re.M | re.S,
)


@dataclass(frozen=True)
class UpdateRule:
    table: str
    columns: tuple[str, ...]
    owners: frozenset[str]
    hint: str
    update_re: re.Pattern[str]
    col_re: re.Pattern[str]


@dataclass(frozen=True)
class InsertStampRule:
    table: str
    owners: frozenset[str]
    hint: str
    insert_re: re.Pattern[str]
    col_re: re.Pattern[str]


@dataclass(frozen=True)
class RuleSet:
    updates: tuple[UpdateRule, ...]
    inserts: tuple[InsertStampRule, ...]


def load_rules(path: pathlib.Path) -> RuleSet:
    updates: list[UpdateRule] = []
    inserts: list[InsertStampRule] = []
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        kind, table, spec, owner_col, hint = raw.split("\t")
        kind, table, hint = kind.strip(), table.strip(), hint.strip()
        items = tuple(c.strip() for c in spec.split(",") if c.strip())
        owners = frozenset(o.strip() for o in owner_col.split(",") if o.strip())
        if kind == "update":
            name = r"\b(?:" + "|".join(re.escape(c) for c in items) + r")\b"
            updates.append(
                UpdateRule(
                    table=table,
                    columns=items,
                    owners=owners,
                    hint=hint,
                    update_re=re.compile(
                        rf"(?:\bUPDATE\s+(?:OR\s+\w+\s+)?(?:[\w{{}}]+\.)?{re.escape(table)}\b"
                        r"(?:\s+(?:AS\s+)?(?!SET\b|INDEXED\b|NOT\b)\w+)?"
                        r"(?:\s+INDEXED\s+BY\s+\w+|\s+NOT\s+INDEXED)?"
                        rf"|\b(?:INSERT\s+(?:OR\s+\w+\s+)?|REPLACE\s+)INTO\s+(?:[\w{{}}]+\.)?{re.escape(table)}\b"
                        r".*?\bDO\s+UPDATE)\s+SET\b(.*)",
                        re.S | re.I,
                    ),
                    # also a column name or the whole list filled in by the code
                    col_re=re.compile(rf"{name}|\{{\w*\}}\s*\)?\s*=|^\s*\{{\w*\}}", re.I),
                )
            )
        elif kind == "insert_stamps":
            name = r"\b(?:" + "|".join(re.escape(c) for c in items) + r")\b"
            inserts.append(
                InsertStampRule(
                    table=table,
                    owners=owners,
                    hint=hint,
                    insert_re=re.compile(
                        rf"\b(?:INSERT\s+(?:OR\s+\w+\s+)?|REPLACE\s+)INTO\s+(?:[\w{{}}]+\.)?{re.escape(table)}"
                        r"(?:\s+AS\s+\w+)?\s*\(([^)]*)\)",
                        re.S | re.I,
                    ),
                    col_re=re.compile(name, re.I),
                )
            )
        else:
            raise ValueError(f"unknown rule kind in {path}: {kind!r}")
    return RuleSet(tuple(updates), tuple(inserts))


def is_test_or_schema(rel_path: str) -> bool:
    return bool(
        re.search(r"(^|/)(tests|[a-z_]*_tests)(\.rs$|/)", rel_path)
        # vault_check.rs is compiled for tests only and breaks rows on purpose; switch_repair.rs is
        # run by the finished schema steps 50, 58 and 65 only
        or rel_path.endswith(("/src/schema.rs", "/src/vault_check.rs", "/persist/switch_repair.rs"))
    )


def plain_sql(tok: re.Match[str]) -> str:
    """The SQL of a Rust string: comments, the content of literals and quotes around names go, so
    that nothing in them reads as a column, a clause or the end of the statement."""
    # a plain string may be wrapped with a backslash at the end of the line
    sql = tok.group("raw") or re.sub(r"\\\n\s*", "", tok.group("text") or "").replace(r"\n", "\n")
    sql = SKIPPED.sub(lambda m: " 0 " if m.group(0).startswith("'") else " ", sql)
    sql = NAME_QUOTES.sub("", QUOTED_CLAUSE.sub("x", sql))
    # IS DISTINCT FROM compares, it starts no FROM clause
    return re.sub(r"\bDISTINCT\s+FROM\b", " 0 ", sql, flags=re.I)


def assigned(after_set: str) -> str:
    """What `a = 1, (b, c) = (2, 3) WHERE ...` sets: the left sides only, so that no comparison
    in a value or a subquery counts."""
    left, depth, target = "", 0, True
    # a parameter or placeholder may have the name of a clause: `:returning`, `{returning}`
    for w in re.finditer(rf"(?<![:@${{])\b{CLAUSE}\b|.", after_set, re.S | re.I):
        c = w.group(0)
        depth += {"(": 1, ")": -1}.get(c, 0)
        if depth == 0 and len(c) > 1:
            break
        if depth == 0 and c in "=,":
            target = c == ","
            left += c
        elif target:
            left += c
    return left


def check_text(rel_path: str, text: str, rules: RuleSet) -> list[tuple[int, str, str]]:
    """Returns list of (line_no, message, hint) violations for one Rust source file."""
    if is_test_or_schema(rel_path):
        return []
    stripped = TESTS.sub(lambda m: "\n" * m.group(0).count("\n"), text)
    violations: list[tuple[int, str, str]] = []

    for tok in TOKEN.finditer(stripped):
        lit = plain_sql(tok)
        line_no = stripped.count("\n", 0, tok.start()) + 1
        for part in lit.split(";"):
            stmt = part.strip()
            if not stmt:
                continue

            for rule in rules.updates:
                if rel_path in rule.owners:
                    continue
                u = rule.update_re.search(stmt)
                if u and rule.col_re.search(assigned(u.group(1))):
                    violations.append(
                        (
                            line_no,
                            f"{rel_path}:{line_no}: writes owned {rule.table} columns ({', '.join(rule.columns)})",
                            rule.hint,
                        )
                    )

            for rule in rules.inserts:
                if rel_path in rule.owners:
                    continue
                ins = rule.insert_re.search(stmt)
                if ins and rule.col_re.search(ins.group(1)):
                    violations.append(
                        (
                            line_no,
                            f"{rel_path}:{line_no}: INSERT INTO {rule.table} sets synced stamp columns directly",
                            rule.hint,
                        )
                    )
    return violations


def main() -> int:
    root = pathlib.Path(__file__).resolve().parent.parent
    rules = load_rules(root / "scripts/sql-owners.tsv")
    out = subprocess.check_output(
        [
            "git",
            "-C",
            str(root),
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "girocrab-core/src/*.rs",
        ]
    )
    hints: list[str] = []
    bad = 0
    for rel in filter(None, out.decode("utf-8").split("\0")):
        path = root / rel
        if not path.is_file():
            continue
        for _, msg, hint in check_text(rel, path.read_text(encoding="utf-8"), rules):
            print(msg)
            if hint not in hints:
                hints.append(hint)
            bad = 1
    for hint in hints:
        print(hint, file=sys.stderr)
    return bad


if __name__ == "__main__":
    raise SystemExit(main())
