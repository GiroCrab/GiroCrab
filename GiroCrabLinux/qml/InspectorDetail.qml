pragma Singleton
import QtQuick
import QtCore

// InspectorDetail.swift (#3484): how much the booking inspector shows. "simple" is
// SimpleInspector.qml (head, actions and one-line rows), "advanced" the full inspector with
// „Anpassen“. Stored per device like UserDefaults (`inspectorDetail` in GiroCrab.conf).
QtObject {
    id: detail
    property Settings store: Settings { property string inspectorDetail: "" }
    readonly property var levels: [
        { id: "simple", title: qsTr("Einfach") },
        { id: "advanced", title: qsTr("Erweitert") }]
    function isLevel(id) { return id === "simple" || id === "advanced" }
    /// The stored choice; a missing or unknown value counts as "advanced".
    readonly property string level: isLevel(store.inspectorDetail) ? store.inspectorDetail : "advanced"
    readonly property bool simple: level === "simple"
    readonly property string title: levels.find(l => l.id === level).title
    function setLevel(id) { if (isLevel(id)) store.inspectorDetail = id }
    /// Everyone who has a vault already keeps the full inspector; a new installation starts simple.
    /// Runs once at launch (AppModel.bootstrap): a stored answer is never changed.
    /// `--demo-inspector-detail simple|advanced` sets the level, the switch still works.
    function migrate(hasData, requested) {
        if (isLevel(requested)) store.inspectorDetail = requested
        else if (store.inspectorDetail === "") store.inspectorDetail = hasData ? "advanced" : "simple"
    }
}
