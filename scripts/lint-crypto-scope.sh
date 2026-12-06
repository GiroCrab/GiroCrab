#!/usr/bin/env bash
# Enforces cryptographic inventory boundaries in girocrab-core (#2347):
# Legacy / quantum-vulnerable or weak primitives required by bank protocols
# (`des`, `sha1`, `rsa`) must stay strictly isolated to their documented
# connector modules and never leak into vault encryption, sync or new code.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

python3 -I - <<'PY'
import pathlib, re, sys

test_re = re.compile(r"(^|/)tests(\.rs$|/)|_tests\.rs$|(^|/)test_support\.rs$")

allow = {
    "des": {
        "girocrab-core/src/connectors/fints/keyfile.rs",
    },
    "sha1": {
        "girocrab-core/src/connectors/fin4u.rs",
    },
    "rsa": {
        "girocrab-core/src/connectors/bunq/protocol.rs",
        "girocrab-core/src/connectors/fin4u.rs",
        "girocrab-core/src/connectors/fints/bank_keys.rs",
        "girocrab-core/src/connectors/fints/keyfile.rs",
        "girocrab-core/src/connectors/fints/rah10.rs",
    },
}

patterns = {
    crate: re.compile(rf"(^|[^A-Za-z0-9_]){crate}::|\buse\s+{crate}(\b|::)")
    for crate in allow
}

use_re = re.compile(r"\buse\b\s*([\w#:{},*\s]+);")
use_token_re = re.compile(r"(?:r#)?\w+|::|[{},*]")
extern_re = re.compile(r"\bextern\s+crate\s+(?:r#)?(" + "|".join(allow) + r")\b")


# Find literals and comments as whole tokens so their contents cannot signal
# a crate import or start a comment. A lifetime has no closing apostrophe.
non_code = re.compile(
    r'//[^\n]*|/\*'
    r'|\b(?:br|cr|r)(?P<hashes>#{0,255})".*?"(?P=hashes)'
    r'|"(?:\\.|[^"\\])*"'
    r"|'(?:\\(?:u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|.)|[^'\\\n])'",
    re.DOTALL,
)
block_marker = re.compile(r"/\*|\*/")


def rust_code(source):
    parts = []
    pos = 0
    while match := non_code.search(source, pos):
        parts.append(source[pos:match.start()])
        pos = match.end()
        if match[0] == "/*":
            depth = 1
            for marker in block_marker.finditer(source, pos):
                depth += 1 if marker[0] == "/*" else -1
                if depth == 0:
                    pos = marker.end()
                    break
            else:
                pos = len(source)
        # Separate adjacent tokens and keep diagnostics on their source lines.
        parts.append(" " + "\n" * source.count("\n", match.start(), pos))
    parts.append(source[pos:])
    return "".join(parts)


def crate_imports(code):
    # Check the original name at the declaration, before it becomes an alias.
    for match in extern_re.finditer(code):
        yield match.start(1), match[1]
    for match in use_re.finditer(code):
        # A bare group inherits its parent's root. A group after a path
        # segment (e.g. crate::crypto::{...}) contains members, not crates.
        roots = [True]
        at_root = True
        for token in use_token_re.finditer(code, *match.span(1)):
            name = token[0]
            if name == "{":
                roots.append(at_root)
            elif name == "}":
                if len(roots) == 1:
                    break
                roots.pop()
                at_root = False
            elif name == ",":
                at_root = roots[-1]
            elif at_root and name != "::":
                name = name.removeprefix("r#")
                if name in allow:
                    yield token.start(), name
                at_root = False


violations = []
for path in sorted(pathlib.Path("girocrab-core/src").rglob("*.rs")):
    rel = path.as_posix()
    if test_re.search(rel):
        continue
    source = path.read_text(encoding="utf-8")
    lines = source.split("\n")
    code = rust_code(source)
    matches = {(code.count("\n", 0, pos) + 1, crate) for pos, crate in crate_imports(code)}
    for lineno, line in enumerate(code.split("\n"), 1):
        for crate, pat in patterns.items():
            if rel not in allow[crate] and ((lineno, crate) in matches or pat.search(line)):
                violations.append(f"{rel}:{lineno}: `{crate}` used outside allowed connector scope: {lines[lineno - 1].strip()}")

if violations:
    print("lint-crypto-scope: legacy crypto primitive used outside its isolated connector scope:", file=sys.stderr)
    for v in violations:
        print(f"  {v}", file=sys.stderr)
    sys.exit(1)

print("lint-crypto-scope: ok")
PY
