#!/usr/bin/env python3
"""Fix-Proof: proves that the tests of a change catch the bug they claim to catch.

For every new or changed test of a PR the tool runs the test twice:

  1. on the base commit WITHOUT the fix, with only the PR's test code laid over it -> must be RED
  2. on the PR head WITH the fix                                                     -> must be GREEN

A test that is red before and green after is the proof that the fix changes behaviour and that
the test would catch the bug if it ever came back. A test that is green on both sides proves
nothing about the fix. The result goes into the job summary and a JSON file, and for `fix:` PRs
it decides the `fix-proof` check. Covers the Rust code of the root workspace: a `fix:` PR that
changes no production code there (only the Swift app, a port, CI, docs) is not judged. See docs/fix-proof.md.

Subcommands:
  plan     which tests are new/changed, is it a fix, is there an exemption (cheap, no build)
  run      run the planned tests on the base and on the head (the current checkout)
  verdict  combine plan + results into fix-proof.json, a Markdown summary and the exit code
  check    all of it locally: `python3 -I tools/fix_proof.py check --base upstream/main`

Only the Python standard library is used.
"""
import argparse
import functools
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

SCHEMA = 1
FIX_TITLE_RE = re.compile(r"^\s*fix(\([^)]*\))?!?\s*:", re.I)
# `Fix-Proof: skip – <reason>` in the PR body or a commit message. The reason is required.
SKIP_RE = re.compile(r"^[ \t]*(?:[-*][ \t]*)?\**Fix-Proof\**[ \t]*:\**[ \t]*skip\b[ \t:–—-]*(.*?)[ \t]*$", re.I | re.M)
MIN_SKIP_REASON = 8
# A PR that changes the verifier itself cannot prove anything with it (the card says so).
VERIFIER_PATHS = ("tools/fix_proof.py", ".github/workflows/fix-proof.yml")
RUST_TEST_DIR_RE = re.compile(r"(^|/)(tests|test_support|fixtures)(/|$)|(^|/)(tests|test_support)\.rs$|_tests?\.rs$")
# Bank data fixtures (ADR 0009): one runner test replays every case, so a changed case is a change
# of that test. Its message names the cases that differ (girocrab-core/tests/bankdata/README.md).
# Folder names: German letters, digits, "_", "-", "." and spaces. The runner prints exactly these unescaped, so
# its message can be matched by name; `plan` stops at a case with any other character.
_CASE_DIR = r"(?!\.\.?/)[A-Za-z0-9ÄÖÜäöüß_. -]+"
BANKDATA_CASE_RE = re.compile(rf"^girocrab-core/tests/bankdata/({_CASE_DIR}(?:/{_CASE_DIR})*)/(?:case|expected)\.json$")
BANKDATA_RUNNER = {"lang": "rust", "package": "girocrab-core", "crate_dir": "girocrab-core", "target": "lib",
                   "path": "connectors::tests::bankdata::bank_data_fixtures_match_their_golden_files",
                   "file": "girocrab-core/src/connectors/tests/bankdata.rs"}
BANKDATA_DIFF_RE = re.compile(r" panicked at [^\n]*\nbank data fixtures differ from expected\.json: \[(.*?)\];")
# What the runner prints for a case that differs: the booked data, not needed for the proof.
# A timeout can cut it off before the closing brace; the line run_logged adds ends it then.
BANKDATA_ACTUAL_RE = re.compile(r"^(--- [^\n]+/expected\.json\n\+\+\+ actual\n)\{\n.*?(?:^\}$|(?=\n\[fix-proof\] exit=))", re.M | re.S)
STRONG = ("proven",)
WEAK = ("proven_build",)
STATUSES = ("proven", "proven_build", "not_red", "base_error", "head_failed", "not_run")
LABELS = {
    "proven": "🟥→🟩 rot → grün",
    "proven_build": "🟧→🟩 rot (ohne Fix nicht baubar) → grün",
    "not_red": "🟩→🟩 grün → grün (beweist den Fix nicht)",
    "base_error": "⚪️ ohne den Fix rot, aber nicht am Ergebnis einer geänderten Fixture (kein Beweis)",
    "head_failed": "❌ auf dem PR-Head rot",
    "not_run": "⚪️ nicht gelaufen",
}
VERDICTS = {
    "proven": "✅ Fix bewiesen",
    "proven_weak": "❌ Fix nur schwach belegt: ohne den Fix lassen sich die Tests nicht bauen",
    "not_red": "❌ Fix nicht bewiesen: kein neuer Test schlägt ohne den Fix fehl",
    "base_error": "❌ Fix nicht bewiesen: der Bankdaten-Test scheitert ohne den Fix aus einem anderen Grund",
    "missing": "❌ Fix ohne neuen oder geänderten Test",
    "not_run": "⚪️ Tests nicht gelaufen",
    "skipped": "⏭️ Ausnahme begründet (Fix-Proof: skip)",
    "not_covered": "➖ Fix ohne Rust-Produktionscode des Root-Workspaces: Fix-Proof prüft hier nichts",
    "not_applicable": "➖ kein Fix: nichts zu beweisen",
}
FAILING_VERDICTS = ("proven_weak", "not_red", "base_error", "missing", "not_run")


# --------------------------------------------------------------------------- shell + git
def sh(cmd, cwd=None, check=True, env=None):
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, env=env)
    if check and r.returncode != 0:
        raise RuntimeError(f"{' '.join(map(str, cmd[:4]))} …: {r.stderr.strip()[:600]}")
    return r.stdout


def git(root, *args, check=True):
    return sh(["git", "-C", str(root), *args], check=check)


def rev_parse(root, rev):
    return git(root, "rev-parse", "--verify", f"{rev}^{{commit}}").strip()


class Tree:
    """Read-only view of one side of the comparison: a commit, or the working tree (rev None)."""

    def __init__(self, root, rev):
        self.root, self.rev = Path(root), rev
        self._cache = {}

    def read(self, path):
        if path in self._cache:
            return self._cache[path]
        if self.rev is None:
            p = self.root / path
            text = p.read_text(encoding="utf-8", errors="replace") if p.is_file() else None
        else:
            r = subprocess.run(["git", "-C", str(self.root), "show", f"{self.rev}:{path}"],
                               capture_output=True)
            text = r.stdout.decode("utf-8", "replace") if r.returncode == 0 else None
        self._cache[path] = text
        return text

    def read_bytes(self, path):
        if self.rev is None:
            p = self.root / path
            return p.read_bytes() if p.is_file() else None
        r = subprocess.run(["git", "-C", str(self.root), "show", f"{self.rev}:{path}"], capture_output=True)
        return r.stdout if r.returncode == 0 else None


