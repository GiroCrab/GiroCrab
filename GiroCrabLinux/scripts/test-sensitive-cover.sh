#!/usr/bin/env bash
# Runs the tests in tests/qml against qml/Sensitive.qml and the input fields, with stubs for the two
# singletons they read. Needs qmltestrunner and the QtTest module (Debian: qt6-declarative-dev-tools, qml6-module-qttest).
set -euo pipefail
cd "$(dirname "$0")/.."
runner=$(command -v qmltestrunner6 || true)
[[ -n "$runner" ]] || runner=/usr/lib/qt6/bin/qmltestrunner
dir=$(mktemp -d)
trap 'rm -rf -- "${dir:?}"' EXIT
cp qml/Sensitive.qml qml/LinesField.qml qml/AppTextField.qml tests/qml/tst_*.qml "$dir/"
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
QtObject {
    readonly property color redactionFill: "#8e8e93"
    readonly property color accent: "#2563eb"
    readonly property color tertiary: "#64748b"
    readonly property color text: "#0f172a"
    readonly property int body: 13
    readonly property real textScale: 1
    function withAlpha(c, a) { return Qt.rgba(c.r, c.g, c.b, a) }
}
QML
printf '%s\n' 'singleton AppModel AppModel.qml' 'singleton Theme Theme.qml' 'Sensitive Sensitive.qml' 'LinesField LinesField.qml' \
    'AppTextField AppTextField.qml' > "$dir/qmldir"
QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software "$runner" -input "$dir"
