import QtQuick

// SidebarView.swift › InstitutionLogoIcon: the logo of a domain the core named (ETF issuer,
// company, bank) on a white tile, from the merchant logo cache and fetch (MerchantLogos.qml);
// the fallback symbol while it loads, when none is found or with logos off.
Item {
    id: tile
    property string domain: ""
    property string symbol: "chart.pie.fill"
    property int size: 30
    readonly property int px: Theme.scaled(size)
    implicitWidth: px; implicitHeight: px
    Accessible.ignored: true

    readonly property var logo: {
        MerchantLogos.version
        return MerchantLogos.domainLogo(domain)
    }
    /// The logo is there: a caller with its own fallback (AccountRow) shows the tile only then.
    readonly property bool loaded: !!logo
    /// `.task(id: domain + model.logoProvider)`
    readonly property string taskID: domain === "" ? "" : domain + "|" + MerchantLogos.provider + "|" + MerchantLogos.epoch
    onTaskIDChanged: if (taskID !== "") MerchantLogos.requestDomain(domain)
    Component.onCompleted: if (taskID !== "") MerchantLogos.requestDomain(domain)

    Rectangle {
        anchors.fill: parent
        radius: tile.px * 0.28
        color: tile.logo ? "white" : Theme.neutralTile
        border.width: tile.logo ? 1 : 0
        border.color: Theme.border
    }
    Image {
        visible: !!tile.logo
        anchors.fill: parent
        anchors.margins: tile.px * 0.12
        source: tile.logo ? tile.logo.url : ""
        sourceSize: Qt.size(128, 128)
        asynchronous: true
        fillMode: Image.PreserveAspectFit
        smooth: true; mipmap: true
    }
    SFIcon {
        visible: !tile.logo
        anchors.centerIn: parent
        symbol: tile.symbol
        size: tile.px * 0.5
        color: Theme.secondary
    }
}
