import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// AccountSettingsView.swift: "Einstellungen …" of an account (sidebar context menu, #981),
// design page docs/KONTO_EINSTELLUNGEN_UI.md. One sheet, built like the former "Konto
// bearbeiten" dialog, that replaces "Konto bearbeiten …", "Umbenennen …", "Symbol & Farbe …",
// "Kontoart ändern …", "Kontoinhaber …" and "Startsaldo …". Changes are applied with Sichern;
// only Symbol & Farbe applies at once, like its popover always did. The note is a field of the
// account, synced like its name (#980).
Sheet {
    id: sheet
    property var accountID: null
    readonly property var account: accountID === null ? null : (AppModel.accountsByID[accountID] || null)
    /// The account when the sheet opened: what a sync changes meanwhile is no edit here (#980).
    property var original: null
    /// an offline account is always cash (#679): no Kontoart
    readonly property bool offline: accountID !== null && OfflineAccounts.isOffline(accountID)
    /// The Startsaldo only exists for accounts whose balance is computed from the bookings.
    property bool showsOpeningBalance: false
    readonly property var openingCents: Fmt.parseCents(openingField.text)
    readonly property bool openingValid: openingField.text.trim() === "" || openingCents !== null
    /// AccountGroupsModel.swift › BankLabelChoice (#1467): what the sidebar shows for the bank.
    readonly property var bankChoices: [
        { id: "standard", text: qsTr("Standard") },
        { id: "custom", text: qsTr("Eigener Name") },
        { id: "hidden", text: qsTr("Ausblenden") }
    ]
    readonly property string bankChoice: bankChoices[Math.max(0, bankChoiceBox.currentIndex)].id
    /// BankLabelChoice.label(custom:): `null` the bank name, `""` none, else the trimmed text (blank = none).
    function bankLabelValue() {
        return bankChoice === "standard" ? null : bankChoice === "hidden" ? "" : bankLabelField.text.trim()
    }
    /// The Kontoart `save` writes: the one picked, else the stored one.
    readonly property string pickedKind: (AppModel.accountKindChoices[kindBox.currentIndex] || { id: account ? account.kind : "" }).id
    /// AccountSettingsView.swift › offersIBAN (#2607): an IBAN the user may type in: the bank sent none
    /// (or it was typed here), and money can be transferred to the picked kind. A typed one stays
    /// editable under any kind, so it can be removed again.
    readonly property bool offersIban: account !== null && !!account.iban_editable
                                       && (["Brokerage", "Cash", "Order", "PaymentService"].indexOf(pickedKind) < 0 || !!account.iban)
    readonly property string ibanTrimmed: ibanField.text.replace(/\s/g, "").toUpperCase()
    readonly property bool ibanValid: ibanTrimmed === "" || AppModel.validateIban(ibanTrimmed)
    readonly property bool canSave: nameField.text.trim() !== "" && (!showsOpeningBalance || openingValid)
                                    && (!offersIban || ibanValid)
    sheetWidth: 440
    onClosed: { accountID = null; if (AppModel.iconColorTarget && AppModel.iconColorTarget.host === "settings") AppModel.iconColorTarget = null }

    function edit(id) {
        const a = AppModel.accountsByID[id]
        if (!a) return
        accountID = id
        original = a
        nameField.text = a.name
        ownerField.text = a.owner || ""
        ibanField.text = AppModel.groupedIBAN(a.iban || "")
        // -1 = a kind the picker does not list: nothing selected, and `save` keeps the stored kind
        kindBox.currentIndex = AppModel.accountKindChoices.findIndex(k => k.id === a.kind)
        showsOpeningBalance = AppModel.canSetOpeningBalance(a)
        openingField.text = a.opening_balance_cents !== null && a.opening_balance_cents !== undefined ? Fmt.plain(a.opening_balance_cents) : ""
        noteField.text = a.note || ""
        const label = a.bank_label === undefined ? null : a.bank_label
        bankChoiceBox.currentIndex = label === null ? 0 : label === "" ? 2 : 1
        bankLabelField.text = label || ""
        archivedBox.checked = a.archived_unix !== null
        open()
        nameField.forceActiveFocus()
    }

    function save() {
        if (!original || !account || !canSave) return
        // a copy: each successful write moves its field's baseline, so after a failed later write
        // a retry still compares against what is stored (untouched fields keep the opening value)
        const a = Object.assign({}, original)
        const newName = nameField.text.trim()
        const owner = ownerField.text.trim()
        const kind = pickedKind
        const note = noteField.text.trim()
        const bankLabel = bankLabelValue()
        // the typed IBAN first (#2607): refused (another account holds it), nothing else is written
        const storedIban = (a.iban || "").replace(/\s/g, "").toUpperCase()
        if (offersIban && ibanTrimmed !== storedIban) { if (!AppModel.setAccountIban(a.id, ibanTrimmed)) return; a.iban = ibanTrimmed; original = Object.assign({}, a) }
        if (newName !== a.name) { if (!AppModel.renameAccount(a.id, newName)) return; a.name = newName; original = Object.assign({}, a) }
        if (owner !== (a.owner || "")) { if (!AppModel.setAccountOwner(a.id, owner)) return; a.owner = owner; original = Object.assign({}, a) }
        if (kind !== a.kind && !offline) { if (!AppModel.setAccountKind(a.id, kind)) return; a.kind = kind; original = Object.assign({}, a) }
        if (note !== (a.note || "")) { if (!AppModel.setAccountNote(a.id, note)) return; a.note = note; original = Object.assign({}, a) }
        const storedLabel = a.bank_label === undefined ? null : a.bank_label
        if (bankLabel !== storedLabel) { if (!AppModel.setAccountBankLabel(a.id, bankLabel)) return; a.bank_label = bankLabel; original = Object.assign({}, a) }
        if (showsOpeningBalance) {
            const text = openingField.text.trim()
            const stored = a.opening_balance_cents === undefined ? null : a.opening_balance_cents
            try {
                if (text === "") {
                    if (stored !== null) AppModel.setOpeningBalance(a.id, null, "")
                } else if (openingCents !== null && openingCents !== stored) {
                    AppModel.setOpeningBalance(a.id, openingCents, a.opening_balance_date || "")
                }
            } catch (e) {
                AppModel.errorMessage = AppModel.parseCoreError(e.message).message
                return
            }
        }
        // last: archiving reloads everything
        const archived = archivedBox.checked
        close()
        if (archived !== (a.archived_unix !== null)) AppModel.setAccountArchived(a, archived)
    }

    /// The Stichtag sheet is its own sheet: this one makes room first; unsaved input is lost.
    function openCalibration() {
        const a = account
        if (!a) return
        close()
        AppModel.openOpeningBalance(a)
    }

    ColumnLayout {
        width: sheet.availableWidth
        spacing: 14
        Text { text: qsTr("Kontoeinstellungen"); font.pixelSize: Theme.title3; font.weight: Font.Bold; color: Theme.text }
        GridLayout {
            Layout.fillWidth: true
            columns: 2
            columnSpacing: 12; rowSpacing: 8
            // Kontoname with the Symbol & Farbe button (applies at once)
            FieldLabel { text: qsTr("Kontoname") }
            RowLayout {
                Layout.fillWidth: true
                spacing: 8
                Rectangle {
                    id: symbolButton
                    implicitWidth: signetRow.implicitWidth + 12; implicitHeight: Math.max(26, signetRow.implicitHeight + 6)
                    radius: 6
                    color: symbolHover.hovered ? Theme.withAlpha(Theme.secondary, 0.18) : Theme.withAlpha(Theme.secondary, 0.1)
                    border.color: Theme.border
                    Accessible.role: Accessible.Button
                    Accessible.name: qsTr("Symbol & Farbe …")
                    ToolTip.visible: symbolHover.hovered; ToolTip.delay: 600; ToolTip.text: qsTr("Symbol & Farbe …")
                    HoverHandler { id: symbolHover }
                    RowLayout {
                        id: signetRow
                        anchors.centerIn: parent
                        spacing: 2
                        AccountSignet { account: sheet.account; size: 20
                                        tintColor: sheet.account ? AppModel.accountColor(sheet.account.id) : Theme.secondary }
                        SFIcon { symbol: "chevron.down"; size: 8; color: Theme.secondary }
                    }
                    TapHandler {
                        onTapped: {
                            const p = symbolButton.mapToItem(null, 0, symbolButton.height + 6)
                            iconPopover.x = Math.max(8, Math.min(p.x, (Overlay.overlay ? Overlay.overlay.width : 1000) - iconPopover.width - 8))
                            iconPopover.y = Math.max(8, Math.min(p.y, (Overlay.overlay ? Overlay.overlay.height : 800) - 560))
                            AppModel.iconColorTarget = { type: "account", id: sheet.accountID, host: "settings" }
                        }
                    }
                }
                TextField { id: nameField; Layout.fillWidth: true; onAccepted: sheet.save(); Sensitive {} }
            }
            FieldLabel { text: qsTr("Kontoinhaber") }
            TextField { id: ownerField; Layout.fillWidth: true; onAccepted: sheet.save(); Sensitive {} }
            // an offline account is always cash (#679)
            FieldLabel { visible: !sheet.offline; text: qsTr("Kontoart") }
            AppComboBox { id: kindBox; visible: !sheet.offline
                          Layout.fillWidth: true; model: AppModel.accountKindChoices; textRole: "text" }
            FieldLabel { visible: sheet.showsOpeningBalance; text: qsTr("Startsaldo") }
            RowLayout {
                visible: sheet.showsOpeningBalance
                Layout.fillWidth: true
                spacing: 6
                TextField {
                    id: openingField
                    Layout.fillWidth: true
                    horizontalAlignment: TextInput.AlignRight; font.features: { "tnum": 1 }
                    placeholderText: qsTr("z. B. %1").arg(Fmt.plain(125000))
                    color: sheet.openingValid ? Theme.text : Theme.negative
                    onAccepted: sheet.save()
                    Sensitive { amounts: true }
                }
                Text { text: sheet.account ? sheet.account.currency : ""; font.pixelSize: Theme.body; color: Theme.secondary }
            }
            Item { visible: sheet.showsOpeningBalance; implicitWidth: 1; implicitHeight: 1 }
            Button {
                visible: sheet.showsOpeningBalance
                text: qsTr("Stichtag und Kalibrierung …")
                font.pixelSize: Theme.body
                contentItem: Text { text: parent.text; font: parent.font; color: Theme.accent }
                background: Item {}
                ToolTip.visible: hovered; ToolTip.delay: 600
                ToolTip.text: qsTr("Startsaldo ab einem Stichtag oder passend zu einem Kontostand eintragen")
                onClicked: sheet.openCalibration()
                Accessible.role: Accessible.Button
                HoverHandler { cursorShape: Qt.PointingHandCursor }
            }
            // Kontonummer, IBAN, Bank: only shown with a value; they come from the bank or the import
            FieldLabel { visible: numberValue.text !== ""; text: qsTr("Kontonummer") }
            ReadOnlyValue { id: numberValue; text: sheet.account ? sheet.account.account_number || "" : "" }
            FieldLabel { visible: ibanValue.visible; text: qsTr("IBAN") }
            ReadOnlyValue { id: ibanValue; visible: !sheet.offersIban && text !== ""; text: sheet.account ? sheet.account.iban || "" : "" }
            // the bank delivers no IBAN (#2607): typed in here, the account becomes a target of an Umbuchung
            FieldLabel { visible: sheet.offersIban; text: qsTr("IBAN") }
            ColumnLayout {
                visible: sheet.offersIban
                Layout.fillWidth: true
                spacing: 4
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8
                    TextField {
                        id: ibanField
                        Layout.fillWidth: true
                        placeholderText: "DE00 0000 0000 0000 0000 00"
                        font.family: "monospace"
                        inputMethodHints: Qt.ImhNoPredictiveText | Qt.ImhPreferUppercase
                        onTextEdited: {
                            const g = AppModel.groupedIBAN(text)
                            if (g === text) return
                            // setting `text` puts the cursor at the end: keep it after the same character
                            const before = text.slice(0, cursorPosition).replace(/[^A-Za-z0-9]/g, "").length
                            text = g
                            let pos = 0
                            for (let seen = 0; pos < g.length && seen < before; pos++) if (g[pos] !== " ") seen++
                            cursorPosition = pos
                        }
                        onAccepted: sheet.save()
                        Sensitive {}
                    }
                    ValidMark { visible: sheet.ibanTrimmed !== ""; ok: sheet.ibanValid
                                ToolTip.text: sheet.ibanValid ? qsTr("Prüfsumme korrekt") : qsTr("IBAN ungültig (Prüfsumme/Länge)") }
                }
                Text { text: qsTr("Die Bank liefert für dieses Konto keine IBAN. Mit IBAN steht es bei Umbuchungen als Ziel zur Wahl.")
                       font.pixelSize: Theme.caption; color: Theme.tertiary; wrapMode: Text.WordWrap; Layout.fillWidth: true }
            }
            FieldLabel { visible: bankValue.text !== ""; text: qsTr("Bank") }
            // a login's name follows its display name in Einstellungen › Banken (#1467)
            ReadOnlyValue { id: bankValue
                            text: !sheet.account || !sheet.account.bank_name ? ""
                                : sheet.account.connection_id === null || sheet.account.connection_id === undefined ? sheet.account.bank_name
                                : qsTr("%1 (vom Bankzugang)").arg(sheet.account.bank_name) }
            // Bank in der Seitenleiste: Standard (the bank name), Eigener Name or Ausblenden (#1467)
            FieldLabel { text: qsTr("Bank in der Seitenleiste") }
            AppComboBox { id: bankChoiceBox; Layout.fillWidth: true; model: sheet.bankChoices; textRole: "text" }
            FieldLabel { visible: sheet.bankChoice === "custom"; text: qsTr("Eigener Name") }
            TextField {
                id: bankLabelField
                visible: sheet.bankChoice === "custom"
                Layout.fillWidth: true
                placeholderText: sheet.account && sheet.account.bank_name ? sheet.account.bank_name : qsTr("z. B. Haushalt")
                onAccepted: sheet.save()
                Sensitive {}
            }
            // Konto-Notiz: the label next to the editor's top edge
            FieldLabel { text: qsTr("Konto-Notiz"); Layout.alignment: Qt.AlignRight | Qt.AlignTop; Layout.topMargin: 6 }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 4
                ScrollView {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 80
                    ScrollBar.vertical: ScrollViewBar {}
                    TextArea {
                        id: noteField
                        wrapMode: TextEdit.Wrap
                        font.pixelSize: Theme.body
                        background: Rectangle { radius: 6; color: "transparent"; border.color: Theme.withAlpha(Theme.tertiary, 0.5) }
                        Sensitive {}
                    }
                }
                Text { text: qsTr("Erscheint unter dem Kontonamen in der Kontoansicht."); font.pixelSize: Theme.caption; color: Theme.tertiary
                       wrapMode: Text.WordWrap; Layout.fillWidth: true }
            }
            Item { implicitWidth: 1; implicitHeight: 1 }
            CheckBox { id: archivedBox; text: qsTr("Das Konto wurde aufgelöst") }
        }
        RowLayout {
            Layout.fillWidth: true
            Item { Layout.fillWidth: true }
            Button { text: qsTr("Abbrechen"); onClicked: sheet.close() }
            Button { text: qsTr("Sichern"); highlighted: true; enabled: sheet.canSave; onClicked: sheet.save() }
        }
    }

    // the "Symbol & Farbe" popover of this sheet (capturablePopover), over the sheet; modal
    // without dimming and with the focus, so Esc closes only the popover, not the sheet with
    // its unsaved input
    IconColorPopover { id: iconPopover; host: "settings"; parent: Overlay.overlay; z: 20; modal: true; dim: false; focus: true }

    /// TransferSheet.qml › ValidMark: the check mark or cross beside the IBAN field.
    component ValidMark: SFIcon {
        property bool ok
        symbol: ok ? "checkmark.circle.fill" : "xmark.circle.fill"
        size: 16
        color: ok ? Theme.inflow : Theme.negative
        HoverHandler { id: hover }
        ToolTip.visible: hover.hovered && ToolTip.text !== ""
        Accessible.role: Accessible.Graphic
        Accessible.name: ToolTip.text
    }
    component FieldLabel: Text {
        font.pixelSize: Theme.body; color: Theme.text
        Layout.alignment: Qt.AlignRight | Qt.AlignVCenter
    }
    /// LabeledContent(label) { Text(verbatim: value).textSelection(.enabled) }: shown only with a value,
    /// each value can be selected and copied on its own.
    component ReadOnlyValue: TextEdit {
        visible: text !== ""
        readOnly: true; selectByMouse: true
        font.pixelSize: Theme.body; color: Theme.text
        Layout.fillWidth: true
        Sensitive {}
    }
}
