#!/usr/bin/env bash
# Every `allow_*` write toggle on `ShareScope` (#2886 Decision 2) must be exposed in:
#   1. `ApiInfo` (`allows_*`) in girocrab-core/src/local_api.rs
#   2. macOS settings (`ExternalAccessSettings.swift`, `field(\.allow...)`)
#   3. Linux settings (`ExternalAccessSettings.qml`, `checked: ... scope.allow_*` + `setField("allow_*"`)
#   4. docs/local-api.md (`allows_*` on the `| `info` |` table row)
set -euo pipefail
cd "$(dirname "$0")/.."

python3 -I - <<'PY'
import re
import sys
from pathlib import Path

local_api = Path("girocrab-core/src/local_api.rs").read_text(encoding="utf-8")
mac_ui = Path("GiroCrabApp/Sources/GiroCrabUI/ExternalAccessSettings.swift").read_text(encoding="utf-8")
linux_ui = Path("GiroCrabLinux/qml/ExternalAccessSettings.qml").read_text(encoding="utf-8")
doc = Path("docs/local-api.md").read_text(encoding="utf-8")

def struct_body(src: str, name: str) -> str:
    stripped = re.sub(r"//[^\n]*", "", src)
    m = re.search(rf"\bpub struct {name}\s*\{{", stripped)
    if not m:
        sys.exit(f"lint-local-api-permissions: struct {name} not found in local_api.rs")
    depth = 1
    i = m.end()
    while i < len(stripped) and depth > 0:
        if stripped[i] == "{":
            depth += 1
        elif stripped[i] == "}":
            depth -= 1
        i += 1
    if depth != 0:
        sys.exit(f"lint-local-api-permissions: unclosed struct {name} in local_api.rs")
    return stripped[m.end() : i - 1]

scope_body = struct_body(local_api, "ShareScope")
info_body = struct_body(local_api, "ApiInfo")

toggles = re.findall(r"\bpub\s+(allow_[a-z0-9_]+)\s*:\s*bool\b", scope_body)
if not toggles:
    sys.exit("lint-local-api-permissions: no allow_* fields found on ShareScope")

info_row_match = re.search(r"^\|\s*`info`\s*\|.*$", doc, re.M)
if not info_row_match:
    sys.exit("lint-local-api-permissions: `| `info` |` row not found in docs/local-api.md")
info_row = info_row_match.group(0)

errors = []
for field in toggles:
    suffix = field.removeprefix("allow_")
    info_field = f"allows_{suffix}"
    swift_field = "allow" + "".join(part.capitalize() for part in suffix.split("_"))

    if not re.search(rf"\bpub\s+{re.escape(info_field)}\s*:\s*bool\b", info_body):
        errors.append(f"girocrab-core/src/local_api.rs: ApiInfo is missing `{info_field}: bool` for ShareScope.{field}")
    if not re.search(rf"\bfield\(\s*\\\.{re.escape(swift_field)}\s*\)", mac_ui):
        errors.append(f"GiroCrabApp/Sources/GiroCrabUI/ExternalAccessSettings.swift: missing `field(\\.{swift_field})` toggle for ShareScope.{field}")
    if not re.search(rf"checked\s*:[^\n]*\bscope\.{re.escape(field)}\b", linux_ui) or not re.search(rf'setField\(\s*"{re.escape(field)}"', linux_ui):
        errors.append(f"GiroCrabLinux/qml/ExternalAccessSettings.qml: missing checked/setField wiring for `{field}`")
    if f"`{info_field}`" not in info_row:
        errors.append(f"docs/local-api.md: `info` table row is missing `{info_field}` for ShareScope.{field}")

if errors:
    for e in errors:
        print(e, file=sys.stderr)
    print("Every local API write toggle must be wired in ApiInfo, macOS, Linux and docs/local-api.md (#2886).", file=sys.stderr)
    sys.exit(1)
PY
