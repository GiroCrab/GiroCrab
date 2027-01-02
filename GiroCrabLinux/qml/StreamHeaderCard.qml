import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Qt.labs.qmlmodels

// BalanceHeaderView.swift › StreamHeaderCard: title, balance, chart, KPI tiles, filter row.
Card {
    id: card
    readonly property var account: AppModel.selectedAccount
    readonly property bool isDepot: account !== null && (account.kind === "Brokerage" || account.name.toLowerCase().indexOf("depot") >= 0)
    /// Sachwerte (#87): items instead of securities, a value chart, „Sachwert hinzufügen“.
    readonly property bool isTangible: account !== null && AppModel.isTangible(account.id)
    readonly property var selectedItem: account !== null ? AppModel.selectedAssetItem(account.id) : null
    /// The selected item's value instead of the account's.
    /// AppModel+Loading.swift › headerBalance (#1981): an offline loan shows its remaining debt as a positive "Restschuld".
    readonly property bool isOfflineLoan: account !== null && account.kind === "Loan" && OfflineAccounts.isOffline(account.id) && account.balance_cents <= 0
    /// BalanceHeaderView.swift (#1143): "Verfügbar X von Y" of a card whose issuer reports its credit
    /// line. The bank's own available figure wins (#2626): it also deducts pending payments.
    function creditLine(a) {
        if (!a) return ""
        const has = v => v !== null && v !== undefined
        const limit = has(a.credit_limit_cents) ? a.credit_limit_cents : null
        const available = has(a.available_credit_cents) ? a.available_credit_cents
                        : limit !== null && !a.balance_unknown ? Math.max(0, limit + a.balance_cents) : null
        if (available === null) return ""
        return limit !== null ? qsTr("Verfügbar %1 von %2").arg(Fmt.money(available, a.currency)).arg(Fmt.money(limit, a.currency))
                              : qsTr("Verfügbar %1").arg(Fmt.money(available, a.currency))
    }
    // Presentation only; booked balances and past chart points remain unchanged.
    readonly property var visaUsed: Fmt.visaUsedCredit(account, AppModel.uiDefaults.amazonVisaUsedCredit)
    readonly property bool usesVisaHeader: !selectedItem && !!AppModel.headerBalance && visaUsed !== null
    readonly property var balance: selectedItem
        ? { label: selectedItem.sold ? qsTr("Verkauft") : qsTr("Wert heute"), cents: selectedItem.holding.value_cents }
        : isOfflineLoan && AppModel.headerBalance && !AppModel.headerTotalSplit
        ? { label: qsTr("Restschuld"), cents: -account.balance_cents }
        : usesVisaHeader
        ? { label: qsTr("Verbraucht"), cents: visaUsed }
        : AppModel.displayHeaderBalance
    // Keep existing copy behavior for unadjusted amounts; protect the new card and total figures.
    readonly property bool usesVisaBalance: usesVisaHeader || (!selectedItem && !isOfflineLoan && !!balance && !!AppModel.headerBalance && balance.cents !== AppModel.headerBalance.cents)
    /// The figure is missing a balance no bank has reported yet: "—" instead of a sum with a placeholder 0.
    readonly property bool balanceUnknown: !selectedItem && !usesVisaHeader && (account !== null ? !!account.balance_unknown
        : Fmt.hasUnknown(AppModel.displayHeaderAccounts, AppModel.displayHeaderTotalSplit ? AppModel.displayHeaderTotalSplit.currency : "EUR"))
    readonly property bool balanceCopyAllowed: !!balance && !balanceUnknown && (!usesVisaBalance || (AppModel.isUnlocked && AppModel.allowsBookingCopy))
    /// Sachwerte: "Sachwerte · Auto (Kombi)" while an item is selected, else "Sachwerte · Gesamt".
    readonly property string headerTitle: isTangible ? AppModel.title + " · " + (selectedItem ? selectedItem.setup.name : qsTr("Gesamt")) : AppModel.title
    /// The item's history follows the selected period like the account chart.
    readonly property var chartPoints: {
        if (!selectedItem) return AppModel.displayHistory
        const r = AppModel.periodRange()
        return AppModel.selectedAssetHistory.filter(p => (!r[0] || p.date >= r[0]) && (!r[1] || p.date <= r[1]))
    }
    /// AccountCopyMenu.bankDetails: name, IBAN and bank as a block for an e-mail.
    function bankDetails(bic) {
        const a = account
        const bank = bic ? (a.bank_name ? "BIC: " + bic + " (" + a.bank_name + ")" : "BIC: " + bic) : (a.bank_name ? "Bank: " + a.bank_name : "")
        return [a.owner ? "Name: " + a.owner : "", "IBAN: " + Fmt.iban(a.iban), bank].filter(s => s).join("\n")
    }
    readonly property int openFixed: AppModel.recurringMonth ? AppModel.recurringMonth.items.filter(i => !i.booked && i.amount_cents < 0).length : 0
    /// `@AppStorage(ViewLayout.compactHeaderKey)`: title, balance and the filter row only (#358).
    readonly property bool compact: AppModel.compactHeader
    /// StreamHeaderCard.Part (#3102): false = the figures on the header band, true = only the filter
    /// row, an area of its own below the band (BookingStreamView), the same with the header minimised.
    property bool filterPart: false
    readonly property string compactHeaderTitle: compact ? qsTr("Kopfbereich einblenden") : qsTr("Kopfbereich minimieren")
    readonly property bool isCategory: AppModel.sidebarSelection.startsWith("category:")
    readonly property bool showAnalytics: AppModel.uiDefaults.showAccountAnalytics
    /// Whether a control of the filter row applies here (BalanceHeaderView.swift › filterControl).
    function showsControl(id) {
        switch (id) {
        case "tags": return TagFilter.available
        case "accounts": return AppModel.showsAccountFilter && AppModel.accountFilterCandidates.length > 1
        case "reset": return ListFilters.hasActive
        case "documents": return account !== null
        case "refreshAccount": return account !== null && account.connection_id !== null
        case "analytics": return AppModel.showStatistics && AppModel.sidebarSelection !== "all" && AppModel.scope !== "Investments" && AppModel.allAccounts.length > 0
        default: return true
        }
    }
    /// accountHolderLine (#606): the account holder under the bank/IBAN line; "" when empty.
    readonly property string holder: account ? (account.owner || "").trim() : ""

    // Header chart (#634): chart and HeaderChartControls below it; „Ausgeblendet“ folds only the
    // chart. The chart follows only „Diagramm anzeigen“, the KPIs follow „Auswertungen anzeigen“ (#1760).
    // Depots and Sachwerte keep their own value chart without the controls (no pie).
    readonly property bool showsChartArea: !compact && AppModel.scope !== "Investments" && (!isDepot || isTangible)
    readonly property bool hasChartControls: showsChartArea && !isDepot
    readonly property bool chartShown: showsChartArea && (isDepot || !BalanceChartPrefs.collapsed)
    readonly property bool showsKpis: !isDepot && !compact && AppModel.showStatistics
    readonly property bool pie: !isDepot && BalanceChartPrefs.style === "pie"

    // ViewLayout.cardPadding / cardVerticalPadding(collapsed:) (#603)
    padding: 12
    verticalPadding: filterPart ? 8 : compact ? 4 : 12

    // the figures on the band; the filter row below it (#3102) builds none of them
    Loader { active: !card.filterPart; width: parent.width; sourceComponent: figures }
    Component { id: figures
    ColumnLayout {
        spacing: 8   // ViewLayout.cardSpacing
        RowLayout {
            Layout.fillWidth: true
            // Minimise the header: more room for the booking list (GitHub #358); CardChevron (#603).
            CardChevron { onBand: true
                Layout.alignment: card.compact ? Qt.AlignVCenter : Qt.AlignTop
                collapsed: card.compact; customTitle: card.compactHeaderTitle
                onToggled: AppModel.compactHeader = !AppModel.compactHeader
            }
            ColumnLayout {
                spacing: 3
                Layout.fillWidth: true
                Layout.maximumWidth: implicitWidth
                Layout.alignment: card.compact ? Qt.AlignVCenter : Qt.AlignTop
                // minimised: .subheadline instead of .title2 (#603)
                Text { text: card.headerTitle; font.pixelSize: card.compact ? Theme.subheadline + 1 : Theme.title2 + 3; font.weight: Font.DemiBold; color: HeaderBand.text; elide: Text.ElideRight; Layout.fillWidth: true
                       Sensitive { labels: card.account === null } }   // an account name, or a group / category
                Text {
                    visible: !card.compact && text !== ""
                    // BalanceHeaderView.swift › accountSubtitle: "Offline note · bank · IBAN"
                    text: card.account ? [OfflineAccounts.isOffline(card.account.id) ? OfflineAccounts.subtitle(card.account) : "",
                                          BookingHeaderLayout.store.headerShowBankName ? card.account.bank_name : "",
                                          BookingHeaderLayout.store.headerShowAccountIdentifier ? Fmt.iban(card.account.iban) : ""].filter(s => s).join(" · ") : AppModel.lastSyncText
                    font.pixelSize: Theme.caption; color: HeaderBand.secondary
                    Sensitive { when: card.account !== null }   // IBAN
                }
                // BalanceHeaderView.swift: the account holder under the bank/IBAN line (#606)
                Text {
                    visible: card.holder !== "" && !card.compact && BookingHeaderLayout.store.headerShowAccountHolder
                    text: card.holder; font.pixelSize: Theme.caption; color: HeaderBand.secondary
                    elide: Text.ElideRight; Layout.fillWidth: true
                    HoverHandler { id: holderHover }
                    ToolTip.visible: holderHover.hovered; ToolTip.delay: 600; ToolTip.text: AppModel.masking(card.holder)
                    Sensitive {}
                }
                // BalanceHeaderView.swift: the account note (AccountEditSheet, #605)
                Text {
                    readonly property string note: card.account ? (card.account.note || "") : ""
                    visible: note !== "" && !card.compact && BookingHeaderLayout.store.headerShowAccountNote
                    text: note; font.pixelSize: Theme.caption; color: HeaderBand.secondary
                    wrapMode: Text.WordWrap; maximumLineCount: 2; elide: Text.ElideRight; Layout.fillWidth: true
                    HoverHandler { id: noteHover }
                    ToolTip.visible: noteHover.hovered && truncated; ToolTip.delay: 600; ToolTip.text: AppModel.masking(note)
                    Sensitive {}
                }
                // AccountCopyMenu on the title
                TapHandler {
                    acceptedButtons: Qt.RightButton
                    enabled: card.account !== null
                    onTapped: { accountCopyMenu.bic = AppModel.run(() => AppModel.core("bic_for_iban", { iban: card.account.iban })) || ""; accountCopyMenu.popup() }
                }
                AppMenu {
                    id: accountCopyMenu
                    property string bic: ""
                    AppMenuSeparator { contentItem: Text { text: qsTr("In Zwischenablage kopieren"); font.pixelSize: Theme.caption; color: Theme.secondary; leftPadding: 8 } }
                    AppMenuItem { text: qsTr("Bankverbindung"); visible: card.account !== null && card.account.iban !== ""; height: visible ? implicitHeight : 0
                               onTriggered: AppModel.copyToClipboard(card.bankDetails(accountCopyMenu.bic)) }
                    AppMenuItem { text: qsTr("IBAN"); visible: card.account !== null && card.account.iban !== ""; height: visible ? implicitHeight : 0
                               onTriggered: AppModel.copyToClipboard(card.account.iban) }
                    AppMenuItem { text: qsTr("BIC"); visible: accountCopyMenu.bic !== ""; height: visible ? implicitHeight : 0
                               onTriggered: AppModel.copyToClipboard(accountCopyMenu.bic) }
                    AppMenuItem { text: qsTr("Kontostand"); enabled: card.account !== null && !card.account.balance_unknown; onTriggered: AppModel.copyToClipboard(Fmt.clipboard(card.account.balance_cents)) }
                }
            }
            Item { Layout.fillWidth: true; Layout.preferredWidth: 0 }
            ColumnLayout {
                visible: card.balance !== null
                spacing: 2
                Layout.alignment: card.compact ? Qt.AlignVCenter : Qt.AlignTop
                // "<Label> kopieren" on the balance
                TapHandler {
                    acceptedButtons: Qt.RightButton
                    enabled: card.balanceCopyAllowed
                    onTapped: balanceCopyMenu.popup()
                }
                AppMenu {
                    id: balanceCopyMenu
                    AppMenuItem { text: card.balance ? qsTr("%1 kopieren").arg(card.balance.label) : ""; icon.name: SF.icon("doc.on.doc")
                               enabled: card.balanceCopyAllowed
                               onTriggered: { if (card.balanceCopyAllowed) AppModel.copyToClipboard(Fmt.clipboard(card.balance.cents)) } }
                }
                Text {
                    Layout.alignment: Qt.AlignRight
                    text: !card.balance ? "" : card.balanceUnknown ? "—" : Fmt.money(card.balance.cents)
                    Accessible.name: AppModel.masking(card.usesVisaHeader && card.compact ? card.balance.label + ": " + text : text, AppModel.redactAmounts)
                    font.pixelSize: card.compact ? Theme.subheadline + 1 : Theme.largeTitle + 4; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                    color: card.account && card.account.kind === "Loan" ? HeaderBand.loan : HeaderBand.text
                    Sensitive { amounts: true }
                }
                Text { visible: !card.compact; Layout.alignment: Qt.AlignRight; text: card.balance ? card.balance.label : ""; font.pixelSize: Theme.caption; color: HeaderBand.secondary }
                // BalanceHeaderView.swift: the credit line the issuer reports (#1143, #2626)
                Text {
                    readonly property string line: (card.compact && !card.usesVisaHeader) || card.selectedItem ? "" : card.creditLine(card.account)
                    visible: line !== ""
                    Layout.alignment: Qt.AlignRight
                    text: line
                    Accessible.name: AppModel.masking(text, AppModel.redactAmounts)
                    readonly property bool visa: card.usesVisaHeader
                    Layout.maximumWidth: visa ? Math.max(100, card.width * 0.55) : implicitWidth
                    horizontalAlignment: Text.AlignRight
                    wrapMode: visa ? Text.WordWrap : Text.NoWrap
                    font.pixelSize: visa ? Theme.title2 : Theme.caption
                    font.weight: Font.Normal
                    font.features: { "tnum": 1 }; color: visa ? HeaderBand.text : HeaderBand.secondary
                    Sensitive { amounts: true }
                }
                // BalanceHeaderView.swift: „Abgerufen vor …“ of a single account, switchable (#815)
                Text {
                    readonly property var fetch: LastFetch.shown && !card.compact && !card.selectedItem ? LastFetch.text(card.account) : null
                    visible: fetch !== null
                    Layout.alignment: Qt.AlignRight
                    text: fetch ? fetch.text : ""
                    font.pixelSize: Theme.caption; color: HeaderBand.secondary; elide: Text.ElideRight
                    HoverHandler { id: fetchHover }
                    ToolTip.visible: fetchHover.hovered && fetch !== null && fetch.help !== ""; ToolTip.delay: 600
                    ToolTip.text: fetch ? fetch.help : ""
                    Sensitive {}
                }
                // #569: the total adds up the base currency only, further currencies stand apart
                Text {
                    readonly property var split: card.account === null && !card.selectedItem ? AppModel.displayHeaderTotalSplit : null
                    visible: split !== null
                    Layout.alignment: Qt.AlignRight
                    text: split ? qsTr("Zusätzlich: %1").arg(split.others.map(o => Fmt.sum(o.cents, o.currency, AppModel.displayHeaderAccounts)).join(" · ")) : ""
                    font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: HeaderBand.secondary
                    HoverHandler { id: splitHover }
                    ToolTip.visible: splitHover.hovered; ToolTip.delay: 600
                    ToolTip.text: qsTr("Weitere Währungen werden nicht umgerechnet und nicht in die Summe einbezogen.")
                    Sensitive { amounts: true }
                }
            }
        }

        LoanProgressCard {
            visible: !card.compact && card.account !== null && card.account.kind === "Loan"
            Layout.fillWidth: true
            account: card.account
            compact: true
            onBand: true
        }
        SavingsInterestCard {
            visible: !card.compact && info !== null
            Layout.fillWidth: true
            account: card.account
            compact: true
            onBand: true
        }
        HoldingsCard {
            visible: card.isDepot && !card.isTangible
            Layout.fillWidth: true
            account: card.isDepot ? card.account : null
        }

        // headerChart (#634): the chosen type, then HeaderChartControls below it (also while hidden)
        ColumnLayout {
            visible: card.showsChartArea
            Layout.fillWidth: true
            spacing: 4
            BalanceChart {
                visible: card.chartShown && !card.pie && (card.isDepot || !card.isCategory)
                Layout.fillWidth: true
                Layout.preferredHeight: 72
                points: card.chartPoints
                currency: AppModel.historyCurrency
                follows: !card.isTangible
                onSelectDay: day => AppModel.jumpToDay(day)
            }
            // A category: its sums instead of the balance (CategorySumChart.swift, #502).
            CategorySumChart {
                visible: card.chartShown && !card.pie && !card.isDepot && card.isCategory
                Layout.fillWidth: true
                Layout.preferredHeight: 72
                sums: AppModel.categoryHistory
            }
            HeaderPieChart {
                visible: card.chartShown && card.pie
                Layout.fillWidth: true
                Layout.preferredHeight: 72
            }
            // chartUnitMenu: category sums (line or bars), balance bars
            HeaderChartControls {
                visible: card.hasChartControls
                Layout.fillWidth: true
                units: card.pie ? [] : card.isCategory ? BalanceChartPrefs.categoryUnits
                       : BalanceChartPrefs.style === "bars" ? BalanceChartPrefs.units : []
                unit: card.isCategory ? BalanceChartPrefs.effectiveCategoryBarUnit : BalanceChartPrefs.barUnit
                resolved: !card.isCategory && BalanceChartPrefs.barUnit === "auto" ? BalanceChartPrefs.resolvedUnit(card.chartPoints.length) : ""
                onUnitChosen: id => card.isCategory ? BalanceChartPrefs.setCategoryBarUnit(id) : BalanceChartPrefs.setBarUnit(id)
            }
        }

        RowLayout {
            visible: card.showsKpis
            Layout.fillWidth: true
            spacing: 10
            KPI { Layout.fillWidth: true; Layout.fillHeight: true; Layout.preferredWidth: 1
                  title: qsTr("Konsumausgaben"); subtitle: AppModel.periodSubtitle; value: AppModel.isLoadingSelection ? "–" : Fmt.money(-AppModel.consumptionThisMonth); tint: Theme.outflow }
            KPI { Layout.fillWidth: true; Layout.fillHeight: true; Layout.preferredWidth: 1
                  title: qsTr("Investiert"); subtitle: qsTr("Sparpläne & Investitionen"); value: AppModel.isLoadingSelection ? "–" : Fmt.money(AppModel.investedThisMonth); tint: Theme.invest }
            KPI { Layout.fillWidth: true; Layout.fillHeight: true; Layout.preferredWidth: 1
                  title: qsTr("Einnahmen"); subtitle: AppModel.periodSubtitle; value: AppModel.isLoadingSelection ? "–" : Fmt.money(AppModel.incomeThisMonth); tint: Theme.inflow }
            KPI { Layout.fillWidth: true; Layout.fillHeight: true; Layout.preferredWidth: 1
                  title: qsTr("Fixkosten offen"); subtitle: qsTr("Diesen Monat · %1 offen").arg(card.openFixed)
                  value: Fmt.money(-(AppModel.recurringMonth ? AppModel.recurringMonth.open_expense_cents : 0)); tint: Theme.outflow
                  disclosure: true
                  onClicked: AppModel.showRecurringSheet = true
                  ToolTip.visible: fixedHover.hovered; ToolTip.delay: 600; ToolTip.text: qsTr("Wiederkehrende Buchungen anzeigen")
                  HoverHandler { id: fixedHover } }
        }

        // depotRow
        RowLayout {
            visible: card.isDepot
            Layout.fillWidth: true
            IconButton { onBand: true; text: qsTr("Dokumente"); symbol: "doc.text"; symbolSize: 12; font.pixelSize: Theme.caption
                         onClicked: AppModel.openAccountDocuments(card.account) }
            // a depot has no filter row: its analytics switch sits here, as the pill did before
            Loader { active: card.isDepot && card.showsControl("analytics"); visible: active; sourceComponent: analyticsControl }
            Item { Layout.fillWidth: true }
            Text { visible: !card.isTangible; text: qsTr("Depot: Positionen statt Buchungen"); font.pixelSize: Theme.caption; color: HeaderBand.secondary }
            BusyIndicator { visible: card.isTangible && AppModel.assetRefreshing; running: visible; implicitWidth: 18; implicitHeight: 18 }
            IconButton { onBand: true
                visible: card.isTangible && !AppModel.assetRefreshing && card.account !== null
                         && AppModel.assetItems(card.account.id).some(i => i.setup.price_source !== "manual")
                text: qsTr("Metallkurse aktualisieren"); symbol: "arrow.clockwise"; symbolSize: 12; font.pixelSize: Theme.caption
                ToolTip.text: qsTr("Metallkurse jetzt abrufen")
                onClicked: AppModel.refreshAssetPrices(true)
            }
            IconButton { onBand: true
                visible: card.isTangible
                text: qsTr("Sachwert hinzufügen"); symbol: "plus"; symbolSize: 12; font.pixelSize: Theme.caption
                onClicked: AppModel.openAssetEditor(card.account.id)
            }
        }
    }
    }

        Component {
        id: filterRow
        // ViewThatFits { filterContent; ScrollView(.horizontal) { filterContent } }: never let the
        // fixed-size filter controls widen the header card – too narrow, the row scrolls sideways.
        Flickable {
            id: filterFlick
            implicitHeight: filterContent.implicitHeight
            contentWidth: filterContent.width; contentHeight: height
            interactive: contentWidth > width + 1
            clip: interactive
            flickableDirection: Flickable.HorizontalFlick
            boundsBehavior: Flickable.StopAtBounds
        // BookingHeaderLayout (#2876): the controls in the order and with the visibility the user chose
        RowLayout {
            id: filterContent
            width: Math.max(filterFlick.width, implicitWidth); height: filterFlick.height
            spacing: 12
            Repeater {
                model: BookingHeaderLayout.visibleRows
                Loader {
                    required property string modelData
                    active: card.showsControl(modelData)
                    visible: active
                    // Tab onto a control scrolled out of the clipped row: scroll it into view
                    onActiveFocusChanged: if (activeFocus) {
                        if (x < filterFlick.contentX) filterFlick.contentX = x
                        else if (x + width > filterFlick.contentX + filterFlick.width) filterFlick.contentX = x + width - filterFlick.width
                    }
                    Layout.alignment: Qt.AlignVCenter
                    sourceComponent: BookingHeaderLayout.isSeparator(modelData) ? separatorControl
                        : ({ period: periodControl, filters: filtersControl, tags: tagsControl, accounts: accountsControl,
                             amount: amountControl, reset: resetControl, documents: documentsControl, analytics: analyticsControl,
                             refreshAccount: refreshAccountControl })[modelData]
                }
            }
            Item { Layout.fillWidth: true }
            Text { text: qsTr("%1 Buchungen").arg(AppModel.bookingCountLabel); font.pixelSize: Theme.caption; color: Theme.secondary }
        }
        }
        }
        Component { id: periodControl
                MenuLabel {
                    symbol: "calendar"; text: AppModel.periodTitle
                    onClicked: { periodMenu.rebuild(); periodMenu.popup() }
                    // MoneyMoney's sections (#382), separated by dividers; rebuilt on every open
                    // because the named months, quarters and years count back from today.
                    Component { id: periodEntry
                        AppMenuItem { property string periodID; text: AppModel.periodTitleOf(periodID); checkable: true
                                      checked: AppModel.period === periodID; onTriggered: AppModel.choosePeriod(periodID) } }
                    Component { id: periodDivider; AppMenuSeparator {} }
                    AppMenu {
                        id: periodMenu
                        property var entries: []
                        function rebuild() {
                            for (const o of entries) removeItem(o)   // Menu.removeItem destroys it
                            const built = []
                            for (const section of AppModel.periodMenu()) {
                                for (const id of section) built.push(periodEntry.createObject(null, { periodID: id }))
                                built.push(periodDivider.createObject(null))
                            }
                            built.forEach((o, i) => insertItem(i, o))
                            entries = built
                        }
                        // The checkmark shows while the custom range is active (PlanningUI.swift › CustomPeriodForm).
                        AppMenuItem {
                            text: AppModel.period === "custom" ? qsTr("Benutzerdefiniert: %1 …").arg(AppModel.periodTitle) : qsTr("Benutzerdefiniert …")
                            checkable: true; checked: AppModel.period === "custom"
                            onTriggered: { checked = Qt.binding(() => AppModel.period === "custom"); AppModel.showCustomPeriod = true }
                        }
                    }
                }
        }
        Component { id: filtersControl
                MenuLabel {
                    symbol: AppModel.statusFilter === "all" && AppModel.directionFilter === "All" && !ListFilters.excludesSubcategories
                            ? "line.3.horizontal.decrease" : "line.3.horizontal.decrease.circle.fill"
                    text: AppModel.filterTitle
                    onClicked: filterMenu.popup()
                    AppMenu {
                        id: filterMenu
                        AppMenuSeparator { contentItem: Text { text: qsTr("Status"); font.pixelSize: Theme.caption; color: Theme.secondary; leftPadding: 8 } }
                        Repeater {
                            model: AppModel.statusFilters
                            AppMenuItem { required property var modelData; text: modelData.title; checkable: true
                                       checked: AppModel.statusFilter === modelData.id; onTriggered: AppModel.statusFilter = modelData.id }
                        }
                        AppMenuSeparator { contentItem: Text { text: qsTr("Buchungsart"); font.pixelSize: Theme.caption; color: Theme.secondary; leftPadding: 8 } }
                        Repeater {
                            model: AppModel.directions
                            AppMenuItem { required property var modelData; text: modelData.title; checkable: true
                                       checked: AppModel.directionFilter === modelData.id; onTriggered: AppModel.directionFilter = modelData.id }
                        }
                        // Toggle("Unterkategorien einbeziehen") in a category's list (#1494)
                        AppMenuSeparator { visible: ListFilters.showsSubcategoryFilter; height: visible ? implicitHeight : 0 }
                        AppMenuItem {
                            visible: ListFilters.showsSubcategoryFilter; height: visible ? implicitHeight : 0
                            text: qsTr("Unterkategorien einbeziehen"); checkable: true; checked: ListFilters.includeSubcategories
                            // the click flipped `checked`: back to the binding (Filter zurücksetzen sets it too)
                            onTriggered: { ListFilters.includeSubcategories = checked; checked = Qt.binding(() => ListFilters.includeSubcategories) }
                        }
                    }
                }
        }
        Component { id: tagsControl
                // TagFilterUI.swift › TagFilterButton (#228, part 3): the popover anchors on the button
                MenuLabel {
                    id: tagFilterButton
                    symbol: TagFilter.isActive ? "tag.fill" : "tag"; text: TagFilter.title; chevron: false
                    tint: TagFilter.isActive ? Theme.accent : Theme.text
                    onClicked: TagFilter.shown = !TagFilter.shown
                    ToolTip.visible: hovered && !TagFilter.shown; ToolTip.delay: 600; ToolTip.text: qsTr("Nach Tags filtern")
                    TagFilterPopover { wanted: TagFilter.shown }
                }
        }
        Component { id: accountsControl
                // Only the bookings of the chosen accounts: category views (GitHub #406), „Alle Konten“,
                // groups and „Neue Umsätze“ (#357).
                MenuLabel {
                    symbol: AppModel.categoryAccountIDs.length ? "building.columns.fill" : "building.columns"
                    text: AppModel.categoryAccountFilterTitle
                    onClicked: accountMenu.popup()
                    ToolTip.visible: hovered; ToolTip.delay: 600; ToolTip.text: qsTr("Nur Buchungen ausgewählter Konten anzeigen")
                    AppMenu {
                        id: accountMenu
                        AppMenuItem { text: qsTr("Alle Konten"); checkable: true
                                      checked: AppModel.categoryAccountIDs.length === 0
                                      onTriggered: { checked = Qt.binding(() => AppModel.categoryAccountIDs.length === 0); AppModel.setCategoryAccountFilter([]) } }
                        // Grouped like the sidebar (#357): a group's entry chooses all its accounts at
                        // once, its accounts stay choosable below it; with one group the flat list stays.
                        readonly property var entries: {
                            const groups = AppModel.accountFilterGroups
                            if (groups.length <= 1)
                                return [{ type: "separator" }].concat(AppModel.accountFilterCandidates.map(a => ({ type: "account", account: a })))
                            const out = []
                            for (const g of groups) {
                                out.push({ type: "separator" }, { type: "group", group: g })
                                for (const a of g.accounts) out.push({ type: "account", account: a })
                            }
                            return out
                        }
                        Repeater {
                            model: accountMenu.entries
                            delegate: DelegateChooser {
                                role: "type"
                                DelegateChoice { roleValue: "separator"; delegate: AppMenuSeparator {} }
                                DelegateChoice { roleValue: "group"; delegate: AppMenuItem {
                                    required property var modelData
                                    text: modelData.group.name
                                    icon.name: SF.icon(modelData.group.symbol)
                                    checkable: true
                                    checked: AppModel.isCategoryGroupChosen(modelData.group)
                                    onTriggered: { checked = Qt.binding(() => AppModel.isCategoryGroupChosen(modelData.group)); AppModel.toggleCategoryGroup(modelData.group) }
                                } }
                                DelegateChoice { roleValue: "account"; delegate: AppMenuItem {
                                    required property var modelData
                                    readonly property var a: modelData.account
                                    text: !a.bank_name || a.name.toLowerCase().indexOf(a.bank_name.toLowerCase()) >= 0
                                          ? a.name : a.name + " · " + a.bank_name
                                    checkable: true
                                    checked: AppModel.categoryAccountIDs.indexOf(a.id) >= 0
                                    onTriggered: { checked = Qt.binding(() => AppModel.categoryAccountIDs.indexOf(a.id) >= 0); AppModel.toggleCategoryAccount(a.id) }
                                } }
                            }
                        }
                    }
                }
        }
        Component { id: amountControl
                // amountFilterPill (#357): the pill opens the popover and shows the range while one is set;
                // the cross next to it resets it with one click.
                RowLayout {
                    spacing: 4
                    MenuLabel {
                        id: amountPill
                        symbol: ListFilters.amountActive ? "eurosign.circle.fill" : "eurosign.circle"
                        text: ListFilters.amountTitle
                        sensitiveText: ListFilters.amountActive
                        onClicked: amountPopover.visible ? amountPopover.close() : amountPopover.open()
                        ToolTip.visible: hovered && !amountPopover.visible; ToolTip.delay: 600; ToolTip.text: qsTr("Nach Betrag filtern")
                        AmountFilterPopover { id: amountPopover }
                    }
                    IconButton {
                        visible: ListFilters.amountActive
                        symbol: "xmark.circle.fill"; symbolSize: 13
                        implicitWidth: 20; implicitHeight: 20
                        ToolTip.text: qsTr("Betragsfilter zurücksetzen")
                        Accessible.name: qsTr("Betragsfilter zurücksetzen")
                        onClicked: ListFilters.clearAmount()
                    }
                }
        }
        Component { id: resetControl
                // all list filters at once (#840); the period is a view choice and stays
                MenuLabel {
                    symbol: "xmark.circle"; text: qsTr("Filter zurücksetzen"); chevron: false
                    onClicked: ListFilters.reset()
                    ToolTip.visible: hovered; ToolTip.delay: 600
                    ToolTip.text: qsTr("Alle Buchungsfilter zurücksetzen")
                }
        }
        Component { id: documentsControl
                MenuLabel { symbol: "doc.text"; text: qsTr("Dokumente"); chevron: false
                            onClicked: AppModel.openAccountDocuments(card.account) }
        }
        // BalanceHeaderView.swift › refreshAccount (#3116): only the selected account, never its whole login
        Component { id: refreshAccountControl
            IconButton {
                symbol: "arrow.clockwise"; symbolSize: 15
                enabled: AppModel.selectedAccountForSync !== null
                ToolTip.text: qsTr("Aktualisieren") + " (" + Fmt.keys("Strg+Umschalt+R") + ")"
                Accessible.name: qsTr("Aktualisieren")
                onClicked: AppModel.requestSelectedAccountSync()
            }
        }
        // headerSeparator: Divider().frame(height: 20)
        Component { id: separatorControl
            Rectangle { implicitWidth: 1; implicitHeight: 20; color: Theme.border; Accessible.ignored: true }
        }
        // analyticsButton: Cashflow and budgets of this account on / off
        Component { id: analyticsControl
            // on the band in a depot's row, below it in the filter row
            IconButton { onBand: !card.filterPart
                symbol: "chart.bar.xaxis"; symbolSize: 15; checked: card.showAnalytics
                ToolTip.text: qsTr("Cashflow und Budgets für dieses Konto ein-/ausblenden")
                Accessible.name: qsTr("Analyse")
                onClicked: AppModel.uiDefaults.showAccountAnalytics = !card.showAnalytics
            }
        }

    // filterRow below the band (#3102); a depot has none, its controls stay in depotRow
    Loader { active: card.filterPart && !card.isDepot; width: parent.width; sourceComponent: filterRow }

    component MenuLabel: Item {
        id: ml
        property string symbol
        property string text
        property bool chevron: true
        property color tint: Theme.text
        /// The label shows amounts (the amount pill's range): covered in privacy mode / bug reports.
        property bool sensitiveText: false
        readonly property bool hovered: mlArea.containsMouse
        signal clicked()
        implicitWidth: r.implicitWidth; implicitHeight: 22
        // keyboard: Tab reaches it, Space / Return opens it
        activeFocusOnTab: true
        Keys.onSpacePressed: ml.clicked()
        Keys.onReturnPressed: ml.clicked()
        Keys.onEnterPressed: ml.clicked()
        Accessible.role: Accessible.Button
        Accessible.name: ml.text
        Accessible.onPressAction: ml.clicked()
        Rectangle {
            visible: ml.activeFocus
            anchors.fill: parent; anchors.margins: -3
            radius: 5; color: "transparent"; border.width: 2; border.color: Theme.accent
        }
        RowLayout {
            id: r
            anchors.verticalCenter: parent.verticalCenter
            spacing: 5
            SFIcon { symbol: ml.symbol; size: 14; color: ml.tint }
            Text { text: ml.text; font.pixelSize: Theme.body; color: ml.tint
                   Sensitive { amounts: true; when: ml.sensitiveText } }
            SFIcon { visible: ml.chevron; symbol: "chevron.down"; size: 9; color: ml.tint }
        }
        MouseArea { id: mlArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: ml.clicked() }
    }
}
