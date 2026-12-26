#!/usr/bin/env bash
# Bank data fixtures (girocrab-core/tests/bankdata, ADR 0009, #3042) hold anonymised
# data from real fetches. This lint catches what anonymisation must never leave behind:
# - an IBAN with a valid check digit that is not a test IBAN: German IBANs use the
#   placeholder bank code 99999999, anything else must be a known example IBAN below.
#   Checked in every JSON string, also inside purposes, in lower case and split by
#   spaces, tabs or line breaks, for every country of the IBAN registry. The report names
#   file, field and country only, so the IBAN is not copied into the CI log.
# - a key that names credentials (PIN, TAN, password, token, session, ...) in any JSON
#   file. case.json rejects unknown keys anyway (deny_unknown_fields in the runner).
# - any file in a case folder other than case.json and expected.json (raw bank
#   responses, logs or notes do not belong there). Files ignored by git (.DS_Store,
#   editor swap files) are local leftovers and not checked.
#
#   scripts/lint-bankdata-fixtures.sh      exits 1 and lists offending files
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

python3 -I - <<'PY'
import json, pathlib, re, subprocess, sys

base = "girocrab-core/tests/bankdata"

# Published example IBANs with a real bank code; they identify no customer.
examples = {"DE89370400440532013000", "DE09100100101234567890"}
test_bank_code = {"DE": "99999999"}

# IBAN length per country of the IBAN registry, so other ids (e.g. creditor ids) are
# not taken for an IBAN.
lengths = {
    "AD": 24, "AE": 23, "AL": 28, "AT": 20, "AZ": 28, "BA": 20, "BE": 16, "BG": 22,
    "BH": 22, "BI": 27, "BR": 29, "BY": 28, "CH": 21, "CR": 22, "CY": 28, "CZ": 24,
    "DE": 22, "DJ": 27, "DK": 18, "DO": 28, "EE": 20, "EG": 29, "ES": 24, "FI": 18,
    "FK": 18, "FO": 18, "FR": 27, "GB": 22, "GE": 22, "GI": 23, "GL": 18, "GR": 27,
    "GT": 28, "HN": 28, "HR": 21, "HU": 28, "IE": 22, "IL": 23, "IQ": 23, "IS": 26,
    "IT": 27, "JO": 30, "KW": 30, "KZ": 20, "LB": 28, "LC": 32, "LI": 21, "LT": 20,
    "LU": 20, "LV": 21, "LY": 25, "MC": 27, "MD": 24, "ME": 22, "MK": 19, "MN": 20,
    "MR": 27, "MT": 31, "MU": 30, "NI": 28, "NL": 18, "NO": 15, "OM": 23, "PK": 24,
    "PL": 28, "PS": 29, "PT": 25, "QA": 29, "RO": 24, "RS": 22, "RU": 33, "SA": 24,
    "SC": 31, "SD": 18, "SE": 24, "SI": 19, "SK": 24, "SM": 27, "SO": 23, "ST": 25,
    "SV": 28, "TL": 23, "TN": 24, "TR": 26, "UA": 29, "VA": 22, "VG": 24, "XK": 20,
    "YE": 30,
}
# Every place an IBAN may start (text upper-cased); the country length cuts it off,
# since text may follow without a break (`DE89 3704 0044 0532 0130 00 BIC COBA...`).
iban_start = re.compile(r"(?<![A-Z0-9])[A-Z]{2}[0-9]{2}")
iban_chars = re.compile(r"[A-Z0-9\s]*")
# Words of a key (snake_case or camelCase) that name credentials.
secret_words = {"pin", "tan", "password", "passwort", "secret", "token", "session", "cookie",
                "credential", "credentials", "otp"}
word_re = re.compile(r"[A-Z]?[a-z0-9]+|[A-Z]+(?![a-z])")


def iban_at_start(text):
    compact = re.sub(r"\s", "", text)
    n = lengths.get(compact[:2])
    if n is None or len(compact) < n:
        return None
    s = compact[:n]
    return s if int("".join(str(int(c, 36)) for c in s[4:] + s[:4])) % 97 == 1 else None


def is_test_iban(s):
    code = test_bank_code.get(s[:2])
    return s in examples or (code is not None and s[4:4 + len(code)] == code)


def walk(value, where, problems):
    if isinstance(value, dict):
        for key, item in value.items():
            if secret_words & {w.lower() for w in word_re.findall(key)}:
                problems.append(f"{where}: key `{key}` names credentials")
            walk(item, f"{where}.{key}", problems)
    elif isinstance(value, list):
        for i, item in enumerate(value):
            walk(item, f"{where}[{i}]", problems)
    elif isinstance(value, str):
        text = value.upper()
        for start in iban_start.finditer(text):
            iban = iban_at_start(iban_chars.match(text, start.start())[0])
            if iban and not is_test_iban(iban):
                problems.append(f"{where}: IBAN of a real bank ({iban[:2]}), use a test IBAN (bank code 99999999)")


# Files in the checkout plus new ones, without what git ignores.
listed = subprocess.run(["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", base],
                        capture_output=True, text=True, check=True).stdout
problems = []
for path in sorted({pathlib.Path(p) for p in listed.split("\0") if p}):
    if not path.is_file() or path.as_posix() == f"{base}/README.md":
        continue
    if path.name not in {"case.json", "expected.json"}:
        problems.append(f"{path}: only case.json and expected.json belong in a case folder")
        continue
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except ValueError as e:
        problems.append(f"{path}: not valid JSON ({e})")
        continue
    walk(data, str(path), problems)

if problems:
    print("lint-bankdata-fixtures: bank data fixtures must stay anonymised "
          "(girocrab-core/tests/bankdata/README.md, Anonymisation):", file=sys.stderr)
    for p in problems:
        print(f"  {p}", file=sys.stderr)
    sys.exit(1)

print("lint-bankdata-fixtures: ok")
PY
