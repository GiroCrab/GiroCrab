"""Stop new direct label classifications while #3760 migrates existing views."""
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
BASELINE = ROOT / "scripts/privacy-labels.tsv"
# Direct literals only. Conditional masks and combinations need a separate migration.
SWIFT = re.compile(r"\.\s*sensitive\s*\(\s*\.labels\s*\)")
QML = re.compile(r"\bSensitive\s*\{[^{}]*?\blabels\s*:\s*true\b(?=\s*[;}\n])")
COMMENTS = re.compile(r'""".*?"""|//[^\n]*|/\*.*?\*/|"(?:\\.|[^"\\\n])*"', re.S)


def hits(text, pattern):
    code = COMMENTS.sub(lambda m: " " + "\n" * m[0].count("\n"), text)
    return [code.count("\n", 0, m.start()) + 1 for m in pattern.finditer(code)]


def check():
    limits = {}
    for line in BASELINE.read_text().splitlines():
        if not line.strip() or line.startswith("#"):
            continue
        count, path = line.split("\t")
        limits[path] = int(count)
    failed = False
    for folder, glob, pattern in [
        ("GiroCrabApp/Sources", "*.swift", SWIFT),
        ("GiroCrabLinux/qml", "*.qml", QML),
    ]:
        for path in sorted((ROOT / folder).rglob(glob)):
            name = str(path.relative_to(ROOT))
            lines = hits(path.read_text(), pattern)
            allowed = limits.pop(name, 0)
            if len(lines) > allowed:
                print(f"{name} lines {lines}: {len(lines)} direct labels, limit {allowed}. "
                      "Use a Core-backed sensitivity kind (#3760).")
                failed = True
            elif len(lines) < allowed:
                print(f"{name}: lower privacy-labels.tsv count to {len(lines)} (remove if zero)")
                failed = True
    for name in limits:
        print(f"{name}: remove missing file from privacy-labels.tsv")
        failed = True
    return failed


if __name__ == "__main__":
    sys.exit(check())
