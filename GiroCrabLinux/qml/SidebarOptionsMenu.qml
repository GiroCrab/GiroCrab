import QtQuick
import QtQuick.Controls

// SidebarParts.swift › SidebarOptionsMenu (#3933): menu of the sidebar itself – footer button,
// Darstellung › Seitenleiste anpassen, right click on free area, headings, footer and rows
// without a menu of their own. The accounts always stay.
AppMenu {
    id: menu
    title: qsTr("Seitenleiste anpassen")

    /// One part of the sidebar with its tick; the tick follows the stored value.
    component PartItem: AppMenuItem {
        id: partItem
        required property string part
        readonly property bool shown: SidebarModel.shows(part)
        checkable: true
        checked: shown
        onTriggered: { SidebarModel.setShown(part, !shown); checked = Qt.binding(() => partItem.shown) }
    }
    /// One value of a submenu that offers several.
    component ChoiceItem: AppMenuItem {
        id: choiceItem
        required property bool current
        signal chosen()
        checkable: true
        checked: current
        onTriggered: { chosen(); checked = Qt.binding(() => choiceItem.current) }
    }

    AppMenuItem { text: qsTr("In der Seitenleiste anzeigen"); enabled: false }
    PartItem { part: "newBookings"; text: qsTr("Neue Umsätze") }
    PartItem { part: "wealth"; text: qsTr("Vermögen") }
    PartItem { part: "accountTools"; text: qsTr("Knöpfe und Suche bei „Konten“") }
    PartItem { part: "payments"; text: qsTr("Zahlungen") }
    PartItem { part: "documents"; text: qsTr("Dokumente") }
    PartItem { part: "categories"; text: qsTr("Kategorien") }
    AppMenuSeparator {}
    AppMenu {
        title: qsTr("Konten anzeigen")
        ChoiceItem { text: qsTr("Nach Gruppe"); current: AppModel.accountView === "byGroup"; onChosen: AppModel.setAccountView("byGroup") }
        ChoiceItem { text: qsTr("Nach Bank"); current: AppModel.accountView === "byBank"; onChosen: AppModel.setAccountView("byBank") }
        ChoiceItem { text: qsTr("Nach Kontoart"); current: AppModel.accountView === "byKind"; onChosen: AppModel.setAccountView("byKind") }
    }
    // the setting of Einstellungen › Allgemein › Seitenleiste
    AppMenu {
        title: qsTr("Dichte")
        ChoiceItem { text: SidebarModel.densities[0].title; current: !SidebarModel.compact; onChosen: SidebarModel.setDensity("spacious") }
        ChoiceItem { text: SidebarModel.densities[1].title; current: SidebarModel.compact; onChosen: SidebarModel.setDensity("compact") }
    }
    // also beside „Konten“, while those buttons show
    ChoiceItem {
        text: qsTr("Archivierte Konten anzeigen")
        enabled: AppModel.hasArchivedAccounts
        current: AppModel.showArchivedAccounts
        onChosen: AppModel.showArchivedAccounts = !AppModel.showArchivedAccounts
    }
}
