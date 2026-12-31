#!/usr/bin/env bash
# Apple requires PrivacyInfo.xcprivacy to name every category of "required reason API" the iOS app
# uses. Fails when our Swift or Rust code uses a category the file does not declare.
# Categories, APIs and reasons: https://developer.apple.com/documentation/bundleresources/app-privacy-configuration/nsprivacyaccessedapitypes/nsprivacyaccessedapitype
#
# Declared today:
#   FileTimestamp   C617.1  own files (vault, debug log)    3B52.1  files and folders the user picked (sync folder, key files)
#   SystemBootTime  35F9.1  time between two clicks in an order form (AppModel.uptime)
#   UserDefaults    CA92.1  the app's own settings
# Not seen here: libraries. SQLCipher calls stat (covered above) and statfs/fstatfs (file system type
# for its locks, no free space). Whether a declared reason still fits the use is up to the review.
set -euo pipefail
cd "$(dirname "$0")/.."
MANIFEST=GiroCrabApp/Xcode/App/PrivacyInfo.xcprivacy
SOURCES=(GiroCrabApp/Sources/GiroCrabUI GiroCrabApp/Sources/GiroCrabMac GiroCrabApp/Xcode/App girocrab-core/src)
for dir in "${SOURCES[@]}"; do # a moved folder would otherwise pass unseen
  [[ -d "$dir" ]] || { echo "$0: folder $dir is missing, adjust SOURCES" >&2; exit 1; }
done

declared=$(python3 -I -c '
import plistlib, sys
with open(sys.argv[1], "rb") as f:
    for entry in plistlib.load(f)["NSPrivacyAccessedAPITypes"]:
        if entry["NSPrivacyAccessedAPITypeReasons"]:
            print(entry["NSPrivacyAccessedAPIType"].removeprefix("NSPrivacyAccessedAPICategory"))
' "$MANIFEST")

failed=0
check() { # check <category> <ERE of its APIs>
  grep -qx "$1" <<<"$declared" && return
  local hits
  # Whole-line comments do not count.
  hits=$(grep -rnE --include='*.swift' --include='*.rs' "$2" "${SOURCES[@]}" \
    | grep -vE '^[^:]+:[0-9]+:[[:space:]]*//' || true)
  [[ -z "$hits" ]] && return
  echo "$MANIFEST does not declare NSPrivacyAccessedAPICategory$1, used in:" >&2
  echo "$hits" >&2
  failed=1
}
check FileTimestamp '[mM]odificationDate|creationDate|getattrlist|\b[fl]?stat(at)?\(|metadata\(|\.(modified|created)\(\)'
check SystemBootTime 'systemUptime|mach_absolute_time'
check DiskSpace 'volume(Available|Total)Capacity|systemFreeSize|\.systemSize|attributesOfFileSystem|statv?fs\b|getattrlist|available_space'
check ActiveKeyboards 'activeInputModes'
check UserDefaults 'UserDefaults|AppStorage'
exit $failed
