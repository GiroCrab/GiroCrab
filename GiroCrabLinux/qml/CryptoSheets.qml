import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// CryptoHoldingsUI.swift › cryptoHoldingSheets(_:) (#1836): "Neuer Crypto-Bestand …", the position
// sheet and the question of "Position löschen …", driven by Crypto.
Item {
    // NewCryptoAccountSheet: a name, then an empty depot
    Sheet {
        id: newAccount
        sheetWidth: 420
        visible: Crypto.showNewAccount
        onAboutToShow: { nameField.text = ""; Qt.callLater(() => nameField.forceActiveFocus()) }
        onClosed: Crypto.showNewAccount = false
        function create() {
            const id = AppModel.run(() => AppModel.core("create_crypto_account", { name: nameField.text }))
            if (id === undefined) return
            close()
            Crypto.created(id)
        }
        ColumnLayout {
            width: newAccount.availableWidth
            spacing: 14
            Text { text: qsTr("Neuer Crypto-Bestand"); font.pixelSize: Theme.title3; font.weight: Font.Bold; color: Theme.text; Accessible.role: Accessible.Heading }
            RowLayout {
                Layout.fillWidth: true
                spacing: 12
                Text { text: qsTr("Name"); font.pixelSize: Theme.body; color: Theme.text }
                TextField { id: nameField; Layout.fillWidth: true; placeholderText: qsTr("z. B. Hardware-Wallet")
                            Accessible.name: qsTr("Name"); onAccepted: newAccount.create(); Sensitive {} }
            }
            Text { text: qsTr("Ein Depot ohne Bank. Die Positionen tragen Sie selbst ein; die Kurse kommen auf Anforderung.")
                   font.pixelSize: Theme.caption; color: Theme.secondary; wrapMode: Text.WordWrap; Layout.fillWidth: true }
            RowLayout {
                Layout.fillWidth: true
                Button { text: qsTr("Abbrechen"); onClicked: newAccount.close() }
                Item { Layout.fillWidth: true }
                Button { text: qsTr("Anlegen"); highlighted: true; onClicked: newAccount.create() }
            }
        }
    }

    // CryptoPositionSheet: ticker, quantity and an optional purchase price per unit. The ticker's
    // price is fetched first: an unknown ticker is refused, a network problem saves the position
    // without a price and says so.
    Sheet {
        id: position
        sheetWidth: 460
        visible: Crypto.editor !== null
        /// kept here: the sheet closes (and clears Crypto.editor) before an answer may arrive
        property var request: null
        property string prefilledQuantity: ""
        /// the stored purchase price and how it was prefilled: unchanged, the stored one is saved
        property string storedText: ""
        property var storedPrice: null
        property bool busy: false
        property string error: ""
        /// the stored values of an edited position could not be read: saving would drop its purchase price
        property bool loadFailed: false
        /// counts the openings: an answer for an earlier opening (closed with Escape meanwhile) is dropped
        property int opening: 0
        readonly property string ticker: Crypto.ticker(symbolField.text)
        readonly property var quantity: request ? Crypto.quantity(quantityField.text, prefilledQuantity, request.quantity) : null
        readonly property var purchase: Crypto.purchase(purchaseField.text, storedPrice === null ? null : storedText, storedPrice)
        readonly property bool valid: ticker !== "" && quantity !== null && purchase.ok && !loadFailed

        onAboutToShow: {
            request = Crypto.editor
            opening++
            busy = false; error = ""; loadFailed = false
            storedText = ""; storedPrice = null
            symbolField.text = request.previousSymbol || ""
            quantityField.text = request.quantity > 0 ? NumberText.format(request.quantity, 8) : ""
            prefilledQuantity = quantityField.text
            purchaseField.text = ""
            // the depot row holds the purchase price in whole cents only: the unrounded one is read here
            if (request.previousSymbol !== null) {
                const listed = AppModel.run(() => AppModel.core("list_crypto_positions", { account_id: request.accountId }))
                loadFailed = !listed
                if (loadFailed) error = qsTr("Die Position konnte nicht gelesen werden.")
                const held = listed ? listed.find(p => p.symbol === request.previousSymbol) : null
                if (held && held.purchase_price_eur !== null && held.purchase_price_eur !== undefined) {
                    storedText = NumberText.formatPrice(held.purchase_price_eur)
                    storedPrice = held.purchase_price_eur
                    purchaseField.text = storedText
                }
            }
            Qt.callLater(() => symbolField.forceActiveFocus())
        }
        onClosed: { opening++; Crypto.editor = null }

        function save() {
            if (!valid || busy || !request) return
            const r = request, ticker = position.ticker, quantity = position.quantity, price = purchase.price
            const gen = AppModel.vaultGeneration, turn = opening
            busy = true
            error = ""
            AppModel.coreAsync("fetch_crypto_price", { symbol: ticker }, () => {
                Crypto.pricesLogged()
                if (gen === AppModel.vaultGeneration && turn === opening) store(r, ticker, quantity, price, false)
            }, err => {
                Crypto.pricesLogged()
                if (gen !== AppModel.vaultGeneration || turn !== opening) return
                const e = AppModel.parseCoreError(err)
                if (e.kind === "InvalidInput") { busy = false; error = e.message; return }
                store(r, ticker, quantity, price, true)
            })
        }
        function store(r, ticker, quantity, price, priceMissing) {
            busy = false
            try {
                AppModel.core("save_crypto_position", { account_id: r.accountId, previous_symbol: r.previousSymbol,
                                                        symbol: ticker, quantity: quantity, purchase_price_eur: price })
            } catch (e) {
                error = AppModel.parseCoreError(e.message).message
                // the price fetched first is stored already: show it
                if (!priceMissing) Crypto.changed()
                return
            }
            Crypto.changed()
            if (priceMissing) AppModel.toast = qsTr("Gespeichert, aber der Kurs für %1 konnte nicht geladen werden.").arg(ticker)
            close()
        }

        ColumnLayout {
            width: position.availableWidth
            spacing: 14
            Text { text: position.request && position.request.previousSymbol !== null ? qsTr("Position bearbeiten") : qsTr("Position hinzufügen")
                   font.pixelSize: Theme.title3; font.weight: Font.Bold; color: Theme.text; Accessible.role: Accessible.Heading }
            GridLayout {
                Layout.fillWidth: true
                columns: 2
                columnSpacing: 12; rowSpacing: 8
                // save() works with the values it started with: no edits while it runs
                enabled: !position.busy
                Text { text: qsTr("Kürzel"); font.pixelSize: Theme.body; color: Theme.text; Layout.alignment: Qt.AlignRight }
                TextField { id: symbolField; Layout.fillWidth: true; placeholderText: qsTr("z. B. BTC"); Accessible.name: qsTr("Kürzel")
                            onAccepted: position.save(); Sensitive { labels: true; when: symbolField.text !== "" } }
                Text { text: qsTr("Stückzahl"); font.pixelSize: Theme.body; color: Theme.text; Layout.alignment: Qt.AlignRight }
                TextField { id: quantityField; Layout.fillWidth: true; placeholderText: qsTr("z. B. %1").arg(NumberText.format(0.25)); Accessible.name: qsTr("Stückzahl")
                            onAccepted: position.save(); Sensitive { amounts: true; when: quantityField.text !== "" } }
                Text { text: qsTr("Einstandskurs pro Stück (EUR, optional)"); font.pixelSize: Theme.body; color: Theme.text
                       Layout.alignment: Qt.AlignRight; Layout.maximumWidth: 180; wrapMode: Text.WordWrap; horizontalAlignment: Text.AlignRight }
                TextField { id: purchaseField; Layout.fillWidth: true; placeholderText: qsTr("z. B. %1").arg(Fmt.plain(3000000))
                            Accessible.name: qsTr("Einstandskurs pro Stück (EUR, optional)")
                            onAccepted: position.save(); Sensitive { amounts: true; when: purchaseField.text !== "" } }
            }
            Text {
                visible: quantityField.text !== "" && position.quantity === null
                Layout.fillWidth: true; wrapMode: Text.WordWrap
                text: qsTr("Bitte eine Stückzahl größer als 0 eingeben.")
                font.pixelSize: Theme.caption; color: Theme.negative
            }
            Text {
                visible: !position.purchase.ok
                Layout.fillWidth: true; wrapMode: Text.WordWrap
                text: qsTr("Bitte einen Betrag von 0 oder mehr eingeben.")
                font.pixelSize: Theme.caption; color: Theme.negative
            }
            Text {
                visible: position.error !== ""
                Layout.fillWidth: true; wrapMode: Text.WordWrap
                text: position.error; font.pixelSize: Theme.caption; color: Theme.negative
                // the message can name the ticker, like the field above
                Sensitive { labels: true }
            }
            RowLayout {
                Layout.fillWidth: true
                Button { text: qsTr("Abbrechen"); enabled: !position.busy; onClicked: position.close() }
                Item { Layout.fillWidth: true }
                BusyIndicator { visible: position.busy; running: visible; implicitWidth: 20; implicitHeight: 20; padding: 0 }
                Button { text: qsTr("Speichern"); highlighted: true; enabled: position.valid && !position.busy; onClicked: position.save() }
            }
        }
    }

    // .alert("Position löschen?")
    ConfirmDialog {
        visible: Crypto.deleting !== null
        heading: qsTr("Position löschen?")
        message: qsTr("Die Position wird aus dem Bestand entfernt.")
        actionTitle: qsTr("Löschen")
        // kept here: the dialog closes (and clears `deleting`) before `confirmed` arrives
        property var target: null
        onAboutToShow: target = Crypto.deleting
        onConfirmed: { const r = target; target = null; if (r) Crypto.deletePosition(r) }
        onClosed: Crypto.deleting = null
    }
}
