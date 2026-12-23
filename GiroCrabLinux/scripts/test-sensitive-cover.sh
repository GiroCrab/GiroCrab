#!/usr/bin/env bash
# Runs tests/qml/tst_sensitive_cover.qml against qml/Sensitive.qml, with stubs for the two singletons
# it reads. Needs qmltestrunner and the QtTest module (Debian: qt6-declarative-dev-tools, qml6-module-qttest).
set -euo pipefail
cd "$(dirname "$0")/.."
runner=$(command -v qmltestrunner6 || true)
[[ -n "$runner" ]] || runner=/usr/lib/qt6/bin/qmltestrunner
dir=$(mktemp -d)
trap 'rm -rf -- "${dir:?}"' EXIT
cp qml/Sensitive.qml tests/qml/tst_sensitive_cover.qml "$dir/"
cat > "$dir/AppModel.qml" <<'QML'
pragma Singleton
import QtQuick
QtObject {
    property int effectiveRedaction: 7
    readonly property int redactPersonal: 1
    readonly property int redactLabels: 2
    readonly property int redactAmounts: 4
}
QML
cat > "$dir/Theme.qml" <<'QML'
pragma Singleton
import QtQuick
QtObject { readonly property color redactionFill: "#8e8e93" }
QML
printf '%s\n' 'singleton AppModel AppModel.qml' 'singleton Theme Theme.qml' 'Sensitive Sensitive.qml' > "$dir/qmldir"
QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software "$runner" -input "$dir/tst_sensitive_cover.qml"
