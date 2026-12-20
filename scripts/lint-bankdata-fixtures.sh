#!/usr/bin/env bash
# Bank data fixtures (girocrab-core/tests/bankdata, ADR 0009, #3042) hold anonymised
# data from real fetches. This lint catches what anonymisation must never leave behind:
# - an IBAN with a valid check digit that is not a test IBAN: German IBANs use the
#   placeholder bank code 99999999, anything else must be a known example IBAN below.
#   Checked in every JSON string, also inside purposes and written in groups of four.
# - a key that names credentials (PIN, TAN, password, token, session, ...) in any JSON
#   file. case.json rejects unknown keys anyway (deny_unknown_fields in the runner).
# - any file in a case folder other than case.json and expected.json (raw bank
#   responses, logs or notes do not belong there).
#
#   scripts/lint-bankdata-fixtures.sh      exits 1 and lists offending files
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

python3 -I - <<'PY'
import json, pathlib, re, sys

base = pathlib.Path("girocrab-core/tests/bankdata")

# Published example IBANs with a real bank code; they identify no customer.
examples = {"DE89370400440532013000", "DE09100100101234567890"}
test_bank_code = {"DE": "99999999"}

# IBAN length per SEPA country, so other ids (e.g. creditor ids) are not taken for one.
lengths = {
    "AD": 24, "AT": 20, "BE": 16, "BG": 22, "CH": 21, "CY": 28, "CZ": 24, "DE": 22,
    "DK": 18, "EE": 20, "ES": 24, "FI": 18, "FR": 27, "GB": 22, "GI": 23, "GR": 27,
    "HR": 21, "HU": 28, "IE": 22, "IS": 26, "IT": 27, "LI": 21, "LT": 20, "LU": 20,
    "LV": 21, "MC": 27, "MT": 31, "NL": 18, "NO": 15, "PL": 28, "PT": 25, "RO": 24,
    "SE": 24, "SI": 19, "SK": 24, "SM": 27, "VA": 22,
}
# Every place an IBAN may start; the country length cuts it off, since text may follow
# without a break (`DE89 3704 0044 0532 0130 00 BIC COBA...`).
iban_start = re.compile(r"(?<![A-Z0-9])[A-Z]{2}[0-9]{2}")
iban_chars = re.compile(r"[A-Z0-9 ]*")
# Words of a key (snake_case or camelCase) that name credentials.
secret_words = {"pin", "tan", "password", "passwort", "secret", "token", "session", "cookie",
                "credential", "credentials", "otp"}
word_re = re.compile(r"[A-Z]?[a-z0-9]+|[A-Z]+(?![a-z])")


def iban_at_start(text):
    compact = text.replace(" ", "")
    n = lengths.get(compact[:2])
    if n is None or len(compact) < n:
        return None
    s = compact[:n]
    return s if int("".join(str(int(c, 36)) for c in s[4:] + s[:4])) % 97 == 1 else None


def is_test_iban(s):
    code = test_bank_code.get(s[:2])
    return s in examples or (code is not None and s[4:4 + len(code)] == code)


def walk(value, path, problems):
    if isinstance(value, dict):
        for key, item in value.items():
            if secret_words & {w.lower() for w in word_re.findall(key)}:
                problems.append(f"{path}: key `{key}` names credentials")
            walk(item, path, problems)
    elif isinstance(value, list):
        for item in value:
            walk(item, path, problems)
    elif isinstance(value, str):
        for start in iban_start.finditer(value):
            iban = iban_at_start(iban_chars.match(value, start.start())[0])
            if iban and not is_test_iban(iban):
                problems.append(f"{path}: IBAN {iban} is not a test IBAN (bank code 99999999)")


problems = []
for path in sorted(p for p in base.rglob("*") if p.is_file()):
    rel = path.relative_to(base).as_posix()
    # Hidden files are local leftovers (.DS_Store, editor swap files), ignored by git.
    if rel == "README.md" or path.name.startswith("."):
        continue
    if path.name not in {"case.json", "expected.json"}:
        problems.append(f"{path}: only case.json and expected.json belong in a case folder")
        continue
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except ValueError as e:
        problems.append(f"{path}: not valid JSON ({e})")
        continue
    walk(data, path, problems)

if problems:
    print("lint-bankdata-fixtures: bank data fixtures must stay anonymised "
          "(girocrab-core/tests/bankdata/README.md, Anonymisation):", file=sys.stderr)
    for p in problems:
        print(f"  {p}", file=sys.stderr)
    sys.exit(1)

print("lint-bankdata-fixtures: ok")
PY