def changed_files(root, base, head):
    """[(status, path, old_path)] between base and head (head None = working tree incl. untracked)."""
    args = ["diff", "--name-status", "-z", "-M", base]
    if head:
        args.append(head)
    fields, rows, i = git(root, *args).split("\0"), [], 0
    while i < len(fields) and fields[i]:
        st = fields[i][:1]
        if st == "R":
            rows.append(("R", fields[i + 2], fields[i + 1]))
            i += 3
            continue
        if st in "AMDT":
            rows.append(("M" if st == "T" else st, fields[i + 1], fields[i + 1]))
        i += 2
    if head is None:
        for p in git(root, "ls-files", "-z", "--others", "--exclude-standard").split("\0"):
            if p:
                rows.append(("A", p, p))
    return rows


def commit_messages(root, base, head):
    return git(root, "log", "--format=%B%x00", f"{base}..{head or 'HEAD'}", check=False) or ""


# --------------------------------------------------------------------------- Rust lexer
IDENT_START = re.compile(r"[A-Za-z_\u0080-￿]")
IDENT_CHAR = re.compile(r"[A-Za-z0-9_\u0080-￿]")


def lex_rust(src):
    """Tokens (kind, text, start, end); comments and whitespace are dropped.
    Enough Rust to find items and match braces: strings, raw strings, chars vs lifetimes,
    nested block comments."""
    toks, i, n = [], 0, len(src)
    while i < n:
        c = src[i]
        if c.isspace():
            i += 1
            continue
        if src.startswith("//", i):
            j = src.find("\n", i)
            i = n if j < 0 else j + 1
            continue
        if src.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif src.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            i = j
            continue
        if IDENT_START.match(c):
            j = i + 1
            while j < n and IDENT_CHAR.match(src[j]):
                j += 1
            word = src[i:j]
            if word in ("r", "br", "cr") and j < n and src[j] in '#"':
                k = j
                while k < n and src[k] == "#":
                    k += 1
                if k < n and src[k] == '"':  # raw string
                    hashes = k - j
                    end = src.find('"' + "#" * hashes, k + 1)
                    end = n if end < 0 else end + 1 + hashes
                    toks.append(("str", src[i:end], i, end))
                    i = end
                    continue
                if word == "r" and k == j + 1 and k < n and IDENT_START.match(src[k]):  # r#ident
                    m = k + 1
                    while m < n and IDENT_CHAR.match(src[m]):
                        m += 1
                    toks.append(("ident", src[k:m], i, m))
                    i = m
                    continue
            if word in ("b", "c") and j < n and src[j] == '"':
                end = _scan_quoted(src, j, '"')
                toks.append(("str", src[i:end], i, end))
                i = end
                continue
            if word == "b" and j < n and src[j] == "'":
                end = _scan_quoted(src, j, "'")
                toks.append(("char", src[i:end], i, end))
                i = end
                continue
            toks.append(("ident", word, i, j))
            i = j
            continue
        if c == '"':
            end = _scan_quoted(src, i, '"')
            toks.append(("str", src[i:end], i, end))
            i = end
            continue
        if c == "'":
            if i + 1 < n and src[i + 1] == "\\":
                end = _scan_quoted(src, i, "'")
                toks.append(("char", src[i:end], i, end))
                i = end
                continue
            if i + 2 < n and src[i + 2] == "'":
                toks.append(("char", src[i:i + 3], i, i + 3))
                i += 3
                continue
            j = i + 1  # lifetime or label
            while j < n and IDENT_CHAR.match(src[j]):
                j += 1
            toks.append(("lifetime", src[i:j], i, j))
            i = j
            continue
        if c.isdigit():
            j = i + 1
            while j < n and (IDENT_CHAR.match(src[j]) or (src[j] == "." and j + 1 < n and src[j + 1].isdigit())):
                j += 1
            toks.append(("num", src[i:j], i, j))
            i = j
            continue
        toks.append(("punct", c, i, i + 1))
        i += 1
    return toks


def _scan_quoted(src, i, q):
    j, n = i + 1, len(src)
    while j < n:
        if src[j] == "\\":
            j += 2
            continue
        if src[j] == q:
            return j + 1
        j += 1
    return n


OPEN, CLOSE = "([{", ")]}"


def _match(toks, i):
    """Index of the token closing the bracket at toks[i]."""
    depth = 0
    for j in range(i, len(toks)):
        t = toks[j]
        if t[0] == "punct":
            if t[1] in OPEN:
                depth += 1
            elif t[1] in CLOSE:
                depth -= 1
                if depth == 0:
                    return j
    return len(toks) - 1


def _is_p(t, ch):
    return t[0] == "punct" and t[1] == ch


def _attr_text(src, toks, i):
    """toks[i] is '#', toks[i+1] '['. -> (text inside the brackets, index after ']')."""
    end = _match(toks, i + 1)
    return src[toks[i + 1][3]:toks[end][2]], end + 1


def cfg_without_test(toks, i):
    """Value of the cfg predicate at toks[i] (lexer tokens, so comments are gone and string
    literals are whole) in a build without `test`: False, True or None when it depends on other
    options. Kleene logic over all/any/not. -> (value, next index)"""
    kind, name = toks[i][0], toks[i][1]
    if kind != "ident":
        raise ValueError(name)
    i += 1
    if name in ("all", "any", "not") and _is_p(toks[i], "("):
        i, vals = i + 1, []
        while not _is_p(toks[i], ")"):
            v, i = cfg_without_test(toks, i)
            vals.append(v)
            if _is_p(toks[i], ","):
                i += 1
            elif not _is_p(toks[i], ")"):
                raise ValueError(toks[i][1])
        if name == "not":
            if len(vals) != 1:
                raise ValueError("not")
            return (None if vals[0] is None else not vals[0]), i + 1
        if name == "all":
            return (False if False in vals else True if all(v is True for v in vals) else None), i + 1
        return (True if True in vals else False if all(v is False for v in vals) else None), i + 1
    if i < len(toks) and _is_p(toks[i], "="):  # key = "value"
        if toks[i + 1][0] != "str":
            raise ValueError(toks[i + 1][1])
        return None, i + 2
    return (False if name == "test" else None), i


def is_test_attr(text):
    """#[test] / #[tokio::test], or a #[cfg(...)] that is false whenever `test` is off."""
    if is_test_fn_attr(text):
        return True
    toks = lex_rust(text)
    if len(toks) < 4 or toks[0][1] != "cfg" or not _is_p(toks[1], "(") or not _is_p(toks[-1], ")"):
        return False
    try:
        value, end = cfg_without_test(toks, 2)
    except (IndexError, ValueError):
        return False  # unparsable: treat as production code
    return value is False and end == len(toks) - 1  # the whole predicate, not just a prefix


