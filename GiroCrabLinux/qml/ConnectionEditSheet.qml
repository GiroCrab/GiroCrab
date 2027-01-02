import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Dialogs
import QtCore

// ConnectionsUI.swift › ConnectionEditSheet: name, login, stored PIN, the settings
// this connector needs, status (consent, session) and removal.
Sheet {
    id: sheet
    property var connection: null
    sheetWidth: 560
    property string name: ""
    property string login: ""
    property string pin: ""
    property bool storePin: false
    property var values: ({})
    /// Enable Banking application of this login as loaded (#824): saved per login, only when changed.
    property var loadedEBApp: ({ id: "", pem: "" })
    readonly property var ebAppKeys: ["enablebanking.application_id", "enablebanking.private_key_pem"]
    function isEBAppKey(key) { return ebAppKeys.indexOf(key) >= 0 }
    property var revealed: ({})
    property var status: null
    property bool capabilitiesCopied: false
    property bool showAdvanced: false
    /// comdirect via FinTS: Postbox through the bank's API as well (#838).
    property bool postbox: false
    /// Scalable Capital (#4543): ex-ante cost information in the Postfach, and whether a fresh web
    /// session is stored.
    property bool scalableCostInfo: false
    property bool scalableSession: false
    /// Document retrieval of this connection (#954, only for banks that deliver documents).
    property bool documentsSupported: false
    property bool documentsFetch: true
    property bool initialDocumentsFetch: true
    /// „Dokumente abrufen“ is off: nothing that fetches documents runs (Postbox included).
    readonly property bool documentsBlocked: documentsSupported && !documentsFetch
    /// The values as loaded: „Speichern“ is only available once something differs.
    property string initialValues: "{}"
    /// Something in the sheet differs from what was loaded (name, login, PIN, settings, account selection).
    readonly property bool hasChanges: {
        if (!connection) return false
        const l = isTR ? AppModel.coreOrNull("normalize_phone_number", { input: login }) || login : login.trim()
        if (name !== connection.display_name || l !== connection.login_name) return true
        if (usesPin && (storePin !== (status ? status.has_pin : false) || pin !== "") && !pinMissing) return true
        if (JSON.stringify(values) !== initialValues) return true
        if (documentsSupported && documentsFetch !== initialDocumentsFetch) return true
        if (isFinTs && tanMedium.trim() !== initialTanMedium) return true
        if (fullHistory !== initialFullHistory) return true
        if (syncSchedule !== initialSyncSchedule) return true
        if (isFinTs && tanChoice !== initialTanChoice) return true
        if (isFinTs && customerID.trim() !== initialCustomerID) return true
        return selection.hasChanges
    }
    /// „… im Tresor speichern“ switched on with nothing stored and nothing typed: nothing to save.
    readonly property bool pinMissing: usesPin && storePin && pin === "" && !(status && status.has_pin)
    readonly property bool isFinTs: ["VolksbankKasselGoettingen", "Direkt1822", "FinTsGeneric"].indexOf(kind) >= 0
    /// ConnectionsUI.swift › „Abrufintervall“ (#1140): this login's automatic fetch (AutoSync.qml)
    property int syncSchedule: 0
    property int initialSyncSchedule: 0
    /// ConnectionsUI.swift › „TAN-Medium“: device name, for banks that ask for one.
    property string tanMedium: ""
    property string initialTanMedium: ""
    /// Full fetch at the next sync (#1043): `max`, days, or "" for none.
    property string fullHistory: ""
    property string initialFullHistory: ""
    /// ConnectionsUI.swift › „TAN-Verfahren“ (#2047): the bank's methods from the last sync and
    /// the choice ("" = automatic).
    property var tanFunctions: []
    property string tanChoice: ""
    property string initialTanChoice: ""
    /// ConnectionsUI.swift › „Kunden-ID“ (#3859): only for banks that issue one besides the user ID.
    property string customerID: ""
    property string initialCustomerID: ""
    /// The login was merged into an older one: another try must not change the one that is gone.
    property bool mergedAway: false

    readonly property string kind: connection ? connection.connector : ""
    readonly property var descriptor: connection ? AppModel.descriptor(kind) : null
    readonly property bool isTR: kind === "TradeRepublic"
    readonly property bool isPortal: kind === "AmericanExpress" || kind === "AmazonVisa"
    /// comdirect logins can switch between FinTS and comdirect's own API.
    readonly property bool isComdirect: kind === "Comdirect"
        || (kind === "FinTsGeneric" && ["20041111", "20041133", "20041144", "20041155"].indexOf(connection.bank_code) >= 0)
    /// Consorsbank via FinTS: documents from the Online-Archiv as well (#1024).
    readonly property bool isConsorsbankFinTS: kind === "FinTsGeneric" && connection.bank_code === "76030080"
    /// Scalable Capital: optional web mailbox and broker PDFs (#4543).
    readonly property bool isScalable: kind === "ScalableCapital"
    readonly property bool usesPin: ["VolksbankKasselGoettingen", "Direkt1822", "FinTsGeneric", "Comdirect", "TradeRepublic", "Trading212", "Bunq", "Ibkr", "Easybank", "AlteLeipziger", "VolkswagenBank", "Uberspace", "Ffb", "FordMoney", "OpelDirektbank", "Bhw", "Kontist", "Monefit", "GoAndGrow", "AyvensBank", "BwBankCard", "LbsSued", "Bitpanda"].indexOf(kind) >= 0
    /// ConnectionsUI.swift › ConnectionEditSheet: these portals take a password, not a PIN
    readonly property bool usesPassword: ["Easybank", "AlteLeipziger", "Uberspace", "FordMoney", "OpelDirektbank", "Bhw", "Kontist", "Monefit", "GoAndGrow", "AyvensBank"].indexOf(kind) >= 0
    /// AppModel+Rah.swift › usesRah10 (#460): the secret is the key file's password, the login is fixed.
    readonly property bool isRah10: !!connection && kind === "FinTsGeneric"
        && (AppModel.run(() => AppModel.core("connection_key", { connection_id: connection.id })) || "").endsWith(":rah10")
    /// Global setting keys relevant for this connector.
    readonly property var allKeys: {
        switch (kind) {
        case "VolksbankKasselGoettingen": return ["fints.url.52090000", "fints.product_id", "fints.product_version"]
        case "Direkt1822": return ["fints.url.50050201", "fints.product_id", "fints.product_version"]
        case "FinTsGeneric": return ["fints.url." + connection.bank_code, "fints.product_id", "fints.product_version"]
        case "Comdirect": return ["comdirect.client_id", "comdirect.client_secret"]
        case "PayPal": return ["paypal.client_id", "paypal.client_secret", "paypal.environment"]
        case "Kontist": return ["kontist.client_id", "kontist.client_secret"]
        case "Bunq": return ["bunq.environment"]
        case "BitcoinCore": return ["bitcoin_core.datadir", "bitcoin_core.rpc_url"]
        case "EnableBanking": return ["enablebanking.application_id", "enablebanking.private_key_pem", "enablebanking.redirect_url"]
        default: return []
        }
    }
    // With GiroCrab's own registration built in, it is chosen in Settings, not per bank.
    readonly property var keys: AppModel.fintsBuiltinAvailable ? allKeys.filter(k => k !== "fints.product_id") : allKeys
    /// comdirect via FinTS: the API credentials for the Postbox (#838), shown in its section.
    readonly property var postboxKeys: isComdirect && kind === "FinTsGeneric" ? ["comdirect.client_id", "comdirect.client_secret"] : []
    /// Optional power-user PSD2 credentials (collapsed "Erweitert" section).
    readonly property var advancedKeys: kind === "AmericanExpress"
        ? ["enablebanking.use.amex", "enablebanking.application_id", "enablebanking.private_key_pem", "enablebanking.redirect_url", "enablebanking.aspsp.amex", "enablebanking.country.amex"]
        // Prototype #156: classic NVP API instead of the REST app.
        : kind === "PayPal" ? AppModel.payPalSignatureKeys
        : kind === "AmazonVisa"
        ? ["enablebanking.use.amazonvisa", "enablebanking.application_id", "enablebanking.private_key_pem", "enablebanking.redirect_url", "enablebanking.aspsp.amazonvisa", "enablebanking.country.amazonvisa"]
        : []
    readonly property string sectionTitle: {
        switch (kind) {
        case "VolksbankKasselGoettingen": case "Direkt1822": case "FinTsGeneric": return "FinTS 3.0"
        case "Comdirect": return "comdirect REST-API"
        case "PayPal": return "PayPal REST-App"
        case "Kontist": return "Kontist OAuth2-Client"
        case "Bunq": return "bunq API"
        case "Bitpanda": return "Bitpanda Public API"
        case "Ibkr": return "Interactive Brokers Flex Web Service"
        case "BitcoinCore": return "Bitcoin Core"
        default: return "Enable Banking (PSD2)"
        }
    }

    function edit(c) { connection = c; open() }
    onAboutToShow: load()
    onClosed: { pin = ""; customerID = ""; initialCustomerID = ""; values = ({}); revealed = ({}); capabilitiesCopied = false; capabilitiesCopiedTimer.stop() }
    Timer { id: capabilitiesCopiedTimer; interval: 2000; onTriggered: sheet.capabilitiesCopied = false }

    function setValue(key, v) { const x = Object.assign({}, values); x[key] = v; values = x }
    function toggleReveal(key) {
        const r = Object.assign({}, revealed)
        if (r[key]) delete r[key]
        else {
            // PayPal fields hold this login's set already; the default must not slip in (#1846)
            if (!(values[key] || "") && !isPayPalKey(key))
                setValue(key, key === "enablebanking.private_key_pem" ? AppModel.connectionEnableBankingKey(connection.id) : AppModel.revealSetting(key))
            r[key] = true
        }
        revealed = r
    }
    function load() {
        capabilitiesCopied = false
        capabilitiesCopiedTimer.stop()
        name = connection.display_name
        login = connection.login_name
        pin = ""
        status = AppModel.connectionStatus(connection.id)
        storePin = status ? status.has_pin : false
        postbox = ((isComdirect || isConsorsbankFinTS) && kind === "FinTsGeneric") || isScalable ? AppModel.comdirectPostbox(connection.id) : false
        scalableCostInfo = isScalable ? AppModel.scalableCostInfo(connection.id) : false
        scalableSession = isScalable ? AppModel.scalableWebSessionActive(connection.id) : false
        documentsSupported = AppModel.documentsFetchSupported(connection.id)
        documentsFetch = AppModel.documentsFetchEnabled(connection.id)
        initialDocumentsFetch = documentsFetch
        tanMedium = isFinTs ? AppModel.finTsTanMedium(connection.id) : ""
        initialTanMedium = tanMedium.trim()
        fullHistory = AppModel.pendingFullHistory(connection.id)
        initialFullHistory = fullHistory
        syncSchedule = AutoSync.schedule(connection)
        initialSyncSchedule = syncSchedule
        tanFunctions = isFinTs ? AppModel.finTsTanFunctions(connection.id) : []
        tanChoice = isFinTs ? AppModel.finTsTanChoice(connection.id, tanFunctions) : ""
        initialTanChoice = tanChoice
        customerID = isFinTs ? AppModel.finTsCustomerID(connection.id) : ""
        initialCustomerID = customerID.trim()
        mergedAway = false
        revealed = ({})
        showAdvanced = false
        const v = {}
        if (keys.concat(advancedKeys).some(isEBAppKey)) {
            const app = AppModel.connectionEnableBankingApp(connection.id)
            const pem = AppModel.connectionEnableBankingKey(connection.id)
            loadedEBApp = { id: app ? app.application_id : "", pem: pem }
            v["enablebanking.application_id"] = loadedEBApp.id
            v["enablebanking.private_key_pem"] = pem
        }
        if (kind === "PayPal") Object.assign(v, AppModel.payPalCredentials(connection.id))
        for (const key of keys.concat(advancedKeys, postboxKeys)) {
            if (isEBAppKey(key) || isPayPalKey(key)) continue
            const e = AppModel.settingEntry(key)
            v[key] = e && e.is_secret ? AppModel.revealSetting(key) : (e ? e.value : AppModel.revealSetting(key))
        }
        values = v
        initialValues = JSON.stringify(v)
    }
    /// ConnectionsUI.swift › saveFullHistoryIfChanged: before anything that fetches, the next sync
    /// must reach back as chosen (#1043). `force`: a fetch starts right away, so the shown period is
    /// stored even when it is the one loaded: a full sync that finished while the sheet was open
    /// has deleted the stored one.
    function saveFullHistoryIfChanged(force) {
        if (!force && fullHistory === initialFullHistory) return true
        if (!AppModel.setFullHistory(connection.id, fullHistory)) return false
        initialFullHistory = fullHistory
        return true
    }
    /// ConnectionsUI.swift › saveTanChoiceIfChanged (#2047): if the TAN method is not stored, the
    /// draft stays and „Speichern & abrufen“ does not fetch with the previous one. It goes before
    /// everything else, so a failed write leaves the rest (also the period) unchanged.
    function saveTanChoiceIfChanged() {
        if (!isFinTs || tanChoice === initialTanChoice) return true
        if (!AppModel.setFinTsTanChoice(connection.id, tanChoice)) return false
        initialTanChoice = tanChoice
        return true
    }
    /// False when the period of the next fetch, the TAN method or the document retrieval was not
    /// stored (the error is shown, nothing else saved): „Speichern & abrufen“ must not fetch with
    /// the previous switch.
    /// After a merge this login is gone: when a later step fails, the sheet closes. Another try could
    /// store the draft for whatever login has the name typed by then.
    function save() {
        const stored = saveSteps()
        if (!stored && mergedAway) close()
        return stored
    }
    function saveSteps() {
        if (!saveTanChoiceIfChanged()) return false
        if (!saveFullHistoryIfChanged(false)) return false
        // stored for this login only: if a changed login name merges it into an older one, the core
        // drops the device name on purpose (it may belong to another person)
        if (isFinTs && tanMedium.trim() !== initialTanMedium) {
            if (!AppModel.setFinTsTanMedium(connection.id, tanMedium.trim())) return false
            initialTanMedium = tanMedium.trim()
        }
        if (documentsSupported && documentsFetch !== initialDocumentsFetch) {
            if (!AppModel.setDocumentsFetch(connection.id, documentsFetch)) return false
            initialDocumentsFetch = documentsFetch
        }
        if (syncSchedule !== initialSyncSchedule) {
            AppModel.saveSetting(AutoSync.scheduleKey(connection.id), String(syncSchedule))
            initialSyncSchedule = syncSchedule
        }
        const l = isTR ? AppModel.core("normalize_phone_number", { input: login }) : login.trim()
        // Advanzia: another login is another profile with its own session (AdvanziaConnectionSettingsState.save)
        if (kind === "Advanzia" && l !== connection.login_name) AppModel.forgetWebCookies(connection.id)
        // nothing below may be stored for a login name the vault did not take
        if (!mergedAway) {
            if (!AppModel.updateConnection(connection.id, name, l)) return false
            mergedAway = AppModel.connectionExists(connection.id) === false
        }
        // a secret the vault did not take: the sheet stays open with the draft for another try
        if (usesPin) {
            if (!storePin && !AppModel.setConnectionPin(connection.id, null)) return false
            if (storePin && pin !== "" && !AppModel.setConnectionPin(connection.id, pin)) return false
        }
        if (!saveSettings(keys.concat(advancedKeys, postboxKeys))) return false
        // an untouched field must not overwrite what the login it was merged into has
        if (isFinTs && customerID.trim() !== initialCustomerID) {
            if (!AppModel.setFinTsCustomerID(connection, l, customerID)) return false
            initialCustomerID = customerID.trim()
        }
        if (keys.concat(advancedKeys).some(isEBAppKey)) {
            const id = (values["enablebanking.application_id"] || "").trim()
            const pem = (values["enablebanking.private_key_pem"] || "").trim()
            if (id !== loadedEBApp.id.trim() || pem !== loadedEBApp.pem.trim())
                AppModel.setConnectionEnableBankingApp(connection.id, id, pem)
        }
        pin = ""
        // the sheet can stay open: what was saved is the new "unchanged"
        initialValues = JSON.stringify(values)
        return true
    }
    /// PayPal REST app / API signature: shown and saved for this login only (#1846).
    function isPayPalKey(key) { return kind === "PayPal" && AppModel.payPalCredentialKeys.indexOf(key) >= 0 }
    /// False when the PayPal set or a setting was not stored: the draft stays unsaved.
    function saveSettings(list) {
        const loaded = JSON.parse(initialValues)
        if (list.some(isPayPalKey) && AppModel.payPalCredentialKeys.some(k => (values[k] || "") !== (loaded[k] || ""))
            && !AppModel.savePayPalCredentials(values, connection.id)) return false
        for (const key of list) {
            if (isEBAppKey(key) || isPayPalKey(key)) continue
            const e = AppModel.settingEntry(key)
            const v = values[key] || ""
            const current = e && e.is_secret ? AppModel.revealSetting(key) : (e ? e.value : "")
            if (v !== current && !AppModel.saveSetting(key, v)) return false
        }
        return true
    }
    /// ConnectionsUI.swift › saveAll(thenSync:): the login's settings and the account selection,
    /// saved together; a fetch only starts after the selection is stored (a switched-off
    /// account must not be fetched).
    function saveAll(thenSync) {
        if (!saveTanChoiceIfChanged()) return
        if (thenSync && !saveFullHistoryIfChanged(true)) return
        if (!save()) return
        const id = connection.id
        selection.saveIfChanged((ok, message) => {
            if (ok) {
                const c = AppModel.connections.find(x => x.id === id)
                if (thenSync && c) AppModel.requestFullSync(c)
            } else {
                AppModel.errorTitle = qsTr("Kontenauswahl nicht gespeichert")
                AppModel.errorMessage = message
            }
        })
        close()
    }
    function current() { return AppModel.connections.find(c => c.id === connection.id) || connection }
    /// The other save-and-go actions (log in, Postbox, reconnect, import): like `saveAll`, the
    /// action starts only once the account selection is stored, never with the old one.
    /// `fetches`: the action starts a fetch, so the shown period is stored even when unchanged
    /// (like `saveAll(true)`); the statement import fetches nothing and passes false.
    function saveThen(action, fetches) {
        if (!saveTanChoiceIfChanged()) return
        if (fetches && !saveFullHistoryIfChanged(true)) return
        if (!save()) return
        const id = connection.id
        const fallback = current()
        selection.saveIfChanged((ok, message) => {
            // after the sheet has closed, as before (the action may open another sheet)
            if (ok) Qt.callLater(() => action(AppModel.connections.find(x => x.id === id) || fallback))
            else {
                AppModel.errorTitle = qsTr("Kontenauswahl nicht gespeichert")
                AppModel.errorMessage = message
            }
        })
        close()
    }

    /// PSD2 consent (PSD2Consent.swift): end date and stage.
    readonly property var consentEnd: status && status.consent_valid_until ? new Date(status.consent_valid_until) : null
    readonly property int consentDaysLeft: consentEnd ? Math.floor((consentEnd - new Date()) / 86400000) : 0
    readonly property string consentStage: !consentEnd || isNaN(consentEnd) ? "none" : consentEnd <= new Date() ? "expired" : consentDaysLeft < 14 ? "expiringSoon" : "valid"

    /// DisclosureGroup „Erweitert: …“: a button, so Tab reaches it and Space opens it, with a focus frame.
    component AdvancedDisclosure: ToolButton {
        id: disclosure
        Layout.fillWidth: true
        Accessible.name: text
        onClicked: sheet.showAdvanced = !sheet.showAdvanced
        contentItem: RowLayout {
            spacing: 6
            SFIcon { symbol: sheet.showAdvanced ? "chevron.down" : "chevron.right"; size: 10; color: Theme.secondary }
            Text { text: disclosure.text; font.pixelSize: Theme.body; color: Theme.text; Layout.fillWidth: true; wrapMode: Text.WordWrap }
        }
        background: Rectangle { radius: 4; color: "transparent"
                                border.width: disclosure.visualFocus ? 2 : 0; border.color: Theme.accent }
    }

    FileDialog {
        id: pemDialog
        title: qsTr("PEM-Datei wählen …")
        currentFolder: StandardPaths.writableLocation(StandardPaths.DownloadLocation)
        nameFilters: [qsTr("Privater Schlüssel (*.pem *.key *.txt)"), qsTr("Alle Dateien (*)")]
        onAccepted: {
            // Key and application ID belong together: the downloaded file is named after the ID.
            try {
                const k = AppModel.readEnableBankingKeyFile(selectedFile)
                sheet.setValue("enablebanking.private_key_pem", k.pem)
                const r = Object.assign({}, sheet.revealed); r["enablebanking.private_key_pem"] = true; sheet.revealed = r
                if (k.applicationID) sheet.setValue("enablebanking.application_id", k.applicationID)
            } catch (e) { AppModel.toast = e.message }
        }
    }
    ConfirmDialog {
        id: confirmSwitch
        destructive: false
        heading: qsTr("Abrufweg umstellen?")
        message: sheet.kind === "Comdirect"
            ? qsTr("GiroCrab ruft comdirect danach per FinTS ab. Die Bankleitzahl kommt aus der IBAN Ihrer Konten. Beim ersten Abruf werden PIN und Freigabe in der App erneut abgefragt. Er holt auch ältere Umsätze und kann länger dauern. Für Umsätze, die mehr als 90 Tage zurückliegen, verlangt die Bank meist eine TAN.")
            : qsTr("GiroCrab ruft comdirect danach über die Schnittstelle der Bank ab. Dafür sind Client-ID und Client-Secret nötig.")
        actionTitle: qsTr("Umstellen")
        onConfirmed: { const id = sheet.connection.id; if (AppModel.switchComdirectAccess(id)) sheet.close() }
    }
    // ConnectionsUI.swift › „Dokumente neu einsortieren?“
    property bool resorting: false
    ConfirmDialog {
        id: confirmResort
        destructive: false
        heading: qsTr("Dokumente neu einsortieren?")
        message: qsTr("GiroCrab prüft die vorhandenen Belege dieses Bankzugangs erneut. Dabei können sich Dokumenttypen und manuell gewählte Ablagekonten ändern. Bestehende Buchungsverknüpfungen bleiben erhalten. Offene Belege können eine neue Verknüpfung erhalten, auch wenn Sie diese zuvor gelöst haben.")
        actionTitle: qsTr("Neu einsortieren")
        onConfirmed: {
            sheet.resorting = true
            AppModel.resortPortalDocuments(sheet.connection.id, () => sheet.resorting = false)
        }
    }
    ConfirmDialog {
        id: confirmClear
        /// "portal" (web-portal cookies) or "tradeRepublic" (stored session + browser cookies).
        property string kind: "tradeRepublic"
        // AdvanziaConnectionFields: „Lokale Sitzung löschen?“
        heading: sheet.kind === "Advanzia" ? qsTr("Lokale Sitzung löschen?") : qsTr("Sitzung löschen?")
        message: sheet.kind === "Advanzia" ? qsTr("Beim nächsten Abruf ist eine neue Anmeldung mit dem gewählten Freigabeverfahren erforderlich.")
                                           : qsTr("Beim nächsten Abruf müssen Sie sich erneut anmelden und die Anmeldung in der App Ihrer Bank bestätigen.")
        actionTitle: qsTr("Sitzung löschen")
        onConfirmed: {
            if (kind === "portal") { AppModel.clearPortalSession(sheet.kind, sheet.connection.id); return }
            AppModel.clearSession(sheet.connection.id)
            AppModel.clearTradeRepublicWebData(false, sheet.connection.id)
            sheet.status = AppModel.connectionStatus(sheet.connection.id)
        }
    }
    ConfirmDialog {
        id: confirmRebuild
        heading: qsTr("Historie neu aufbauen?")
        message: qsTr("Die folgenden Abrufe holen Buchungen, Wertpapieraktivitäten und noch fehlende Dokumente nach. Das kann einige Abrufe dauern.")
        actionTitle: qsTr("Neu aufbauen")
        onConfirmed: AppModel.resetTradeRepublicHistory(sheet.connection.id)
    }
    FileDialog {
        id: statementDialog
        title: qsTr("CSV- oder PDF-Kontoauszug importieren …")
        nameFilters: [qsTr("Kontoauszüge (*.csv *.txt *.pdf)"), qsTr("Alle Dateien (*)")]
        currentFolder: StandardPaths.writableLocation(StandardPaths.DownloadLocation)
        onAccepted: { const file = selectedFile; sheet.saveThen(c => AppModel.importStatement(c, file), false) }
    }
    // Finpension export (#975): CSV, JSON or plain text, like the Mac's file importer
    FileDialog {
        id: finpensionDialog
        title: qsTr("Finpension-Export importieren …")
        nameFilters: [qsTr("Finpension-Export (*.csv *.json *.txt)"), qsTr("Alle Dateien (*)")]
        currentFolder: StandardPaths.writableLocation(StandardPaths.DownloadLocation)
        onAccepted: { const file = selectedFile; sheet.saveThen(c => AppModel.importFinpension(c, file), false) }
    }

    ColumnLayout {
        width: sheet.availableWidth
        spacing: 12
        RowLayout {
            Layout.fillWidth: true
            spacing: 10
            SymbolTile { symbol: sheet.connection ? sheet.connection.sf_symbol : ""; size: 34; tint: Theme.accent }
            ColumnLayout { spacing: 2; Layout.fillWidth: true
                Text { text: sheet.connection ? sheet.connection.display_name : ""; font.pixelSize: Theme.body + 1; font.weight: Font.DemiBold; color: Theme.text
                       Layout.fillWidth: true; wrapMode: Text.Wrap; Sensitive {} }
                Text { text: sheet.descriptor ? sheet.descriptor.protocol : ""; font.pixelSize: Theme.caption; color: Theme.secondary } }
        }
        Rectangle { Layout.fillWidth: true; height: 1; color: Theme.border }
        ScrollView {
            ScrollBar.vertical: ScrollViewBar {}
            id: scroll
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(form.implicitHeight, 600, sheet.maxBodyHeight - 150)
            contentWidth: availableWidth
            clip: true
            ColumnLayout {
                id: form
                width: scroll.availableWidth
                spacing: 16
                SettingsFormSection {
                    title: qsTr("Zugang")
                    SettingsFormRow { label: qsTr("Anzeigename")
                        TextField { text: sheet.name; onTextEdited: sheet.name = text; Layout.fillWidth: true; Layout.preferredWidth: 300; Sensitive {} } }
                    // why a new name may not show in the sidebar (#1467)
                    Text {
                        readonly property int ownLabels: sheet.connection ? AppModel.accountsWithOwnBankLabel(sheet.connection.id) : 0
                        visible: ownLabels > 0
                        Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                        text: ownLabels === 1 ? qsTr("Ein Konto dieses Zugangs zeigt in der Seitenleiste einen eigenen Banknamen oder keinen (Kontoeinstellungen).")
                            : qsTr("%1 Konten dieses Zugangs zeigen in der Seitenleiste einen eigenen Banknamen oder keinen (Kontoeinstellungen).").arg(ownLabels)
                    }
                    SettingsFormRow { label: sheet.descriptor ? sheet.descriptor.login_label : qsTr("Benutzerkennung")
                        TextField { text: sheet.login; onTextEdited: sheet.login = text; enabled: !sheet.isRah10; Layout.fillWidth: true; Layout.preferredWidth: 300; Sensitive {} } }
                    SettingsFormRow { visible: sheet.isTR && sheet.login !== ""; label: qsTr("Gespeichert als"); personal: true
                              value: sheet.isTR && sheet.login !== "" ? AppModel.core("normalize_phone_number", { input: sheet.login }) : "" }
                    SettingsFormRow {
                        readonly property string blz: !sheet.connection ? "" : sheet.connection.bank_code !== "" ? sheet.connection.bank_code : (sheet.descriptor ? sheet.descriptor.bank_code : "")
                        visible: blz !== "" && sheet.isFinTs; label: qsTr("BLZ"); value: blz
                    }
                    CheckBox {
                        visible: sheet.usesPin
                        text: sheet.isRah10 ? qsTr("Passwort im Tresor speichern") : (sheet.kind === "Bunq" || sheet.kind === "Bitpanda") ? qsTr("API-Schlüssel im Tresor speichern") : sheet.kind === "Ibkr" ? qsTr("Flex-Query-ID im Tresor speichern") : sheet.kind === "Bhw" ? qsTr("Anmeldedaten im Tresor speichern") : sheet.kind === "Trading212" ? qsTr("API-Secret im Tresor speichern") : sheet.usesPassword ? qsTr("Passwort im Tresor speichern") : qsTr("PIN im Tresor speichern")
                        checked: sheet.storePin
                        onToggled: sheet.storePin = checked
                    }
                    TextField {
                        visible: sheet.usesPin && sheet.storePin
                        Layout.fillWidth: true
                        echoMode: TextInput.Password
                        text: sheet.pin; onTextEdited: sheet.pin = text
                        placeholderText: sheet.isRah10 ? qsTr("Passwort der Schlüsseldatei (leer = unverändert)") : sheet.kind === "Trading212" ? qsTr("API-Secret") : sheet.kind === "Bhw" ? (sheet.status && sheet.status.has_pin ? qsTr("Gespeicherte Anmeldedaten (leer = unverändert)") : qsTr("Vorname;TT.MM.JJJJ;PLZ")) : sheet.status && sheet.status.has_pin ? qsTr("Gespeicherte PIN (leer = unverändert)") : (sheet.kind === "Ibkr" ? qsTr("Flex-Query-ID") : sheet.kind === "Bitpanda" ? qsTr("API-Schlüssel") : sheet.usesPassword ? qsTr("Passwort") : qsTr("PIN"))
                    }
                    // a key file brings its own customer ID
                    SettingsFormRow { visible: sheet.isFinTs && !sheet.isRah10; label: qsTr("Kunden-ID")
                        TextField { text: sheet.customerID; onTextEdited: sheet.customerID = text; placeholderText: qsTr("Optional"); Accessible.name: qsTr("Kunden-ID")
                                    Layout.fillWidth: true; Layout.preferredWidth: 300; Sensitive { when: parent.text !== "" } } }
                    // ConnectionsUI.swift › „TAN-Verfahren“ (#2047): the bank's methods are known after
                    // the first sync; a key file login has no TAN.
                    SettingsFormRow {
                        visible: sheet.isFinTs && !sheet.isRah10
                        label: qsTr("TAN-Verfahren")
                        AppComboBox {
                            readonly property var options: [{ code: "", name: qsTr("Automatisch") }].concat(sheet.tanFunctions)
                            Layout.fillWidth: true; Layout.preferredWidth: 300
                            Accessible.name: qsTr("TAN-Verfahren")
                            model: options
                            textRole: "name"; valueRole: "code"
                            currentIndex: Math.max(0, options.findIndex(f => f.code === sheet.tanChoice))
                            enabled: sheet.tanFunctions.length > 0
                            onActivated: sheet.tanChoice = currentValue
                            ToolTip.visible: hovered; ToolTip.delay: 600
                            ToolTip.text: qsTr("Automatisch: GiroCrab wählt das Verfahren. Ein gewähltes Verfahren gilt, solange die Bank es anbietet.")
                        }
                    }
                    Text {
                        visible: sheet.isFinTs && !sheet.isRah10 && sheet.tanFunctions.length === 0
                        Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                        text: sheet.connection && sheet.connection.last_sync_unix !== null
                            ? qsTr("Keine wählbaren Verfahren bekannt. Der nächste Abruf aktualisiert die Liste.")
                            : qsTr("Nach dem ersten Abruf wählbar.")
                    }
                    SettingsFormRow { visible: sheet.isFinTs && !sheet.isRah10; label: qsTr("TAN-Medium")
                        TextField { text: sheet.tanMedium; onTextEdited: sheet.tanMedium = text; placeholderText: qsTr("Optional"); Accessible.name: qsTr("TAN-Medium")
                                    Layout.fillWidth: true; Layout.preferredWidth: 300; Sensitive { when: parent.text !== "" } } }   // may name its owner
                    // #954: only for banks that deliver documents; applied with „Speichern“
                    CheckBox {
                        visible: sheet.documentsSupported
                        text: qsTr("Dokumente abrufen")
                        checked: sheet.documentsFetch
                        onToggled: sheet.documentsFetch = checked
                        ToolTip.visible: hovered; ToolTip.delay: 600
                        ToolTip.text: qsTr("Belege, Kontoauszüge und Postbox-Dokumente werden bei jedem Abruf geladen. Aus: keine neuen Dokumente, bereits gespeicherte bleiben. Beim Einschalten lädt der nächste Abruf fehlende Dokumente nach.")
                    }
                }
                SettingsFormSection {
                    visible: sheet.keys.length > 0
                    title: sheet.sectionTitle
                    Repeater { model: sheet.keys; KeyField { required property string modelData; key: modelData } }
                }
                // ConnectionsUI.swift › Section „Abruf“: not for portals and file imports
                SettingsFormSection {
                    visible: sheet.connection !== null && AutoSync.supports(sheet.connection)
                    title: qsTr("Abruf")
                    SettingsFormRow {
                        label: qsTr("Abrufintervall")
                        AppComboBox {
                            // a value set elsewhere stays selectable
                            readonly property var options: AutoSync.scheduleOptions.indexOf(sheet.syncSchedule) >= 0
                                ? AutoSync.scheduleOptions : AutoSync.scheduleOptions.concat([sheet.syncSchedule])
                            Layout.preferredWidth: 200 * Theme.textScale
                            model: options.map(h => ({ id: h, title: AutoSync.label(h) }))
                            textRole: "title"; valueRole: "id"
                            currentIndex: options.indexOf(sheet.syncSchedule)
                            onActivated: sheet.syncSchedule = currentValue
                        }
                    }
                }
                // Prototype #156: classic NVP API (API signature) instead of the REST app.
                SettingsFormSection {
                    visible: sheet.kind === "PayPal"
                    AdvancedDisclosure { text: qsTr("Erweitert: API-Signatur (klassische NVP-API)") }
                    Text { visible: sheet.showAdvanced; Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                           text: qsTr("Ist die API-Signatur gesetzt, ruft GiroCrab per API-Benutzername, API-Passwort und Signatur ab; Client-ID und Secret werden dann nicht gebraucht.") }
                    Repeater { model: sheet.showAdvanced ? sheet.advancedKeys : []; KeyField { required property string modelData; key: modelData } }
                }
                // Finpension (#975): no interface, the export file is imported here
                SettingsFormSection {
                    visible: sheet.kind === "Finpension"
                    Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                           text: qsTr("Finpension hat keine Schnittstelle: Laden Sie in Ihrem Finpension-Konto den Export (CSV oder JSON) mit Positionen und Cash-Buchungen herunter und lesen Sie ihn hier ein. Säule 3a, Freizügigkeit und 1e werden gleich behandelt. Es gibt keine Anmeldung und keinen Netzwerkzugriff.") }
                    Button { text: qsTr("Finpension-Export importieren …"); icon.name: SF.icon("doc.badge.plus"); icon.color: palette.buttonText; highlighted: true
                             onClicked: finpensionDialog.open() }
                }
                SettingsFormSection {
                    visible: sheet.isPortal
                    title: qsTr("Direkt-Login (Web-Session)")
                    Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                           text: qsTr("Melden Sie sich im Browser-Fenster mit Ihrem normalen Benutzernamen, Passwort und 2FA an. GiroCrab liest die Umsätze direkt aus dem Portal – es sind keine API-Schlüssel nötig. Die Sitzung bleibt für spätere Abrufe erhalten.") }
                    Button { text: qsTr("Anmelden && Abrufen"); highlighted: true
                             onClicked: sheet.saveThen(c => { AppModel.webLoginConnection = c }, true) }
                    IconButton { symbol: "doc.badge.plus"; text: qsTr("CSV- oder PDF-Kontoauszug importieren …"); tint: Theme.accent
                                 onClicked: statementDialog.open() }
                    Button { text: qsTr("Web-Sitzung (Cookies) löschen …"); palette.buttonText: Theme.negative
                             onClicked: { confirmClear.kind = "portal"; confirmClear.open() } }
                }
                // Browser-only portal: sign in, and remove its session cookies like for the cards above.
                SettingsFormSection {
                    visible: sheet.kind === "SchwaebischHall"
                    title: qsTr("Direkt-Login (Web-Session)")
                    Button { text: qsTr("Anmelden && Abrufen"); highlighted: true
                             onClicked: sheet.saveThen(c => { AppModel.webLoginConnection = c }, true) }
                    Button { text: qsTr("Web-Sitzung (Cookies) löschen …"); palette.buttonText: Theme.negative
                             onClicked: { confirmClear.kind = "portal"; confirmClear.open() } }
                }
                // AdvanziaConnectionFields (#935) without the saved password and release method: on
                // Linux the user signs in and confirms in the browser window, nothing is filled in.
                SettingsFormSection {
                    visible: sheet.kind === "Advanzia"
                    title: qsTr("Advanzia-Anmeldung")
                    footer: qsTr("Melden Sie sich im Browser-Fenster bei Advanzia an und bestätigen Sie die Freigabe per SMS-Code oder in der Advanzia-App. GiroCrab speichert kein Passwort und trägt nichts ein; danach werden die Umsätze automatisch übernommen.")
                    Button { text: qsTr("Anmelden && Abrufen"); highlighted: true
                             onClicked: sheet.saveThen(c => { AppModel.webLoginConnection = c }, true) }
                    Button { text: qsTr("Web-Sitzung löschen …"); palette.buttonText: Theme.negative
                             onClicked: { confirmClear.kind = "portal"; confirmClear.open() } }
                }
                SettingsFormSection {
                    visible: sheet.isPortal
                    AdvancedDisclosure { text: qsTr("Erweitert: Eigene PSD2/Enable-Banking API (Optional)") }
                    Text { visible: sheet.showAdvanced; Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                           text: qsTr("Nur für Power-User: Mit eigener Application-ID und PEM-Schlüssel nutzt GiroCrab statt des Web-Logins die PSD2-Schnittstelle von Enable Banking.") }
                    Repeater { model: sheet.showAdvanced ? sheet.advancedKeys : []; KeyField { required property string modelData; key: modelData } }
                }
                SettingsFormSection {
                    visible: sheet.isComdirect
                    title: qsTr("Abrufweg")
                    footer: qsTr("Konten, Kategorien und Notizen bleiben erhalten. Beim nächsten Abruf ordnet GiroCrab Konten und Buchungen dem neuen Weg zu.")
                    SettingsFormRow { label: qsTr("Abrufweg")
                                      value: sheet.kind === "Comdirect" ? qsTr("Schnittstelle der Bank") : qsTr("Online-Banking (FinTS)") }
                    Button { text: sheet.kind === "Comdirect" ? qsTr("Auf FinTS umstellen …") : qsTr("Auf die Schnittstelle der Bank umstellen …")
                             enabled: AppModel.syncingConnectionID === null
                             onClicked: confirmSwitch.open() }
                }
                SettingsFormSection {
                    visible: sheet.isComdirect && sheet.kind === "FinTsGeneric"
                    title: qsTr("Postbox")
                    footer: qsTr("Kontoauszüge, Finanzreport und Wertpapierabrechnungen aus der comdirect-Postbox, höchstens einmal pro Woche beim Abruf. Dafür sind Client-ID und Client-Secret der comdirect-API nötig und eine eigene Freigabe in der photoTAN-App. Wertpapierdokumente kommen ans Depot, die übrigen auf das erste Girokonto. Über das Kontextmenü in „Belege & Postbox“ lässt sich ein Dokument einem anderen Konto zuordnen.")
                    Repeater { model: sheet.postboxKeys; KeyField { required property string modelData; key: modelData } }
                    CheckBox {
                        text: qsTr("Postbox über die Schnittstelle der Bank abrufen")
                        checked: sheet.postbox
                        enabled: !sheet.documentsBlocked
                        onToggled: {
                            // the switch needs the credentials stored
                            if (checked) sheet.saveSettings(sheet.postboxKeys)
                            AppModel.setComdirectPostbox(sheet.connection.id, checked)
                            sheet.postbox = AppModel.comdirectPostbox(sheet.connection.id)
                            checked = Qt.binding(() => sheet.postbox)
                        }
                    }
                    RowLayout {
                        visible: sheet.documentsBlocked
                        Layout.fillWidth: true
                        spacing: 4
                        SFIcon { symbol: "info.circle"; size: 11; color: Theme.secondary; Layout.alignment: Qt.AlignTop }
                        Text { text: qsTr("Wird nicht abgerufen, solange „Dokumente abrufen“ oben ausgeschaltet ist.")
                               font.pixelSize: Theme.caption; color: Theme.secondary; wrapMode: Text.WordWrap; Layout.fillWidth: true }
                    }
                    Button {
                        visible: sheet.postbox
                        text: qsTr("Postbox jetzt abrufen")
                        enabled: AppModel.syncingConnectionID === null && !sheet.documentsBlocked
                        onClicked: sheet.saveThen(c => AppModel.fetchComdirectPostbox(c), true)
                    }
                }
                // Consorsbank via FinTS: documents from the Online-Archiv as well (#1024)
                SettingsFormSection {
                    visible: sheet.isConsorsbankFinTS
                    title: qsTr("Online-Archiv")
                    footer: qsTr("Kontoauszüge, Abrechnungen, Depotauszüge und Steuerdokumente aus dem Online-Archiv der Consorsbank, höchstens einmal pro Woche beim Abruf. GiroCrab meldet sich dafür mit Kontonummer und PIN dieses Zugangs im Online-Banking an, die Anmeldung geben Sie in der Consorsbank App frei. Die Schnittstelle ist inoffiziell. Gespeicherte Dokumente werden nicht erneut geladen, denn jeder Abruf markiert ein Dokument bei der Bank als gelesen.")
                    CheckBox {
                        text: qsTr("Online-Archiv abrufen")
                        checked: sheet.postbox
                        enabled: !sheet.documentsBlocked
                        onToggled: {
                            AppModel.setComdirectPostbox(sheet.connection.id, checked)
                            sheet.postbox = AppModel.comdirectPostbox(sheet.connection.id)
                            checked = Qt.binding(() => sheet.postbox)
                        }
                    }
                    RowLayout {
                        visible: sheet.documentsBlocked
                        Layout.fillWidth: true
                        spacing: 4
                        SFIcon { symbol: "info.circle"; size: 11; color: Theme.secondary; Layout.alignment: Qt.AlignTop }
                        Text { text: qsTr("Wird nicht abgerufen, solange „Dokumente abrufen“ oben ausgeschaltet ist.")
                               font.pixelSize: Theme.caption; color: Theme.secondary; wrapMode: Text.WordWrap; Layout.fillWidth: true }
                    }
                    Button {
                        visible: sheet.postbox
                        text: qsTr("Online-Archiv jetzt abrufen")
                        icon.name: SF.icon("tray.and.arrow.down")
                        enabled: AppModel.syncingConnectionID === null && !sheet.documentsBlocked
                        onClicked: sheet.saveThen(c => AppModel.fetchComdirectPostbox(c), true)
                    }
                }
                // ConnectionsUI.swift › Section „Postfach“ (Scalable Capital, #4543): web mailbox and
                // broker PDFs; signing in happens in the browser window (ScalableWebLoginFlow.qml)
                SettingsFormSection {
                    id: scalablePostbox
                    visible: sheet.isScalable
                    title: qsTr("Postfach")
                    footer: qsTr("Kontoauszüge, Depotauszüge, Wertpapierabrechnungen und Steuerdokumente aus dem Scalable-Web-Postfach für das neue Scalable-Depot. Nach der Anmeldung und Freigabe im Browser-Fenster schließt es sich automatisch und GiroCrab lädt neue Dokumente im Hintergrund. Die Web-Sitzung bleibt verschlüsselt im Tresor gespeichert, bis Scalable sie bei einem Abruf ablehnt oder Sie sie löschen. Die Schnittstelle ist inoffiziell.")
                    /// The Postfach buttons start a fetch: not while one runs, the demo or a blocked document retrieval.
                    readonly property bool canFetch: AppModel.syncingConnectionID === null && AppModel.webLoginConnection === null
                        && AppModel.syncBatchTotal <= 1 && !AppModel.isDemo && !sheet.documentsBlocked
                    CheckBox {
                        text: qsTr("Postfach abrufen")
                        checked: sheet.postbox
                        enabled: !sheet.documentsBlocked
                        onToggled: {
                            AppModel.setComdirectPostbox(sheet.connection.id, checked)
                            sheet.postbox = AppModel.comdirectPostbox(sheet.connection.id)
                            // switching it off drops the stored web session in the core
                            sheet.scalableSession = AppModel.scalableWebSessionActive(sheet.connection.id)
                            checked = Qt.binding(() => sheet.postbox)
                        }
                    }
                    RowLayout {
                        visible: sheet.documentsBlocked
                        Layout.fillWidth: true
                        spacing: 4
                        SFIcon { symbol: "info.circle"; size: 11; color: Theme.secondary; Layout.alignment: Qt.AlignTop }
                        Text { text: qsTr("Wird nicht abgerufen, solange „Dokumente abrufen“ oben ausgeschaltet ist.")
                               font.pixelSize: Theme.caption; color: Theme.secondary; wrapMode: Text.WordWrap; Layout.fillWidth: true }
                    }
                    CheckBox {
                        visible: sheet.postbox
                        text: qsTr("Order-Kosteninformationen (Ex-ante) mit abrufen")
                        checked: sheet.scalableCostInfo
                        enabled: !sheet.documentsBlocked
                        onToggled: {
                            AppModel.setScalableCostInfo(sheet.connection.id, checked)
                            sheet.scalableCostInfo = AppModel.scalableCostInfo(sheet.connection.id)
                            checked = Qt.binding(() => sheet.scalableCostInfo)
                        }
                    }
                    SettingsFormRow {
                        visible: sheet.postbox
                        label: qsTr("Sitzung")
                        value: sheet.scalableSession ? qsTr("gespeichert") : qsTr("nicht angemeldet")
                    }
                    IconButton {
                        visible: sheet.postbox && sheet.scalableSession
                        symbol: "tray.and.arrow.down"; text: qsTr("Postfach jetzt abrufen"); tint: Theme.accent
                        enabled: scalablePostbox.canFetch
                        onClicked: sheet.saveThen(c => AppModel.fetchScalablePostbox(c, false), true)
                    }
                    IconButton {
                        visible: sheet.postbox
                        symbol: sheet.scalableSession ? "safari" : "tray.and.arrow.down"; tint: Theme.accent
                        text: sheet.scalableSession ? qsTr("Im Browser-Fenster neu anmelden …") : qsTr("Postfach im Browser-Fenster abrufen …")
                        enabled: scalablePostbox.canFetch
                        onClicked: sheet.saveThen(c => AppModel.fetchScalablePostbox(c, true), true)
                    }
                    Button {
                        visible: sheet.postbox && sheet.scalableSession
                        text: qsTr("Web-Sitzung löschen"); palette.buttonText: Theme.negative
                        onClicked: {
                            AppModel.clearScalableWebSession(sheet.connection.id)
                            sheet.scalableSession = AppModel.scalableWebSessionActive(sheet.connection.id)
                        }
                    }
                }
                // ConnectionsUI.swift › Section "Umsätze" (#1043)
                SettingsFormSection {
                    title: qsTr("Umsätze")
                    footer: qsTr("Ein Zeitraum holt beim nächsten Abruf alle Umsätze daraus, auch für Konten, die schon Umsätze haben. Vorhandene Umsätze werden nicht doppelt angelegt. Für mehr als 90 Tage verlangen viele Banken eine TAN.")
                    SettingsFormRow {
                        label: qsTr("Beim nächsten Abruf")
                        AppComboBox {
                            readonly property var options: [{ id: "", title: qsTr("Ab dem neuesten Umsatz") }].concat(AppModel.historyOptionsWith(sheet.fullHistory))
                            Layout.preferredWidth: 220 * Theme.textScale
                            model: options
                            textRole: "title"; valueRole: "id"
                            currentIndex: options.findIndex(o => o.id === sheet.fullHistory)
                            onActivated: sheet.fullHistory = currentValue
                        }
                    }
                }
                SettingsFormSection {
                    title: qsTr("Kontenauswahl")
                    // saved by the sheet's own Speichern, so there is a single place to confirm (#720)
                    AccountSelectionList { id: selection; connection: sheet.visible ? sheet.connection : null; showsSaveButton: false }
                }
                SettingsFormSection {
                    title: qsTr("Status")
                    SettingsFormRow { visible: sheet.status !== null; label: qsTr("Konten"); value: sheet.status ? String(sheet.status.account_count) : "" }
                    SettingsFormRow { visible: sheet.status !== null; label: qsTr("Buchungen"); value: sheet.status ? String(sheet.status.booking_count) : "" }
                    // PSD2 consent: end date, warning before expiry, accounts without access, "Neu verbinden …".
                    SettingsFormRow {
                        visible: sheet.kind === "EnableBanking" && sheet.status !== null
                        label: qsTr("Zustimmung")
                        Text {
                            text: sheet.consentStage === "none" ? qsTr("keine Zustimmung gespeichert")
                                : qsTr("gültig bis %1").arg(sheet.consentEnd.toLocaleDateString(Fmt.locale, Fmt.pattern("d. MMM yyyy")))
                            font.pixelSize: Theme.callout + 1; color: sheet.consentStage === "none" ? Theme.secondary : Theme.text
                        }
                        SFIcon { visible: sheet.consentStage === "expired" || sheet.consentStage === "expiringSoon"; symbol: "exclamationmark.triangle"; size: 12
                                 color: sheet.consentStage === "expired" ? Theme.negative : Theme.warning }
                        Text {
                            visible: sheet.consentStage === "expired" || sheet.consentStage === "expiringSoon"
                            text: sheet.consentStage === "expired" ? qsTr("abgelaufen") : qsTr("noch %1 Tage").arg(Math.max(0, sheet.consentDaysLeft))
                            font.pixelSize: Theme.callout + 1; color: sheet.consentStage === "expired" ? Theme.negative : Theme.warning
                        }
                    }
                    SettingsFormRow {
                        visible: sheet.kind === "EnableBanking" && sheet.status !== null && sheet.status.revoked_account_count > 0
                        label: qsTr("Ohne Zugriff")
                        SFIcon { symbol: "lock.slash"; size: 12; color: Theme.warning }
                        Text { text: qsTr("%1 Konten").arg(sheet.status ? sheet.status.revoked_account_count : 0); font.pixelSize: Theme.body; color: Theme.warning
                               ToolTip.visible: revokedHover.hovered; ToolTip.text: qsTr("Diese Konten sind in der Zustimmung nicht mehr enthalten. Buchungen bleiben erhalten; Konto bei Bedarf selbst löschen.")
                               HoverHandler { id: revokedHover } }
                    }
                    IconButton {
                        visible: sheet.kind === "EnableBanking" && sheet.status !== null
                        symbol: "arrow.triangle.2.circlepath"; text: qsTr("Neu verbinden …"); tint: Theme.accent
                        ToolTip.text: qsTr("Neue Zustimmung bei der Bank erteilen (z. B. vor Ablauf oder um Konten hinzuzufügen oder zu entfernen).")
                        onClicked: sheet.saveThen(c => AppModel.reconnect(c), true)
                    }
                    Text { visible: sheet.kind === "EnableBanking" && sheet.status !== null; Layout.fillWidth: true; wrapMode: Text.WordWrap
                           font.pixelSize: Theme.caption; color: Theme.secondary
                           text: qsTr("Konten in Enable Banking verknüpft oder entfernt? Das wirkt erst nach „Neu verbinden“.") }
                    SettingsFormRow {
                        visible: sheet.isTR && sheet.status !== null
                        label: qsTr("Sitzung")
                        value: !sheet.status ? "" : !sheet.status.has_session ? qsTr("keine gespeichert")
                            : sheet.status.session_saved_unix === null ? qsTr("gespeichert") : qsTr("gespeichert %1").arg(Fmt.relative(sheet.status.session_saved_unix))
                    }
                    Button {
                        visible: sheet.isTR && sheet.status !== null && sheet.status.has_session
                        text: qsTr("Sitzung löschen …"); palette.buttonText: Theme.negative
                        onClicked: { confirmClear.kind = "tradeRepublic"; confirmClear.open() }
                    }
                    // ConnectionsUI.swift: the next syncs read the whole history again
                    Button {
                        visible: sheet.isTR && sheet.status !== null
                        text: qsTr("Historie neu aufbauen …")
                        enabled: AppModel.syncingConnectionID === null
                        onClicked: confirmRebuild.open()
                    }
                    SettingsFormRow { visible: sheet.connection !== null && sheet.connection.last_sync_unix !== null; label: qsTr("Letzter Abruf")
                              value: sheet.connection && sheet.connection.last_sync_unix !== null ? Fmt.relative(sheet.connection.last_sync_unix) : "" }
                    // ConnectionsUI.swift: logins whose documents GiroCrab files itself
                    Button {
                        visible: sheet.connection !== null && (sheet.isTR || sheet.isComdirect || sheet.kind === "Fnz" || sheet.kind === "Quirion")
                        text: qsTr("Dokumente neu einsortieren …")
                        enabled: !sheet.resorting && AppModel.syncingConnectionID === null && AppModel.webLoginConnection === null
                        onClicked: confirmResort.open()
                    }
                    IconButton {
                        visible: sheet.isTR
                        symbol: "safari"; text: qsTr("Im Browser-Fenster anmelden …"); tint: Theme.accent
                        onClicked: sheet.saveThen(c => { AppModel.webLoginConnection = c }, true)
                    }
                    IconButton {
                        visible: sheet.connection !== null
                        enabled: !PrivacyMode.enabled
                        symbol: sheet.capabilitiesCopied ? "checkmark" : "doc.on.doc"
                        text: sheet.capabilitiesCopied ? qsTr("Bank-Fähigkeiten kopiert") : qsTr("Bank-Fähigkeiten kopieren")
                        tint: Theme.accent
                        ToolTip.text: qsTr("Kopiert unterstützte Bank-Funktionen (ohne Zugangsdaten/IBANs; vor dem Teilen kurz prüfen).")
                        onClicked: {
                            if (PrivacyMode.enabled) return
                            const report = AppModel.exportConnectionCapabilities(sheet.connection.id)
                            if (report !== null) {
                                AppModel.copyToClipboard(report)
                                sheet.capabilitiesCopied = true
                                capabilitiesCopiedTimer.restart()
                            }
                        }
                    }
                }
            }
        }
        Rectangle { Layout.fillWidth: true; height: 1; color: Theme.border }
        // HIG: the default button (Return) is the rightmost one.
        // #954: no „Bankzugang entfernen …“ here (the trash in the list of logins removes it, like on
        // the Mac); „Speichern & abrufen“ as an icon; „Speichern“ only after a change, else „Schließen“.
        RowLayout {
            Layout.fillWidth: true
            Item { Layout.fillWidth: true }
            Button { text: sheet.hasChanges ? qsTr("Abbrechen") : qsTr("Schließen"); onClicked: sheet.close() }
            Button {
                icon.name: SF.icon("arrow.triangle.2.circlepath"); display: AbstractButton.IconOnly
                onClicked: sheet.saveAll(true)
                Accessible.name: qsTr("Speichern & abrufen")
                ToolTip.text: qsTr("Speichern & abrufen"); ToolTip.visible: hovered; ToolTip.delay: 600
            }
            Button { text: qsTr("Speichern"); highlighted: true; enabled: sheet.hasChanges; onClicked: sheet.saveAll(false) }
        }
    }

    // One setting of this connector (`field(_:)`): PEM key, secret with reveal, or plain text.
    component KeyField: ColumnLayout {
        id: kf
        property string key
        readonly property var entry: AppModel.settingEntry(key)
        readonly property string label: AppModel.settingLabel(key)
        readonly property bool secret: AppModel.isSecretSetting(key, entry)
        readonly property bool isRevealed: !!sheet.revealed[key]
        readonly property bool isPem: key.indexOf("private_key") >= 0
        Layout.fillWidth: true
        spacing: 4
        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            Text { text: kf.label; font.pixelSize: Theme.body; color: Theme.text; wrapMode: Text.WordWrap
                   Layout.fillWidth: true; Layout.preferredWidth: 200 }
            Button { visible: kf.isPem; text: qsTr("PEM-Datei wählen …"); onClicked: pemDialog.open() }
            TextField {
                visible: !kf.isPem
                Layout.fillWidth: true; Layout.preferredWidth: 260
                horizontalAlignment: kf.secret ? TextInput.AlignRight : TextInput.AlignLeft
                echoMode: kf.secret && !kf.isRevealed ? TextInput.Password : TextInput.Normal
                text: sheet.values[kf.key] || ""
                placeholderText: kf.label
                Accessible.name: kf.label   // TextField(label, …).labelsHidden() (ff91866)
                onTextEdited: sheet.setValue(kf.key, text)
            }
            IconButton {
                visible: kf.isPem || kf.secret
                symbol: kf.isRevealed ? "eye.slash" : "eye"
                ToolTip.text: kf.isRevealed ? qsTr("Verbergen") : qsTr("Anzeigen")
                onClicked: sheet.toggleReveal(kf.key)
            }
        }
        TextArea {
            visible: kf.isPem && kf.isRevealed
            Layout.fillWidth: true; Layout.preferredHeight: 90
            font.family: "monospace"; font.pixelSize: Theme.caption
            text: sheet.values[kf.key] || ""
            onTextChanged: if (visible && text !== (sheet.values[kf.key] || "")) sheet.setValue(kf.key, text)
        }
        Text {
            visible: kf.isPem && !kf.isRevealed
            text: (sheet.isEBAppKey(kf.key) ? !!(sheet.values[kf.key] || "") : !!(kf.entry && kf.entry.has_value))
                  ? qsTr("•••••• (gespeichert)") : qsTr("nicht gesetzt")
            font.pixelSize: Theme.body; color: Theme.secondary
        }
        Text { visible: kf.entry !== null && kf.entry.help !== ""; text: kf.entry ? kf.entry.help : ""; Layout.fillWidth: true; wrapMode: Text.WordWrap
               font.pixelSize: Theme.caption2; color: Theme.secondary }
        Text { visible: kf.key === "enablebanking.private_key_pem"; Layout.fillWidth: true; wrapMode: Text.WordWrap
               text: qsTr("Gilt nur für diesen Bankzugang. Eine andere Anwendung braucht beim nächsten Abruf eine neue Zustimmung bei der Bank.")
               font.pixelSize: Theme.caption2; color: Theme.secondary }
    }
}
