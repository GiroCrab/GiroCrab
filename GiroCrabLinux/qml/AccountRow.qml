import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// SidebarView.swift › AccountRow: signet, the name (owner as tooltip), in „Großzügig“ the owner's
// initials, the unread count and the balance in one line; below it bank / loan progress / archived
// date (#624, #667). The layout follows Einstellungen › Allgemein › Seitenleiste (SidebarDensity.swift,
// #884, #2076): „Kompakt“ uses a smaller signet and title and one line per account – the bank alone,
// the repayment bar and the archive date stay out, what tells accounts apart (namesakes, owner or IBAN
// hit while searching) stays. Linux deviation: the count is a larger pill in the strong blue at the
// end of the name line, readable in both modes and with three digits.
SidebarRow {
    id: row
    required property var modelData
    readonly property var account: modelData.account
    readonly property bool archived: account.archived_unix !== null
    readonly property bool compact: SidebarModel.compact
    readonly property var visaUsed: Fmt.visaUsedCredit(account, AppModel.uiDefaults.amazonVisaUsedCredit)
    readonly property var displayBalance: visaUsed !== null ? visaUsed : account.balance_cents
    /// SidebarView.swift › accountRow(syncing:): its bank login is being fetched, not only another
    /// of its accounts (#1572)
    readonly property bool syncing: AppModel.isSyncing(account)
    /// right click: SidebarView opens accountMenu(_:)
    signal contextMenuRequested()
    readonly property var repaid: !account.balance_unknown && account.kind === "Loan" && account.initial_balance_cents > 0
        ? Math.max(0, Math.min(1, 1 - (-account.balance_cents) / account.initial_balance_cents)) : null
    /// Bank name (or the user's label for it, #1467) and the account note (#679), e.g. "Bargeld"
    /// without a bank shows just its note; between them what tells accounts of the same name apart
    /// (owner or end of the IBAN, #954).
    readonly property string baseSubtitle: [AppModel.sidebarBankName(account), AppModel.accountDistinction(account), (account.note || "").replace(/\n/g, " ")]
        .filter(t => t !== "").join(" · ")
    /// While searching, prefer Kontoinhaber or IBAN so the hit is obvious.
    readonly property string searchAwareSubtitle: {
        if (!AppModel.isSidebarAccountSearching) return baseSubtitle
        const q = AppModel.sidebarAccountSearch.trim()
        const compact = q.replace(/\s/g, "").toLowerCase()
        const terms = q.split(/\s+/).filter(t => t)
        if (account.owner && terms.length && terms.every(t => account.owner.toLowerCase().includes(t.toLowerCase())))
            return account.owner
        if (compact.length >= 3 && AppModel.compactAccountIds(account).some(x => x.includes(compact)))
            return account.iban ? Fmt.iban(account.iban) : account.account_number
        return baseSubtitle
    }
    readonly property bool ibanSubtitle: AppModel.isSidebarAccountSearching && account.iban !== "" && searchAwareSubtitle === Fmt.iban(account.iban)
    /// SidebarDensity.showsStatusLine: the repayment bar and the archive date, „Großzügig“ only
    readonly property bool showsStatus: !compact && (repaid !== null || archived)
    /// SidebarDensity.showsSubtitle: „Kompakt“ leaves out the bank alone, unless an account of the
    /// same name exists (then the bank may be all that tells them apart)
    readonly property bool showsSubtitle: searchAwareSubtitle !== ""
        && !(compact && searchAwareSubtitle === AppModel.sidebarBankName(account) && !AppModel.hasNamesake(account))
    /// SidebarView.swift › showsInitials: the initials chip in „Großzügig“, unless the subtitle the row
    /// shows already names the owner (accounts of the same name told apart by owner, or an owner hit
    /// while searching). Archived accounts and loans show a date or the repayment bar there, so they keep it.
    readonly property string initials: SidebarModel.initials(account.owner)
    readonly property bool showsInitials: {
        // SidebarDensity.hasSeveralOwners: initials tell accounts apart only with more than one owner
        if (compact || initials === "" || !SidebarModel.severalOwners) return false
        if (repaid !== null || archived) return true
        if (searchAwareSubtitle === account.owner) return false
        return !(AppModel.accountDistinction(account) === account.owner && searchAwareSubtitle.includes(account.owner))
    }
    /// SidebarView.swift › signetSize / signetGap / detailIndent
    readonly property int signetSize: compact ? 20 : 24
    readonly property int signetGap: compact ? SidebarModel.gap : 9
    /// SidebarView.swift › dialogAccountID: the row a confirmation dialog is about stays marked (#668).
    readonly property bool dialogTarget: AppModel.sidebarDialog !== null && !!AppModel.sidebarDialog.account
                                         && AppModel.sidebarDialog.account.id === account.id
    selectionKey: "account:" + account.id
    // SidebarRowMinHeight (#2076): one minimum for every one-line row in both densities; a second
    // line makes the row taller by that line
    rowHeight: Math.max(26, Math.ceil(content.implicitHeight) + (compact ? 4 : 6))
    opacity: archived ? 0.55 : 1
    TapHandler { acceptedButtons: Qt.RightButton; onTapped: row.contextMenuRequested() }
    Rectangle { anchors.fill: parent; radius: 6; visible: row.dialogTarget; color: Theme.withAlpha(Theme.accent, 0.22) }

    ColumnLayout {
        id: content
        anchors.left: parent.left; anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter
        anchors.leftMargin: SidebarModel.rowLeading + row.modelData.indent; anchors.rightMargin: SidebarModel.rowTrailing
        spacing: 0
        // line 1: signet, name, initials, count and balance; the name truncates, never the balance (#343)
        RowLayout {
            spacing: row.signetGap
            Layout.fillWidth: true
            // tinted like the account's marker in the booking list; the bank's logo instead when
            // „Bank-Logos in der Seitenleiste“ is on and the bank is known (#2614)
            Item {
                id: signet
                implicitWidth: accountSignet.width; implicitHeight: accountSignet.height
                AccountSignet {
                    id: accountSignet
                    visible: !bankLogo.loaded
                    account: row.account; size: row.signetSize; tintColor: AppModel.accountColor(row.account.id); onSelection: row.selected
                }
                InstitutionLogo {
                    id: bankLogo
                    visible: loaded
                    domain: MerchantLogos.sidebarLogoDomain(row.account, AppModel.accountView) || ""
                    size: row.signetSize
                }
            }
            RowLayout {
                spacing: 4
                Layout.fillWidth: true
                Text {
                    text: row.account.name; font.pixelSize: row.compact ? Theme.callout : Theme.body; font.weight: Font.Medium; color: Theme.text
                    elide: Text.ElideRight; Layout.maximumWidth: Math.ceil(implicitWidth); Layout.fillWidth: true
                    HoverHandler { id: nameHover }
                    readonly property string tipRaw: row.account.owner ? row.account.owner : (row.account.iban ? Fmt.iban(row.account.iban) : (row.account.account_number || ""))
                    ToolTip.visible: nameHover.hovered && tipRaw !== ""; ToolTip.delay: 600
                    ToolTip.text: AppModel.masking(tipRaw)
                    Sensitive {}
                }
                // owner initials (Großzügig, #884)
                Rectangle {
                    visible: row.showsInitials
                    implicitWidth: initialsText.implicitWidth + 8; implicitHeight: initialsText.implicitHeight
                    radius: height / 2
                    color: Theme.withAlpha(Theme.secondary, 0.15)
                    Text { id: initialsText; anchors.centerIn: parent; text: row.initials
                           font.pixelSize: Theme.caption2; font.weight: Font.DemiBold; color: Theme.secondary }
                    Sensitive {}
                }
                SFIcon { visible: row.account.access_revoked; symbol: "lock.slash"; size: 10; color: Theme.warning
                         Accessible.name: qsTr("Zugriff entzogen")
                         HoverHandler { id: revokedHover }
                         ToolTip.visible: revokedHover.hovered; ToolTip.delay: 600
                         ToolTip.text: qsTr("Zugriff entzogen: Die Bank liefert dieses Konto nicht mehr. Buchungen bleiben erhalten.") }
                Item { Layout.fillWidth: true; Layout.preferredWidth: 0 }
                // unread count at the end of the name line, readable at a glance
                Rectangle {
                    readonly property string label: row.account.new_count <= 0 ? "" : row.account.new_count > 999 ? "999+" : String(row.account.new_count)
                    visible: label !== ""
                    implicitWidth: Math.max(20, newText.implicitWidth + 12); implicitHeight: 18
                    radius: height / 2
                    color: Theme.dark ? "#2563EB" : Theme.accent
                    Accessible.name: qsTr("%1 neue Buchungen").arg(row.account.new_count)
                    Text { id: newText; anchors.centerIn: parent; text: parent.label; color: "white"
                           font.pixelSize: Theme.caption + 1; font.weight: Font.Bold; font.features: { "tnum": 1 } }
                }
                BusyIndicator { visible: row.syncing; running: row.syncing; implicitWidth: 12; implicitHeight: 12; padding: 0
                                Accessible.name: qsTr("Wird synchronisiert") }
                // archived accounts show no balance (#667)
                Text {
                    visible: !row.archived
                    text: row.visaUsed !== null ? Fmt.money(row.displayBalance, row.account.currency) : Fmt.balance(row.account)
                    Accessible.name: AppModel.masking((row.visaUsed !== null ? qsTr("Verbraucht") + ": " : "") + text, AppModel.redactAmounts)
                    font.pixelSize: row.compact ? Theme.subheadline : Theme.callout; font.features: { "tnum": 1 }
                    color: row.selected ? Theme.text : (row.account.kind === "Loan" ? Theme.loan
                           : (row.visaUsed !== null ? row.visaUsed > 0 : row.account.balance_cents < 0) ? Theme.negative : Theme.text)
                    Sensitive { amounts: true }
                }
            }
        }
        // line 2 below the name: loan progress, archived date or bank / search hit
        RowLayout {
            visible: row.showsStatus || row.showsSubtitle
            spacing: 6
            Layout.fillWidth: true
            Layout.leftMargin: signet.width + row.signetGap
            ProgressBar {
                visible: row.showsStatus && row.repaid !== null
                from: 0; to: 1; value: row.repaid || 0
                Layout.preferredWidth: row.compact ? 44 : 110; Layout.maximumWidth: Layout.preferredWidth
                Layout.fillWidth: !row.compact; implicitHeight: 4
                background: Rectangle { radius: 2; color: Theme.withAlpha(Theme.loan, 0.2) }
                contentItem: Item { Rectangle { width: parent.width * (row.repaid || 0); height: parent.height; radius: 2; color: Theme.withAlpha(Theme.loan, 0.7) } }
                Sensitive { amounts: true }   // SidebarView.swift: the bar shows the share too
            }
            Item { visible: row.showsStatus && row.repaid !== null; Layout.fillWidth: true; Layout.preferredWidth: 0 }
            Text {
                visible: row.showsStatus && row.repaid !== null && !row.archived
                text: qsTr("%1 getilgt").arg(Fmt.percent(row.repaid || 0)); font.pixelSize: Theme.caption2; color: Theme.secondary
                elide: Text.ElideRight; Layout.fillWidth: row.compact
                wrapMode: row.compact ? Text.Wrap : Text.NoWrap; maximumLineCount: row.compact ? 2 : 1   // lineLimit(2) (#650)
                Sensitive { amounts: true }
            }
            Text {
                // „Großzügig“: the archive date (loans show their bar); „Kompakt“: what tells it apart
                visible: row.showsStatus ? row.repaid === null : row.showsSubtitle
                text: row.showsStatus && row.archived ? qsTr("Archiviert %1").arg(new Date(row.account.archived_unix * 1000).toLocaleDateString(Fmt.locale, Fmt.pattern("dd.MM.yy"))) : row.searchAwareSubtitle
                font.pixelSize: Theme.caption2; font.family: row.ibanSubtitle ? "monospace" : Qt.application.font.family
                color: Theme.secondary; elide: Text.ElideRight; Layout.fillWidth: true
                HoverHandler { id: archivedHover; enabled: row.showsStatus && row.archived }
                ToolTip.visible: row.showsStatus && row.archived && archivedHover.hovered; ToolTip.delay: 600
                ToolTip.text: qsTr("Archiviert – wird nicht mehr abgerufen")
                // owner / IBAN hits, own bank label (#1467)
                Sensitive { when: !(row.showsStatus && row.archived) && (row.searchAwareSubtitle !== row.account.bank_name
                                                     || (row.account.bank_label !== null && row.account.bank_label !== undefined)) }
            }
        }
    }

    // accounts are dragged in the "Nach Gruppe" view only
    DropSlot {
        readonly property var g: row.modelData.group || null
        key: "a:" + row.account.id
        intoKey: g ? "g:" + g.uuid : key
        payload: g ? { type: "account", id: row.account.id, label: row.account.name } : null
        enabled: g !== null
        edgeFor: (half, p) => {
            if (p.type === "group") return AppModel.canDropGroup(p.uuid, g, true) ? "into" : null
            return half
        }
        onPerform: (p, edge) => {
            if (p.type === "account") {
                const from = g.accounts.findIndex(a => a.id === p.id)
                AppModel.moveAccount(p.id, g.uuid, AppModel.insertionIndex(row.modelData.row, edge === "below", from))
            } else {
                AppModel.dropUserGroup(p.uuid, g, edge !== "into")
            }
        }
    }
}