def is_test_fn_attr(text):
    a = re.sub(r"\s+", "", text)
    return a == "test" or bool(re.match(r"(tokio::|async_std::)?test(\(|$)", a))


def _item_end(toks, j):
    """Index of the last token of the item starting at toks[j] (depth 0)."""
    k = j
    while k < len(toks):
        t = toks[k]
        if _is_p(t, ";"):
            return k
        if t[0] == "punct" and t[1] in "([":
            k = _match(toks, k) + 1
            continue
        if _is_p(t, "{"):
            end = _match(toks, k)
            if end + 1 < len(toks) and _is_p(toks[end + 1], ";"):
                end += 1
            return end
        k += 1
    return len(toks) - 1


# Tokens before the keyword that names an item's kind (`pub(crate) unsafe impl …`).
ITEM_MODIFIERS = ("pub", "(", ")", "crate", "super", "self", "in", "unsafe", "default")


def rust_items(src):
    """Top-level items -> [{start, end, key, test, body}]; `test` = gated on cfg(test) / #[test];
    `body` = (start, end) of the inside of an inline `mod x { … }` or `impl … { … }`, else None."""
    toks = lex_rust(src)
    items, i = [], 0
    while i < len(toks):
        start_tok, attrs = i, []
        if _is_p(toks[i], "#") and i + 1 < len(toks) and _is_p(toks[i + 1], "!"):  # inner attribute
            i = _match(toks, i + 2) + 1
            continue
        while i + 1 < len(toks) and _is_p(toks[i], "#") and _is_p(toks[i + 1], "["):
            text, i = _attr_text(src, toks, i)
            attrs.append(text)
        if i >= len(toks):
            break
        end = _item_end(toks, i)
        head = []
        k = i
        while k <= end and not (toks[k][0] == "punct" and toks[k][1] in "{;="):
            head.append(toks[k][1])
            k += 1
        kind = next((w for w in head if w not in ITEM_MODIFIERS), "")
        body = None
        if kind in ("mod", "impl") and k <= end and _is_p(toks[k], "{"):
            body = (toks[k][3], toks[_match(toks, k)][2])
        items.append({"start": toks[start_tok][2], "end": toks[end][3], "key": " ".join(head),
                      "test": any(is_test_attr(a) for a in attrs), "body": body})
        i = end + 1
    return items


def splice_tests(base_src, head_src):
    """Base source with its test-only items replaced by the head's, also inside inline modules
    and impl blocks that exist on both sides: the production code stays as it was before the
    fix, the test code is the PR's."""
    base_all, head_all = rust_items(base_src), rust_items(head_src)
    head_items = [it for it in head_all if it["test"]]
    pool, nested = {}, {}
    for it in head_items:
        pool.setdefault(it["key"], []).append(it)
    for it in head_all:
        if not it["test"] and it["body"]:
            nested.setdefault(it["key"], []).append(it)
    out, pos, used = [], 0, set()
    for it in base_all:
        if it["test"]:
            out.append(base_src[pos:it["start"]])
            cands = pool.get(it["key"]) or []
            if cands:
                h = cands.pop(0)
                used.add(id(h))
                out.append(head_src[h["start"]:h["end"]])
            pos = it["end"]
        elif it["body"] and nested.get(it["key"]):
            # a production module or impl: keep its production items, splice its tests
            h = nested[it["key"]].pop(0)
            (bs, be), (hs, he) = it["body"], h["body"]
            out.append(base_src[pos:bs])
            out.append(splice_tests(base_src[bs:be], head_src[hs:he]))
            pos = be
    out.append(base_src[pos:])
    rest = [h for h in head_items if id(h) not in used]
    text = "".join(out)
    if rest:
        text = text.rstrip("\n") + "\n" + "".join("\n" + head_src[h["start"]:h["end"]] + "\n" for h in rest)
    return text


def rust_tests_in(src):
    """Test functions -> {"mod::path::name": normalized source of the whole test item}."""
    toks = lex_rust(src)
    found, stack, depth, attrs, attr_start = {}, [], 0, [], None
    i = 0
    while i < len(toks):
        t = toks[i]
        if _is_p(t, "#") and i + 1 < len(toks) and _is_p(toks[i + 1], "["):
            if attr_start is None:
                attr_start = t[2]
            text, i = _attr_text(src, toks, i)
            attrs.append(text)
            continue
        if t[0] == "ident" and t[1] == "mod" and i + 2 < len(toks) and toks[i + 1][0] == "ident" \
                and _is_p(toks[i + 2], "{"):
            stack.append((toks[i + 1][1], depth + 1))
            depth += 1
            attrs, attr_start = [], None
            i += 3
            continue
        if t[0] == "ident" and t[1] == "fn" and any(is_test_fn_attr(a) for a in attrs) \
                and i + 1 < len(toks) and toks[i + 1][0] == "ident":
            name = toks[i + 1][1]
            k = i + 2
            while k < len(toks) and not _is_p(toks[k], "{") and not _is_p(toks[k], ";"):
                k = _match(toks, k) + 1 if toks[k][0] == "punct" and toks[k][1] in "([" else k + 1
            end = _match(toks, k) if k < len(toks) and _is_p(toks[k], "{") else k
            path = "::".join([m for m, _ in stack] + [name])
            body = src[attr_start if attr_start is not None else t[2]:toks[min(end, len(toks) - 1)][3]]
            found[path] = [tok[1] for tok in lex_rust(body)]
            attrs, attr_start = [], None
            i = end + 1
            continue
        if t[0] == "ident" and t[1] in ("pub", "async", "unsafe", "const", "extern", "crate", "in", "super", "self"):
            i += 1
            continue
        if _is_p(t, "(") and attrs:  # pub(crate)
            i = _match(toks, i) + 1
            continue
        if t[0] == "punct" and t[1] in OPEN:
            depth += 1
        elif t[0] == "punct" and t[1] in CLOSE:
            depth -= 1
            while stack and depth < stack[-1][1]:
                stack.pop()
        attrs, attr_start = [], None
        i += 1
    return found


