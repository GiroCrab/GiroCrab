import QtQuick
import QtQuick.Layouts

// One web login of WebLoginSheet.qml (the footer row plus what the sheet shows
// above the browser). Subtypes: TrWebLoginFlow (ConnectionsUI.swift › WebLoginSheet),
// PortalWebLoginFlow (PortalUI.swift), AmazonWebLoginFlow (AmazonUI.swift),
// FnzWebLoginFlow (FnzUI.swift), QuirionWebLoginFlow (QuirionUI.swift),
// SchwaebischHallWebLoginFlow (SchwaebischHallUI.swift), EquatePlusWebLoginFlow (EquatePlusUI.swift),
// AdvanziaWebLoginFlow (AdvanziaWorkflow.swift, AdvanziaUI.swift),
// PostboxWebLoginFlow (PostboxDownloadUI.swift), ScalableWebLoginFlow (ScalablePostboxUI.swift).
RowLayout {
    /// The sheet (browser API: load, evaluate, runAsync, currentURL, onPortal, …).
    property var browser
    property var connection
    // header
    property string title
    property string info
    property bool infoWarning: false
    property string symbol: "safari"
    property string badgeText: ""
    property string badgeSymbol: ""
    property color badgeColor: Theme.secondary
    property bool busy: false
    property bool showBatchProgress: false
    // browser
    /// The page is loaded only once this is true (Trade Republic drops an old session first).
    property bool readyToLoad: true
    property string startURL: connection ? AppModel.portalURL(connection.connector) : ""
    /// Domains the browser may read from (PortalDomains).
    property var domains: connection ? AppModel.portalDomains(connection.connector) : []
    /// PortalBrowser(captureTraffic:): mirror the portal's JSON fetch/XHR responses.
    property bool captureTraffic: false
    /// PortalBrowser(userScript:): main frame, document start, page world.
    property string userScript: ""
    /// PortalNavigationGuard: main frame https only.
    property bool navigationGuard: true
    /// With `navigationGuard`: an https page the main frame may open (all of them unless a flow
    /// keeps to its own hosts, ScalableWebLoginSheet.allowsMainFrame).
    function allowsMainFrame(url) { return true }
    /// AccountSelectionPanel over the browser (FNZ, #346); `endAccountChoice` when done.
    property bool choosingAccounts: false
    function endAccountChoice() { choosingAccounts = false }
    /// Shown over the browser while `covering` (Amex card switch, Advanzia account choice).
    property Component cover: null
    property bool covering: false
    /// Downloads of the portal are taken (Postfach, #2379): WebLoginSheet asks `fromPortal`
    /// and hands each finished file to `downloaded(path)`; otherwise downloads are refused.
    property bool takesDownloads: false
    function fromPortal(url) { return false }
    function downloaded(path) {}

    /// Esc / window close.
    function cancel() { AppModel.closeWebLogin() }
    /// A page finished loading in the main frame.
    function pageLoaded(url) {}
    /// The main frame could not be loaded (no connection, server gone).
    function pageFailed() {}
    /// A JSON response captured by the traffic hook (main frame of the portal).
    function captured(body, url) {}

    Layout.fillWidth: true
    spacing: 8
}
