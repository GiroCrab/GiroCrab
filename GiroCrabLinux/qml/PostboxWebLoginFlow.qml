import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// PostboxDownloadUI.swift › PostboxDownloadSheet (#2379): the online banking whose Postfach holds
// the login's documents (norisbank) in the browser window. The user signs in and downloads as
// usual; WebLoginSheet hands every finished download of the portal to `downloaded`, the PDF goes
// into the vault (dispatch.rs › import_postbox_file). Only while this window is open.
WebLoginFlow {
    id: flow
    readonly property var request: AppModel.postboxRequest
    title: qsTr("Dokumente aus dem Postfach")
    info: notice !== "" ? notice
        : imported + known > 0 ? qsTr("Übernommen: %1, schon vorhanden: %2").arg(imported).arg(known)
        : qsTr("Melden Sie sich an, öffnen Sie das Postfach und laden Sie die gewünschten Dokumente herunter. GiroCrab übernimmt jedes PDF, dessen Download fertig ist, solange dieses Fenster offen ist.")
    infoWarning: notice !== ""
    symbol: "arrow.down.doc"
    busy: pending > 0
    startURL: request ? request.url : ""
    // PortalDomains(includeBaseDomains:): the bank's domain too, the Postfach lives on a sibling
    // host (postfach.norisbank.de next to meine.norisbank.de)
    domains: {
        const u = browser.urlParts(startURL)
        if (!u) return []
        const h = u.hostname.toLowerCase(), base = h.split(".").slice(-2).join(".")
        return h === base ? [h] : [h, base]
    }
    takesDownloads: true
    property int imported: 0
    property int known: 0
    property int pending: 0
    property string notice: ""

    function cancel() { AppModel.closePostbox() }

    /// PortalDownloads.fromPortal: https from the portal's domains, or a `blob:` URL of such a page
    /// (`blob:https://host/…` carries the page's origin). data:, http and other hosts are refused.
    function fromPortal(url) {
        let s = String(url || "")
        if (s.toLowerCase().startsWith("blob:")) s = s.substring(5)
        const u = browser.urlParts(s)
        return !!u && u.protocol === "https:" && AppModel.domainAllows(domains, u.hostname)
    }

    /// A finished download in its private folder: into the vault, off the GUI thread.
    function downloaded(path) {
        if (!request) { AppModel.discardPostboxDownload(path); return }
        const args = { connection_id: request.connection, path: path, vault_identity: request.identity }
        pending++
        // one channel per download, unique for the app's lifetime: no file supersedes another
        AppModel.loadOffMain("postbox-" + (++AppModel.postboxImports), () => [["import_postbox_file", args]], r => {
            pending = Math.max(0, pending - 1)
            if (r[0]) imported++; else known++
            // also for a known one: a stored copy may have got its account (#4111)
            AppModel.documentsVersion++
            notice = ""
        }, err => {
            pending = Math.max(0, pending - 1)
            notice = AppModel.parseCoreError(err).message
        }, true)
    }

    Item { Layout.fillWidth: true }
    Button { text: qsTr("Fertig"); highlighted: true; onClicked: flow.cancel() }
}