# --------------------------------------------------------------------------- Rust layout
@functools.lru_cache(maxsize=8)
def workspace_members(root):
    """Directories of the root workspace's packages (other workspaces, e.g. the Qt port, need
    their own toolchain and are left to their CI jobs)."""
    text = (Path(root) / "Cargo.toml").read_text(encoding="utf-8", errors="replace") \
        if (Path(root) / "Cargo.toml").is_file() else ""
    ws = re.search(r"^\[workspace\][ \t]*$(.*?)(?=^\[|\Z)", text, re.M | re.S)
    section = ws.group(1) if ws else ""  # `exclude` under [package] means something else

    def listed(key):  # paths of `members` / `exclude`, globs such as `crates/*` resolved
        m = re.search(rf"^{key}\s*=\s*\[(.*?)\]", section, re.M | re.S)
        return {p.relative_to(root).as_posix() for pattern in re.findall(r'"([^"]+)"', m.group(1) if m else "")
                for p in Path(root).glob(pattern)}

    members = {d for d in listed("members") - listed("exclude") if (Path(root) / d / "Cargo.toml").is_file()}
    if re.search(r"^\[package\]", text, re.M):
        members.add(".")
    return members


PACKAGE_NAME_RE = re.compile(r"^\[package\][^\[]*?^name\s*=\s*\"([^\"]+)\"", re.M | re.S)


def workspace_packages(root):
    """Package names of the root workspace's members."""
    names = []
    for d in sorted(workspace_members(str(root))):
        manifest = Path(root) / d / "Cargo.toml"
        m = PACKAGE_NAME_RE.search(manifest.read_text(encoding="utf-8", errors="replace")) if manifest.is_file() else None
        if m:
            names.append(m.group(1))
    return names


def crate_of(path, tree_root):
    """(crate_dir, package_name) for a path in the root workspace, from the nearest Cargo.toml."""
    if Path(path).parts and Path(path).parts[0] in ("target", "generated"):
        return None
    parts = Path(path).parts
    for k in range(len(parts) - 1, -1, -1):
        d = Path(*parts[:k]) if k else Path(".")
        manifest = tree_root / d / "Cargo.toml"
        if manifest.is_file():
            text = manifest.read_text(encoding="utf-8", errors="replace")
            m = PACKAGE_NAME_RE.search(text)
            if m and str(d) in workspace_members(str(tree_root)):
                return str(d), m.group(1)
            return None
    return None


def rust_location(path, crate_dir):
    """-> (target, module_prefix) for a .rs file, or None if it is not a test location we run.
    target: "lib" | "bin" (src/main.rs) | "bin:<name>" | "test:<stem>"."""
    rel = Path(path).relative_to(crate_dir) if crate_dir != "." else Path(path)
    parts = rel.parts
    if parts[0] == "tests":
        if len(parts) == 2:
            return f"test:{rel.stem}", ""
        return None  # helper modules of integration tests
    if parts[0] != "src":
        return None
    mod = list(parts[1:])
    mod[-1] = mod[-1][:-3]
    if mod[-1] == "mod":
        mod = mod[:-1]
    if len(mod) > 1 and mod[0] == "bin":  # src/bin/<name>.rs or src/bin/<name>/main.rs: binary <name>
        name, mod = mod[1], mod[2:]
        return f"bin:{name}", "::".join(mod[1:] if mod[:1] == ["main"] else mod)
    target = "lib"
    if mod == ["lib"]:
        mod = []
    elif mod == ["main"]:
        mod, target = [], "bin"
    return target, "::".join(mod)


def _parent_module_files(path):
    """Candidate files of the module that declares `path` (Rust 2018 layout)."""
    p = Path(path)
    stem = p.parent.name if p.name == "mod.rs" else p.stem
    d = p.parent.parent if p.name == "mod.rs" else p.parent
    cands = [str(d) + ".rs", str(d / "mod.rs")]
    if d.name == "src":
        cands = [str(d / "lib.rs"), str(d / "main.rs")]
    return stem, cands


def rust_test_only(path, tree, memo=None):
    """True if the file is compiled only in test builds: a test directory/name, or a module
    declared `#[cfg(test)] mod x;` (also transitively)."""
    memo = {} if memo is None else memo
    if path in memo:
        return memo[path]
    memo[path] = False
    result = bool(RUST_TEST_DIR_RE.search(path))
    if not result and path.endswith(".rs") and "/src/" in "/" + path \
            and Path(path).name not in ("lib.rs", "main.rs"):
        stem, parents = _parent_module_files(path)
        parent = next((p for p in parents if tree.read(p) is not None), parents[0])
        for it in rust_items(tree.read(parent) or ""):
            if re.search(rf"(^| )mod {re.escape(stem)}$", it["key"]):
                result = it["test"]
                break
        # a child of a test-only module is test-only, whatever its own declaration says
        result = result or rust_test_only(parent, tree, memo)
    memo[path] = result
    return result


def production_tokens(src):
    """Token texts of everything that is not test-only: comments, whitespace and test items do
    not count, so a diff of these lists is a change to the production code."""
    spans = [(it["start"], it["end"]) for it in rust_items(src) if it["test"]]
    return [t[1] for t in lex_rust(src) if not any(s <= t[2] < e for s, e in spans)]


def rust_production_change(status, path, old, btree, htree, root):
    """True if the change touches code that the Rust tests of the root workspace can catch:
    sources, data and manifest of a member crate, but not its tests, docs, examples or benches.
    The root package is only its `src/`, `build.rs` and `Cargo.toml` (its directory holds the
    whole repository)."""
    side_path, tree = (old, btree) if status == "D" else (path, htree)
    crate = crate_of(side_path, Path(root))
    if not crate:
        return False
    crate_dir = crate[0]
    rel = Path(side_path) if crate_dir == "." else Path(side_path).relative_to(crate_dir)
    if crate_dir == "." and rel.parts[0] != "src" and str(rel) not in ("build.rs", "Cargo.toml"):
        return False
    if rel.parts[0] in ("tests", "examples", "benches") or rel.suffix == ".md":
        return False
    if side_path.endswith(".rs") and rust_test_only(side_path, tree, {}):
        return False
    if side_path.endswith(".rs") and status in ("M", "R"):
        return production_tokens(btree.read(old) or "") != production_tokens(htree.read(path) or "")
    return True


# --------------------------------------------------------------------------- plan
def is_fix(title):
    return bool(FIX_TITLE_RE.search(title or ""))


def find_exemption(body, messages):
    body = re.sub(r"<!--.*?-->", "", body or "", flags=re.S)  # template hints are not statements
    for text in (body, (messages or "").replace("\x00", "\n")):
        for m in SKIP_RE.finditer(text):
            reason = m.group(1).strip(" *_`")
            if len(reason) >= MIN_SKIP_REASON:
                return reason[:300]
    return None


def bankdata_cases(rows):
    """Bank data cases with a new, changed or renamed file. A deleted case leaves nothing to replay."""
    hits = (BANKDATA_CASE_RE.match(path) for status, path, _ in rows if status != "D")
    return sorted({m.group(1) for m in hits if m})


