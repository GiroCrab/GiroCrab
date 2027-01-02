import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Dialogs
import QtCore
import GiroCrab

// RootView.swift: GiroCrabScenes (window + menu commands), GiroCrabRootView
// (vault state) and MainSplitView (sidebar | booking column | inspector).
ApplicationWindow {
    id: window
    // `--dark` / `--light`: the controls follow the forced appearance (Theme.forcedPalette)
    Binding on palette { when: Theme.forced !== ""; value: Theme.forcedPalette }
    // appTextSize: controls without their own size follow the text size (#343)
    font.pointSize: Theme.controlPointSize
    visible: true
    // Fits a 13" MacBook Air with room for the Dock – same default here.
    width: 1280; height: 820
    // The booking list gives up width first (560 → 360) so the inspector never leaves the
    // window on small screens (e.g. 1920 px at 200 % scaling).
    minimumWidth: 240 * Theme.textScale + 360 + 280; minimumHeight: 480
    // BookingListView.swift › WindowTitle: an account or category name stays out of the title
    // while privacy mode (or the report) hides personal data or labels
    title: AppModel.isUnlocked && (AppModel.effectiveRedaction & (AppModel.redactPersonal | AppModel.redactLabels)) === 0
           ? AppModel.title + " – GiroCrab" : "GiroCrab"
    color: Theme.canvas

    // LanguagePreference.startupQuestion (RootView on the Mac): decided once at start-up.
    readonly property string languageQuestion: (AppModel.run(() => AppModel.core("language_state")) || { question: "none" }).question
    property bool languagePromptDone: false
    // Externe Analyse (#136): the singleton starts and stops the local socket with the vault
    // (AppModel+LocalApi.swift › reconcileLocalApiServer), also while Settings never opened.
    readonly property QtObject externalAccess: ExternalAccess
    readonly property bool showLanguagePrompt: languageQuestion === "choose" && !languagePromptDone
    Component.onCompleted: {
        // `girocrab girocrab://transfer?…` (desktop file, %u): the link waits for the open
        // vault (AppModel.openLink); links of later starts come through `Core.linkReceived`.
        Core.listenForLinks()
        const link = Qt.application.arguments.slice(1).find(a => /^girocrab:/i.test(a))
        if (link !== undefined) AppModel.openLink(link)
        if (showLanguagePrompt) return   // the vault opens after the language screen
        Qt.callLater(AppModel.bootstrap)
        if (languageQuestion.startsWith("changed:")) Qt.callLater(systemLanguageChanged.open)
    }
    /// A link opened while GiroCrab runs: the open main window takes it and comes to the front.
    Connections {
        target: Core
        function onLinkReceived(url) {
            if (window.visibility === Window.Minimized || !window.visible) window.showNormal()
            window.raise()
            window.requestActivate()
            AppModel.openLink(url)
        }
    }
    /// Bearbeiten › Suchen …: after the menu has closed (it hands the focus back to the
    /// item that had it before), so the search field keeps it.
    function focusSearch() {
        window.requestActivate()
        mainToolbar.focusSearch()
    }

    menuBar: MenuBar {
        font: Qt.application.font   // menus keep the system size (#343)
        // Same look as the menus (AppMenu): calm bar, rounded highlight for the open menu.
        background: Rectangle { color: Theme.canvas; Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Theme.border } }
        delegate: MenuBarItem {
            id: mbi
            topPadding: 4; bottomPadding: 4; leftPadding: 9; rightPadding: 9
            background: Rectangle {
                anchors.fill: parent; anchors.topMargin: 2; anchors.bottomMargin: 2
                radius: 5
                color: mbi.highlighted || mbi.menu && mbi.menu.visible ? Theme.selection : "transparent"
            }
        }
        AppMenu {
            title: qsTr("&Ablage")
            Action { text: qsTr("Neue Überweisung …"); shortcut: "Ctrl+N"; enabled: AppModel.canTransfer && !TagManager.shown; onTriggered: AppModel.openTransfer() }
            Action { text: qsTr("Neue Kontogruppe …"); shortcut: "Ctrl+Shift+N"; enabled: AppModel.isUnlocked
                     onTriggered: AppModel.groupDialog = { kind: "create", movingAccount: null, parent: null } }
            Action { text: qsTr("Bank hinzufügen …"); enabled: AppModel.isUnlocked; onTriggered: AppModel.showAddBank = true }
            Action { text: qsTr("Neues Darlehen …"); enabled: AppModel.isUnlocked; onTriggered: AppModel.openLoanEditor("create") }
            Action { text: qsTr("Neues Sachwerte-Konto …"); enabled: AppModel.isUnlocked; onTriggered: AppModel.createTangibleAccount() }
            Action { text: qsTr("Neues Offline-Konto …"); enabled: AppModel.isUnlocked; onTriggered: OfflineAccounts.openNewAccount() }
            Action { text: qsTr("Neuer Crypto-Bestand …"); enabled: AppModel.isUnlocked; onTriggered: Crypto.openNewAccount() }
            Action { text: qsTr("Neue Hauptkategorie …"); enabled: AppModel.isUnlocked; onTriggered: AppModel.newCategoryRequest = { parent: null } }
            AppMenuSeparator {}
            Action { text: qsTr("Vorhandene Daten importieren …"); enabled: AppModel.isUnlocked; onTriggered: AppModel.openMoneyMoneyImport() }
            // RootView.swift: one export command (#831), ⇧⌘E
            Action { text: qsTr("Umsätze exportieren …"); shortcut: "Ctrl+Shift+E"; enabled: AppModel.isUnlocked; onTriggered: AppModel.openBookingExport(false) }
            AppMenuSeparator {}
            Action { text: qsTr("Drucken …"); shortcut: "Ctrl+P"; enabled: AppModel.exportAllowed; onTriggered: AppModel.openPrintSheet() }
            AppMenuSeparator {}
            Action { text: qsTr("Einstellungen …"); shortcut: "Ctrl+,"; onTriggered: AppModel.openSettings() }
            AppMenuSeparator {}
            Action { text: qsTr("Tresor sperren"); shortcut: "Ctrl+Meta+L"; enabled: AppModel.hasOwnVault; onTriggered: AppModel.lock() }
            Action { text: qsTr("Beenden"); shortcut: StandardKey.Quit; onTriggered: Qt.quit() }
        }
        AppMenu {
            title: qsTr("&Bearbeiten")
            // The window's undo manager (ManualLoansUI.swift › windowUndoManager): tags, loans
            // and the Startsaldo register on it; text fields keep their own Strg+Z
            Action { text: UndoManager.undoName ? qsTr("Rückgängig: %1").arg(UndoManager.undoName) : qsTr("Rückgängig")
                     shortcut: StandardKey.Undo; enabled: UndoManager.canUndo; onTriggered: UndoManager.undo() }
            Action { text: UndoManager.redoName ? qsTr("Wiederholen: %1").arg(UndoManager.redoName) : qsTr("Wiederholen")
                     shortcut: StandardKey.Redo; enabled: UndoManager.canRedo; onTriggered: UndoManager.redo() }
            AppMenuSeparator {}
            Action { id: findAction; text: qsTr("Suchen …"); shortcut: StandardKey.Find; enabled: AppModel.isUnlocked && !TagManager.shown; onTriggered: Qt.callLater(window.focusSearch) }
            Action { text: qsTr("Alles auswählen"); shortcut: StandardKey.SelectAll
                     enabled: AppModel.isUnlocked && AppModel.sidebarSelection !== "documents"; onTriggered: AppModel.selectAllBookings() }
        }
        AppMenu {
            title: qsTr("&Darstellung")
            // NavigationMenuItems (#3102): the views shown before; Strg+[ / Strg+] as at the Mac, Alt+← / Alt+→ as in Linux apps
            Action { text: qsTr("Zurück"); shortcut: "Ctrl+["; enabled: Navigation.canGoBack; onTriggered: Navigation.goBack() }
            Action { text: qsTr("Vor"); shortcut: "Ctrl+]"; enabled: Navigation.canGoForward; onTriggered: Navigation.goForward() }
            AppMenuSeparator {}
            Action { text: AppModel.showInspector ? qsTr("Informationen ausblenden") : qsTr("Informationen einblenden")
                     shortcut: "Ctrl+Alt+I"; enabled: AppModel.isUnlocked; onTriggered: AppModel.showInspector = !AppModel.showInspector }
            Action { text: qsTr("Auswertungen anzeigen"); checkable: true; checked: AppModel.showStatistics; onToggled: AppModel.showStatistics = checked }
            Action { text: qsTr("Budgets anzeigen"); checkable: true; checked: AppModel.showBudgets; enabled: AppModel.isUnlocked; onToggled: AppModel.showBudgets = checked }
            // RootView.swift › Toggle("Saldo anzeigen") (#577)
            Action { text: qsTr("Saldo anzeigen"); checkable: true; checked: ListBalances.shown; enabled: AppModel.isUnlocked
                     onToggled: { ListBalances.setShown(checked); checked = Qt.binding(() => ListBalances.shown) } }
            // RootView.swift › Toggle("Kopfbereich minimieren") (#358)
            Action { text: qsTr("Kopfbereich minimieren"); checkable: true; checked: AppModel.compactHeader; enabled: AppModel.isUnlocked; onToggled: AppModel.compactHeader = checked }
            // ToolbarCustomizeSheet.swift › „Kopfleiste anpassen …“ (#2876): a window of its own
            Action { text: qsTr("Kopfleiste anpassen …"); enabled: AppModel.isUnlocked; onTriggered: BookingHeaderLayout.showCustomizer = true }
            SidebarOptionsMenu { enabled: AppModel.isUnlocked }   // „Seitenleiste anpassen“ (#3933)
            // RootView.swift › Toggle("Letzten Abruf anzeigen") (#815)
            Action { text: qsTr("Letzten Abruf anzeigen"); checkable: true; checked: LastFetch.shown; enabled: AppModel.isUnlocked
                     onToggled: { LastFetch.setShown(checked); checked = Qt.binding(() => LastFetch.shown) } }
            // the header chart (#634, #1760): its own switch, independent of „Auswertungen anzeigen“
            Action { text: qsTr("Diagramm anzeigen"); checkable: true; checked: !BalanceChartPrefs.collapsed; enabled: AppModel.isUnlocked
                     onToggled: { BalanceChartPrefs.setCollapsed(!checked); checked = Qt.binding(() => !BalanceChartPrefs.collapsed) } }
            AppMenu {
                title: qsTr("Diagramm")
                enabled: AppModel.isUnlocked
                Repeater {
                    model: BalanceChartPrefs.styles
                    AppMenuItem { required property var modelData; text: modelData.title; checkable: true
                                  checked: BalanceChartPrefs.style === modelData.id
                                  onTriggered: { checked = Qt.binding(() => BalanceChartPrefs.style === modelData.id); BalanceChartPrefs.setStyle(modelData.id) } }
                }
            }
            // RootView.swift › Toggle("Privatmodus") ⇧⌘H (#719): hides amounts (or all personal data, Einstellungen › Allgemein)
            Action { text: qsTr("Privatmodus"); shortcut: "Ctrl+Shift+H"; checkable: true; checked: PrivacyMode.enabled; onToggled: PrivacyMode.setEnabled(checked) }
            AppMenuSeparator {}
            // Like Mail/Notes: text size of the whole app (#343).
            Action { text: qsTr("Größer"); shortcut: "Ctrl++"; enabled: Theme.steppedTextSize(1) !== ""
                     onTriggered: Theme.setTextSize(Theme.steppedTextSize(1)) }
            Action { text: qsTr("Kleiner"); shortcut: "Ctrl+-"; enabled: Theme.steppedTextSize(-1) !== ""
                     onTriggered: Theme.setTextSize(Theme.steppedTextSize(-1)) }
            Action { text: qsTr("Originalgröße"); shortcut: "Ctrl+0"; enabled: Theme.textSize !== "standard"
                     onTriggered: Theme.setTextSize("standard") }
            AppMenuSeparator {}
            Action { text: qsTr("Befehlspalette …"); shortcut: "Ctrl+K"; enabled: AppModel.isUnlocked; onTriggered: AppModel.showCommandPalette = true }
            AppMenuSeparator {}
            // Picker("Konten anzeigen"): a submenu with the three AccountSidebarMode titles
            AppMenu {
                title: qsTr("Konten anzeigen")
                enabled: AppModel.isUnlocked
                Action { text: qsTr("Nach Gruppe"); checkable: true; checked: AppModel.accountView === "byGroup"; onTriggered: AppModel.setAccountView("byGroup") }
                Action { text: qsTr("Nach Bank"); checkable: true; checked: AppModel.accountView === "byBank"; onTriggered: AppModel.setAccountView("byBank") }
                Action { text: qsTr("Nach Kontoart"); checkable: true; checked: AppModel.accountView === "byKind"; onTriggered: AppModel.setAccountView("byKind") }
            }
            Action { text: qsTr("Kontogruppen bearbeiten …"); enabled: AppModel.isUnlocked; onTriggered: AppModel.openGroupManager() }
            Action { text: qsTr("Kategorien bearbeiten …"); enabled: AppModel.isUnlocked; onTriggered: AppModel.openCategoryManager() }
            AppMenuSeparator {}
            Action { text: AppModel.demoActive ? qsTr("Eigenen Tresor anzeigen") : qsTr("Demo-Daten anzeigen"); shortcut: "Ctrl+Shift+D"
                     enabled: AppModel.isUnlocked
                     onTriggered: AppModel.demoActive ? AppModel.showOwnVault() : AppModel.showDemo() }
        }
        AppMenu {
            title: qsTr("&Konten")
            Action { text: qsTr("Alle Konten abrufen"); shortcut: "Ctrl+R"; enabled: AppModel.isUnlocked && AppModel.syncingConnectionID === null && !AppModel.bankingBlocksAll
                     onTriggered: AppModel.requestSyncAll() }
            // MainCommands.swift (#3116): only the selected account, never its whole login
            Action { text: qsTr("Ausgewähltes Konto abrufen"); shortcut: "Ctrl+Shift+R"; enabled: AppModel.selectedAccountForSync !== null
                     onTriggered: AppModel.requestSelectedAccountSync() }
            AppMenuSeparator {}
            Action { text: qsTr("Regeln …"); shortcut: "Ctrl+Alt+K"; enabled: AppModel.isUnlocked; onTriggered: AppModel.openRuleEditor(null) }
            // TagManagerView.swift (#228): while the sheet is up it takes Strg+N („Neuer Tag …“)
            Action { text: qsTr("Tags verwalten …"); shortcut: "Ctrl+Shift+T"; enabled: AppModel.isUnlocked; onTriggered: TagManager.open() }
            Action { text: qsTr("Wiederkehrende Buchungen …"); enabled: AppModel.isUnlocked; onTriggered: AppModel.showRecurringSheet = true }
            Action { text: qsTr("Mögliche Duplikate …"); enabled: AppModel.isUnlocked; onTriggered: Duplicates.open() }
        }
        AppMenu {
            title: qsTr("B&uchung")
            // Offline accounts (#679, #81): typed bookings
            Action { text: qsTr("Neue Buchung …"); shortcut: "Ctrl+Alt+N"; enabled: OfflineAccounts.canAddManualBooking; onTriggered: OfflineAccounts.openManualBooking() }
            Action { text: qsTr("Buchung bearbeiten …"); enabled: OfflineAccounts.isManuallyEditable(AppModel.selectedBooking)
                     onTriggered: OfflineAccounts.editManualBooking(AppModel.selectedBooking) }
            // BookingDeletion.swift (#2502): every account, the whole selection
            Action { readonly property int count: Object.keys(AppModel.selectedBookingIDs).length
                     text: count > 1 ? qsTr("%1 Buchungen löschen …").arg(count) : qsTr("Buchung löschen …")
                     enabled: count > 0 && AppModel.isUnlocked
                     onTriggered: BookingDeletion.askSelected() }
            AppMenuSeparator {}
            // In the list, the single keys C and R do the same (kept for speed).
            Action { text: qsTr("Kategorisieren …"); shortcut: "Ctrl+Meta+C"; enabled: AppModel.selectedBooking !== null
                     onTriggered: AppModel.showCategorizer = true }
            Action { text: qsTr("Regel für diesen Händler erstellen …"); shortcut: "Ctrl+Meta+R"; enabled: AppModel.selectedBooking !== null
                     onTriggered: AppModel.openRuleEditor(AppModel.selectedBooking) }
            Action { text: qsTr("Geprüft"); shortcut: "Ctrl+Shift+U"; checkable: true
                     enabled: AppModel.selectedBooking !== null
                     checked: AppModel.selectedBooking ? AppModel.selectedBooking.checked : false
                     onTriggered: AppModel.setChecked(!AppModel.selectedBooking.checked, AppModel.selectedBooking) }
            Action { text: qsTr("Alle Buchungen als gelesen markieren"); shortcut: "Ctrl+Shift+Alt+U"; enabled: AppModel.canMarkAllChecked
                     onTriggered: AppModel.markAllChecked() }
            Action { text: qsTr("Notiz bearbeiten"); enabled: AppModel.selectedBooking !== null; onTriggered: AppModel.editNote(AppModel.selectedBooking) }
            Action { text: qsTr("Tags bearbeiten"); enabled: AppModel.selectedBooking !== null; onTriggered: TagsModel.editTags(AppModel.selectedBooking) }
            // like the Finder (Strg+Y); Space in the list does the same
            Action { text: qsTr("Beleg in Quick Look anzeigen"); shortcut: "Ctrl+Y"
                     enabled: AppModel.selectedBooking !== null && AppModel.documents(AppModel.selectedBooking).length > 0
                     onTriggered: AppModel.quickLookFirstDocument(AppModel.selectedBooking) }
            AppMenuSeparator {}
            // RecurringMenu
            AppMenu {
                id: recurringMenu
                title: qsTr("Wiederkehrend")
                enabled: AppModel.selectedBooking !== null
                readonly property var series: AppModel.selectedBooking ? AppModel.recurringSeries(AppModel.selectedBooking) : null
                Action { text: AppModel.intervalLabels.Monthly; checkable: true; checked: recurringMenu.series !== null && recurringMenu.series.interval === "Monthly"
                         onTriggered: AppModel.markRecurring(AppModel.selectedBooking, "Monthly") }
                Action { text: AppModel.intervalLabels.Quarterly; checkable: true; checked: recurringMenu.series !== null && recurringMenu.series.interval === "Quarterly"
                         onTriggered: AppModel.markRecurring(AppModel.selectedBooking, "Quarterly") }
                Action { text: AppModel.intervalLabels.HalfYearly; checkable: true; checked: recurringMenu.series !== null && recurringMenu.series.interval === "HalfYearly"
                         onTriggered: AppModel.markRecurring(AppModel.selectedBooking, "HalfYearly") }
                Action { text: AppModel.intervalLabels.Yearly; checkable: true; checked: recurringMenu.series !== null && recurringMenu.series.interval === "Yearly"
                         onTriggered: AppModel.markRecurring(AppModel.selectedBooking, "Yearly") }
                Action { text: qsTr("Individuell …"); checkable: true; checked: recurringMenu.series !== null && recurringMenu.series.interval === "Custom"
                         onTriggered: { checked = Qt.binding(() => recurringMenu.series !== null && recurringMenu.series.interval === "Custom"); AppModel.openCustomRecurring(AppModel.selectedBooking) } }
                AppMenuSeparator {}
                Action { text: qsTr("Automatisch erkennen"); enabled: recurringMenu.series !== null && recurringMenu.series.source === "Manual"
                         onTriggered: AppModel.resetRecurring(recurringMenu.series.series_key) }
                Action { text: qsTr("Nicht wiederkehrend"); enabled: recurringMenu.series !== null; onTriggered: AppModel.ignoreRecurring(recurringMenu.series) }
            }
            Action { text: qsTr("Als Gehalt / Rente zählen"); checkable: true
                     enabled: AppModel.selectedBooking !== null && AppModel.selectedBooking.amount_cents > 0
                     checked: AppModel.selectedBooking ? AppModel.selectedBooking.is_salary : false
                     onTriggered: { const on = !AppModel.selectedBooking.is_salary; checked = Qt.binding(() => AppModel.selectedBooking ? AppModel.selectedBooking.is_salary : false)
                                    AppModel.setSalaryFlag(AppModel.selectedBooking, on) } }
            AppMenuSeparator {}
            Action { text: qsTr("Nächste Buchung"); shortcut: "Ctrl+Meta+Down"; onTriggered: AppModel.moveSelection(1) }
            Action { text: qsTr("Vorherige Buchung"); shortcut: "Ctrl+Meta+Up"; onTriggered: AppModel.moveSelection(-1) }
            AppMenuSeparator {}
            // AccountPresentation.menuTitle: booking scopes, the depot tabs (#564) or nothing for Sachwerte
            Action { text: DepotState.menuTitle(0, qsTr("Alle Buchungen")); shortcut: "Ctrl+1"; onTriggered: DepotState.applyScopeShortcut(0, "All") }
            Action { text: DepotState.menuTitle(1, qsTr("Alltag && Konsum")); shortcut: "Ctrl+2"; onTriggered: DepotState.applyScopeShortcut(1, "Everyday") }
            Action { text: DepotState.menuTitle(2, qsTr("Sparpläne && Investitionen")); shortcut: "Ctrl+3"; onTriggered: DepotState.applyScopeShortcut(2, "Investments") }
            Action { text: DepotState.menuTitle(3, "–"); enabled: DepotState.presentation === "securities"; shortcut: "Ctrl+4"; onTriggered: DepotState.applyScopeShortcut(3, "") }
            // MARK: manual loans – LoanAssignMenu(model:booking: model.selectedBooking)
            AppMenuSeparator {}
            LoanAssignMenu { booking: AppModel.selectedBooking }
        }
        AppMenu {
            title: qsTr("&Fenster")
            Action { text: qsTr("Abruf-Protokoll"); enabled: AppModel.isUnlocked; onTriggered: AppModel.showSyncLog = true }
        }
        AppMenu {
            title: qsTr("&Hilfe")
            Action { text: qsTr("GiroCrab-Hilfe"); shortcut: "Ctrl+?"; onTriggered: AppModel.showHelp = true }
            AppMenuSeparator {}
            // Hilfe › Mitteilungen …: ellipsis because a window opens (AnnouncementsWindow.qml)
            Action { text: qsTr("Mitteilungen …"); onTriggered: Announcements.showWindow = true }
            AppMenuSeparator {}
            // #301: redacted screenshot + scrubbed diagnostics, then a prefilled issue.
            // greyed out while the report is open: its „Neu aufnehmen“ refreshes the picture (#384)
            Action { text: qsTr("Problem melden …"); shortcut: "Ctrl+Alt+B"; enabled: !AppModel.showBugReport; onTriggered: AppModel.showBugReport = true }
            AppMenuSeparator {}
            Action { text: qsTr("Webseite && Dokumentation (girocrab.de)"); onTriggered: Qt.openUrlExternally("https://girocrab.de") }
            Action { text: qsTr("Fehler melden / Issue erstellen (GitHub)"); onTriggered: Qt.openUrlExternally("https://github.com/GiroCrab/GiroCrab/issues") }
            Action { text: qsTr("Community && Diskussionen (GitHub)"); onTriggered: Qt.openUrlExternally("https://github.com/GiroCrab/GiroCrab/discussions") }
        }
    }

    // `--demo-menu <title>` (e.g. "Ablage", "Buchung"): pops up that menu of the menu bar
    // over the window, for screenshots of the menus (Screenshot.swift › captureMenu).
    Timer {
        running: AppModel.launchValue("--demo-menu") !== "" && AppModel.vaultState === "open"
        interval: 700
        onTriggered: {
            const wanted = AppModel.launchValue("--demo-menu")
            for (let i = 0; i < window.menuBar.count; i++) {
                const item = window.menuBar.itemAt(i)
                if (item && item.menu && item.menu.title.replace(/&/g, "").toLowerCase() === wanted) {
                    item.menu.popup(item, 0, item.height)
                    return
                }
            }
            console.warn("--demo-menu: no menu", wanted)
        }
    }

    property real sidebarWidth: 300

    ColumnLayout {
    id: rootLayout
    anchors.fill: parent
    spacing: 0
    MainToolbar { id: mainToolbar; Layout.fillWidth: true }
    // GiroCrabRootView: vault state
    StackLayout {
        Layout.fillWidth: true
        Layout.fillHeight: true
        currentIndex: AppModel.vaultState === "open" ? 2 : AppModel.vaultState === "starting" ? 0 : 1

        // splash (starting)
        // RootView.swift › SplashView (Mac window): MacLaunchBackground, MacHeroIcon(.idle) and a spinner
        LaunchBackground {
            ColumnLayout {
                anchors.centerIn: parent
                spacing: 20
                HeroIcon { Layout.alignment: Qt.AlignHCenter }
                Spinner { Layout.alignment: Qt.AlignHCenter; size: 32 }
            }
        }

        // LockView / LockView(error:)
        LockView { error: AppModel.vaultState === "failed" ? AppModel.failure : "" }

        // MainSplitView
        SplitView {
            orientation: Qt.Horizontal
            handle: Rectangle {
                implicitWidth: 1
                color: Theme.border
            }
            SidebarView {
                id: sidebarPane
                SplitView.minimumWidth: 240 * Theme.textScale; SplitView.preferredWidth: 300 * Theme.textScale; SplitView.maximumWidth: 480 * Theme.textScale
                onWidthChanged: window.sidebarWidth = width
            }
            // bookingColumn: Belege, Vermögen, Geplant or Lastschriften replace the booking list
            StackLayout {
                SplitView.minimumWidth: Math.max(360, Math.min(560, window.width - sidebarPane.width - (inspectorPane.visible ? 280 : 0) - 2))
                SplitView.fillWidth: true
                currentIndex: DepotState.presentation === "securities" ? 5 : DepotState.presentation === "tangible" ? 6
                              : ({ documents: 1, wealth: 2, planned: 3, directDebits: 4, subscriptions: 7 })[AppModel.sidebarSelection] ?? 0
                BookingStreamView {}
                DocumentsView {}
                // built only while shown (it loads the depot positions and the cash history)
                Loader { active: AppModel.sidebarSelection === "wealth"; sourceComponent: Component { WealthView {} } }
                Loader { active: AppModel.sidebarSelection === "planned"; sourceComponent: Component { PlannedPaymentsView {} } }
                Loader { active: AppModel.sidebarSelection === "directDebits"; sourceComponent: Component { DirectDebitsView {} } }
                // accountColumn (RootView.swift, #564): a securities depot and a Sachwerte account each have their
                // own view; one instance per account (`.id(account.id)`), so no state of another account stays
                Item {
                    Repeater {
                        model: DepotState.selectedSecuritiesDepot ? [DepotState.selectedSecuritiesDepot.id] : []
                        DepotDetailView { required property var modelData; anchors.fill: parent; account: AppModel.account(modelData) }
                    }
                }
                Item {
                    Repeater {
                        model: DepotState.selectedTangibleAccount ? [DepotState.selectedTangibleAccount.id] : []
                        TangibleAccountDetailView { required property var modelData; anchors.fill: parent; account: AppModel.account(modelData) }
                    }
                }
                // „Abos & Verträge“ (#1787)
                Loader { active: AppModel.sidebarSelection === "subscriptions"; sourceComponent: Component { SubscriptionsView {} } }
            }
            InspectorView {
                id: inspectorPane
                // RootView.swift (#934): Belege & Postbox has its own preview; the booking inspector
                // would show whatever booking was selected last
                visible: AppModel.showInspector && AppModel.sidebarSelection !== "documents"
                SplitView.minimumWidth: 280; SplitView.preferredWidth: 320; SplitView.maximumWidth: 380
            }
        }
    }

    }

    // MainToolbar (macOS): scope picker in the centre, then transfer, sync, inspector, search.
    /// `.toolbarHelp`: the tooltip of a toolbar button also while it is disabled (the wrapper sees the hover).
    component ToolbarHelp: Item {
        property string help
        default property alias button: helpBox.data
        implicitWidth: helpBox.children.length ? helpBox.children[0].implicitWidth : 0
        implicitHeight: helpBox.children.length ? helpBox.children[0].implicitHeight : 0
        Item { id: helpBox; anchors.fill: parent }
        HoverHandler { id: helpHover }
        ToolTip.visible: helpHover.hovered && help !== ""; ToolTip.delay: 600; ToolTip.text: help
    }
    component MainToolbar: ToolBar {
        visible: AppModel.isUnlocked
        // the search field is an id inside this component: Main.focusSearch() reaches it here
        function focusSearch() { search.forceActiveFocus(Qt.ShortcutFocusReason); search.selectAll() }
        background: Rectangle { color: Theme.canvas; Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Theme.border } }
        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: window.sidebarWidth + 8; anchors.rightMargin: 10
            spacing: 6
            // NavigationToolbar (#3102): ‹ › and the header switch at the leading edge; fixed, not in „Kopfleiste anpassen“
            ToolbarHelp { help: qsTr("Zurück zur vorherigen Ansicht")
                IconButton { anchors.fill: parent; symbol: "chevron.backward"; enabled: Navigation.canGoBack; onClicked: Navigation.goBack()
                             Accessible.name: qsTr("Zurück"); ToolTip.text: "" } }
            ToolbarHelp { help: qsTr("Vor zur nächsten Ansicht")
                IconButton { anchors.fill: parent; symbol: "chevron.forward"; enabled: Navigation.canGoForward; onClicked: Navigation.goForward()
                             Accessible.name: qsTr("Vor"); ToolTip.text: "" } }
            // on: the header in full; off: its one-line form (Darstellung › Kopfbereich minimieren)
            ToolbarHelp { Layout.leftMargin: 6; help: AppModel.compactHeader ? qsTr("Kopfbereich einblenden") : qsTr("Kopfbereich minimieren")
                IconButton { anchors.fill: parent; symbol: "rectangle.topthird.inset.filled"; enabled: Navigation.hasMinimizableHeader
                             checkable: true; checked: !AppModel.compactHeader; onToggled: AppModel.compactHeader = !checked
                             Accessible.name: qsTr("Kopfbereich"); ToolTip.text: "" } }
            Item { Layout.fillWidth: true }
            // Same toolbar item, other content: the booking filter makes no sense in the wealth view.
            Segmented {
                visible: AppModel.sidebarSelection === "wealth"
                options: AppModel.wealthScopes
                current: AppModel.wealthScope
                onActivated: id => AppModel.wealthScope = id
                Accessible.name: qsTr("Ansicht")
            }
            // DocumentsScopePicker (DocumentsUI.swift, #526) in „Belege & Postbox“
            Segmented {
                visible: AppModel.sidebarSelection === "documents"
                options: DocumentsScope.options
                current: DocumentsScope.current
                onActivated: id => DocumentsScope.current = id
                Accessible.name: qsTr("Dokumente")
                HoverHandler { id: docScopeHover }
                ToolTip.text: qsTr("Alle Dokumente, eigene Belege oder Bankdokumente anzeigen"); ToolTip.visible: docScopeHover.hovered; ToolTip.delay: 600
            }
            // DepotTabPicker (DepotDetailView.swift, #564); Sachwerte have neither booking scopes nor depot tabs
            Segmented {
                visible: DepotState.presentation === "securities"
                options: DepotState.depotTabs
                current: DepotState.depotTab
                onActivated: id => DepotState.depotTab = id
                HoverHandler { id: depotTabHover }
                ToolTip.text: qsTr("Positionen, Wertpapieraktivitäten, Ausschüttungen oder Sparpläne (Strg+1, Strg+2, Strg+3, Strg+4)"); ToolTip.visible: depotTabHover.hovered; ToolTip.delay: 600
            }
            Segmented {
                visible: AppModel.sidebarSelection !== "wealth" && AppModel.sidebarSelection !== "documents" && DepotState.presentation === "bookings"
                options: AppModel.scopes
                current: AppModel.scope
                enabled: AppModel.sidebarSelection !== "newBookings"
                onActivated: id => AppModel.scope = id
                Accessible.name: qsTr("Ansicht")
                ToolTip.text: qsTr("Ansicht wählen (Strg+1, Strg+2, Strg+3)")
            }
            IconButton { symbol: "paperplane"; enabled: AppModel.canTransfer; onClicked: AppModel.openTransfer(); ToolTip.text: qsTr("Neue Überweisung (Strg+N)"); ToolTip.visible: hovered }
            // MainToolbar › ToolbarItem(id: "newBooking") (#679)
            IconButton { symbol: "plus"; enabled: OfflineAccounts.canAddManualBooking; onClicked: OfflineAccounts.openManualBooking()
                         ToolTip.text: qsTr("Neue Buchung (Strg+Alt+N)"); ToolTip.visible: hovered; Accessible.name: qsTr("Neue Buchung") }
            // .disabled(bankingBlocksAll).help(gate message): the wrapper sees the hover of the disabled button
            Item {
                implicitWidth: syncAllButton.implicitWidth; implicitHeight: syncAllButton.implicitHeight
                HoverHandler { id: syncAllHover }
                IconButton {
                    id: syncAllButton
                    anchors.fill: parent
                    symbol: "arrow.triangle.2.circlepath"
                    enabled: AppModel.syncingConnectionID === null && !AppModel.bankingBlocksAll
                    onClicked: AppModel.requestSyncAll()
                    ToolTip.text: AppModel.bankingBlocksAll ? (AppModel.bankingPolicy.message || "") : qsTr("Alle Konten abrufen (Strg+R)")
                    ToolTip.visible: syncAllHover.hovered
                }
            }
            IconButton {
                symbol: "sidebar.trailing"
                checkable: true; checked: AppModel.showInspector
                onToggled: AppModel.showInspector = checked
                ToolTip.text: AppModel.showInspector ? qsTr("Informationen ausblenden (Strg+Alt+I)") : qsTr("Informationen einblenden (Strg+Alt+I)")
                ToolTip.visible: hovered
            }
            // MainToolbar › ToolbarItem(id: "privacy") (BookingListView.swift, #719)
            IconButton {
                symbol: PrivacyMode.enabled ? "eye.slash" : "eye"
                checkable: true; checked: PrivacyMode.enabled
                onToggled: PrivacyMode.setEnabled(checked)
                ToolTip.text: PrivacyMode.enabled ? qsTr("Privatmodus beenden (Strg+Umschalt+H)")
                    : PrivacyMode.scope === "personal" ? qsTr("Privatmodus: Beträge und persönliche Angaben ausblenden (Strg+Umschalt+H)")
                    : qsTr("Privatmodus: Beträge ausblenden (Strg+Umschalt+H)")
                ToolTip.visible: hovered
            }
            TextField {
                id: search
                Layout.preferredWidth: Math.max(220, Math.min(510, window.width * 0.22))
                // AssetAccountFrame `.searchable`: the holdings views search their own positions (#564)
                readonly property bool holdings: DepotState.presentation !== "bookings"
                // BookingListView.swift `.searchable(prompt:)`: the short prompt at large text sizes
                placeholderText: holdings ? DepotState.searchPrompt
                    : Theme.textScale > 1 ? qsTr("Händler, Zweck, IBAN …") : qsTr("Händler, Zweck, IBAN / Kontonummer, Betrag")
                text: holdings ? DepotState.query : AppModel.searchText
                onTextEdited: { if (holdings) DepotState.query = text; else AppModel.searchText = text }
                leftPadding: 28
                SFIcon { symbol: "magnifyingglass"; size: 14; anchors.verticalCenter: parent.verticalCenter; x: 8 }
                Keys.onEscapePressed: { if (holdings) DepotState.query = ""; else AppModel.searchText = "" }
                Sensitive { when: search.text !== "" }   // typed names, IBANs, amounts (#301)
            }
        }
    }


    // .overlay(alignment: .bottom) { toast }
    Rectangle {
        id: toastView
        visible: opacity > 0
        opacity: AppModel.toast !== "" ? 1 : 0
        Behavior on opacity { NumberAnimation { duration: 250 } }
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom; anchors.bottomMargin: 22
        width: toastRow.implicitWidth + 32; height: toastRow.implicitHeight + 20
        radius: height / 2
        color: Theme.card; border.color: Theme.border
        z: 100
        RowLayout { id: toastRow; anchors.centerIn: parent; spacing: 6
            SFIcon { symbol: "checkmark.circle.fill"; size: 16; color: Theme.inflow }
            // names of accounts, merchants, loans and notes: covered like on macOS (ToastText.shown)
            Text { text: AppModel.toast; color: Theme.text; font.pixelSize: Theme.body; Sensitive {} } }
        // a changed notice gets its full time again
        Timer { id: toastTimer; interval: 3500; onTriggered: AppModel.toast = "" }
        Connections { target: AppModel; function onToastChanged() { if (AppModel.toast !== "") toastTimer.restart() } }
    }

    // Linux addition: while QtWebEngine lays out a report (a minute for some thousand pages, no
    // progress to show), a notice in the toast's place says it is on its way.
    Rectangle {
        visible: AppModel.printJob !== null
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom; anchors.bottomMargin: 22
        width: printRow.implicitWidth + 32; height: printRow.implicitHeight + 20
        radius: height / 2
        color: Theme.card; border.color: Theme.border
        z: 100
        RowLayout { id: printRow; anchors.centerIn: parent; spacing: 8
            BusyIndicator { running: parent.visible; implicitWidth: 16; implicitHeight: 16; padding: 0 }
            Text { text: AppModel.printJob && AppModel.printJob.done ? qsTr("PDF wird erstellt …") : qsTr("Druck wird vorbereitet …")
                   color: Theme.text; font.pixelSize: Theme.body }
            Text { readonly property int pages: AppModel.printJob && AppModel.printJob.pages ? AppModel.printJob.pages : 0
                   visible: pages >= 10
                   text: qsTr("etwa %1 Seiten").arg(pages.toLocaleString(Fmt.locale, "f", 0))
                   color: Theme.secondary; font.pixelSize: Theme.body; font.features: { "tnum": 1 } } }
    }

    // RootView.swift: the form closes on sending; until the bank answers (a TAN request, the name check),
    // or a cancelled order has ended, nothing else would show that the app is working
    Rectangle {
        visible: AppModel.isUnlocked && (AppModel.orderRunning || AppModel.orderEnding) && !AppModel.orderFormShown
                 && AppModel.activeChallenge === null && AppModel.payeeCheck === null
        anchors.centerIn: parent
        width: orderRow.implicitWidth + 32; height: orderRow.implicitHeight + 24
        radius: 10
        color: Theme.card; border.color: Theme.border
        z: 100
        RowLayout { id: orderRow; anchors.centerIn: parent; spacing: 10
            BusyIndicator { running: parent.visible; implicitWidth: 18; implicitHeight: 18; padding: 0 }
            Text { text: AppModel.orderEnding ? qsTr("Der abgebrochene Auftrag wird noch beendet …") : qsTr("Auftrag wird an die Bank übermittelt …")
                   color: Theme.text; font.pixelSize: Theme.callout } }
    }

    // Sheets of MainSplitView
    PinSheet {}
    // Settings & recurring: sheets of the main window, separate windows.
    RecurringSheet {}
    DuplicatesSheet {}
    CashflowDetailSheet {}
    CustomDatesSheet {}
    CustomPeriodForm {}
    // Separate windows, created when opened (built eagerly they cost start-up time
    // and memory, the help window carries the whole help text).
    Loader { id: settingsLoader; active: AppModel.showSettings; sourceComponent: Component { SettingsWindow {} }
             onLoaded: { item.requestActivate(); item.raise() } }
    Loader { active: AppModel.showSyncLog; sourceComponent: Component { SyncLogWindow {} }
             onLoaded: { item.reload(); item.requestActivate(); item.raise() } }
    Loader { active: AppModel.showHelp; sourceComponent: Component { HelpWindow {} }
             onLoaded: { item.requestActivate(); item.raise(); item.focusSearch() } }
    Loader { active: Announcements.showWindow; sourceComponent: Component { AnnouncementsWindow {} } }
    Loader { active: BookingHeaderLayout.showCustomizer; sourceComponent: Component { BookingHeaderCustomizeWindow {} }
             onLoaded: { item.requestActivate(); item.raise() } }
    // BugReportView: its own window, so the main window stays free to be captured.
    Loader { active: AppModel.showBugReport
             sourceComponent: Component { BugReportWindow { mainWindow: window; captureItem: rootLayout; settingsWindow: settingsLoader.item } }
             onLoaded: { item.requestActivate(); item.raise() } }
    TwoFactorSheet {}
    BankSetupSheet {}
    AccountDocumentsSheet {}
    Loader {
        active: AppModel.showAddBank
        sourceComponent: Component {
            AddBankSheet {
                visible: AppModel.showAddBank
                onClosed: AppModel.showAddBank = false
            }
        }
    }
    // LanguagePromptView: before the vault opens, only when the system speaks neither language.
    Loader {
        anchors.fill: parent
        z: 1000
        active: window.showLanguagePrompt
        sourceComponent: Component {
            LanguagePromptView {
                onDone: { window.languagePromptDone = true; Qt.callLater(AppModel.bootstrap) }
            }
        }
    }
    // SystemLanguageChangedAlert: the system language moved away from the chosen app language.
    Sheet {
        id: systemLanguageChanged
        reportCapturable: false   // an alert on the Mac (ReportDialogs.qml)
        readonly property string newCode: window.languageQuestion.startsWith("changed:") ? window.languageQuestion.slice(8) : ""
        readonly property string newName: ({ de: "Deutsch", en: "English" })[newCode] || newCode
        readonly property string currentName: ({ de: "Deutsch", en: "English" })[(AppModel.run(() => AppModel.core("language_state")) || { running: "de" }).running] || ""
        sheetWidth: 420
        ColumnLayout {
            width: systemLanguageChanged.availableWidth
            spacing: 12
            Text { text: qsTr("Die Systemsprache wurde geändert"); font.pixelSize: Theme.body + 2; font.weight: Font.Bold; color: Theme.text; wrapMode: Text.WordWrap; Layout.fillWidth: true }
            Text {
                text: qsTr("Ihr Computer verwendet jetzt %1, GiroCrab ist auf %2 eingestellt. Zum Wechseln startet GiroCrab neu.")
                      .arg(systemLanguageChanged.newName).arg(systemLanguageChanged.currentName)
                font.pixelSize: Theme.body; color: Theme.secondary; wrapMode: Text.WordWrap; Layout.fillWidth: true
            }
            RowLayout {
                Layout.fillWidth: true
                Item { Layout.fillWidth: true }
                Button {
                    text: qsTr("%1 beibehalten").arg(systemLanguageChanged.currentName)
                    onClicked: { AppModel.run(() => AppModel.core("acknowledge_system_language")); systemLanguageChanged.close() }
                }
                Button {
                    text: qsTr("Zu %1 wechseln").arg(systemLanguageChanged.newName)
                    highlighted: true; focus: true
                    onClicked: {
                        AppModel.run(() => AppModel.core("set_language_choice", { choice: "system" }))
                        AppModel.run(() => AppModel.core("request_relaunch"))
                        Qt.quit()
                    }
                }
            }
        }
    }

    // Printing: QtWebEngine lays the report out (optional at runtime, loaded per job).
    Loader {
        active: AppModel.printJob !== null && AppModel.printJob.html !== undefined
        source: "WebPrinter.qml"
        onStatusChanged: if (status === Loader.Error)
            Qt.callLater(AppModel.finishPrintJob, false, qsTr("Zum Drucken fehlt QtWebEngine (Paket „qml6-module-qtwebengine“)."))
        onLoaded: {
            item.finished.connect(ok => Qt.callLater(AppModel.finishPrintJob, ok, item.failure))
            item.render(AppModel.printJob.html, AppModel.printJob.path)
        }
    }
    // Sheets with long lists (categories, accounts, bookings, symbols) are built only
    // while open – like SwiftUI's .sheet – and dropped again when closed. Built eagerly,
    // every category reload rebuilt all of them (minutes with a large MoneyMoney import).
    // categorizing, rules, categories
    Loader { active: AppModel.showRuleEditor; sourceComponent: Component { RuleEditorView {} } }
    Loader { active: AppModel.showCategorizer; sourceComponent: Component { CategorizerSheet {} } }
    Loader { active: AppModel.splitBookingID !== null; sourceComponent: Component { SplitSheet {} } }
    Loader { active: AppModel.isUnlocked && AppModel.refundBookingID !== null; sourceComponent: Component { RefundSheet {} } }
    Loader { active: AppModel.isUnlocked && AppModel.refundGroupIDs !== null; sourceComponent: Component { RefundGroupSheet {} } }
    Loader { active: AppModel.newCategoryRequest !== null; sourceComponent: Component { NewCategoryDialog {} } }
    Loader { active: AppModel.coverageAccountIds !== null; sourceComponent: Component { DepotHistoryCoverageSheet {} } }
    Loader { active: AppModel.budgetCategoryID !== null; sourceComponent: Component { BudgetEditorSheet {} } }
    CategoryDialogs {}
    Loader {
        active: AppModel.showMoneyMoneyImport
        sourceComponent: Component {
            MoneyMoneyImportSheet {
                visible: AppModel.showMoneyMoneyImport
                onClosed: AppModel.showMoneyMoneyImport = false
            }
        }
    }
    Loader {
        active: AppModel.showPrintSheet
        sourceComponent: Component {
            PrintSheet {
                visible: AppModel.showPrintSheet
                onClosed: AppModel.showPrintSheet = false
            }
        }
    }
    // Umsätze exportieren (ExportSheet.swift); the save panel opens here, after the sheet has closed.
    Loader { active: AppModel.showExportSheet; sourceComponent: Component { ExportSheet { visible: AppModel.showExportSheet } } }
    FileDialog {
        readonly property var request: AppModel.exportSaveRequest
        readonly property string folder: "file://" + BookingExport.preferredDirectory()
        title: qsTr("Umsätze sichern")
        acceptLabel: qsTr("Sichern")
        fileMode: FileDialog.SaveFile
        nameFilters: !request ? [] : request.format === "pdf" ? [qsTr("PDF-Dokumente (*.pdf)")]
                   : request.format === "csv" ? [qsTr("CSV-Dateien (*.csv)")] : [qsTr("XML-Dateien (*.xml)")]
        currentFolder: folder
        selectedFile: request ? folder + "/" + request.filename : ""
        visible: request !== null
        onAccepted: BookingExport.saveExportRequest(AppModel.localPath(selectedFile))
        onRejected: BookingExport.saveExportRequest(null)
    }
    // AppModel+Printing.swift › presentExportFiles: NSOpenPanel for the folder of the per-account files
    FolderDialog {
        readonly property var files: AppModel.exportFolderRequest
        title: qsTr("Ordner für %1 Dateien wählen").arg(files ? files.length : 0)
        acceptLabel: qsTr("Sichern")
        currentFolder: "file://" + BookingExport.preferredDirectory()
        visible: files !== null
        onAccepted: BookingExport.saveExportFiles(AppModel.localPath(selectedFolder))
        onRejected: BookingExport.saveExportFiles(null)
    }

    TransferSheet {}
    PayeeCheckSheet {}
    // Sammelüberweisung, Dauerauftrag (RootView: showBatchSheet, showStandingSheet, standingUnknown)
    BatchTransferSheet {}
    StandingOrderSheet {}
    // MARK: manual loans / Startsaldo: .manualLoanSheets(model), .openingBalanceSheet(model)
    LoanEditorSheet {}
    // Sachwerte (TangibleAssetsUI.swift › tangibleAssetSheets)
    AssetEditorSheet {}
    AssetActionSheet {}
    AssetClassificationSheet {}
    OpeningBalanceSheet {}
    // Offline accounts (OfflineAccountsUI.swift › offlineAccountSheets)
    Loader { active: OfflineAccounts.bookingRequest !== null; sourceComponent: Component { ManualBookingSheet {} } }
    OfflineAccountSheets {}
    // Tagesgeldzinsen (SavingsInterestUI.swift › savingsInterestSheets)
    SavingsInterestSheet {}
    // BookingDeletion.swift › BookingDeletionAlert (#2502)
    ConfirmDialog {
        visible: BookingDeletion.pending.length > 0
        heading: ids.length > 1 ? qsTr("%1 Buchungen löschen?").arg(ids.length) : qsTr("Buchung löschen?")
        message: qsTr("Gelöschte Buchungen verschwinden auch auf Ihren anderen Geräten. Buchungen, die Ihre Bank liefert, kommen beim nächsten Abruf wieder; importierte und selbst angelegte bleiben gelöscht. Das lässt sich nicht widerrufen. Legen Sie vorher eine Sicherung an: Einstellungen › Sicherheit › „Tresor sichern …“.")
        actionTitle: qsTr("Löschen")
        // kept here: the dialog closes (and clears `pending`) before `confirmed` arrives
        property var ids: []
        onAboutToShow: ids = BookingDeletion.pending
        onConfirmed: { const d = ids; ids = []; BookingDeletion.remove(d) }
        onClosed: BookingDeletion.pending = []
    }
    CryptoSheets {}

    // MARK: account groups & command palette (AccountGroupsUI.swift, CommandPalette.swift)
    AccountGroupDialogs {}
    Loader { active: AppModel.showGroupManager; sourceComponent: Component { GroupManagerSheet {} } }
    Loader { active: AppModel.showCategoryManager; sourceComponent: Component { CategoryManagerSheet {} } }
    Loader { active: TagManager.shown; sourceComponent: Component { TagManagerSheet {} } }
    Loader { active: AppModel.accountSelectionConnection !== null; sourceComponent: Component { AccountSelectionSheet {} } }
    Loader { active: AppModel.showCommandPalette; sourceComponent: Component { CommandPaletteSheet {} } }

    // MARK: - Web logins
    // .sheet(item: $model.webLoginConnection): WebLoginSheet.qml needs QtWebEngine, so it is
    // loaded on first use and then kept (its browser profile holds the portal sessions).
    Loader {
        id: webLoginLoader
        active: false
        source: "WebLoginSheet.qml"
        Connections {
            target: AppModel
            function onWebLoginConnectionChanged() { if (AppModel.webLoginConnection !== null) webLoginLoader.active = true }
        }
        onStatusChanged: if (status === Loader.Error) {
            const c = AppModel.webLoginConnection
            active = false
            AppModel.cancelWebLogin()
            AppModel.errorTitle = qsTr("Browser-Fenster nicht verfügbar")
            AppModel.errorMessage = qsTr("Für die Anmeldung im Browser-Fenster (%1) wird QtWebEngine benötigt (Paket qml6-module-qtwebengine).").arg(c ? c.display_name : "")
        }
    }

    // .alert("Stornierung nicht bestätigt") (RootView.swift)
    Sheet {
        id: transferCancelDialog
        reportCapturable: false   // an alert on the Mac (ReportDialogs.qml)
        sheetWidth: 460
        visible: AppModel.transferCancelShown
        // closed by the user, not by a lock: then it comes back after unlocking
        onClosed: if (AppModel.transferCancelShown) AppModel.transferCancelNotice = null
        ColumnLayout {
            width: transferCancelDialog.availableWidth
            spacing: 12
            Text { text: qsTr("Stornierung nicht bestätigt"); font.pixelSize: Theme.body + 2; font.weight: Font.Bold; color: Theme.text
                   wrapMode: Text.WordWrap; Layout.fillWidth: true }
            TextEdit {
                Layout.fillWidth: true; readOnly: true; selectByMouse: true; wrapMode: Text.WordWrap; color: Theme.text; font.pixelSize: Theme.body
                text: AppModel.transferCancelMessage(AppModel.transferCancelNotice)
            }
            RowLayout {
                Item { Layout.fillWidth: true }
                Button { text: qsTr("Schließen"); onClicked: transferCancelDialog.close() }
                Button { text: qsTr("Status erneut prüfen"); highlighted: true
                         visible: AppModel.transferCancelNotice !== null && AppModel.transferCancelNotice.session !== null
                         enabled: AppModel.transferCancelNotice !== null && !AppModel.transferCancelNotice.busy
                         onClicked: AppModel.recheckTransferCancel() }
            }
        }
    }

    // .alert("Status der Überweisung unklar")
    Sheet {
        id: transferUnknownDialog
        reportCapturable: false   // an alert on the Mac (ReportDialogs.qml)
        sheetWidth: 440
        visible: AppModel.transferUnknown !== null
        onClosed: AppModel.transferUnknown = null
        ColumnLayout {
            width: transferUnknownDialog.availableWidth
            spacing: 12
            Text { text: qsTr("Status der Überweisung unklar"); font.pixelSize: Theme.body + 2; font.weight: Font.Bold; color: Theme.text; wrapMode: Text.WordWrap; Layout.fillWidth: true }
            TextEdit {
                Layout.fillWidth: true; readOnly: true; selectByMouse: true; wrapMode: Text.WordWrap; color: Theme.text; font.pixelSize: Theme.body
                text: AppModel.transferUnknown ? qsTr("Der Auftrag hat die Bank erreicht, aber die Antwort ist nicht eindeutig. Die Überweisung wurde möglicherweise bereits ausgeführt.\n\nBitte prüfen Sie zuerst Ihr Konto (Umsätze oder Online-Banking), bevor Sie sie erneut senden. In GiroCrab ist sie als „Status unklar“ vorgemerkt.\n\nReferenz (EndToEnd-ID): %1\nBank: %2")
                                                 .arg(AppModel.transferUnknown.end_to_end_id).arg(AppModel.transferUnknown.reason) : ""
            }
            RowLayout {
                Item { Layout.fillWidth: true }
                Button { text: qsTr("Verstanden"); highlighted: true; onClicked: transferUnknownDialog.close() }
            }
        }
    }

    // .alert(errorTitle, errorMessage) with "Erneut versuchen"
    Sheet {
        id: errorDialog
        reportCapturable: false   // an alert on the Mac (ReportDialogs.qml)
        sheetWidth: 420
        visible: AppModel.errorMessage !== ""
        // AppModel.swift › errorMessage didSet: closing runs `errorOnClose` ("Überspringen" in
        // "Alle abrufen", #1041); retry and the alternatives clear it first.
        // The state of this alert is cleared when it is answered, not when the closing animation
        // ends: a retry that fails at once installs a new alert, which must neither be cleared
        // nor have its continuation run by this one's late `closed`.
        function clearError() {
            AppModel.errorMessage = ""; AppModel.errorTitle = ""; AppModel.errorRetry = null; AppModel.errorAlternatives = []
            AppModel.errorCloseTitle = ""; AppModel.errorOnClose = null
        }
        property bool answered: false
        // reopened for a newer alert during the exit transition: `closed` never came for the old one
        onOpened: answered = false
        /// A button: clears this alert, closes it, then runs `action` (none: its `errorOnClose`).
        function answer(action) {
            const next = action || AppModel.errorOnClose
            answered = true
            clearError()
            close()
            if (next) next()
        }
        onClosed: {
            if (answered) {
                answered = false
                // a newer alert arrived while this one was closing: show it
                if (AppModel.errorMessage !== "") open()
                return
            }
            // closed with Esc: like the close button
            const onClose = AppModel.errorOnClose
            clearError()
            if (onClose) onClose()
        }
        ColumnLayout {
            width: errorDialog.availableWidth
            spacing: 12
            Text { text: AppModel.errorTitle || qsTr("Etwas ist schiefgelaufen"); font.pixelSize: Theme.body + 2; font.weight: Font.Bold; color: Theme.text; wrapMode: Text.WordWrap; Layout.fillWidth: true }
            TextEdit { text: AppModel.errorMessage; readOnly: true; selectByMouse: true; wrapMode: Text.WordWrap; color: Theme.text; font.pixelSize: Theme.body; Layout.fillWidth: true }
            // errorAlternatives (rejected FinTS registration): long titles, one per line
            Repeater {
                model: AppModel.errorAlternatives
                Button { required property var modelData; text: modelData.title; Layout.alignment: Qt.AlignRight
                         onClicked: errorDialog.answer(modelData.action) }
            }
            RowLayout {
                Item { Layout.fillWidth: true }
                Button { visible: AppModel.errorRetry !== null; text: qsTr("Erneut versuchen")
                         onClicked: errorDialog.answer(AppModel.errorRetry || (() => {})) }
                Button { text: AppModel.errorCloseTitle || qsTr("OK"); highlighted: true; onClicked: errorDialog.answer(null) }
            }
        }
    }

    // --screenshot <path>: render the demo once and save the window (Screenshot.swift).
    Timer {
        running: AppModel.screenshotMode && AppModel.vaultState !== "starting" && AppModel.vaultState !== "unlocking"
        // `--demo-sync`: long enough for the simulated PIN / TAN sheet to appear
        // `--demo-sheet report:…`: the report opens 1.2 s after the sheet and then captures
        interval: AppModel.optionDemoSync ? 4000 : AppModel.demoSheetOpensReport ? 4500 : 1500
        onTriggered: { AppModel.core("grab_window", { path: AppModel.screenshotPath, title: AppModel.screenshotWindow }); Qt.quit() }
    }
}
