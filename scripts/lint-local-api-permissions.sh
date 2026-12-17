#!/usr/bin/env bash
# Every `allow_*` write toggle on `ShareScope` (#2886 Decision 2) must be exposed in:
#   1. `ApiInfo` (`allows_*`) in girocrab-core/src/local_api.rs
#   2. macOS settings (`ExternalAccessSettings.swift`, camelCase key path)
#   3. Linux settings (`ExternalAccessSettings.qml`, snake_case JSON key)
#   4. docs/local-api.md (`allows_*`)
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
    m = re.search(rf"pub struct {name}\s*\{{(.*?)\n\}}", src, re.S)
    if not m:
        sys.exit(f"lint-local-api-permissions: struct {name} not found in local_api.rs")
    return m.group(1)

scope_body = struct_body(local_api, "ShareScope")
info_body = struct_body(local_api, "ApiInfo")

toggles = re.findall(r"pub\s+(allow_[a-z0-9_]+)\s*:\s*bool", scope_body)
if not toggles:
    sys.exit("lint-local-api-permissions: no allow_* fields found on ShareScope")

errors = []
for field in toggles:
    suffix = field.removeprefix("allow_")
    info_field = f"allows_{suffix}"
    swift_field = "allow" + "".join(part.capitalize() for part in suffix.split("_"))

    if not re.search(rf"\bpub\s+{re.escape(info_field)}\s*:\s*bool\b", info_body):
        errors.append(f"girocrab-core/src/local_api.rs: ApiInfo is missing `{info_field}: bool` for ShareScope.{field}")
    if f"\\.{swift_field}" not in mac_ui:
        errors.append(f"GiroCrabApp/Sources/GiroCrabUI/ExternalAccessSettings.swift: missing toggle for `\\.{swift_field}` (ShareScope.{field})")
    if f'"{field}"' not in linux_ui or f"scope.{field}" not in linux_ui:
        errors.append(f"GiroCrabLinux/qml/ExternalAccessSettings.qml: missing toggle for `{field}`")
    if f"`{info_field}`" not in doc:
        errors.append(f"docs/local-api.md: missing `{info_field}` documentation for ShareScope.{field}")

if errors:
    for e in errors:
        print(e, file=sys.stderr)
    print("Every local API write toggle must be wired in ApiInfo, macOS, Linux and docs/local-api.md (#2886).", file=sys.stderr)
    sys.exit(1)
PY
