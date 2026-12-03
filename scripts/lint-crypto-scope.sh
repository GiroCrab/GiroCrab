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

violations = []
for path in sorted(pathlib.Path("girocrab-core/src").rglob("*.rs")):
    rel = path.as_posix()
    if test_re.search(rel):
        continue
    for lineno, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        code = raw.split("//", 1)[0]
        for crate, pat in patterns.items():
            if pat.search(code) and rel not in allow[crate]:
                violations.append(f"{rel}:{lineno}: `{crate}` used outside allowed connector scope: {raw.strip()}")

if violations:
    print("lint-crypto-scope: legacy crypto primitive used outside its isolated connector scope:", file=sys.stderr)
    for v in violations:
        print(f"  {v}", file=sys.stderr)
    sys.exit(1)

print("lint-crypto-scope: ok")
PY
