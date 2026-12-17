pragma Singleton
import QtQuick
import QtCore
import GiroCrab

// AppModel+Logos.swift: merchant logos from the internet (Tier 2, GitHub #33), plus the
// `logoProvider` state of AppModel.swift and MerchantLogoTip.swift's persistence.
// Privacy: nothing is requested while the provider is "off" (the default, also in the
// demo vault); the core gates cached and fetched logos on the same setting (#422).
QtObject {
    id: logos

    /// AppModel.logoProvider: "off", "duckduckgo" or "google", as stored in the open vault.
    property string provider: "off"
    /// AppModel.onlineLogos
    readonly property bool onlineLogos: provider !== "off"
    /// Bumped whenever logos arrive or the cache changes: signets re-read through it.
    property int version: 0
    /// AppModel.logoVersion + cache resets: part of every signet's task id, so a changed
    /// domain or a cleared cache makes the signets on screen ask again.
    property int epoch: 0

    /// logoCache: candidate key → { url: "data:…", pixels } | null (nothing found). Only
    /// the logos of merchants shown so far; dropped with the vault.
    property var cache: ({})
    /// logoInflight: candidate keys being loaded (one request per merchant at a time).
    property var inflight: ({})
    /// Waiting requests; at most `maxRunning` worker threads ask the core at once, so a
    /// fast scroll over many new merchants does not start a thread per row.
    property var queue: []
    property int running: 0
    readonly property int maxRunning: 4

    // MARK: provider (AppModel+Connections.swift › reloadSettings: `onlineLogoProvider()`)
    function reloadProvider() {
        let p = "off"
        if (AppModel.settings.length > 0) {
            try { p = AppModel.core("online_logo_provider") } catch (e) { p = "off" }
        }
        if (p === provider) return
        provider = p
        // a logo not found with the previous provider may exist with this one
        const kept = {}
        for (const k in cache) if (cache[k] !== null) kept[k] = cache[k]
        cache = kept
        queue = []
        inflight = ({})
        epoch++
        version++
        if (onlineLogos) tipDone = true // MerchantLogoTipEligibility: answered for good
    }
    /// MerchantLogoSettingsSection / MerchantLogoTip: stores the choice in the vault;
    /// `provider` follows once the core has stored it.
    function setProvider(value) { AppModel.saveSetting("merchants.online_logos", value) }

    property Connections appModel: Connections {
        target: AppModel
        function onSettingsChanged() { logos.reloadProvider() }
        // another vault in front: nothing of the previous one may appear
        function onVaultGenerationChanged() { logos.reset() }
    }

    // MARK: logos
    /// logoCandidates
    function candidates(merchant) {
        if (!merchant) return []
        const c = merchant.domain_candidates || []
        return c.length === 0 && merchant.domain ? [merchant.domain] : c
    }
    function key(merchant) { return candidates(merchant).join("|") }

    /// cachedLogo(for:): `{ url, pixels }` once loaded; null while online logos are off
    /// (the in-memory cache stays, so switching back on shows the logos at once).
    function cachedLogo(merchant) {
        if (!onlineLogos) return null
        const k = key(merchant)
        return k !== "" ? (cache[k] || null) : null
    }

    /// logo(for:): loads the logo of `merchant` in the background unless it is cached or
    /// already on its way; the signets showing it pick it up through `version`.
    function request(merchant) {
        if (!onlineLogos || !AppModel.isUnlocked) return
        const c = candidates(merchant)
        if (c.length === 0) return
        const k = c.join("|")
        if (k in cache || inflight[k]) return
        inflight[k] = true
        queue.push({ key: k, candidates: c })
        pump()
    }
    function pump() {
        while (running < maxRunning && queue.length > 0) {
            const job = queue.shift(), ep = epoch
            running++
            // vault read, then (if not cached) the provider's favicon – on a worker thread
            AppModel.coreAsync("merchant_logo", { candidates: job.candidates },
                               r => finish(ep, job.key, r), () => finish(ep, job.key, null))
        }
    }
    function finish(ep, k, result) {
        running--
        if (ep === epoch) {
            delete inflight[k]
            cache[k] = result || null
            version++
        }
        pump()
    }
    // MARK: institution logos (SidebarView.swift › InstitutionLogoIcon): a domain the core named
    /// The logo of `domain` once loaded, else null (the same cache and fetch as merchants).
    function domainLogo(domain) { return domain ? cachedLogo({ domain_candidates: [domain] }) : null }
    function requestDomain(domain) { if (domain) request({ domain_candidates: [domain] }) }

    /// AppModel.positionLogos (#2231): positions in the depot view show their logo: a provider
    /// is set and Einstellungen › Logos › „Logos in der Depotansicht“ is on (the default).
    readonly property bool positionLogos: onlineLogos && positionLogosSetting
    /// The switch itself (`logos.positions`, missing = on).
    readonly property bool positionLogosSetting: AppModel.settings.every(e => e.key !== "logos.positions" || e.value !== "0")
    /// PositionLogoDomain: asked of the core once per position (the lookup scans the merchant
    /// table, a depot redraws its rows often); never for an item the user named himself.
    property var positionDomains: ({})
    function positionDomain(p) {
        if (!positionLogos || !p || p.isOwnItem) return null
        const h = p.holding, k = [h.isin, h.wkn, h.name].join("|")
        if (k in positionDomains) return positionDomains[k]
        let d = null
        try { d = AppModel.core("security_logo_domain", { isin: h.isin || "", wkn: h.wkn || "", name: h.name || "" }) } catch (e) {}
        positionDomains[k] = d
        return d
    }
    /// PositionLogoIcon.symbol(for:): the tile of a position without a logo, by its class.
    function positionSymbol(c) {
        if (!c) return "chart.pie.fill"
        if (String(c.security_key || "").indexOf("asset:") === 0) return "cube.fill"
        if (c.instrument === "etf" || c.instrument === "fund") return "chart.line.uptrend.xyaxis"
        if (c.asset_class === "crypto") return "bitcoinsign.circle"
        if (c.asset_class === "bond") return "percent"
        if (c.asset_class === "equity") return "chart.bar.fill"
        return "chart.pie.fill"
    }

    /// AppModel.accountLogos (#2614): accounts in the sidebar show their bank's logo: a provider
    /// is set and Einstellungen › Logos › „Bank-Logos in der Seitenleiste“ is on (the default).
    readonly property bool accountLogos: onlineLogos && accountLogosSetting
    /// The switch itself (`logos.accounts`, missing = on).
    readonly property bool accountLogosSetting: AppModel.settings.every(e => e.key !== "logos.accounts" || e.value !== "0")
    /// Account.logoDomain, asked of the core once per bank (connector, kind, IBAN, bank name).
    property var accountDomains: ({})
    function accountDomain(a) {
        if (!a) return null
        const args = { connector: a.connector === undefined ? null : a.connector, kind: a.kind, iban: a.iban || "", bank_name: a.bank_name || "" }
        const k = [args.connector, args.kind, args.iban, args.bank_name].join("|")
        if (k in accountDomains) return accountDomains[k]
        let d = null
        try { d = AppModel.core("institution_domain", args) } catch (e) {}
        accountDomains[k] = d
        return d
    }
    /// AppModel.sidebarLogoDomain: the logo an account row shows, null for its symbol. A symbol the
    /// user picked stays (#3237). Not under „Nach Bank“: there the group header names the bank and every
    /// account would repeat it.
    function sidebarLogoDomain(a, accountView) {
        return accountLogos && accountView !== "byBank" && !(a && a.custom_symbol) ? accountDomain(a) : null
    }

    function reset() {
        // the merchant table (and with it a position's domain) belongs to the vault
        positionDomains = ({})
        cache = ({}); inflight = ({}); queue = []
        epoch++
        version++
    }

    /// setMerchantDomain: manual domain from the inspector; null/empty removes the override.
    function setMerchantDomain(merchant, domain) {
        let stored
        try {
            stored = AppModel.core("set_merchant_domain", { merchant_key: merchant.key, domain: domain || null })
        } catch (e) { AppModel.errorMessage = e.message; return }
        // with online logos off, no logo will appear (#422)
        AppModel.toast = stored !== null
            ? (onlineLogos ? qsTr("Domain für %1: %2 – Logo wird geladen").arg(merchant.name).arg(stored)
                           : qsTr("Domain für %1: %2").arg(merchant.name).arg(stored))
            : qsTr("Domain-Zuordnung entfernt")
        reset()
        AppModel.reloadBookings()
    }

    function clearLogoCache() {
        try { AppModel.core("clear_logo_cache") } catch (e) { AppModel.errorMessage = e.message; return }
        reset()
        AppModel.toast = qsTr("Logo-Cache geleert")
    }

    // MARK: MerchantLogoTip (TipKit state: shown until answered or closed)
    property Settings tipState: Settings {
        id: tipSettings
        category: "tips"
        property bool merchantLogoDone: false
    }
    property alias tipDone: tipSettings.merchantLogoDone
    /// `--show-tips` (LaunchOptions.showTips): tips also in the demo vault, state reset.
    readonly property bool showTips: AppModel.launchArgs.indexOf("--show-tips") >= 0
    Component.onCompleted: if (showTips) tipDone = false
    /// MerchantLogoTipEligibility: real (non-demo) bookings on screen, online logos off.
    // with the recognition off no booking has a logo to show (#1373)
    readonly property bool tipEligible: !tipDone && provider === "off" && AppModel.isUnlocked && AppModel.merchantRecognitionEnabled
        && AppModel.dayGroups.length > 0 && (!AppModel.isDemo || showTips)
}
