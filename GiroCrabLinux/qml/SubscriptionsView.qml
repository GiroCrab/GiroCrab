import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// SubscriptionsView.swift: „Abos & Verträge“ (GitHub #1787, docs/ABOS_UI.md). Divided into expenses
// and incomes, then by rhythm or by active / inactive; amounts in the own rhythm or converted to one
// period. State: Subscriptions.qml; the contract fields are in the inspector (SubscriptionInspector.qml).
Rectangle {
    id: view
    color: Theme.canvas

    Component.onCompleted: Subscriptions.open()
    Component.onDestruction: Subscriptions.active = false

    property string search: ""
    property string statusFilter: "all"
    property string kindFilter: "all"
    /// A rhythm group, or "" for all.
    property string rhythmFilter: ""
    readonly property var prefs: Subscriptions.prefs
    readonly property int activeFilters: (kindFilter === "all" ? 0 : 1) + (rhythmFilter === "" ? 0 : 1)
                                         + (statusFilter === "all" ? 0 : 1) + (prefs.hideEnded ? 1 : 0)
    readonly property var shown: {
        const q = search.trim().toLowerCase()
        return Subscriptions.items.filter(i => Subscriptions.statusMatches(statusFilter, i) && Subscriptions.kindMatches(kindFilter, i)
            && !(prefs.hideEnded && i.isEnded && statusFilter !== "inactive")
            && (rhythmFilter === "" || i.group === rhythmFilter)
            && (q === "" || i.name.toLowerCase().indexOf(q) >= 0 || i.details.note.toLowerCase().indexOf(q) >= 0
                // a renamed series is still found by the name the detection gave it (#2026)
                || (i.series !== null && i.series.name.toLowerCase().indexOf(q) >= 0)))
    }
    /// The list flattened: kind header, group header, rows.
    readonly property var entries: {
        const out = []
        for (const income of [false, true]) {
            const part = shown.filter(i => i.isIncome === income)
            if (!part.length) continue
            out.push({ type: "kind", income: income, count: part.length })
            const section = (title, members, rhythm) => {
                if (!members.length) return
                if (title !== null) out.push({ type: "group", title: title, items: members, rhythm: rhythm })
                for (const m of Subscriptions.sorted(members, prefs.sort)) out.push({ type: "row", item: m })
            }
            if (prefs.grouping === "rhythm")
                for (const g of Subscriptions.groups) section(Subscriptions.groupTitle(g), part.filter(i => i.group === g), g)
            else if (prefs.grouping === "activity") {
                section(qsTr("Aktiv"), part.filter(i => i.isActive), null)
                section(qsTr("Inaktiv"), part.filter(i => !i.isActive), null)
            } else section(null, part, null)
        }
        return out
    }

    ScrollView {
        anchors.fill: parent
        contentWidth: availableWidth
        ScrollBar.vertical: AppScrollBar {}
        ColumnLayout {
            width: parent.width
            spacing: 12

            // MARK: overview
            ColumnLayout {
                Layout.fillWidth: true; Layout.topMargin: 16; Layout.leftMargin: 20; Layout.rightMargin: 20
                spacing: 4
                Text { text: qsTr("Abos & Verträge"); font.pixelSize: Theme.title2; font.weight: Font.DemiBold; color: Theme.text }
                Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                       text: qsTr("Wiederkehrende Ausgaben und Einnahmen, die du als Abo oder Vertrag markiert hast, und selbst angelegte Einträge. Die Beträge stehen im eigenen Turnus oder umgerechnet.") }
            }
            // controls: they wrap when the column is narrow
            Flow {
                Layout.fillWidth: true; Layout.leftMargin: 20; Layout.rightMargin: 20
                spacing: 10
                TextField {
                    width: Math.min(240, Math.max(140, parent.width * 0.3))
                    placeholderText: qsTr("Suchen")
                    text: view.search
                    onTextChanged: view.search = text
                    Accessible.name: qsTr("Suchen")
                }
                AppComboBox {
                    width: 170 * Theme.textScale
                    model: ["name", "yearlyAmount", "nextPayment", "deadline"].map(s => Subscriptions.sortTitle(s))
                    currentIndex: ["name", "yearlyAmount", "nextPayment", "deadline"].indexOf(view.prefs.sort)
                    onActivated: i => view.prefs.sort = ["name", "yearlyAmount", "nextPayment", "deadline"][i]
                    Accessible.name: qsTr("Sortieren")
                    ToolTip.visible: hovered; ToolTip.delay: 600; ToolTip.text: qsTr("Sortieren")
                }
                AppComboBox {
                    width: 170 * Theme.textScale
                    model: ["rhythm", "activity", "none"].map(g => Subscriptions.groupingTitle(g))
                    currentIndex: ["rhythm", "activity", "none"].indexOf(view.prefs.grouping)
                    onActivated: i => view.prefs.grouping = ["rhythm", "activity", "none"][i]
                    Accessible.name: qsTr("Gruppieren")
                    ToolTip.visible: hovered; ToolTip.delay: 600; ToolTip.text: qsTr("Gruppieren")
                }
                AppComboBox {
                    width: 200 * Theme.textScale
                    model: Subscriptions.bases.map(b => Subscriptions.basisTitle(b))
                    displayText: Subscriptions.basisShortTitle(view.prefs.basis)
                    currentIndex: Subscriptions.bases.indexOf(view.prefs.basis)
                    onActivated: i => view.prefs.basis = Subscriptions.bases[i]
                    Accessible.name: qsTr("Beträge anzeigen")
                    ToolTip.visible: hovered; ToolTip.delay: 600; ToolTip.text: qsTr("Beträge im eigenen Turnus oder umgerechnet anzeigen")
                }
                Button {
                    text: view.activeFilters === 0 ? qsTr("Filter") : qsTr("Filter (%1)").arg(view.activeFilters)
                    icon.name: SF.icon(view.activeFilters === 0 ? "line.3.horizontal.decrease.circle" : "line.3.horizontal.decrease.circle.fill")
                    onClicked: filterMenu.popup()
                    ToolTip.visible: hovered; ToolTip.delay: 600; ToolTip.text: qsTr("Nach Art, Turnus und Status filtern")
                }
                Button {
                    text: qsTr("Abo hinzufügen …"); icon.name: SF.icon("plus")
                    onClicked: Subscriptions.showAdd = true
                }
            }
            // MARK: totals of the active subscriptions
            ColumnLayout {
                readonly property var active: view.shown.filter(i => i.isActive)
                visible: view.shown.length > 0
                Layout.fillWidth: true; Layout.leftMargin: 20; Layout.rightMargin: 20
                spacing: 8
                Flow {
                    Layout.fillWidth: true
                    spacing: 32
                    Repeater {
                        model: [false, true].filter(income => parent.parent.active.some(i => i.isIncome === income))
                        TotalColumn { required property bool modelData; income: modelData
                                      part: parent.parent.active.filter(i => i.isIncome === modelData) }
                    }
                }
                Text { text: qsTr("Aktive Abos: %1 · beendete nicht eingerechnet").arg(parent.active.length); font.pixelSize: Theme.caption; color: Theme.secondary }
            }

            // MARK: empty states
            ColumnLayout {
                visible: view.shown.length === 0
                Layout.fillWidth: true; Layout.topMargin: 40
                spacing: 8
                readonly property bool allEmpty: Subscriptions.items.length === 0
                SFIcon { Layout.alignment: Qt.AlignHCenter; symbol: parent.allEmpty ? "repeat.circle" : "magnifyingglass"; size: 36; color: Theme.tertiary }
                Text { Layout.alignment: Qt.AlignHCenter; text: parent.allEmpty ? qsTr("Keine Abos") : qsTr("Nichts gefunden")
                       font.pixelSize: Theme.title3; font.weight: Font.DemiBold; color: Theme.text }
                Text { Layout.alignment: Qt.AlignHCenter; Layout.preferredWidth: Math.min(420, view.width - 40)
                       horizontalAlignment: Text.AlignHCenter; wrapMode: Text.WordWrap; font.pixelSize: Theme.body; color: Theme.secondary
                       text: parent.allEmpty ? qsTr("Wähle erkannte wiederkehrende Buchungen aus oder lege ein Abo von Hand an. Verträge beim selben Anbieter erscheinen nur dann als eigene Einträge, wenn sich ihre Beträge deutlich unterscheiden.")
                                             : qsTr("Kein Abo passt zu Suche und Filtern.") }
                Button { visible: parent.allEmpty; Layout.alignment: Qt.AlignHCenter; text: qsTr("Abo hinzufügen …"); onClicked: Subscriptions.showAdd = true }
            }

            // MARK: list
            ColumnLayout {
                Layout.fillWidth: true; Layout.leftMargin: 20; Layout.rightMargin: 20; Layout.bottomMargin: 18
                spacing: 0
                Repeater {
                    model: view.entries
                    Loader {
                        required property var modelData
                        Layout.fillWidth: true
                        sourceComponent: modelData.type === "kind" ? kindHeader : modelData.type === "group" ? groupHeader : rowComponent
                        onLoaded: item.entry = modelData
                    }
                }
            }
        }
    }

    // MARK: filter menu
    AppMenu {
        id: filterMenu
        AppMenuItem { text: qsTr("Art"); enabled: false }
        AppMenuItem { text: Subscriptions.kindTitle("all"); checkable: true; checked: view.kindFilter === "all"; onTriggered: view.kindFilter = "all" }
        AppMenuItem { text: Subscriptions.kindTitle("expenses"); checkable: true; checked: view.kindFilter === "expenses"; onTriggered: view.kindFilter = "expenses" }
        AppMenuItem { text: Subscriptions.kindTitle("income"); checkable: true; checked: view.kindFilter === "income"; onTriggered: view.kindFilter = "income" }
        AppMenuSeparator {}
        AppMenuItem { text: qsTr("Turnus"); enabled: false }
        AppMenuItem { text: qsTr("Alle Turnusse"); checkable: true; checked: view.rhythmFilter === ""; onTriggered: view.rhythmFilter = "" }
        AppMenuItem { text: Subscriptions.groupTitle("monthly"); checkable: true; checked: view.rhythmFilter === "monthly"; onTriggered: view.rhythmFilter = "monthly" }
        AppMenuItem { text: Subscriptions.groupTitle("quarterly"); checkable: true; checked: view.rhythmFilter === "quarterly"; onTriggered: view.rhythmFilter = "quarterly" }
        AppMenuItem { text: Subscriptions.groupTitle("halfYearly"); checkable: true; checked: view.rhythmFilter === "halfYearly"; onTriggered: view.rhythmFilter = "halfYearly" }
        AppMenuItem { text: Subscriptions.groupTitle("yearly"); checkable: true; checked: view.rhythmFilter === "yearly"; onTriggered: view.rhythmFilter = "yearly" }
        AppMenuItem { text: Subscriptions.groupTitle("custom"); checkable: true; checked: view.rhythmFilter === "custom"; onTriggered: view.rhythmFilter = "custom" }
        AppMenuSeparator {}
        AppMenuItem { text: qsTr("Status"); enabled: false }
        AppMenuItem { text: Subscriptions.statusTitle("all"); checkable: true; checked: view.statusFilter === "all"; onTriggered: view.statusFilter = "all" }
        AppMenuItem { text: Subscriptions.statusTitle("active"); checkable: true; checked: view.statusFilter === "active"; onTriggered: view.statusFilter = "active" }
        AppMenuItem { text: Subscriptions.statusTitle("inactive"); checkable: true; checked: view.statusFilter === "inactive"; onTriggered: view.statusFilter = "inactive" }
        AppMenuItem { text: Subscriptions.statusTitle("cancelled"); checkable: true; checked: view.statusFilter === "cancelled"; onTriggered: view.statusFilter = "cancelled" }
        AppMenuItem { text: Subscriptions.statusTitle("deadlineSoon"); checkable: true; checked: view.statusFilter === "deadlineSoon"; onTriggered: view.statusFilter = "deadlineSoon" }
        AppMenuSeparator {}
        AppMenuItem { text: qsTr("Beendete ausblenden"); checkable: true; checked: view.prefs.hideEnded; onTriggered: view.prefs.hideEnded = !view.prefs.hideEnded }
        AppMenuItem { visible: view.activeFilters > 0; height: visible ? implicitHeight : 0; text: qsTr("Filter zurücksetzen")
                      onTriggered: { view.kindFilter = "all"; view.rhythmFilter = ""; view.statusFilter = "all"; view.prefs.hideEnded = false } }
    }

    /// One column of the totals: per month (or the chosen period) above per year, per currency.
    component TotalColumn: ColumnLayout {
        property bool income: false
        property var part: []
        // „Original“ has no single period for a sum: per month, like the year below it
        readonly property string main: view.prefs.basis === "original" ? "monthly" : view.prefs.basis
        readonly property string second: main === "yearly" ? "monthly" : "yearly"
        spacing: 3
        Text { text: parent.income ? qsTr("Einnahmen") : qsTr("Ausgaben"); font.pixelSize: Theme.callout; font.weight: Font.DemiBold; color: Theme.text }
        Repeater {
            model: Subscriptions.totals(parent.part, i => Subscriptions.cents(i, parent.main))
            Text { required property var modelData
                   text: Fmt.money(modelData.cents, modelData.currency) + " / " + Subscriptions.basisPeriod(parent.main)
                   font.pixelSize: Theme.title3; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                   color: modelData.cents > 0 ? Theme.inflow : Theme.text; Sensitive { amounts: true } }
        }
        Repeater {
            model: Subscriptions.totals(parent.part, i => Subscriptions.cents(i, parent.second))
            Text { required property var modelData
                   text: Fmt.money(modelData.cents, modelData.currency) + " / " + Subscriptions.basisPeriod(parent.second)
                   font.pixelSize: Theme.callout; font.features: { "tnum": 1 }; color: Theme.secondary; Sensitive { amounts: true } }
        }
    }

    /// „Ausgaben“ / „Einnahmen“ above the groups.
    Component {
        id: kindHeader
        RowLayout {
            property var entry: ({})
            spacing: 8
            SFIcon { Layout.topMargin: 18; symbol: entry.income ? "arrow.down.circle" : "arrow.up.circle"; size: 16
                     color: entry.income ? Theme.inflow : Theme.secondary }
            Text { Layout.topMargin: 18; text: entry.income ? qsTr("Einnahmen") : qsTr("Ausgaben"); font.pixelSize: Theme.title3; font.weight: Font.DemiBold; color: Theme.text }
            Text { Layout.topMargin: 18; text: "(" + (entry.count || 0) + ")"; font.pixelSize: Theme.caption; color: Theme.secondary }
            Item { Layout.fillWidth: true }
        }
    }

    /// "Vierteljährlich (1)" with the sum of its active subscriptions: in the own rhythm per payment and per
    /// year, otherwise one converted amount and the year.
    Component {
        id: groupHeader
        ColumnLayout {
            id: gh
            property var entry: ({ items: [] })
            readonly property var sums: {
                const active = (entry.items || []).filter(i => i.isActive)
                if (!active.length) return []
                const basis = view.prefs.basis
                if (basis === "original" && entry.rhythm) {
                    if (entry.rhythm === "custom") return []
                    const out = [Subscriptions.joined(Subscriptions.totals(active, i => i.amountCents)) + " / " + Subscriptions.perPeriod(entry.rhythm)]
                    if (entry.rhythm !== "yearly") out.push(Subscriptions.joined(Subscriptions.totals(active, i => i.yearlyCents)) + " / " + qsTr("Jahr"))
                    return out
                }
                const b = basis === "original" ? "monthly" : basis
                const out = [Subscriptions.joined(Subscriptions.totals(active, i => Subscriptions.cents(i, b))) + " / " + Subscriptions.basisPeriod(b)]
                if (b !== "yearly") out.push(Subscriptions.joined(Subscriptions.totals(active, i => i.yearlyCents)) + " / " + qsTr("Jahr"))
                return out
            }
            spacing: 6
            RowLayout {
                Layout.topMargin: 14
                spacing: 8
                Text { text: gh.entry.title || ""; font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text }
                Text { text: "(" + (gh.entry.items || []).length + ")"; font.pixelSize: Theme.caption; color: Theme.secondary }
                Item { Layout.fillWidth: true }
                Text { text: gh.sums.join("  ·  "); font.pixelSize: Theme.callout; font.features: { "tnum": 1 }; color: Theme.secondary
                       elide: Text.ElideLeft; Layout.maximumWidth: gh.width * 0.6; Sensitive { amounts: true } }
            }
            Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: Theme.border }
        }
    }

    Component { id: rowComponent; SubscriptionRow {} }
    SubscriptionAddSheet {}
}