def check_bankdata_names(rows):
    """A case the runner replays but `BANKDATA_CASE_RE` skips would lose its proof without a word."""
    bad = sorted({path for status, path, _ in rows if status != "D" and path.startswith("girocrab-core/tests/bankdata/")
                  and path.endswith(("/case.json", "/expected.json")) and not BANKDATA_CASE_RE.match(path)})
    if bad:
        raise RuntimeError("bank data folders may only use German letters, digits, '_', '-', '.' and spaces; "
                           f"please rename: {', '.join(map(ascii, bad))}")


def bankdata_rewritten(rows, btree, htree):
    """Cases whose existing expected.json has new content. That can correct a wrong golden file or hide a
    side effect on another bank; only a person can tell, so the summary names them."""
    # Git may report a renamed case with a new result as a rename of case.json only.
    moved = {path: old for status, path, old in rows if status == "R" and path.endswith("/case.json")}
    # It pairs a case.json with one new path only. Every other new case with the input of a case that
    # is gone counts as renamed, too.
    gone = {}
    for status, _, old in rows:
        if status in "DR" and BANKDATA_CASE_RE.match(old) and old.endswith("/case.json"):
            gone.setdefault(btree.read(old), []).append(btree.read(old.removesuffix("case.json") + "expected.json"))
    # A deleted case whose input is nowhere in the PR may have moved with an edited input: git and the
    # comparison above cannot tell, so a new case with a result unlike the deleted ones is named as well.
    kept = {htree.read(path) for status, path, _ in rows if status != "D" and path.endswith("/case.json")}
    lost = [btree.read(old.removesuffix("case.json") + "expected.json") for status, _, old in rows
            if status == "D" and BANKDATA_CASE_RE.match(old) and old.endswith("/case.json") and btree.read(old) not in kept]
    cases = []
    for status, path, old in rows:
        m = BANKDATA_CASE_RE.match(path)
        if status == "D" or not m or not path.endswith("/expected.json"):
            continue
        new_input = path.removesuffix("expected.json") + "case.json"
        old_input = moved.get(new_input)
        before = [btree.read(old_input.removesuffix("case.json") + "expected.json" if old_input else old)]
        if status != "M" and not old_input:
            before = gone.get(htree.read(new_input)) or ([b for b in before if b is not None] or lost)
        if any(b is not None for b in before) and htree.read(path) not in before:
            cases.append(m.group(1))
    return sorted(cases)


def build_plan(root, base, head=None, title="", body=""):
    root = Path(root).resolve()
    base_sha = rev_parse(root, base)
    head_sha = rev_parse(root, head) if head else None
    btree, htree = Tree(root, base_sha), Tree(root, head_sha)
    rows = changed_files(root, base_sha, head_sha)
    check_bankdata_names(rows)
    messages = commit_messages(root, base_sha, head_sha)
    tests, production = [], []
    for status, path, old in rows:
        if rust_production_change(status, path, old, btree, htree, root):
            production.append(path)
        if status == "D":
            continue
        if path.endswith(".rs"):
            crate = crate_of(path, root)
            if not crate:
                continue
            crate_dir, pkg = crate
            loc = rust_location(path, crate_dir)
            if not loc:
                continue
            head_src, base_src = htree.read(path) or "", btree.read(old) or ""
            before = rust_tests_in(base_src)
            target, prefix = loc
            for name, text in rust_tests_in(head_src).items():
                if before.get(name) == text:
                    continue
                full = "::".join(x for x in (prefix, name) if x)
                tests.append({"lang": "rust", "package": pkg, "crate_dir": crate_dir, "target": target,
                              "path": full, "file": path, "change": "modified" if name in before else "added"})
    cases = bankdata_cases(rows)
    if cases:
        same = ("package", "target", "path", "file")  # another crate may have a test of the same path
        runner = next((t for t in tests if all(t[k] == BANKDATA_RUNNER[k] for k in same)), None)
        if runner is None:
            runner = {**BANKDATA_RUNNER, "change": "fixture"}
            tests.append(runner)
        runner["cases"] = cases
    paths = [p for _, p, _ in rows] + [o for s, _, o in rows if s == "R"]
    return {
        "schema": SCHEMA,
        "base": base_sha,
        "head": head_sha,
        "title": title or "",
        "is_fix": is_fix(title),
        "exempt": find_exemption(body, messages),
        "verifier_changed": any(p in VERIFIER_PATHS for p in paths),
        "changed": [[s, p, o] for s, p, o in rows],
        "production": production,
        "rewritten_cases": bankdata_rewritten(rows, btree, htree),
        "tests": tests,
    }


# --------------------------------------------------------------------------- overlays
def apply_overlay(plan, root, wt):
    """Lay the PR's test code over the base worktree `wt`. Production code stays at base."""
    root = Path(root)
    htree, btree = Tree(root, plan["head"]), Tree(root, plan["base"])
    memo, written = {}, []
    for status, path, old in plan["changed"]:
        target = Path(wt) / path
        if status == "D":
            if rust_test_only(path, btree, {}) and target.exists():
                target.unlink()
                written.append(f"-{path}")
            continue
        if rust_test_only(path, htree, memo):
            if not _in_crate(path, root):
                continue
            data = htree.read_bytes(path)
            if data is not None:
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(data)
                written.append(path)
            if status == "R" and old != path and (Path(wt) / old).exists():
                (Path(wt) / old).unlink()
            continue
        if path.endswith(".rs") and status in ("M", "R") and _in_crate(path, root):
            base_src, head_src = btree.read(old), htree.read(path)
            if base_src is None or head_src is None:
                continue
            spliced = splice_tests(base_src, head_src)
            if spliced != base_src:
                (Path(wt) / old).write_text(spliced, encoding="utf-8")
                written.append(f"~{old}")
    return written


def _in_crate(path, root):
    return crate_of(path, Path(root)) is not None


ERROR_LOC_RE = re.compile(r"^\s*--> ([^:\s]+\.rs):\d+:\d+")


def compile_error_files(output):
    """Source files named by rustc errors (not warnings), relative to the workspace."""
    lines, files = output.splitlines(), []
    for i, line in enumerate(lines):
        if re.match(r"^error(\[E\d+\])?: ", line):
            for nxt in lines[i + 1:i + 4]:
                m = ERROR_LOC_RE.match(nxt)
                if m:
                    files.append(m.group(1))
                    break
    return list(dict.fromkeys(files))


