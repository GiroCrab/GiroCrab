import QtQuick
import QtQuick.Layouts

// ScalablePostboxUI.swift › ScalableWebLoginSheet (#4543): de.scalable.capital in the embedded
// browser for the optional Scalable-Postfach. The user signs in and confirms in the Scalable app;
// once the cockpit or broker area has loaded, the Scalable cookies go to the core's encrypted
// session (src/web_login.rs › apply_scalable_web_session, read there, never in QML; kept until
// Scalable rejects it on a fetch or it is cleared) and the window closes, so the Postfach is
// fetched in the background. The cookies are never kept in the profile: they are dropped before
// the page loads and when the window closes (WebLoginSheet). Privacy mode covers the page.
WebLoginFlow {
    id: flow
    title: qsTr("Scalable Capital – Anmeldung für das Postfach")
    info: hidden ? qsTr("Der Privatmodus verdeckt die Portalseite. Schalten Sie ihn aus, um sich anzumelden.") : status
    infoWarning: hidden
    /// ScalableWebLoginSheet.hidden: privacy mode hides personal data or amounts, so the page
    /// (name, depot values in the cockpit) is covered; the sign-in keeps running underneath.
    readonly property bool hidden: (AppModel.effectiveRedaction & (AppModel.redactPersonal | AppModel.redactAmounts)) !== 0
    covering: hidden
    cover: Component {
        Rectangle {
            color: Theme.card
            // nothing reaches the page underneath: no clicks, wheel or keys
            focus: true
            Component.onCompleted: forceActiveFocus()
            Keys.onPressed: event => event.accepted = true
            MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons; hoverEnabled: true; onWheel: wheel => wheel.accepted = true }
        }
    }
    /// The step shown while privacy mode is off.
    property string status: defaultInfo
    readonly property string defaultInfo: qsTr("Melden Sie sich wie gewohnt bei Scalable Capital an und bestätigen Sie die Freigabe in der Scalable-App. Danach schließt sich das Fenster automatisch.")
    showBatchProgress: true
    badgeText: found ? qsTr("Sitzung gefunden") : ""
    badgeSymbol: "checkmark.seal.fill"
    badgeColor: Theme.inflow
    busy: !found
    startURL: "https://de.scalable.capital/secure-login"
    // ScalableWebCoordinator: main frame on Scalable's own https hosts only (subframes stay
    // free for the sign-in's captcha widgets)
    navigationGuard: true
    readyToLoad: false
    /// A session to hand over by hand („Sitzung übernehmen“).
    property bool found: false
    /// The settle pause before the automatic hand-over is running.
    property bool settling: false
    /// The hand-over started: nothing runs a second time.
    property bool handingOver: false
    /// The vault this window was opened for: the session goes only into that one.
    property string identity: ""

    /// The URL as written has no port (not even `:443`, which `URL` drops) and no user info
    /// (ScalableWebLoginSheet: `url.port == nil`, `url.user == nil`).
    function plainAuthority(url) {
        const m = /^https:\/\/([^\/?#]*)/i.exec(String(url))
        return !!m && m[1].indexOf(":") < 0 && m[1].indexOf("@") < 0
    }
    /// ScalableWebLoginSheet.allowsMainFrame: https on scalable.capital or a subdomain, standard
    /// port, no user info.
    function allowsMainFrame(url) {
        let u
        try { u = new URL(url) } catch (e) { return false }
        if (u.protocol !== "https:" || !plainAuthority(url) || u.port !== "" || u.username !== "" || u.password !== "") return false
        const h = u.hostname.toLowerCase()
        return h === "scalable.capital" || h.endsWith(".scalable.capital")
    }
    /// ScalableWebLoginSheet.isCockpitURL: signed in, on the cockpit or broker area (not the
    /// sign-in or its confirmation).
    function isCockpitURL(url) {
        let u
        try { u = new URL(url) } catch (e) { return false }
        if (u.protocol !== "https:" || !plainAuthority(url) || u.port !== "" || u.username !== "" || u.password !== ""
            || u.hostname.toLowerCase() !== "de.scalable.capital") return false
        const p = u.pathname.toLowerCase()
        return p === "/cockpit" || p.startsWith("/cockpit/") || p === "/broker" || p.startsWith("/broker/")
    }
    /// Only yes or no comes back from Rust: a usable Scalable session is in the profile.
    function hasSession() {
        try { return AppModel.core("web_has_scalable_session") === true } catch (e) { return false }
    }

    // ScalableWebLoginSheet: „Abbrechen“ is model.cancelWebLogin() – in „Alle abrufen“ (a session
    // the core dropped meanwhile) it skips this login; „Alle abbrechen“ is SyncPromptButtons' own
    function cancel() { settleTimer.stop(); AppModel.cancelScalableWebLogin(connection) }
    function apply() {
        if (handingOver || !connection) return
        handingOver = true
        settleTimer.stop()
        AppModel.applyScalableWebSession(connection, identity)
    }

    // An earlier session left in the profile would be taken over at once: drop it before the
    // sign-in loads (the vault is not touched).
    Component.onCompleted: {
        identity = AppModel.coreOrNull("refund_vault_identity") || ""
        try { AppModel.core("web_attach") } catch (e) {}
        AppModel.clearScalableWebData()
        storeCleared.start()
    }
    Timer { id: storeCleared; interval: 300; onTriggered: flow.readyToLoad = true }

    Timer {
        interval: 700
        repeat: true
        running: flow.readyToLoad && !flow.found && !flow.settling && !flow.handingOver
        onTriggered: flow.check()
    }
    function check() {
        if (found || settling || handingOver || !connection) return
        if (!isCockpitURL(browser.currentURL) || !hasSession()) return
        // Last automatic hand-over per login: if the core refused a fresh session right away,
        // the window comes back – then the user decides (no loop).
        const last = browser.lastAutoApply[connection.id]
        if (last && Date.now() - last < 120000) {
            found = true
            status = qsTr("Sitzung gefunden – bitte „Sitzung übernehmen“ wählen.")
            return
        }
        settling = true
        status = qsTr("Angemeldet – Sitzung wird übernommen …")
        settleTimer.start()
    }
    // After the pause the page must still be the cockpit (not bounced back to the sign-in) and
    // the session still there.
    Timer {
        id: settleTimer
        interval: 800
        onTriggered: {
            flow.settling = false
            if (!flow.connection || !flow.isCockpitURL(flow.browser.currentURL) || !flow.hasSession()) {
                flow.status = flow.defaultInfo
                return
            }
            flow.found = true
            flow.browser.lastAutoApply[flow.connection.id] = Date.now()
            flow.apply()
        }
    }

    SyncPromptButtons {
        Layout.fillWidth: true
        defaultTitle: qsTr("Sitzung übernehmen")
        defaultEnabled: flow.found && !flow.handingOver
        onCancel: flow.cancel()
        onAccept: flow.apply()
    }
}
