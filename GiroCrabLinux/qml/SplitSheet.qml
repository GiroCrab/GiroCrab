import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// PlanningUI.swift › SplitSheet: split one booking (`AppModel.splitBookingID`)
// into category parts that add up to its amount.
Sheet {
    id: sheet
    /// The booking at the vault's current state (#2710); the typed parts stay as they are.
    readonly property var booking: AppModel.bookingByID(AppModel.splitBookingID)
    /// Deleted or merged on sync while the sheet is open: nothing can be saved.
    readonly property bool gone: AppModel.isBookingGone(AppModel.splitBookingID)
    /// [{ uid, categoryID, amount, note }] – edits bump `revision` instead of
    /// rebuilding the list, so the field being typed in keeps its focus.
    /// The first part keeps the rest (#1663): its amount follows from the others, so the
    /// parts always add up and only what is split off is typed.
    property var parts: []
    property int revision: 0
    property int nextUid: 0
    property string error: ""
    /// The booking is split already (loaded with the parts).
    property bool hasSplits: false
    /// The stored split was read (an empty result counts). Until then, and after a failed read,
    /// nothing can be added, picked or saved: a draft must never replace a split it has not seen.
    property bool ready: false
    /// What the stored split looked like when it was read; the core saves only while it still does.
    property string splitState: ""
    /// The stored split is another one by now (#4049, e.g. a connected program) or could not be
    /// read: only loading again helps.
    property bool outdated: false
    /// Counts the loads: an answer to an older one is dropped.
    property int loadGeneration: 0
    /// The loaded parts no longer add up to the booking (its amount changed after saving): the
    /// first part shows the rest instead of what was stored (#1663), so the sheet says so.
    property bool storedPartsDiffer: false
    /// The share picked in the row menu, when the booking is split already and it was not
    /// applied (#1663); "" otherwise. Not seeing that a booking is split is #1662.
    property string ignoredShare: ""
    /// The part whose amount field takes the focus once its row exists.
    property int focusUid: -1
    /// The part the share buttons fill: the one typed in last, else the last part.
    property int pickUid: -1
    /// Saving without stored parts that carry more than the sheet shows asks first (#2345, #4049):
    /// `{ inputs, lost }`, see `AppModel.splitLosses`.
    property var confirmRemoval: null
    visible: AppModel.splitBookingID !== null
    sheetWidth: 600
    padding: 22
    onClosed: { AppModel.splitBookingID = null; parts = [] }

    property string bookingCents: ""
    readonly property bool expense: bookingCents.startsWith("-")
    readonly property var draft: {
        revision
        return ready ? AppModel.splitDraft(bookingCents, parts.slice(1).map(p => p.amount)) : null
    }
    readonly property bool valid: draft !== null && draft.amounts_to_save !== null
    readonly property string problem: {
        if (draft === null || draft.problem === null || error !== "") return ""
        return draft.problem === "ZeroPart"
            ? qsTr("Jeder Teil braucht einen Betrag ungleich 0.")
            : qsTr("Teilbeträge sind Beträge wie „43,71“ oder Anteile wie „50 %“.")
    }
    // Format exact cent strings from Rust. Ordinary values use the standard locale formatter.
    function amountText(cents, reverseSign) {
        const negative = cents.startsWith("-")
        const digits = (negative ? cents.slice(1) : cents).padStart(3, "0")
        const sign = negative !== reverseSign && cents !== "0" ? "−" : ""
        if (digits.length <= 15) return Fmt.plain(Number(digits) * (sign ? -1 : 1))
        return sign + digits.slice(0, -2) + Fmt.locale.decimalPoint + digits.slice(-2)
    }
    function presetText(percent) {
        const cents = percent === null ? null : AppModel.splitShareCents(bookingCents, percent, 100)
        return cents === null ? "" : amountText(cents, expense)
    }
    function part(categoryID, amount, note, uuid) { return { uid: nextUid++, uuid: uuid || null, categoryID: categoryID, amount: amount, note: note } }

    onAboutToShow: load()
    /// Reads the stored split and the booking's amount. Also run while the sheet is open when
    /// the booking's amount changed (a sync): typed parts would not add up any more.
    function load() {
        bookingChangedDuringRead = false
        ready = false; error = ""; outdated = false; splitState = ""; hasSplits = false; storedPartsDiffer = false; ignoredShare = ""; confirmRemoval = null; parts = []
        const generation = ++loadGeneration
        const b = booking
        // not known (any more): nothing to read; `canWrite` keeps the sheet from saving
        if (!b) return
        AppModel.splitEditorData(b, data => {
            if (AppModel.splitBookingID !== b.id || generation !== loadGeneration) return
            if (data === null) {
                // a booking deleted meanwhile says so (`gone`) instead of a read error
                AppModel.refreshHeldBookings()
                // never offer a fresh split over one that could not be read
                if (!gone) { error = qsTr("Die bestehende Aufteilung konnte nicht geladen werden."); outdated = true }
                return
            }
            bookingCents = data.booking_cents
            splitState = data.split_state
            const existing = data.parts
            hasSplits = existing.length > 0
            // the share picked in the row menu (#1663) goes into the second part
            const loaded = hasSplits
                ? existing.map(s => part(s.category_id, amountText(s.amount_cents, expense), s.note, s.uuid))
                : [part(b.category_id, "", ""), part(null, presetText(AppModel.splitPresetPercent), "")]
            // before `parts`: the Repeater builds the rows (and reads focusUid) on assignment
            if (!hasSplits) focusUid = loaded[1].uid
            parts = loaded
            ready = true
            if (hasSplits) {
                storedPartsDiffer = data.stored_parts_differ
                const percent = AppModel.splitPresetPercent
                ignoredShare = percent === null ? "" : qsTr("%1 %").arg(percent)
            }
            // the booking changed while this read ran: compare its amount once now
            if (bookingChangedDuringRead) followBooking()
        })
    }
    /// The held booking first: another program may have changed its category too.
    function reload() { AppModel.refreshHeldBookings(); load() }
    /// The held booking changed while a read ran (`followBooking` waits for its answer).
    property bool bookingChangedDuringRead: false
    function followBooking() {
        if (!booking) return
        if (!ready) { bookingChangedDuringRead = true; return }
        bookingChangedDuringRead = false
        if (String(booking.amount_cents) !== bookingCents) load()
    }
    onBookingChanged: followBooking()
    /// Nothing is saved for a booking that is gone or not known (any more), or over a split this
    /// sheet has not shown.
    readonly property bool canWrite: booking !== null && !gone && !outdated
    function store(inputs) {
        const b = booking, generation = loadGeneration
        error = AppModel.saveSplits(inputs, b, splitState)
        if (error === "") { close(); return }
        // refused because of another edit? Only `load` clears `outdated`: checks can answer out of order
        AppModel.splitEditorData(b, data => {
            if (AppModel.splitBookingID === b.id && generation === loadGeneration && (data === null || data.split_state !== splitState)) outdated = true
        })
    }
    /// Asks before `store` when links or tags would go with a removed part, as stored now: the
    /// sheet does not show them. An edit after the question is refused by the core (`splitState`).
    function storeAsking(inputs) {
        const lost = AppModel.splitLosses(inputs, booking)
        if (lost === null) error = qsTr("Die bestehende Aufteilung konnte nicht geladen werden.")
        else if (lost.refunds || lost.loans || lost.tags) confirmRemoval = { inputs: inputs, lost: lost }
        else store(inputs)
    }
    function removalMessage(request) {
        const lost = request.lost
        if (request.inputs.length === 0 && !lost.refunds)
            return qsTr("Mindestens ein Teil dieser Buchung ist einem Darlehen zugeordnet. Wenn Sie die Aufteilung aufheben, fällt die Darlehenszuordnung weg.")
        const names = []
        if (lost.refunds) names.push(qsTr("Erstattungszuordnungen"))
        if (lost.loans) names.push(qsTr("Darlehenszuordnungen"))
        if (lost.tags) names.push(qsTr("Tags"))
        const last = names.pop()
        const list = names.length > 0 ? names.join(", ") + qsTr(" und ") + last : last
        return (request.inputs.length === 0 ? qsTr("Damit gehen auch verloren: %1.") : qsTr("Mit den entfernten Teilen gehen auch verloren: %1.")).arg(list)
    }
    function save() {
        if (!valid || !canWrite) return
        const amounts = draft.amounts_to_save
        const inputs = parts.map((p, i) => ({ uuid: p.uuid, category_id: p.categoryID, amount_cents: amounts[i], note: p.note }))
        storeAsking(inputs)
    }
    /// The share buttons (#1663): `percent` of the booking into the part typed in last
    /// (else the last part); the odd cent stays with the rest.
    function pick(percent) {
        let index = parts.findIndex(p => p.uid === pickUid)
        if (index < 1) index = parts.length - 1
        if (index < 1) return
        parts[index].amount = presetText(percent)
        // rebuild the rows: the amount field shows the new text
        parts = parts.slice()
        revision++
    }
    /// A share typed as "50 %" turns into the amount it stands for once the field is left;
    /// anything else stays. Returns the field's new text.
    function settle(index) {
        const p = parts[index]
        if (!p || draft === null || !p.amount.includes("%")) return null
        const cents = draft.split_off_cents[index - 1]
        if (cents === null || cents === undefined) return null
        p.amount = amountText(cents, expense)
        revision++
        return p.amount
    }

    readonly property var categoryOptions: [{ id: null, title: SidebarModel.uncategorizedLabel }]
        .concat(AppModel.categories.map(c => ({ id: c.id, title: c.path })))

    ColumnLayout {
        width: sheet.availableWidth
        spacing: 14
        Text { text: qsTr("Umsatz aufteilen"); font.pixelSize: Theme.title3 + 1; font.weight: Font.Bold; color: Theme.text }
        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            Text {
                Layout.fillWidth: true
                text: sheet.booking ? sheet.booking.merchant_name + " · " + Fmt.money(sheet.booking.amount_cents) : ""
                font.pixelSize: Theme.body; color: Theme.secondary
                elide: Text.ElideRight
                Sensitive { amounts: true }   // [.personal, .amounts]
            }
            // one click to split off 7 %, 19 % or 50 % (#1663)
            Repeater {
                model: AppModel.splitShares
                Button {
                    required property int modelData
                    text: qsTr("%1 %").arg(modelData)
                    font.pixelSize: Theme.body
                    ToolTip.visible: hovered; ToolTip.delay: 600; ToolTip.text: qsTr("%1 abspalten").arg(text)
                    enabled: sheet.ready
                    onClicked: sheet.pick(modelData)
                }
            }
        }
        Repeater {
            model: sheet.parts
            RowLayout {
                id: row
                required property var modelData
                required property int index
                readonly property bool isRest: index === 0
                Layout.fillWidth: true
                spacing: 8
                AppComboBox {
                    Layout.preferredWidth: 190
                    Accessible.name: qsTr("Kategorie")   // Picker("Kategorie", …) (ff91866)
                    model: sheet.categoryOptions
                    textRole: "title"
                    currentIndex: Math.max(0, sheet.categoryOptions.findIndex(o => o.id === row.modelData.categoryID))
                    onActivated: i => { sheet.parts[row.index].categoryID = sheet.categoryOptions[i].id; sheet.revision++ }
                }
                // the rest: what the parts below leave, never typed (#1663)
                TextField {
                    visible: row.isRest
                    Layout.preferredWidth: 120 * Theme.textScale   // holds "−1.234.567,89" at every text size
                    text: sheet.draft === null || sheet.draft.rest_cents === null ? "–" : sheet.amountText(sheet.draft.rest_cents, sheet.expense)
                    readOnly: true
                    enabled: false
                    horizontalAlignment: TextInput.AlignRight
                    font.features: { "tnum": 1 }
                    Accessible.name: qsTr("Rest")
                    Binding on color { when: sheet.draft !== null && sheet.draft.rest_is_negative; value: Theme.warning }
                    HoverHandler { id: restHover }
                    ToolTip.visible: restHover.hovered; ToolTip.delay: 600
                    ToolTip.text: qsTr("Bekommt automatisch, was die anderen Teile übrig lassen")
                    Sensitive { amounts: true }
                }
                TextField {
                    id: amountField
                    visible: !row.isRest
                    Layout.preferredWidth: 120 * Theme.textScale   // holds "−1.234.567,89" at every text size
                    text: row.modelData.amount
                    placeholderText: Fmt.plain(0)
                    horizontalAlignment: TextInput.AlignRight
                    font.features: { "tnum": 1 }
                    onTextEdited: { sheet.parts[row.index].amount = text; sheet.revision++ }
                    onActiveFocusChanged: {
                        if (activeFocus) { sheet.pickUid = row.modelData.uid; return }
                        // "50 %" becomes the amount once the field is left (#1663)
                        const settled = sheet.settle(row.index)
                        if (settled !== null) text = settled
                    }
                    onAccepted: { const settled = sheet.settle(row.index); if (settled !== null) text = settled }
                    ToolTip.visible: hovered; ToolTip.delay: 600
                    ToolTip.text: qsTr("Betrag oder Anteil, z. B. „50 %“")
                    Sensitive { amounts: true }
                    Component.onCompleted: if (!row.isRest && row.modelData.uid === sheet.focusUid) { forceActiveFocus(); sheet.focusUid = -1 }
                }
                TextField {
                    Layout.fillWidth: true
                    text: row.modelData.note
                    placeholderText: qsTr("Notiz")
                    onTextEdited: sheet.parts[row.index].note = text
                    Sensitive {}   // notes are personal (.sensitive())
                }
                IconButton {
                    visible: !row.isRest && sheet.parts.length > 2
                    symbol: "minus.circle"
                    ToolTip.text: qsTr("Aufteilung entfernen")
                    Accessible.name: qsTr("Aufteilung entfernen")
                    onClicked: sheet.parts = sheet.parts.filter(p => p.uid !== row.modelData.uid)
                }
            }
        }
        IconButton {
            text: qsTr("Teil hinzufügen"); symbol: "plus"; symbolSize: 13
            enabled: sheet.ready
            onClicked: {
                const p = sheet.part(null, "", "")
                sheet.focusUid = p.uid
                sheet.parts = sheet.parts.concat([p])
            }
        }
        Text {
            visible: sheet.ignoredShare !== ""
            text: qsTr("Die Buchung ist schon aufgeteilt, deshalb wurde „%1“ nicht eingetragen.").arg(sheet.ignoredShare)
            font.pixelSize: Theme.callout + 1; color: Theme.secondary; wrapMode: Text.WordWrap; Layout.fillWidth: true
        }
        Text {
            visible: sheet.storedPartsDiffer
            text: qsTr("Die gespeicherten Teile ergeben nicht mehr den Betrag der Buchung. Die erste Zeile gleicht die Differenz aus; bitte vor dem Speichern prüfen.")
            font.pixelSize: Theme.callout + 1; color: Theme.warning; wrapMode: Text.WordWrap; Layout.fillWidth: true
        }
        Text {
            visible: sheet.problem !== ""
            text: sheet.problem
            font.pixelSize: Theme.callout + 1; color: Theme.secondary; wrapMode: Text.WordWrap; Layout.fillWidth: true
        }
        Text {
            visible: sheet.draft !== null && sheet.draft.rest_is_negative && sheet.error === ""
            text: qsTr("Der Rest in der ersten Zeile ist negativ und bucht die anderen Teile gegen. Ist das nicht gewollt, bitte die Beträge prüfen.")
            font.pixelSize: Theme.callout + 1; color: Theme.warning; wrapMode: Text.WordWrap; Layout.fillWidth: true
        }
        Text { visible: sheet.gone || sheet.booking === null; text: qsTr("Die Buchung ist nicht mehr vorhanden."); font.pixelSize: Theme.callout + 1; color: Theme.warning; wrapMode: Text.WordWrap; Layout.fillWidth: true }
        Text { visible: sheet.error !== ""; text: sheet.error; font.pixelSize: Theme.callout + 1; color: Theme.negative; wrapMode: Text.WordWrap; Layout.fillWidth: true }
        RowLayout {
            visible: sheet.outdated && !sheet.gone
            Layout.fillWidth: true
            spacing: 8
            Text { text: sheet.ready ? qsTr("Beim Neuladen gehen Ihre Eingaben in diesem Fenster verloren.") : ""; font.pixelSize: Theme.callout + 1; color: Theme.secondary; wrapMode: Text.WordWrap; Layout.fillWidth: true }
            Button { text: qsTr("Aufteilung neu laden"); onClicked: sheet.reload() }
        }
        RowLayout {
            Layout.fillWidth: true
            Button {
                visible: sheet.hasSplits
                enabled: sheet.canWrite
                text: qsTr("Aufteilung aufheben")
                palette.buttonText: Theme.negative
                onClicked: sheet.storeAsking([])
            }
            Item { Layout.fillWidth: true }
            Button { text: qsTr("Abbrechen"); onClicked: sheet.close() }
            Button { text: qsTr("Speichern"); highlighted: true; enabled: sheet.valid && sheet.canWrite; onClicked: sheet.save() }
        }
    }
    ConfirmDialog {
        readonly property var request: sheet.confirmRemoval
        property var current: null   // stays while the dialog closes
        readonly property bool whole: current !== null && current.inputs.length === 0
        visible: request !== null
        parent: Overlay.overlay
        onAboutToShow: current = request
        onClosed: sheet.confirmRemoval = null
        heading: whole ? qsTr("Aufteilung entfernen?") : qsTr("Teile entfernen?")
        message: current ? sheet.removalMessage(current) : ""
        actionTitle: whole ? qsTr("Aufteilung aufheben") : qsTr("Teile entfernen")
        onConfirmed: {
            if (!sheet.canWrite) return
            sheet.store(current.inputs)
        }
    }
}
