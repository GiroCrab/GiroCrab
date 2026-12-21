import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// SavingsInterestUI.swift › SavingsInterestSheet (#1785): rate, interval and start date of an
// offline savings account. Driven by `SavingsInterest.editor` { accountId }.
Sheet {
    id: sheet
    readonly property var request: SavingsInterest.editor
    readonly property var account: request ? (AppModel.accountsByID[request.accountId] || null) : null
    readonly property var existing: request ? SavingsInterest.info(request.accountId) : null
    visible: request !== null
    sheetWidth: 520
    closePolicy: saving ? Popup.NoAutoClose : Popup.CloseOnEscape

    /// Filled in once the vault's list is there: "not loaded" is not "no terms yet".
    property bool initialized: false
    property bool wasConfigured: false
    property bool saving: false
    property string saveError: ""
    property string interval: "Monthly"
    property date start: new Date()
    /// "3,5" / "3.5" / "3,5 %" -> 35000; null while no usable rate is typed.
    readonly property var rate: { const p = Fmt.percentPpm(rateField.text); return p !== null && p >= 0 && p <= 1000000 ? p : null }
    readonly property bool canSave: initialized && !saving && rate !== null

    onAboutToShow: { initialized = false; saving = false; saveError = ""; load() }
    onClosed: SavingsInterest.editor = null
    Connections { target: SavingsInterest; function onLoadedChanged() { sheet.load() } }

    function load() {
        // read the request directly: aboutToShow comes before the bindings above are updated
        const req = SavingsInterest.editor
        if (!req || initialized || !SavingsInterest.loaded) return
        const info = SavingsInterest.info(req.accountId)
        wasConfigured = info !== null
        rateField.text = info ? SavingsInterest.rateText(info.setup.rate_ppm) : ""
        interval = info ? info.setup.interval : "Monthly"
        start = info ? Fmt.date(info.setup.start_date) || new Date() : new Date()
        initialized = true
        Qt.callLater(() => rateField.forceActiveFocus())
    }
    function save() {
        if (!canSave) return
        saving = true
        saveError = ""
        SavingsInterest.save(request.accountId, { rate_ppm: rate, interval: interval, start_date: Fmt.iso(start) },
                             () => { saving = false; close() }, message => { saving = false; saveError = message })
    }

    ColumnLayout {
        width: sheet.availableWidth
        spacing: 14
        Text { text: !sheet.initialized ? qsTr("Zinsen") : sheet.wasConfigured ? qsTr("Zinsen bearbeiten") : qsTr("Zinsen automatisch berechnen")
               font.pixelSize: Theme.title3; font.weight: Font.Bold; color: Theme.text; Accessible.role: Accessible.Heading }
        Text { visible: sheet.account !== null; text: sheet.account ? sheet.account.name : ""
               font.pixelSize: Theme.callout; color: Theme.secondary; elide: Text.ElideRight; Layout.fillWidth: true; Sensitive {} }
        BusyIndicator { visible: !sheet.initialized; running: visible; Layout.alignment: Qt.AlignHCenter }
        ColumnLayout {
            visible: sheet.initialized
            enabled: !sheet.saving
            Layout.fillWidth: true
            spacing: 14
            FormSection {
                footers: [qsTr("Nominaler Jahreszins. GiroCrab rechnet taggenau (actual/365) auf den jeweiligen Saldo.")]
                FormRow {
                    label: qsTr("Zinssatz p. a. in %")
                    TextField { id: rateField; Layout.preferredWidth: 160; placeholderText: qsTr("z. B. 3,5"); onAccepted: sheet.save()
                                Sensitive { amounts: true; when: parent.text !== "" } }
                }
            }
            FormSection {
                footers: [qsTr("Die Gutschrift erfolgt am Monats-, Quartals- bzw. Jahresende. Bereits gebuchte Zinsen bleiben unverändert; der Zinseszins wird mit jedem Saldo automatisch berücksichtigt.")]
                FormRow {
                    label: qsTr("Gutschrift")
                    AppComboBox {
                        Layout.preferredWidth: 160
                        model: SavingsInterest.intervals
                        textRole: "title"
                        currentIndex: SavingsInterest.intervals.findIndex(i => i.id === sheet.interval)
                        onActivated: i => sheet.interval = SavingsInterest.intervals[i].id
                    }
                }
                FormRow {
                    label: qsTr("Zinsen ab")
                    DateField { date: sheet.start; onPicked: d => sheet.start = d }
                }
            }
            FormSection {
                id: standing
                readonly property var s: sheet.existing ? sheet.existing.status : null
                function money(cents) { return Fmt.money(cents, sheet.account ? sheet.account.currency : "EUR") }
                visible: s !== null
                title: qsTr("Stand")
                FormRow { label: qsTr("Bisher gutgeschrieben"); amounts: true; value: standing.s ? standing.money(standing.s.credited_cents) : "" }
                FormRow { label: qsTr("Seit letzter Gutschrift"); amounts: true; value: standing.s ? standing.money(standing.s.accrued_cents) : "" }
                FormRow { label: qsTr("Letzte Gutschrift"); value: standing.s && standing.s.last_credit_date !== "" ? Fmt.medium(standing.s.last_credit_date) : "–" }
            }
        }
        Text { visible: sheet.saveError !== ""; text: sheet.saveError; font.pixelSize: Theme.caption; color: Theme.negative
               wrapMode: Text.WordWrap; Layout.fillWidth: true }
        RowLayout {
            Layout.fillWidth: true
            Item { Layout.fillWidth: true }
            Button { text: qsTr("Abbrechen"); enabled: !sheet.saving; onClicked: sheet.close() }
            Button { text: sheet.wasConfigured ? qsTr("Speichern") : qsTr("Aktivieren"); highlighted: true; enabled: sheet.canSave; onClicked: sheet.save() }
        }
    }
}
