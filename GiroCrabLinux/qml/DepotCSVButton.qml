import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtCore

// DepotDetailView.swift exportButton / DepotActivitiesView `export`: „Als CSV exportieren …“ saves
// what the table shows (search, period and filter applied). The file dialog is made on first use;
// privacy mode closes it and nothing gets written.
Button {
    id: b
    /// The default file name without extension (DepotCSV.filename).
    property string fileName: ""
    /// Called on the click: the CSV text of what is shown at that moment.
    property var csv: null
    /// Without room the button keeps only its icon.
    property bool titled: true
    /// The table has a period to choose (activities); the positions have none.
    property bool hasPeriod: false
    property string pending: ""

    text: titled ? qsTr("Als CSV exportieren …") : ""
    display: titled ? AbstractButton.TextBesideIcon : AbstractButton.IconOnly
    icon.name: SF.icon("square.and.arrow.up")
    flat: true
    enabled: AppModel.exportAllowed
    Accessible.name: qsTr("Als CSV exportieren")
    ToolTip.visible: hovered; ToolTip.delay: 600
    ToolTip.text: hasPeriod ? qsTr("Exportiert, was die Tabelle gerade zeigt (Suche, Zeitraum und Filter)")
                            : qsTr("Exportiert, was die Tabelle gerade zeigt (Suche und Filter)")
    onClicked: {
        if (!AppModel.exportAllowed || !csv) return
        pending = csv()
        saveLoader.active = true
        const d = saveLoader.item
        d.selectedFile = d.currentFolder + "/" + fileName + ".csv"
        d.open()
    }

    Connections {
        target: AppModel
        function onExportAllowedChanged() {
            if (AppModel.exportAllowed) return
            b.pending = ""
            if (saveLoader.item) saveLoader.item.close()
        }
    }
    Loader { id: saveLoader; active: false; sourceComponent: Component { FileDialog {
        title: qsTr("Als CSV exportieren …")
        fileMode: FileDialog.SaveFile
        defaultSuffix: "csv"
        nameFilters: [qsTr("CSV-Datei (*.csv)")]
        currentFolder: StandardPaths.writableLocation(StandardPaths.DocumentsLocation)
        onAccepted: {
            const text = b.pending
            b.pending = ""
            if (!AppModel.exportAllowed || text === "") return
            AppModel.coreAsync("write_text_file", { path: AppModel.localPath(selectedFile), text: text }, null, e => {
                AppModel.errorTitle = qsTr("Export fehlgeschlagen")
                AppModel.errorMessage = AppModel.parseCoreError(e).message
            })
        }
        onRejected: b.pending = ""
    } } }
}
