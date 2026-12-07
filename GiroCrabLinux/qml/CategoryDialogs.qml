import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// The dialogs behind a category's context menu (SidebarView.swift › categoryMenu):
// "Kategorie umbenennen" (AccountGroupDialogs' text alert) and the
// "Kategorie „…“ löschen?" confirmation (SidebarDialog.deleteCategory).
Item {
    Sheet {
        id: rename
        readonly property var category: AppModel.renameCategoryTarget
        visible: category !== null
        sheetWidth: 340
        parent: Overlay.overlay
        onAboutToShow: { field.text = category.edit_name; field.selectAll(); field.forceActiveFocus() }
        onClosed: AppModel.renameCategoryTarget = null
        function submit() {
            const c = category
            const name = field.text.trim()
            if (name === "") return
            close()
            AppModel.renameCategory(c.id, name)
        }
        ColumnLayout {
            width: rename.availableWidth
            spacing: 12
            Text { text: qsTr("Kategorie umbenennen"); font.pixelSize: Theme.body + 1; font.weight: Font.Bold; color: Theme.text; Layout.alignment: Qt.AlignHCenter }
            TextField { id: field; Layout.fillWidth: true; placeholderText: qsTr("Name, z. B. „Privat“ oder „Geschäft“"); onAccepted: rename.submit() }
            RowLayout {
                Layout.fillWidth: true
                Button { text: qsTr("Abbrechen"); Layout.fillWidth: true; onClicked: rename.close() }
                Button { text: qsTr("Umbenennen"); highlighted: true; Layout.fillWidth: true; enabled: field.text.trim() !== ""; onClicked: rename.submit() }
            }
        }
    }

    // SidebarDialog.deleteCategory: the same form as the account dialogs (#669)
    ConfirmDialog {
        id: del
        readonly property var category: AppModel.deleteCategoryTarget
        property var current: null
        visible: category !== null
        parent: Overlay.overlay
        onAboutToShow: current = category
        onClosed: AppModel.deleteCategoryTarget = null
        heading: current ? qsTr("Kategorie „%1“ löschen?").arg(current.name) : ""
        message: qsTr("Die Kategorie wird samt ihren Unterkategorien und Regeln unwiderruflich gelöscht. Zugeordnete Buchungen bleiben erhalten und stehen danach ohne Kategorie da.")
        actionTitle: qsTr("Löschen")
        onConfirmed: AppModel.deleteCategory(current.id)
    }
    // A split booking has no category of its own (#1662): giving it one removes the split.
    ConfirmDialog {
        id: unsplit
        readonly property var request: AppModel.splitCategoryRequest
        property var current: null
        readonly property int splitCount: current ? current.list.filter(b => b.split_count > 0).length : 0
        readonly property bool hasLoanParts: current ? current.list.some(b => AppModel.hasPartLoanLinks(b)) : false
        readonly property var category: current ? AppModel.categoryByID(current.categoryID) : null
        readonly property string categoryName: current && current.name ? current.name : (category ? category.name : "")
        visible: request !== null
        parent: Overlay.overlay
        onAboutToShow: current = request
        onClosed: AppModel.splitCategoryRequest = null
        heading: qsTr("Aufteilung entfernen?")
        message: current === null ? ""
            : hasLoanParts
                ? (current.list.length === 1
                    ? qsTr("Die Buchung ist aufgeteilt, ihre Teile haben eigene Kategorien und Darlehenszuordnungen. Mit der Kategorie „%1“ wird die Aufteilung samt Darlehenszuordnung entfernt.").arg(categoryName)
                    : qsTr("%1 von %2 Buchungen sind aufgeteilt, ihre Teile haben eigene Kategorien und Darlehenszuordnungen. Mit der Kategorie „%3“ wird ihre Aufteilung samt Darlehenszuordnung entfernt.").arg(splitCount).arg(current.list.length).arg(categoryName))
                : (current.list.length === 1
                    ? qsTr("Die Buchung ist aufgeteilt, ihre Teile haben eigene Kategorien. Mit der Kategorie „%1“ wird die Aufteilung entfernt.").arg(categoryName)
                    : qsTr("%1 von %2 Buchungen sind aufgeteilt, ihre Teile haben eigene Kategorien. Mit der Kategorie „%3“ wird ihre Aufteilung entfernt.").arg(splitCount).arg(current.list.length).arg(categoryName))
        actionTitle: qsTr("Aufteilung entfernen")
        onConfirmed: AppModel.setCategoryFor(current.list, current.categoryID, true, "", current.skippedZero)
    }
}
