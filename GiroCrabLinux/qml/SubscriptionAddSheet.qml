import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// SubscriptionAddSheet.swift: „Abo hinzufügen“ (#1787) – pick from the detected recurring expenses
// and incomes (search, account, sort; one click per subscription, the sheet stays open to add several),
// or create a subscription by hand.
Sheet {
    id: sheet
    property bool manualMode: false
    property string search: ""
    property string sortBy: "name"
    property var accountFilter: null

    visible: Subscriptions.showAdd
    sheetWidth: 580
    padding: 0
    closePolicy: Popup.CloseOnEscape
    onAboutToShow: { manualMode = false; search = ""; resetForm() }
    onClosed: if (Subscriptions.showAdd) Subscriptions.showAdd = false

    /// Accounts that have at least one detected series left.
    readonly property var candidateAccounts: {
        const ids = Subscriptions.candidates.map(s => s.account_id)
        return AppModel.allAccounts.filter(a => ids.indexOf(a.id) >= 0)
            .sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }))
    }
    /// The chosen account while it still has candidates (else the list is not narrowed by a hidden filter).
    readonly property var shownAccount: candidateAccounts.some(a => a.id === accountFilter) ? accountFilter : null
    readonly property var candidates: {
        const q = search.trim().toLowerCase()
        const all = Subscriptions.candidates.filter(s => (shownAccount === null || s.account_id === shownAccount)
                                                         && (q === "" || s.name.toLowerCase().indexOf(q) >= 0))
        if (sortBy === "amount") return all.sort((a, b) => Math.abs(b.amount_cents) - Math.abs(a.amount_cents))
        if (sortBy === "lastDate") return all.sort((a, b) => a.last_date < b.last_date ? 1 : a.last_date > b.last_date ? -1 : 0)
        return all.sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }))
    }

    // MARK: manual form
    property string name: ""
    property bool income: false
    property string amountText: ""
    property string group: "monthly"
    property string currency: "EUR"
    property date date: new Date()
    property string symbol: ""
    property string noticeText: ""
    property string noticeUnit: "months"
    property string renewalText: ""
    property bool hasEnd: false
    property date end: new Date()
    property bool hasTrial: false
    property date trialEnd: new Date()
    readonly property var currencies: [...new Set(AppModel.allAccounts.map(a => a.currency || "EUR").concat(["EUR"]))]
        .sort((a, b) => a === "EUR" ? -1 : b === "EUR" ? 1 : (a < b ? -1 : 1))
    readonly property var cents: { const c = Fmt.parseCents(amountText); return c !== null && c > 0 ? c : null }
    readonly property bool valid: name.trim() !== "" && cents !== null
    function resetForm() {
        name = ""; income = false; amountText = ""; group = "monthly"; currency = "EUR"; date = new Date(); symbol = ""
        noticeText = ""; noticeUnit = "months"; renewalText = ""; hasEnd = false; end = new Date(); hasTrial = false; trialEnd = new Date()
    }
    function create() {
        if (!valid) return
        const d = Subscriptions.details(null)
        const n = parseInt(noticeText), r = parseInt(renewalText)
        if (n > 0) { d.noticeValue = n; d.noticeUnit = noticeUnit }
        if (r > 0) d.renewalMonths = r
        if (hasEnd) d.contractEnd = Fmt.iso(end)
        if (hasTrial) d.trialEnd = Fmt.iso(trialEnd)
        if (Subscriptions.addManual(name.trim(), income ? cents : -cents, group, currency, Fmt.iso(date), symbol, d))
            Subscriptions.showAdd = false
    }

    ColumnLayout {
        width: sheet.availableWidth
        spacing: 0
        RowLayout {
            Layout.fillWidth: true; Layout.margins: 16
            Text { text: sheet.manualMode ? qsTr("Abo von Hand anlegen") : qsTr("Abo hinzufügen"); font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text }
            Item { Layout.fillWidth: true }
            Button { text: qsTr("Fertig"); highlighted: !sheet.manualMode; onClicked: Subscriptions.showAdd = false }
        }
        Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: Theme.border }

        // MARK: picker
        ColumnLayout {
            visible: !sheet.manualMode
            Layout.fillWidth: true
            spacing: 0
            ColumnLayout {
                Layout.fillWidth: true; Layout.leftMargin: 16; Layout.rightMargin: 16; Layout.topMargin: 10; Layout.bottomMargin: 10
                spacing: 8
                TextField { Layout.fillWidth: true; placeholderText: qsTr("Erkannte Buchungen durchsuchen"); text: sheet.search; onTextChanged: sheet.search = text
                            Sensitive { when: sheet.search !== "" } }
                RowLayout {
                    spacing: 10
                    AppComboBox {
                        visible: sheet.candidateAccounts.length > 1
                        Layout.preferredWidth: 220
                        readonly property var choices: [{ id: null, title: qsTr("Alle Konten") }].concat(sheet.candidateAccounts.map(a => ({ id: a.id, title: a.name })))
                        model: choices.map(c => c.title)
                        currentIndex: Math.max(0, choices.findIndex(c => c.id === sheet.shownAccount))
                        onActivated: i => sheet.accountFilter = choices[i].id
                        Accessible.name: qsTr("Konto")
                        sensitiveFrom: 1
                        Sensitive { when: sheet.shownAccount !== null }
                    }
                    AppComboBox {
                        Layout.preferredWidth: 160
                        model: [qsTr("Name"), qsTr("Betrag"), qsTr("Letzte Zahlung")]
                        currentIndex: ["name", "amount", "lastDate"].indexOf(sheet.sortBy)
                        onActivated: i => sheet.sortBy = ["name", "amount", "lastDate"][i]
                        Accessible.name: qsTr("Sortieren")
                    }
                    Item { Layout.fillWidth: true }
                }
            }
            ColumnLayout {
                visible: sheet.candidates.length === 0
                Layout.fillWidth: true; Layout.preferredHeight: 300
                spacing: 8
                Item { Layout.fillHeight: true }
                SFIcon { Layout.alignment: Qt.AlignHCenter; symbol: sheet.search === "" ? "repeat" : "magnifyingglass"; size: 32; color: Theme.tertiary }
                Text { Layout.alignment: Qt.AlignHCenter; text: sheet.search === "" ? qsTr("Keine weiteren Serien erkannt") : qsTr("Nichts gefunden")
                       font.pixelSize: Theme.title3; font.weight: Font.DemiBold; color: Theme.text }
                Text { Layout.alignment: Qt.AlignHCenter; Layout.preferredWidth: 400; horizontalAlignment: Text.AlignHCenter; wrapMode: Text.WordWrap
                       font.pixelSize: Theme.body; color: Theme.secondary
                       text: sheet.search === "" ? qsTr("Du kannst ein Abo von Hand anlegen oder eine Buchung in der Detailansicht als wiederkehrend markieren.")
                                                 : qsTr("Kein erkannter Eintrag passt zur Suche.") }
                Item { Layout.fillHeight: true }
            }
            ListView {
                visible: sheet.candidates.length > 0
                Layout.fillWidth: true
                Layout.preferredHeight: Math.min(360, sheet.maxBodyHeight - 200)
                clip: true
                model: sheet.candidates
                ScrollBar.vertical: AppScrollBar {}
                delegate: RowLayout {
                    required property var modelData
                    width: ListView.view.width - 32; x: 16
                    height: 44
                    spacing: 10
                    SFIcon { symbol: modelData.category_symbol || "repeat"; size: 16; Layout.preferredWidth: 22 }
                    ColumnLayout {
                        Layout.fillWidth: true; spacing: 1
                        Text { Layout.fillWidth: true; text: modelData.name; elide: Text.ElideRight; font.pixelSize: Theme.body; color: Theme.text; Sensitive {} }
                        Text { text: qsTr("%1 · zuletzt am %2").arg(AppModel.intervalText(modelData)).arg(Fmt.medium(modelData.last_date))
                               font.pixelSize: Theme.caption; color: Theme.secondary }
                    }
                    Text { text: Fmt.money(modelData.amount_cents, Subscriptions.accountCurrency(modelData.account_id)); font.pixelSize: Theme.body
                           font.features: { "tnum": 1 }; color: modelData.amount_cents > 0 ? BookingPrefs.positiveColor : BookingPrefs.negativeColor
                           Sensitive { amounts: true } }
                    Button { text: qsTr("Hinzufügen"); flat: true; onClicked: Subscriptions.setMarked(modelData, true) }
                }
            }
            Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: Theme.border }
            RowLayout {
                Layout.fillWidth: true; Layout.margins: 12
                Text { text: qsTr("%1 erkannte Serien").arg(sheet.candidates.length); font.pixelSize: Theme.caption; color: Theme.secondary }
                Item { Layout.fillWidth: true }
                Button { text: qsTr("Von Hand anlegen …"); onClicked: sheet.manualMode = true }
            }
        }

        // MARK: ManualSubscriptionForm
        ColumnLayout {
            visible: sheet.manualMode
            Layout.fillWidth: true
            spacing: 0
            // scrolls in small windows and with large text: the buttons below stay reachable
            Flickable {
                Layout.fillWidth: true
                Layout.preferredHeight: Math.min(form.implicitHeight, Math.max(160, sheet.maxBodyHeight - 130))
                contentHeight: form.implicitHeight
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: ScrollBar {}
                ColumnLayout {
                    id: form
                    width: parent.width
                    spacing: 0
                    GridLayout {
                        Layout.fillWidth: true; Layout.margins: 16
                        columns: 2; columnSpacing: 12; rowSpacing: 10
                        Text { text: qsTr("Name"); color: Theme.text; font.pixelSize: Theme.body }
                        TextField { Layout.fillWidth: true; text: sheet.name; onTextEdited: sheet.name = text; Sensitive {} }
                        Text { text: qsTr("Art"); color: Theme.text; font.pixelSize: Theme.body }
                        Segmented { options: [{ id: "expense", title: qsTr("Ausgabe") }, { id: "income", title: qsTr("Einnahme") }]
                                    current: sheet.income ? "income" : "expense"; onActivated: id => sheet.income = id === "income" }
                        Text { text: qsTr("Betrag pro Zahlung"); color: Theme.text; font.pixelSize: Theme.body }
                        RowLayout {
                            spacing: 6
                            TextField { Layout.preferredWidth: 110; horizontalAlignment: Text.AlignRight; placeholderText: "0,00"; text: sheet.amountText
                                        onTextEdited: sheet.amountText = text.replace(/-/g, ""); Accessible.name: qsTr("Betrag pro Zahlung"); Sensitive { amounts: true } }
                            AppComboBox { Layout.preferredWidth: 90; model: sheet.currencies; currentIndex: sheet.currencies.indexOf(sheet.currency)
                                          onActivated: i => sheet.currency = sheet.currencies[i]; Accessible.name: qsTr("Währung") }
                        }
                        Text { text: qsTr("Turnus"); color: Theme.text; font.pixelSize: Theme.body }
                        AppComboBox { Layout.preferredWidth: 180; model: ["monthly", "quarterly", "halfYearly", "yearly"].map(g => Subscriptions.groupTitle(g))
                                      currentIndex: ["monthly", "quarterly", "halfYearly", "yearly"].indexOf(sheet.group)
                                      onActivated: i => sheet.group = ["monthly", "quarterly", "halfYearly", "yearly"][i] }
                        Text { text: qsTr("Eine Zahlung am"); color: Theme.text; font.pixelSize: Theme.body }
                        DateField { date: sheet.date; onPicked: d => sheet.date = d }
                        Text { text: qsTr("Symbol"); color: Theme.text; font.pixelSize: Theme.body }
                        SubscriptionSymbolPicker { symbol: sheet.symbol; onPicked: s => sheet.symbol = s }

                        Text { Layout.columnSpan: 2; Layout.topMargin: 8; text: qsTr("Vertrag (optional)"); font.pixelSize: Theme.callout; font.weight: Font.DemiBold; color: Theme.text }
                        Text { text: qsTr("Kündigungsfrist"); color: Theme.text; font.pixelSize: Theme.body }
                        RowLayout {
                            spacing: 6
                            TextField { Layout.preferredWidth: 64; horizontalAlignment: Text.AlignRight; validator: IntValidator { bottom: 0; top: 999 }
                                        text: sheet.noticeText; onTextEdited: sheet.noticeText = text; Accessible.name: qsTr("Kündigungsfrist") }
                            AppComboBox { Layout.preferredWidth: 110; model: ["days", "weeks", "months"].map(u => Subscriptions.noticeUnitTitle(u))
                                          currentIndex: ["days", "weeks", "months"].indexOf(sheet.noticeUnit)
                                          onActivated: i => sheet.noticeUnit = ["days", "weeks", "months"][i]; Accessible.name: qsTr("Einheit") }
                        }
                        Text { text: qsTr("Vertragsende"); color: Theme.text; font.pixelSize: Theme.body }
                        RowLayout {
                            CheckBox { text: qsTr("Endet am"); checked: sheet.hasEnd; onToggled: sheet.hasEnd = checked }
                            DateField { visible: sheet.hasEnd; date: sheet.end; onPicked: d => sheet.end = d }
                        }
                        Text { text: qsTr("Verlängerung um"); color: Theme.text; font.pixelSize: Theme.body }
                        RowLayout {
                            spacing: 6
                            TextField { Layout.preferredWidth: 64; horizontalAlignment: Text.AlignRight; validator: IntValidator { bottom: 0; top: 999 }
                                        text: sheet.renewalText; onTextEdited: sheet.renewalText = text; Accessible.name: qsTr("Verlängerung") }
                            Text { text: qsTr("Monate"); color: Theme.secondary; font.pixelSize: Theme.body }
                        }
                        Text { text: qsTr("Probezeit"); color: Theme.text; font.pixelSize: Theme.body }
                        RowLayout {
                            CheckBox { text: qsTr("Endet am"); checked: sheet.hasTrial; onToggled: sheet.hasTrial = checked }
                            DateField { visible: sheet.hasTrial; date: sheet.trialEnd; onPicked: d => sheet.trialEnd = d }
                        }
                    }
                    Text { Layout.fillWidth: true; Layout.leftMargin: 20; Layout.rightMargin: 20; Layout.bottomMargin: 12; wrapMode: Text.WordWrap
                           font.pixelSize: Theme.caption; color: Theme.secondary
                           text: qsTr("Aus dem Datum und dem Turnus berechnet GiroCrab die nächste Zahlung. Eine Notiz trägst du danach in der rechten Spalte ein.") }
                }
            }
            Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: Theme.border }
            RowLayout {
                Layout.fillWidth: true; Layout.margins: 12
                Button { text: qsTr("Zurück"); onClicked: sheet.manualMode = false }
                Item { Layout.fillWidth: true }
                Button { text: qsTr("Anlegen"); highlighted: true; enabled: sheet.valid; onClicked: sheet.create() }
            }
        }
    }
}