def restore_base_file(plan, root, wt, path):
    """Undo the overlay for one file: back to the base version (or gone, if the PR added it)."""
    data = Tree(root, plan["base"]).read_bytes(path)
    target = Path(wt) / path
    if data is None:
        if target.exists():
            target.unlink()
    else:
        target.write_bytes(data)


class BaseWorktree:
    def __init__(self, root, rev, keep=False):
        self.root, self.rev, self.keep = Path(root), rev, keep
        self.path = Path(tempfile.mkdtemp(prefix="fix-proof-base-"))

    def __enter__(self):
        git(self.root, "worktree", "add", "--detach", "--force", str(self.path), self.rev)
        return self.path

    def __exit__(self, *exc):
        if self.keep:
            print(f"fix-proof: base worktree kept at {self.path}", file=sys.stderr)
            return
        git(self.root, "worktree", "remove", "--force", str(self.path), check=False)
        shutil.rmtree(self.path, ignore_errors=True)
        git(self.root, "worktree", "prune", check=False)


# --------------------------------------------------------------------------- running
def run_logged(cmd, cwd, env, log_path, timeout):
    """Run cmd in its own process group; on timeout kill the whole group.
    -> (returncode | None on timeout, output)."""
    start = time.time()
    with open(log_path, "w", encoding="utf-8", errors="replace") as log:
        log.write(f"$ {' '.join(map(str, cmd))}\n  (cwd: {cwd})\n\n")
        log.flush()
        p = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=log, stderr=subprocess.STDOUT,
                             start_new_session=True)
        try:
            rc = p.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            try:
                os.killpg(p.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            p.wait()
            rc = None
        log.write(f"\n[fix-proof] exit={rc} after {time.time() - start:.0f}s\n")
    # CI keeps the logs for 30 days: the case names stay, the data of the fixtures does not.
    text = BANKDATA_ACTUAL_RE.sub(r"\1[fix-proof] values left out", Path(log_path).read_text(encoding="utf-8", errors="replace"))
    Path(log_path).write_text(text, encoding="utf-8")
    return rc, text


CARGO_RUNNING_RE = re.compile(r"^\s*Running \S")
CARGO_RESULT_RE = re.compile(r"^test (\S+)(?: - should panic)? \.\.\. (ok|FAILED|ignored)\b")


def parse_cargo(output):
    """-> {test path: "ok" | "FAILED" | "ignored"} and whether the build failed. run_rust calls
    cargo once per planned target, so every result belongs to that target."""
    results, running = {}, False
    for line in output.splitlines():
        if CARGO_RUNNING_RE.match(line):
            running = True
            continue
        m = CARGO_RESULT_RE.match(line)
        if m and running:
            results[m.group(1)] = m.group(2)
    build_failed = bool(re.search(r"^error: could not compile|^error\[E\d+\]|^error: no (test|library|bin) target",
                                  output, re.M))
    return results, build_failed


STDOUT_HEADER_RE = re.compile(r"^---- (\S+) stdout ----$")


def failure_reasons(output):
    """{test path: first lines of its panic message}, e.g. "assertion `left == right` failed · left: 8"."""
    reasons, name, lines, grab = {}, None, [], False
    for line in output.splitlines() + [""]:
        m = STDOUT_HEADER_RE.match(line)
        if m:
            name, lines, grab = m.group(1), [], False
        elif name and " panicked at " in line:
            grab = True
        elif name and grab:
            if line.strip() and not line.startswith("note:") and len(lines) < 3:
                lines.append(line.strip())
            else:
                reasons[name], name = " · ".join(lines)[:200], None
    return reasons


# Cargo hashes workspace members by their path relative to the workspace, so the same crate in
# two worktrees is ONE unit in a shared target dir: the base run would reuse the head build
# (its sources are older than it). A profile override that changes nothing about the code gives
# every member its own unit on the base, also members the tested package depends on (a test in
# girocrab-mcp of a fix in girocrab-core). Dependencies from crates.io stay shared and cached.
BASE_CODEGEN_UNITS = 255
MAX_REVERT_ROUNDS = 4  # base builds after taking back test files that need the fix to compile


def cargo_cmd(tests, package, crate_has_lib, base_members=()):
    targets = sorted({t["target"] for t in tests})
    flags = []
    for tg in targets:
        if tg == "lib":
            flags.append("--lib" if crate_has_lib else "--bins")
        elif tg == "bin":
            flags.append("--bins")
        elif tg.startswith("bin:"):
            flags += ["--bin", tg[4:]]
        elif tg.startswith("test:"):
            flags += ["--test", tg[5:]]
    names = sorted({t["path"] for t in tests})
    cfg = []
    for member in base_members:
        for prof in ("dev", "test"):
            cfg += ["--config", f'profile.{prof}.package."{member}".codegen-units={BASE_CODEGEN_UNITS}']
    return ["cargo", *cfg, "test", "-p", package, *dict.fromkeys(flags), "--no-fail-fast", "--", "--exact", *names]


def classify(base_status, head_status, base_build_failed, base_timed_out, reverted=False):
    if head_status is None or head_status == "ignored":
        return "not_run"
    if head_status == "FAILED":
        return "head_failed"
    if base_status == "FAILED":
        return "proven"
    if base_status == "ok":
        return "not_red"
    if base_timed_out or base_status == "ignored":
        return "not_run"
    if base_build_failed or reverted:
        return "proven_build"  # the base does not compile with this test: it needs the fix to compile
    return "not_run"  # no base result and no compile error: nothing was proven


def bankdata_differs(output, cases):
    """True if the runner compared the vault with expected.json and one of `cases` differs. Any other
    failure (unknown connector, unreadable JSON, a panic on the way) says nothing about the bug."""
    # Only the runner's own panic message: other tests and programs write to the same log.
    block = output.partition(f"---- {BANKDATA_RUNNER['path']} stdout ----\n")[2]
    m = BANKDATA_DIFF_RE.search(re.split(r"^(?:---- \S+ stdout ----|failures:)$", block, maxsplit=1, flags=re.M)[0])
    return bool(m) and not set(cases).isdisjoint(re.findall(r'"([^"]*)"', m.group(1)))


def run_rust(plan, root, out_dir, timeout=1800, keep=False, log=print):
    root = Path(root).resolve()
    tests = [t for t in plan["tests"] if t["lang"] == "rust"]
    out = {"lang": "rust", "tests": [], "runs": []}
    if not plan["is_fix"] or not tests or not plan["production"]:
        # Only a fix claims "this was broken before"; without a production change the base and
        # the head run the same code. Either way there is nothing to prove.
        out["status"] = "not_fix" if not plan["is_fix"] else "no_tests" if not tests else "no_production"
        return out
    env = dict(os.environ, GIROCRAB_SKIP_SWIFT="1", CARGO_TERM_COLOR="never", RUST_BACKTRACE="0",
               CARGO_TARGET_DIR=os.environ.get("CARGO_TARGET_DIR", str(root / "target")))
    env.pop("BANKDATA_UPDATE", None)  # would rewrite the golden files and pass on both sides
    # One cargo invocation per test target: a base compile error in the unit tests must not
    # hide an integration test that does compile (and can be red on its own).
    by_target = {}
    for t in tests:
        by_target.setdefault((t["package"], t["crate_dir"], t["target"]), []).append(t)
    head_res, base_res, base_text = {}, {}, {}
    if plan["head"] and rev_parse(root, "HEAD") != plan["head"]:
        raise RuntimeError(f"the planned head {plan['head'][:10]} is not checked out")
    with BaseWorktree(root, plan["base"], keep) as wt:
        members = workspace_packages(wt)
        written = apply_overlay(plan, root, wt)
        log(f"fix-proof: base worktree {wt}, test overlay: {', '.join(written) or '–'}")
        overlay = {w.lstrip("~-") for w in written}
        reverted = set()
        for (pkg, crate_dir, target), ts in by_target.items():
            has_lib = (root / crate_dir / "src" / "lib.rs").exists()
            slug = re.sub(r"[^\w.-]+", "_", f"{pkg}-{target}")
            for side, cwd, store in (("head", root, head_res), ("base", wt, base_res)):
                cmd = cargo_cmd(ts, pkg, has_lib, base_members=members if side == "base" else ())
                for attempt in range(MAX_REVERT_ROUNDS + 1):
                    suffix = f"-retry{attempt}" if attempt else ""
                    log(f"fix-proof: {side}{suffix}: {' '.join(cmd)}")
                    rc, text = run_logged(cmd, cwd, env, Path(out_dir) / f"rust-{side}-{slug}{suffix}.log", timeout)
                    results, build_failed = parse_cargo(text)
                    out["runs"].append({"side": side, "package": pkg, "target": target, "exit": rc,
                                        "timed_out": rc is None, "build_failed": build_failed,
                                        "results": len(results), "attempt": attempt})
                    if side == "head" or not build_failed:
                        break
                    if attempt == MAX_REVERT_ROUNDS:
                        log(f"fix-proof: base still does not compile after {MAX_REVERT_ROUNDS} rounds; giving up")
                        break
                    # Some test code needs what only the fix adds, so the base does not compile.
                    # Take back the overlay of exactly those files and build again: their tests
                    # count as weak proof, every other test still gets a real red/green answer.
                    culprits = [f for f in compile_error_files(text) if f in overlay and f not in reverted]
                    if not culprits:
                        break
                    for f in culprits:
                        restore_base_file(plan, root, wt, f)
                    reverted.update(culprits)
                    log(f"fix-proof: base does not compile with the PR's tests in {', '.join(culprits)};"
                        " those stay at base, retrying")
                store[(pkg, target)] = (results, build_failed, rc is None, failure_reasons(text))
                if side == "base":
                    base_text[(pkg, target)] = text
        out["reverted"] = sorted(reverted)
    for t in tests:
        hr = head_res.get((t["package"], t["target"]), ({},))[0]
        br, bfail, btime, why = base_res.get((t["package"], t["target"]), ({}, False, False, {}))
        # A file taken back ran its base version: its base results belong to the old tests.
        restored = t["file"] in out["reverted"]
        base = None if restored else br.get(t["path"])
        status = classify(base, hr.get(t["path"]), bfail, btime, restored)
        if status == "proven" and "cases" in t and not bankdata_differs(base_text[(t["package"], t["target"])], t["cases"]):
            status = "base_error"
        out["tests"].append({**t, "status": status, "base": base, "head": hr.get(t["path"]),
                             "reason": why.get(t["path"], "") if status in ("proven", "base_error") else "",
                             "overlay_reverted": restored})
    out["status"] = "ran"
    return out


# --------------------------------------------------------------------------- verdict
def combine(plan, results):
    by_lang = {r["lang"]: r for r in results}
    tests = []
    for t in plan["tests"]:
        r = by_lang.get(t["lang"])
        hit = next((x for x in (r or {}).get("tests", []) if x["path"] == t["path"] and x.get("file") == t["file"]), None)
        tests.append({"lang": t["lang"], "path": t["path"], "file": t["file"], "change": t["change"],
                      "status": hit["status"] if hit else "not_run", "reason": (hit or {}).get("reason", "")})
    counts = {s: sum(1 for t in tests if t["status"] == s) for s in STATUSES}
    strong = sum(counts[s] for s in STRONG)
    weak = sum(counts[s] for s in WEAK)
    if not plan["is_fix"]:
        verdict = "not_applicable"
    elif not plan["production"]:
        verdict = "not_covered"
    elif not tests:
        verdict = "missing"
    elif strong:
        verdict = "proven"
    elif weak:
        verdict = "proven_weak"
    elif counts["not_red"]:
        verdict = "not_red"
    elif counts["base_error"]:
        verdict = "base_error"
    else:
        verdict = "not_run"
    if plan["exempt"] and verdict in FAILING_VERDICTS:
        verdict = "skipped"
    return {
        "schema": SCHEMA,
        "verdict": verdict,
        "is_fix": plan["is_fix"],
        "exempt": plan["exempt"],
        "verifier_changed": plan["verifier_changed"],
        "base": plan["base"],
        "head": plan["head"],
        "production_files": len(plan["production"]),
        "rewritten_cases": plan.get("rewritten_cases", []),
        "counts": counts,
        "tests": tests[:50],
        "tests_total": len(tests),
    }


def fails(summary):
    return summary["is_fix"] and summary["verdict"] in FAILING_VERDICTS


def render_summary(s):
    lines = ["## 🧪 Fix-Proof", "",
             f"**{VERDICTS[s['verdict']]}**" + (" · `fix:`-PR" if s["is_fix"] else ""), ""]
    if s["exempt"]:
        lines += [f"Ausnahme: {s['exempt']}", ""]
    if s["verifier_changed"]:
        lines += ["⚠️ Dieser PR ändert den Prüfer selbst (`tools/fix_proof.py` oder `fix-proof.yml`): "
                  "sein Ergebnis ist kein unabhängiger Beleg.", ""]
    if s["is_fix"] and s["rewritten_cases"]:
        names = ", ".join(f"`{c}`" for c in s["rewritten_cases"])
        lines += [f"⚠️ Bestehendes Ergebnis geändert: {names}. Bitte fachlich prüfen, ob die neue `expected.json` "
                  "stimmt oder der Fix hier ungewollt wirkt.", ""]
    if s["verdict"] == "not_covered":
        lines += ["Fix-Proof prüft bisher nur Rust-Code des Root-Workspaces (`girocrab-core`, `girocrab-mcp`, …). "
                  "Für Fixes an der App für macOS und iOS oder an den Ports für Linux, Windows und Android "
                  "steht der Beleg im Abschnitt „Nachweis“ des PRs.", ""]
    elif s["tests"] and s["is_fix"]:
        lines += ["| Test | Ergebnis | ohne den Fix |", "|---|---|---|"]
        for t in s["tests"]:
            why = t.get("reason", "").replace("|", "\\|")
            lines.append(f"| `{t['path']}` | {LABELS[t['status']]} | {f'`` {why} ``' if why else ''} |")
        if s["tests_total"] > len(s["tests"]):
            lines.append(f"| … {s['tests_total'] - len(s['tests'])} weitere | | |")
        lines.append("")
        if s["verdict"] == "proven_weak":
            lines += ["Ohne den Fix kompilieren diese Tests nicht, also zeigen sie den Fehler nicht. Ein Test über "
                      "eine Schnittstelle, die es vor dem Fix schon gab (aufrufende Funktion, Integrationstest), "
                      "macht daraus einen Beweis.", ""]
    elif s["is_fix"] and s["verdict"] != "skipped":
        lines += ["Ein Fix braucht einen Test, der ohne den Fix fehlschlägt (rot) und mit ihm besteht (grün). "
                  "Ausnahme nur mit Begründung: `Fix-Proof: skip – <Grund>` im PR-Body.", ""]
    lines.append("<sub>Rot auf der Base ohne den Fix, grün mit ihm: docs/fix-proof.md</sub>")
    return "\n".join(lines) + "\n"


# --------------------------------------------------------------------------- CLI
def _load(p):
    return json.loads(Path(p).read_text(encoding="utf-8"))


def _dump(obj, p):
    Path(p).parent.mkdir(parents=True, exist_ok=True)
    Path(p).write_text(json.dumps(obj, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")


def cmd_plan(a):
    body = Path(a.body_file).read_text(encoding="utf-8") if a.body_file and Path(a.body_file).exists() else ""
    plan = build_plan(a.root, a.base, a.head, a.title or "", body)
    _dump(plan, a.out)
    langs = sorted({t["lang"] for t in plan["tests"]})
    run_rust_tests = plan["is_fix"] and "rust" in langs and bool(plan["production"])
    print(f"fix-proof plan: fix={plan['is_fix']} tests={len(plan['tests'])} langs={','.join(langs) or '-'}"
          f" production={len(plan['production'])} exempt={'yes' if plan['exempt'] else 'no'}")
    if a.github_output:
        with open(a.github_output, "a", encoding="utf-8") as f:
            f.write(f"rust={'true' if run_rust_tests else 'false'}\n")


def cmd_run(a):
    plan = _load(a.plan)
    Path(a.logs).mkdir(parents=True, exist_ok=True)
    res = run_rust(plan, a.root, a.logs, timeout=a.timeout, keep=a.keep)
    _dump(res, a.out)
    for t in res["tests"]:
        print(f"  {LABELS[t['status']]:<45} {t['path']}")


def cmd_verdict(a):
    plan = _load(a.plan)
    results = [_load(p) for p in a.results if Path(p).exists()]
    s = combine(plan, results)
    md = render_summary(s)
    if a.json:
        _dump(s, a.json)
    if a.summary:
        with open(a.summary, "a", encoding="utf-8") as f:
            f.write(md)
    sys.stdout.write(md)
    if a.enforce and fails(s):
        print("::error::Fix-Proof: " + VERDICTS[s["verdict"]] + " (docs/fix-proof.md)", file=sys.stderr)
        return 1
    return 0


def cmd_check(a):
    root = Path(a.root).resolve()
    base = git(root, "merge-base", a.base, "HEAD").strip()
    out = Path(a.out or tempfile.mkdtemp(prefix="fix-proof-"))
    out.mkdir(parents=True, exist_ok=True)
    title = a.title
    if title is None:
        ahead = git(root, "rev-list", "--count", f"{base}..HEAD").strip() != "0"
        title = git(root, "log", "-1", "--format=%s").strip() if ahead else ""
    plan = build_plan(root, base, None, title or "", "")
    if git(root, "status", "--porcelain"):
        print("fix-proof: uncommitted changes are included (head = working tree)", file=sys.stderr)
    _dump(plan, out / "plan.json")
    s = combine(plan, [run_rust(plan, root, out, timeout=a.timeout, keep=a.keep)])
    _dump(s, out / "fix-proof.json")
    sys.stdout.write(render_summary(s))
    print(f"\nLogs: {out}", file=sys.stderr)
    return 1 if fails(s) else 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--root", default=".", help="repository root (default: .)")
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("plan")
    p.add_argument("--base", required=True)
    p.add_argument("--head", help="the checked-out commit (default: working tree)")
    p.add_argument("--title", default="")
    p.add_argument("--body-file")
    p.add_argument("--out", required=True)
    p.add_argument("--github-output", help="append the `rust` flag (GitHub Actions)")
    r = sub.add_parser("run")
    r.add_argument("--plan", required=True)
    r.add_argument("--out", required=True)
    r.add_argument("--logs", default="fix-proof-logs")
    r.add_argument("--timeout", type=int, default=1800, help="seconds per cargo invocation")
    r.add_argument("--keep", action="store_true", help="keep the base worktree for inspection")
    v = sub.add_parser("verdict")
    v.add_argument("--plan", required=True)
    v.add_argument("--results", nargs="*", default=[])
    v.add_argument("--json")
    v.add_argument("--summary", help="append the Markdown summary here (e.g. $GITHUB_STEP_SUMMARY)")
    v.add_argument("--enforce", action="store_true", help="exit 1 when a fix: PR is not proven")
    c = sub.add_parser("check", help="local run: plan + run + verdict, head = working tree")
    c.add_argument("--base", default="upstream/main")
    c.add_argument("--title", help="PR title (default: last commit subject)")
    c.add_argument("--out")
    c.add_argument("--timeout", type=int, default=1800)
    c.add_argument("--keep", action="store_true")
    a = ap.parse_args(argv)
    try:
        rc = {"plan": cmd_plan, "run": cmd_run, "verdict": cmd_verdict,
              "check": cmd_check}[a.cmd](a)
    except RuntimeError as err:
        sys.exit(f"fix-proof: {err}")
    return rc or 0


if __name__ == "__main__":
    sys.exit(main())
