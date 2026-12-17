import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// DocumentsUI.swift › DocumentImportButtons (#3137): „Kontoauszüge abrufen“ in „Belege & Postbox“
// next to „Beleg hinzufügen …“. With an account in the filter it fetches that account (or opens its
// bank's Postfach, „Aus dem Postfach abrufen“); otherwise a menu lists the accounts that can fetch.
// Fetch, TAN flow and filing stay as in the account's „Dokumente“ sheet.
Button {
    id: button
    /// AppModel+Documents.swift › documentStatementAccounts
    readonly property var accounts: AppModel.isUnlocked
        ? statementAccounts(AppModel.accountMenuSections, AppModel.connections.map(c => c.id), DocumentsScope.current,
                            AppModel.documentsConnectionFilter, AppModel.documentsAccountFilter, a => AppModel.canFetchStatements(a))
        : []
    /// The bank's web Postfach takes precedence over FinTS (statementRoutes): connection id -> URL.
    readonly property var postboxURLs: {
        const out = {}
        for (const a of accounts)
            if (a.connector === "FinTsGeneric" && out[a.connection_id] === undefined) out[a.connection_id] = AppModel.postboxWebURL(a.connection_id)
        return out
    }
    /// The account in the filter: the button acts on it directly.
    readonly property var single: AppModel.documentsAccountFilter !== null && accounts.length > 0 ? accounts[0] : null
    readonly property bool busy: AppModel.syncingConnectionID !== null || AppModel.webLoginConnection !== null

    visible: accounts.length > 0
    // the row is narrow next to the preview: the title must not be elided
    Layout.minimumWidth: implicitWidth
    enabled: !busy && (single === null || canStart(single))
    text: single !== null && postboxOf(single) !== "" ? qsTr("Aus dem Postfach abrufen") : qsTr("Kontoauszüge abrufen")
    icon.name: SF.icon("arrow.down.doc")
    ToolTip.text: single !== null ? qsTr("Kontoauszüge dieses Kontos von der Bank laden") : qsTr("Konto wählen, dessen Kontoauszüge von der Bank geladen werden")
    ToolTip.visible: hovered; ToolTip.delay: 600
    onClicked: single !== null ? start(single, button) : accountMenu.popup(button, 0, button.height)

    /// Live accounts of existing logins that can fetch, within the scope and the login/account filter
    /// („Ohne Konto“ matches none); never for „Belege“.
    function statementAccounts(sections, logins, scope, connectionFilter, accountFilter, canFetch) {
        if (scope === "receipts") return []
        const out = []
        for (const s of sections) for (const a of s.accounts) {
            const id = a.connection_id
            if (id === null || id === undefined || logins.indexOf(id) < 0 || a.archived_unix !== null) continue
            if (connectionFilter !== null && connectionFilter !== id) continue
            if (accountFilter !== null && accountFilter !== a.id) continue
            if (canFetch(a)) out.push(a)
        }
        return out
    }
    /// Menu entry: the account's label, with its bank login when the menu spans several logins
    /// (two „Girokonto“ of different banks are told apart).
    function menuTitle(a, list, loginName) {
        const several = list.some(o => o.connection_id !== a.connection_id)
        const login = several ? loginName(a.connection_id) : ""
        return login ? AppModel.accountLabel(a) + " · " + login : AppModel.accountLabel(a)
    }
    function postboxOf(a) { return postboxURLs[a.connection_id] || "" }
    /// StatementFetchAction.disabled: the account's own fetch is running, or a portal window is open.
    function canStart(a) {
        if (busy) return false
        return postboxOf(a) !== "" || a.connector === "Advanzia" || AppModel.statementsAccountID !== a.id
    }
    /// Advanzia asks for the time range first (AccountDocumentsSheet), the Postfach opens in the browser window.
    function start(a, anchor) {
        if (!canStart(a)) return
        const url = postboxOf(a)
        if (url !== "") AppModel.openPostbox(a.connection_id, url)
        else if (a.connector === "Advanzia") { periods.account = a; periods.popup(anchor, 0, anchor.height) }
        else AppModel.fetchStatements(a)
    }

    // as wide as the longest account name (a plain Menu stays at 200 px and elides it)
    AppMenu {
        id: accountMenu
        Instantiator {
            model: button.single === null ? button.accounts : []
            delegate: AppMenuItem {
                required property var modelData
                text: button.menuTitle(modelData, button.accounts, id => (AppModel.connections.find(c => c.id === id) || {}).display_name || "")
                enabled: button.canStart(modelData)
                onTriggered: button.start(modelData, button)
                Sensitive {}
            }
            onObjectAdded: (index, object) => accountMenu.insertItem(index, object)
            onObjectRemoved: (index, object) => accountMenu.removeItem(object)
        }
    }
    AppMenu {
        id: periods
        property var account: null
        AppMenuItem { text: qsTr("Letzte 12 Monate"); onTriggered: AppModel.fetchStatements(periods.account, 12) }
        AppMenuItem { text: qsTr("Alle Kontoauszüge laden"); onTriggered: AppModel.fetchStatements(periods.account, 0) }
    }
}
