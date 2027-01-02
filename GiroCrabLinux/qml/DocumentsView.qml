import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Dialogs
import QtCore

// DocumentsUI.swift › DocumentsView: "Belege & Postbox" – list left, preview right.
// The scope (Alle Dokumente / Belege / Postbox, #526) sits in the toolbar like on the Mac
// (Main.qml › DocumentsScope). Linux keeps its search field above the list.
// Read status, type and year filter, export of the filtered list (#934): docs/BELEGE_UND_POSTBOX_UI.md.
Rectangle {
    id: view
    color: Theme.canvas
    property string search: ""
    property bool unlinkedOnly: false
    property bool unseenOnly: false
    /// Document type (`types`) and calendar year of the document date; null = all.
    property var typeFilter: null
    property var yearFilter: null
    /// List selection by id, several with Ctrl/Shift (#1968); the shown document is looked up in
    /// `docs`, so one that is filtered out or deleted leaves the preview (Swift: `docs.first { $0.id == selected }`).
    property var selectedIDs: []
    /// Where a Shift click starts: the last document clicked without Shift.
    property var anchorID: null
    /// One document chosen: the preview shows it (and opening reads it). Several: no preview.
    readonly property var selectedID: selectedIDs.length === 1 ? selectedIDs[0] : null
    readonly property var selected: selectedID === null ? null : (docs.find(d => d.id === selectedID) || null)
    /// The chosen documents still in the list (`selected.formIntersection(ids)`).
    readonly property var chosen: docs.filter(d => selectedIDs.indexOf(d.id) >= 0)
    /// "Beleg löschen …" / "N Belege löschen …": the documents waiting for the answer.
    property var docsToDelete: []

    /// List(selection:) on the Mac: a plain click chooses one document, Ctrl adds or removes one,
    /// Shift takes the documents from the anchor to the clicked one in list order.
    /// Returns { ids, anchor }.
    function clickSelection(listed, current, anchor, id, ctrl, shift) {
        if (shift && anchor !== null && listed.indexOf(anchor) >= 0) {
            const a = listed.indexOf(anchor), b = listed.indexOf(id)
            return { ids: listed.slice(Math.min(a, b), Math.max(a, b) + 1), anchor: anchor }
        }
        if (ctrl) {
            const ids = current.indexOf(id) >= 0 ? current.filter(x => x !== id) : current.concat([id])
            return { ids: ids, anchor: id }
        }
        return { ids: [id], anchor: id }
    }
    function choose(id, modifiers) {
        const r = clickSelection(docs.map(d => d.id), selectedIDs, anchorID, id,
                                 (modifiers & Qt.ControlModifier) !== 0, (modifiers & Qt.ShiftModifier) !== 0)
        selectedIDs = r.ids
        anchorID = r.anchor
    }
    /// .contextMenu(forSelectionType:): the whole selection when the click is inside it, else only
    /// the clicked document; the selection itself stays (#934).
    function menuTargets(d, chosenDocs) {
        return chosenDocs.length > 1 && chosenDocs.some(x => x.id === d.id) ? chosenDocs : [d]
    }
    /// model.allDocuments(search:unlinkedOnly:accountId:connectionId:scope:)
    readonly property var found: {
        void DocumentsScope.current
        return AppModel.sidebarSelection !== "documents" ? []
            : AppModel.allDocuments(search, unlinkedOnly, AppModel.documentsAccountFilter, AppModel.documentsConnectionFilter).filter(d => DocumentsScope.includes(d))
    }
    /// DocumentFilters.apply: type, year and „Nur ungelesene“ on the list already in memory; the open
    /// document stays (it must not vanish from the list the moment it is read).
    readonly property var docs: found.filter(d => (typeFilter === null || d.doc_type === typeFilter)
        && (yearFilter === null || String(d.doc_date || "").startsWith(yearFilter + "-"))
        && (!unseenOnly || !d.seen || selectedIDs.indexOf(d.id) >= 0))
    // `.onChange(of: docs.map(\.id)) { selected.formIntersection(ids) }`: a filter that hides a chosen
    // document drops it from the selection, so the one left is shown again (CodeRabbit #2902)
    onDocsChanged: {
        const ids = docs.map(d => d.id), kept = selectedIDs.filter(id => ids.indexOf(id) >= 0)
        if (kept.length !== selectedIDs.length) selectedIDs = kept
    }
    /// Nothing filtered: the general empty state instead of „Keine passenden Dokumente“.
    readonly property bool unfiltered: DocumentsScope.current === "all" && AppModel.documentsAccountFilter === null
        && AppModel.documentsConnectionFilter === null && !unlinkedOnly
        && !unseenOnly && search === "" && typeFilter === null && yearFilter === null
    /// Any filter (bank login, account, scope, search, „ohne Umsatz“, unread, type, year): the export takes the list on screen.
    readonly property bool filtered: !unfiltered
    readonly property var unreadIDs: docs.filter(d => !d.seen).map(d => d.id)

    // MARK: DocumentFilters (DocumentsUI.swift)
    /// Known types in reading order; others follow alphabetically.
    readonly property var typeOrder: ["abrechnung", "steuer", "kontoauszug", "postbox", "beleg"]
    /// DocumentFilters.types(of:active:): those of `found`, plus the one being filtered by, even when
    /// the documents found now have none of it: the picker needs an item for its selection.
    readonly property var types: {
        const present = {}
        for (const d of found) if (d.doc_type) present[d.doc_type] = true
        if (typeFilter !== null && typeFilter !== "") present[typeFilter] = true
        return typeOrder.filter(t => present[t]).concat(Object.keys(present).filter(t => typeOrder.indexOf(t) < 0).sort())
    }
    /// DocumentFilters.years(of:active:): newest first, plus the one being filtered by.
    readonly property var years: {
        const ys = {}
        for (const d of found) { const y = parseInt(String(d.doc_date || "").slice(0, 4)); if (!isNaN(y)) ys[y] = true }
        if (yearFilter !== null) ys[yearFilter] = true
        return Object.keys(ys).map(Number).sort((a, b) => b - a)
    }
    readonly property bool showsType: types.length > 1 || typeFilter !== null
    readonly property bool showsYear: years.length > 1 || yearFilter !== null
    function typeTitle(t) {
        switch (t) {
        case "abrechnung": return qsTr("Abrechnung")
        case "steuer": return qsTr("Steuer")
        case "kontoauszug": return qsTr("Kontoauszug")
        case "postbox": return qsTr("Postbox")
        case "beleg": return qsTr("Beleg")
        }
        return t
    }
    /// The account's name while the list is narrowed to one account: the export puts its files there.
    readonly property string exportSubfolder: {
        const id = AppModel.documentsAccountFilter
        const a = id === null || id === AppModel.documentsWithoutAccount ? null : AppModel.account(id)
        return a ? a.name : ""
    }
    /// The account of a document; with its owner when another account has the same name (#954).
    function accountText(d) {
        const a = d.account_id === null || d.account_id === undefined ? null : AppModel.account(d.account_id)
        if (a) return AppModel.accountLabel(a)
        return d.account_name || qsTr("Ohne Konto")
    }
    /// The documents the export was started for (null: all).
    property var exportIDs: null
    /// A dropped or added receipt is stored as read, with today's type and year: no filter may hide it.
    function clearReadFilters() {
        unseenOnly = false
        typeFilter = null
        yearFilter = null
    }
    // opened = read
    onSelectedIDChanged: {
        const d = selectedID === null ? null : docs.find(x => x.id === selectedID)
        if (d && !d.seen) AppModel.markDocumentsSeen([d.id], true)
    }

    function showAll() {
        DocumentsScope.current = "all"
        AppModel.documentsAccountFilter = null
        AppModel.documentsConnectionFilter = null
        unlinkedOnly = false
        clearReadFilters()
        searchField.text = ""
    }
    // The account filter is only set on purpose ("Belege anzeigen" on an account); opening
    // the section later starts at "Alle Konten" again (#670, `.onDisappear`).
    Connections {
        target: AppModel
        function onSidebarSelectionChanged() {
            if (AppModel.sidebarSelection === "documents") return
            AppModel.documentsAccountFilter = null
            AppModel.documentsConnectionFilter = null
        }
        // account and bank-login ids belong to the vault: another vault starts unfiltered
        // (like TagFilter and UndoManager), also with the list open
        function onVaultReplaced() {
            // document ids belong to the vault too (#1968): nothing stays chosen or asked for deletion
            view.selectedIDs = []
            view.anchorID = null
            view.docsToDelete = []
            AppModel.documentsAccountFilter = null
            AppModel.documentsConnectionFilter = null
        }
    }

    // One context menu for all documents (built once, not per row). With several documents only
    // unlink, move to an account and delete work; the rest stays visible but off (#1968).
    property var menuDocs: []
    readonly property var menuDoc: menuDocs.length === 1 ? menuDocs[0] : null
    /// The one document is only linked (#590): open in the browser and copy the address, no file actions.
    readonly property bool menuLink: menuDoc !== null && AppModel.linkURL(menuDoc) !== ""
    readonly property var menuIDs: menuDocs.map(d => d.id)
    readonly property var menuLinked: menuDocs.filter(d => d.booking_id !== null && d.booking_id !== undefined).map(d => d.id)
    function allIn(accountID) { return menuDocs.length > 0 && menuDocs.every(d => (d.account_id === undefined ? null : d.account_id) === accountID) }
    AppMenu { id: docMenu
        AppMenuItem { text: view.menuLink ? qsTr("Im Browser öffnen") : qsTr("Vorschau"); enabled: view.menuDoc !== null; onTriggered: AppModel.quickLook(view.menuDoc) }
        AppMenuItem { text: view.menuDoc && !view.menuDoc.seen ? qsTr("Als gelesen markieren") : qsTr("Als ungelesen markieren")
                      enabled: view.menuDoc !== null
                      onTriggered: AppModel.markDocumentsSeen([view.menuDoc.id], !view.menuDoc.seen) }
        // „Im Finder anzeigen“ (#622)
        AppMenuItem { visible: view.menuLink; height: visible ? implicitHeight : 0; enabled: !AppModel.documentActionsOff
                      text: qsTr("Link kopieren"); onTriggered: AppModel.copyDocumentLink(view.menuDoc) }
        AppMenuItem { visible: !view.menuLink; height: visible ? implicitHeight : 0
                      text: qsTr("Im Dateimanager anzeigen"); enabled: view.menuDoc !== null && !AppModel.documentActionsOff; onTriggered: AppModel.showInFileManager(view.menuDoc) }
        AppMenuItem { visible: !view.menuLink; height: visible ? implicitHeight : 0
                      text: qsTr("Pfad kopieren"); enabled: view.menuDoc !== null && !AppModel.documentActionsOff; onTriggered: AppModel.copyDocumentPath(view.menuDoc) }
        AppMenuItem { text: qsTr("Zuordnung aufheben")
                      enabled: view.menuLinked.length > 0
                      onTriggered: AppModel.unlinkDocuments(view.menuLinked) }
        // move to another account or none (#838), one submenu per sidebar section
        AppMenu {
            id: accountMenu
            title: qsTr("Konto zuordnen")
            AppMenuItem { text: qsTr("Ohne Konto")
                          enabled: view.menuDocs.length > 0 && !view.allIn(null)
                          onTriggered: AppModel.setDocumentsAccount(view.menuIDs, null) }
            Instantiator {
                model: AppModel.accountMenuSections
                delegate: AppMenu {
                    id: sectionMenu
                    required property var modelData
                    title: AppModel.menuText(modelData.title)
                    Instantiator {
                        model: sectionMenu.modelData.accounts
                        delegate: AppMenuItem {
                            required property var modelData
                            text: AppModel.menuText(modelData.name)
                            enabled: view.menuDocs.length > 0 && !view.allIn(modelData.id)
                            onTriggered: AppModel.setDocumentsAccount(view.menuIDs, modelData.id)
                        }
                        onObjectAdded: (index, object) => sectionMenu.insertItem(index, object)
                        onObjectRemoved: (index, object) => sectionMenu.removeItem(object)
                    }
                }
                onObjectAdded: (index, object) => accountMenu.addMenu(object)
                onObjectRemoved: (index, object) => accountMenu.removeMenu(object)
            }
        }
        AppMenuSeparator {}
        AppMenuItem { text: view.menuDocs.length > 1 ? qsTr("%1 Belege löschen …").arg(view.menuDocs.length) : qsTr("Beleg löschen …")
                      onTriggered: view.docsToDelete = view.menuDocs } }

    RowLayout {
        anchors.fill: parent
        spacing: 0
        ColumnLayout {
            // The list keeps its width; the preview takes what is left.
            Layout.preferredWidth: Math.min(520, Math.max(400, view.width * 0.55)); Layout.minimumWidth: 430; Layout.fillHeight: true
            clip: true
            Layout.margins: 18
            spacing: 12
            ColumnLayout { spacing: 4; Layout.fillWidth: true
                Text { text: DocumentsScope.heading; font.pixelSize: Theme.title2 + 3; font.weight: Font.DemiBold; color: Theme.text }
                Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                       text: DocumentsScope.description } }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 8
                // ViewThatFits: bank login and account picker and switch in one row, else stacked
                GridLayout {
                    id: filterGrid
                    /// what the row needs: the pickers at their minimum width, the switch, the gaps
                    readonly property bool fits: width >= (connectionPicker.visible ? 162 : 0) + 162 + unlinkedSwitch.implicitWidth + 24
                    Layout.fillWidth: true
                    columns: fits ? 4 : 1
                    columnSpacing: 12; rowSpacing: 8
                    // connectionPicker (#1042): only with more than one bank login (or while one is chosen).
                    // „Ohne Konto“: documents without an account have no bank login.
                    AppComboBox {
                        id: connectionPicker
                        readonly property var options: [{ id: null, title: qsTr("Alle Bankzugänge") },
                                                        { id: AppModel.documentsWithoutAccount, title: qsTr("Ohne Konto") }]
                            .concat(AppModel.documentsFilterConnections.map(c => ({ id: c.id, title: c.display_name })))
                        visible: AppModel.documentsFilterConnections.length > 1 || AppModel.documentsConnectionFilter !== null
                        Layout.minimumWidth: 150; Layout.maximumWidth: 270; Layout.fillWidth: true
                        model: options
                        textRole: "title"
                        currentIndex: Math.max(0, options.findIndex(o => o.id === AppModel.documentsConnectionFilter))
                        onActivated: i => AppModel.selectDocumentsConnection(options[i].id)
                        Accessible.name: qsTr("Bankzugang")
                        ToolTip.text: qsTr("Dokumente eines Bankzugangs anzeigen"); ToolTip.visible: hovered; ToolTip.delay: 600
                        Sensitive { when: AppModel.documentsConnectionFilter !== null && AppModel.documentsConnectionFilter !== AppModel.documentsWithoutAccount }   // the login's name
                    }
                    // same order and groups as the sidebar (#412), narrowed to the chosen bank login
                    AppComboBox {
                        readonly property var options: AppModel.accountMenuOptions(a => AppModel.accountLabel(a), AppModel.documentsConnectionFilter === null,
                                                                                    AppModel.documentsAccountSections)
                        enabled: AppModel.documentsConnectionFilter !== AppModel.documentsWithoutAccount
                        Layout.minimumWidth: 150; Layout.maximumWidth: 270; Layout.fillWidth: true
                        model: options
                        textRole: "title"
                        currentIndex: Math.max(0, options.findIndex(o => o.id === AppModel.documentsAccountFilter && !o.header))
                        onActivated: i => { if (!options[i].header) AppModel.documentsAccountFilter = options[i].id }
                        ToolTip.text: qsTr("Dokumente eines Kontos anzeigen"); ToolTip.visible: hovered; ToolTip.delay: 600
                        Sensitive { when: AppModel.documentsAccountFilter !== null && AppModel.documentsAccountFilter !== AppModel.documentsWithoutAccount }   // the selected account's name
                    }
                    Item { visible: filterGrid.fits; Layout.fillWidth: true }
                    Switch { id: unlinkedSwitch; text: qsTr("Nur ohne zugeordneten Umsatz"); checked: view.unlinkedOnly; onToggled: view.unlinkedOnly = checked }
                }
                // unseenRow: „Nur ungelesene“ and, next to it, mark what the list shows as read
                RowLayout {
                    Layout.fillWidth: true
                    Switch { text: qsTr("Nur ungelesene"); checked: view.unseenOnly; onToggled: view.unseenOnly = checked }
                    Item { Layout.fillWidth: true }
                    Button {
                        flat: true; text: qsTr("Alle als gelesen markieren"); font.pixelSize: Theme.callout
                        enabled: view.unreadIDs.length > 0
                        onClicked: AppModel.markDocumentsSeen(view.unreadIDs, true)
                        ToolTip.text: qsTr("Markiert die Dokumente, die gerade in der Liste stehen, als gelesen"); ToolTip.visible: hovered; ToolTip.delay: 600
                    }
                }
                // typeAndYearChoices: only with a choice, or while their filter is on, so an active
                // filter never loses its control
                RowLayout {
                    visible: view.showsType || view.showsYear
                    spacing: 12
                    AppComboBox {
                        readonly property var options: [{ id: null, title: qsTr("Alle Typen") }].concat(view.types.map(t => ({ id: t, title: view.typeTitle(t) })))
                        visible: view.showsType
                        model: options; textRole: "title"
                        currentIndex: Math.max(0, options.findIndex(o => o.id === view.typeFilter))
                        onActivated: i => view.typeFilter = options[i].id
                        ToolTip.text: qsTr("Nur Dokumente dieses Typs"); ToolTip.visible: hovered; ToolTip.delay: 600
                    }
                    AppComboBox {
                        readonly property var options: [{ id: null, title: qsTr("Alle Jahre") }].concat(view.years.map(y => ({ id: y, title: String(y) })))
                        visible: view.showsYear
                        model: options; textRole: "title"
                        currentIndex: Math.max(0, options.findIndex(o => o.id === view.yearFilter))
                        onActivated: i => view.yearFilter = options[i].id
                        ToolTip.text: qsTr("Nur Dokumente dieses Kalenderjahres"); ToolTip.visible: hovered; ToolTip.delay: 600
                    }
                }
                Text { text: view.docs.length === view.found.length ? qsTr("%1 Dokumente").arg(view.docs.length)
                                                                    : qsTr("%1 von %2 Dokumenten").arg(view.docs.length).arg(view.found.length)
                       font.pixelSize: Theme.caption; color: Theme.secondary }
                // documentsOffHint (#954): retrieval switched off for a login in view, otherwise
                // nobody knows why nothing new arrives
                ColumnLayout {
                    id: offHint
                    readonly property var off: AppModel.connectionsWithDocumentsOff(AppModel.documentsAccountFilter, AppModel.documentsConnectionFilter)
                    visible: off.length > 0
                    Layout.fillWidth: true
                    spacing: 4
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 4
                        SFIcon { symbol: "info.circle"; size: 11; color: Theme.secondary; Layout.alignment: Qt.AlignTop }
                        Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                               text: qsTr("Dokumentenabruf ausgeschaltet für: %1. Neue Dokumente kommen erst wieder, wenn er eingeschaltet ist.")
                                     .arg(offHint.off.map(c => c.display_name).join(", "))
                               Sensitive {} }
                    }
                    Button {
                        flat: true; text: qsTr("Einstellungen › Banken öffnen"); font.pixelSize: Theme.caption
                        onClicked: AppModel.openSettings("banks")
                        ToolTip.text: qsTr("Beim Zugang „Dokumente abrufen“ einschalten"); ToolTip.visible: hovered; ToolTip.delay: 600
                    }
                }
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 12
                    Button {
                        text: qsTr("Beleg hinzufügen …"); icon.name: SF.icon("plus.circle")
                        onClicked: importDialog.open()
                        ToolTip.text: qsTr("PDFs oder Fotos auswählen und einem passenden Umsatz zuordnen"); ToolTip.visible: hovered; ToolTip.delay: 600
                    }
                    // #3137: the fetch the account header offers, here too (hidden for „Belege“)
                    DocumentStatementsButton {}
                    Item { Layout.fillWidth: true }
                    // Without a filter: the whole collection. With one: exactly the documents on screen.
                    Button {
                        text: view.filtered ? qsTr("%1 exportieren …").arg(view.docs.length) : qsTr("Alle exportieren …")
                        icon.name: SF.icon("square.and.arrow.up")
                        enabled: !view.filtered || view.docs.length > 0
                        onClicked: { view.exportIDs = view.filtered ? view.docs.map(d => d.id) : null; folderDialog.open() }
                        ToolTip.text: view.filtered ? qsTr("Nur die Dokumente exportieren, die gerade in der Liste stehen")
                                                    : qsTr("Die gesamte Dokumentensammlung exportieren")
                        ToolTip.visible: hovered; ToolTip.delay: 600
                    }
                }
            }
            TextField { id: searchField; Layout.fillWidth: true; placeholderText: qsTr("Belege durchsuchen"); onTextChanged: view.search = text
                        Sensitive { when: parent.text !== "" } }
            ListView {
                id: list
                Layout.fillWidth: true; Layout.fillHeight: true
                clip: true
                model: view.docs
                ScrollBar.vertical: AppScrollBar {}
                delegate: Rectangle {
                    id: docRow
                    required property var modelData
                    readonly property bool bank: DocumentsScope.isBankDocument(modelData)
                    width: ListView.view.width; height: rowCol.implicitHeight + 14
                    radius: 6
                    color: view.selectedIDs.indexOf(modelData.id) >= 0 ? Theme.selection : "transparent"
                    RowLayout {
                        anchors.fill: parent; anchors.leftMargin: 8; anchors.rightMargin: 8; spacing: 10
                        SFIcon {
                            symbol: AppModel.docSymbol(modelData); size: 18; color: Theme.accent; Layout.preferredWidth: 22
                            // unread: a dot at the symbol's top left
                            Rectangle { visible: !docRow.modelData.seen; width: 8; height: 8; radius: 4; color: "#0a84ff"; x: -4; y: -3
                                        Accessible.name: qsTr("Ungelesen") }
                        }
                        ColumnLayout { id: rowCol; spacing: 2; Layout.fillWidth: true
                            Text { text: modelData.title; font.pixelSize: Theme.body + 1; font.weight: modelData.seen ? Font.Medium : Font.Bold; color: Theme.text
                                   wrapMode: Text.Wrap; maximumLineCount: 2; elide: Text.ElideRight; Layout.fillWidth: true
                                   Sensitive { amounts: true } }   // DocumentsUI.swift: [.personal, .amounts]
                            Text { text: DocumentsScope.originTitle(modelData) + " · " + view.accountText(modelData)
                                   font.pixelSize: Theme.caption; color: Theme.secondary; elide: Text.ElideRight; Layout.fillWidth: true; Sensitive {} }
                            Text { text: modelData.booking_label || qsTr("Ohne zugeordneten Umsatz"); font.pixelSize: Theme.caption
                                   color: !modelData.booking_label && !docRow.bank ? Theme.warning : Theme.secondary
                                   elide: Text.ElideRight; Layout.fillWidth: true; Sensitive { amounts: true } } }   // "merchant · amount"
                        Text { text: Fmt.medium(modelData.doc_date); font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: Theme.secondary }
                    }
                    MouseArea {
                        anchors.fill: parent; acceptedButtons: Qt.LeftButton | Qt.RightButton
                        // .contextMenu leaves the selection alone: opening selects (and reads) a document, the menu does not (#934)
                        onClicked: m => { if (m.button === Qt.RightButton) { view.menuDocs = view.menuTargets(modelData, view.chosen); docMenu.popup() }
                                          else view.choose(modelData.id, m.modifiers) }
                        onDoubleClicked: AppModel.quickLook(modelData)
                    }
                }
                ColumnLayout {
                    anchors.centerIn: parent; visible: view.docs.length === 0; spacing: 8; width: parent.width - 40
                    SFIcon { Layout.alignment: Qt.AlignHCenter; symbol: "doc.on.doc"; size: 30 }
                    Text { Layout.alignment: Qt.AlignHCenter; font.pixelSize: Theme.title3 + 1; font.weight: Font.Bold; color: Theme.text
                           text: view.unfiltered ? qsTr("Keine Belege") : qsTr("Keine passenden Dokumente") }
                    Text { Layout.fillWidth: true; horizontalAlignment: Text.AlignHCenter; wrapMode: Text.WordWrap; color: Theme.secondary
                           text: view.unfiltered ? qsTr("Belege kommen beim Abruf (Trade Republic, comdirect-Postbox, FinTS-Kontoauszug) oder per Drag & Drop.")
                                                 : qsTr("Für diese Auswahl wurden keine Dokumente gefunden.") }
                    Button { visible: !view.unfiltered; Layout.alignment: Qt.AlignHCenter; text: qsTr("Alle Dokumente anzeigen"); onClicked: view.showAll() }
                }
            }
        }
        Rectangle { Layout.fillHeight: true; implicitWidth: 1; color: Theme.border }
        Item {
            Layout.fillWidth: true; Layout.fillHeight: true; Layout.preferredWidth: 520
            DocumentPreview { anchors.fill: parent; visible: view.selected !== null; doc: view.selected }
            ColumnLayout {
                readonly property bool several: view.chosen.length > 1
                anchors.centerIn: parent; visible: view.selected === null; spacing: 8; width: Math.min(parent.width - 40, 360)
                SFIcon { Layout.alignment: Qt.AlignHCenter; symbol: parent.several ? "doc.on.doc" : "doc.richtext"; size: 30 }
                Text { Layout.alignment: Qt.AlignHCenter; font.pixelSize: Theme.title3 + 1; font.weight: Font.Bold; color: Theme.text
                       text: parent.several ? qsTr("%1 Dokumente ausgewählt").arg(view.chosen.length) : qsTr("Dokument auswählen") }
                Text { Layout.fillWidth: true; horizontalAlignment: Text.AlignHCenter; wrapMode: Text.WordWrap; color: Theme.secondary
                       text: parent.several ? qsTr("Die Vorschau zeigt ein einzelnes Dokument.")
                                            : qsTr("Ein Dokument aus der Liste auswählen, um die Vorschau zu öffnen.") }
            }
        }
    }
    // .dropDestination: drop anywhere → auto-match
    DropArea {
        id: drop
        anchors.fill: parent
        onDropped: d => { if (d.hasUrls) { view.clearReadFilters(); AppModel.dropAnywhere(d.urls) } }
    }
    Rectangle { anchors.fill: parent; anchors.margins: 8; visible: drop.containsDrag; color: "transparent"; radius: 14; border.color: Theme.accent; border.width: 2 }

    // importButton › .fileImporter([.pdf, .png, .jpeg, .heic], allowsMultipleSelection: true)
    FileDialog {
        id: importDialog
        title: qsTr("Beleg hinzufügen …")
        fileMode: FileDialog.OpenFiles
        nameFilters: [qsTr("PDFs und Fotos (*.pdf *.png *.jpg *.jpeg *.heic)")]
        currentFolder: StandardPaths.writableLocation(StandardPaths.DownloadLocation)
        onAccepted: {
            if (!selectedFiles.length) return
            // An unmatched upload has no account. Make it visible even when the dialog
            // was opened from Postbox or a filtered account.
            DocumentsScope.current = "receipts"
            AppModel.documentsAccountFilter = null
            AppModel.documentsConnectionFilter = null
            searchField.text = ""
            view.unlinkedOnly = false
            view.clearReadFilters()
            AppModel.dropAnywhere(selectedFiles)
        }
    }
    FolderDialog { id: folderDialog; title: qsTr("Ordner für die exportierten Belege wählen"); acceptLabel: qsTr("Exportieren")
                   onAccepted: AppModel.exportAllDocuments(AppModel.localPath(selectedFolder), view.exportIDs, view.exportSubfolder) }
    Sheet {
        id: deleteSheet
        visible: view.docsToDelete.length > 0
        onClosed: view.docsToDelete = []
        sheetWidth: 380
        readonly property var list: view.docsToDelete
        /// the vault the documents were chosen in: the ids were confirmed for it, not for one opened meanwhile
        property int generation: -1
        onAboutToShow: generation = AppModel.vaultGeneration
        ColumnLayout { width: parent.width; spacing: 12
            Text { text: deleteSheet.list.length > 1 ? qsTr("%1 Belege löschen?").arg(deleteSheet.list.length) : qsTr("Beleg löschen?")
                   font.pixelSize: Theme.body + 2; font.weight: Font.Bold; color: Theme.text }
            Text { text: deleteSheet.list.length === 1 ? qsTr("„%1“ wird unwiderruflich gelöscht.").arg(deleteSheet.list[0].title)
                       : qsTr("%1 Belege werden unwiderruflich gelöscht.").arg(deleteSheet.list.length)
                   wrapMode: Text.WordWrap; Layout.fillWidth: true; color: Theme.text
                   Sensitive { when: deleteSheet.list.length === 1 } }   // the title; a count is no personal data
            RowLayout { Item { Layout.fillWidth: true }
                Button { text: qsTr("Abbrechen"); onClicked: view.docsToDelete = [] }
                Button { text: qsTr("Löschen")
                         onClicked: {
                             const ids = deleteSheet.list.map(d => d.id)
                             if (deleteSheet.generation === AppModel.vaultGeneration) AppModel.deleteDocuments(ids)
                             view.docsToDelete = []
                         } } } }
    }
}
