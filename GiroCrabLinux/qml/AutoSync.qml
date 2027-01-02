pragma Singleton
import QtQuick
import QtCore

// Automatischer Abruf (GiroCrab/GiroCrab#546, #567, #1140): AutoSync.swift (interval rules) and
// PSD2Consent.swift › syncSchedule / startAutoSync / autoSyncTick. Each login has its own interval
// (ConnectionEditSheet › „Abrufintervall“, vault setting `sync.schedule.<id>`); a login without one
// inherits the former global interval. While GiroCrab runs and the
// own vault is open, at most one login is fetched per tick with `begin_quiet_sync`: never a PIN
// or TAN prompt, never an error dialog (AppModel.quietSyncConnectionID, see startSync,
// handleStep and finishSync). The menu bar with balances of the Mac is macOS-only.
QtObject {
    id: auto

    /// `UserDefaults` of the Mac (`autoSync.hours`, `autoSync.attempt.<id>`): outside the vault
    /// on purpose, known while the vault is locked and right after a relaunch.
    property Settings store: Settings {
        category: "autoSync"
        /// The former global interval, inherited by logins without their own schedule;
        /// -1 = never set (the former hidden vault setting `sync.psd2_auto_hours` applies), 0 = off.
        property int hours: -1
    }

    // MARK: AutoSync.swift
    /// Offered in the picker; 0 = manual only.
    readonly property var hourOptions: [0, 1, 2, 4, 6, 12, 24]
    /// A login's schedule: hours, 0 = manual only, -1 = never (also not in „Alle abrufen“).
    readonly property int never: -1
    readonly property var scheduleOptions: hourOptions.concat([never])
    function scheduleKey(connectionID) { return "sync.schedule." + connectionID }
    /// Stored hours: a missing, negative or unparsable value means off.
    function hoursFromStored(stored) { return Math.max(0, parseInt(stored) || 0) }
    /// Due when no fetch or attempt is known, or the newer of the two is at least `hours`
    /// ago. The attempt counts too: a login that needs a TAN would otherwise be retried at
    /// every tick.
    function isDue(lastSyncUnix, lastAttemptUnix, hours, nowUnix) {
        if (hours <= 0) return false
        const known = [lastSyncUnix, lastAttemptUnix].filter(x => x !== null && x !== undefined)
        if (!known.length) return true
        return nowUnix - Math.max.apply(null, known) >= hours * 3600
    }
    /// "off" | "skippedLocked" | "notDue" | "run". Locked: nothing runs, the next tick after
    /// the unlock catches up (nothing is queued, the last fetch time is unchanged).
    function decide(hours, isUnlocked, lastSyncUnix, lastAttemptUnix, nowUnix) {
        if (hours <= 0) return "off"
        if (!isUnlocked) return "skippedLocked"
        return isDue(lastSyncUnix, lastAttemptUnix, hours, nowUnix) ? "run" : "notDue"
    }
    function attemptKey(connectionID) { return "attempt." + connectionID }
    /// Picker wording of an interval.
    function label(h) {
        if (h === never) return qsTr("Nie")
        if (h === 0) return qsTr("Nur manuell")
        if (h === 1) return qsTr("Jede Stunde")
        return qsTr("Alle %1 Stunden").arg(h)
    }

    // MARK: PSD2Consent.swift › scheduled sync
    /// inheritedAutoSyncHours: the former global interval (0 = off), or the former hidden vault
    /// setting `sync.psd2_auto_hours`; for logins without their own schedule.
    readonly property int inheritedHours: {
        if (store.hours >= 0) return hoursFromStored(store.hours)
        const e = AppModel.settingEntry("sync.psd2_auto_hours")
        return parseInt(e ? (e.value || "").trim() : "") || 0
    }
    /// supportsSyncSchedule: portals need an interactive login, file imports have nothing to fetch.
    function supports(c) { return !AppModel.usesPortal(c) && !AppModel.usesFileImport(c) }
    /// syncSchedule: the login's own interval, else the inherited one (read from the vault like
    /// the Mac's revealSetting: `sync.schedule.<id>` is no listed setting)
    function schedule(c) {
        const h = parseInt(AppModel.revealSetting(scheduleKey(c.id)).trim())
        return !isNaN(h) && h >= never ? h : inheritedHours
    }
    /// hasScheduledBankSync
    function hasScheduled() { return AppModel.connections.some(c => !c.all_accounts_archived && supports(c) && schedule(c) > 0) }

    /// startAutoSync / stopAutoSync: runs while the own vault is open, never in the demo.
    readonly property bool active: AppModel.isUnlocked && !AppModel.isDemo
    onActiveChanged: active ? start() : stop()
    // onActiveChanged does not fire for the initial value: a vault that is already open when the
    // singleton is created must start the schedule too
    Component.onCompleted: if (active) start()
    property Timer timer: Timer {
        repeat: true
        onTriggered: { interval = 15 * 60 * 1000; auto.tick() }
    }
    function start() {
        timer.stop()
        // let the launch / unlock settle first
        timer.interval = 60 * 1000
        timer.start()
    }
    function stop() { timer.stop(); catchingUp = false }

    /// Nothing else is going on: no sync, no TAN, no transfer, no prompt.
    function idle() {
        const m = AppModel
        // a transfer waiting for its TAN shows `activeChallenge` / `transferBusy`
        return m.isUnlocked && !m.isDemo && m.syncingConnectionID === null && m.activeChallenge === null
            && !m.transferBusy && !m.orderEnding && m.pendingLogin === null && m.webLoginConnection === null
            && m.setupRequest === null && m.syncQueue.length === 0
    }
    /// While the screen is locked (#3641) nothing starts, so no bank asks for an approval nobody
    /// expects. The lock is asked at every tick, then once a minute: a missed fetch is caught up
    /// shortly after the unlock, once and not per missed slot.
    function tick() {
        // busy after a lock: a missed fetch does not wait for the next quarter of an hour
        if (!idle()) { keepCatchingUp(); return }
        whenUnlocked(AppModel.vaultGeneration, startDue)
    }
    /// The screen was locked at a tick, and since then no fetch has started and none was found due.
    property bool catchingUp: false
    function askAgainSoon() { catchingUp = true; timer.interval = 60 * 1000; timer.restart() }
    /// Something else began before the missed fetch could start: it stays due in a minute.
    function keepCatchingUp() { if (catchingUp) askAgainSoon() }
    /// `then` runs unless the screen is locked now; without an answer the schedule goes on.
    function whenUnlocked(generation, then) {
        AppModel.coreAsync("screen_locked", {}, locked => {
            if (generation !== AppModel.vaultGeneration || !active) return
            if (locked) askAgainSoon(); else then()
        }, () => { if (generation === AppModel.vaultGeneration && active) then() })
    }
    /// autoSyncTick: starts at most one quiet sync when nothing else is going on. The
    /// connection states are read off the GUI thread, the sync runs there as well.
    function startDue() {
        if (!idle()) { keepCatchingUp(); return }
        // Sachwerte: missing gold prices (at most one request a day, none without gold items)
        if (inheritedHours > 0 || hasScheduled()) AppModel.refreshAssetPrices(false)
        const nowUnix = Math.floor(Date.now() / 1000)
        // never a login prompt: PSD2 needs a valid consent, the others a stored PIN or session
        const candidates = AppModel.connections.filter(c => {
            if (!supports(c) || c.all_accounts_archived || AppModel.bankingGate(c) !== null) return false
            const attempt = Number(store.value(attemptKey(c.id), 0)) || 0
            return decide(schedule(c), AppModel.isUnlocked, c.last_sync_unix, attempt > 0 ? attempt : null, nowUnix) === "run"
        })
        // the login that has waited longest first (never attempted: 0), so every login gets a turn
        const waited = c => Math.max(c.last_sync_unix || 0, Number(store.value(attemptKey(c.id), 0)) || 0)
        candidates.sort((a, b) => waited(a) - waited(b))
        pick(candidates, 0, AppModel.vaultGeneration, nowUnix)
    }
    /// The first candidate that needs no prompt, checked one after the other.
    function pick(candidates, i, generation, nowUnix) {
        if (generation !== AppModel.vaultGeneration) return
        if (i >= candidates.length) { catchingUp = false; return }
        const c = candidates[i]
        AppModel.coreAsync("connection_status", { connection_id: c.id }, st => {
            if (generation !== AppModel.vaultGeneration) return
            let ok
            if (c.connector === "EnableBanking") {
                const end = st && st.consent_valid_until ? new Date(st.consent_valid_until) : null
                ok = end !== null && !isNaN(end) && end.getTime() > nowUnix * 1000
            } else {
                ok = !!st && (st.has_pin || st.has_session) && AppModel.missingSettings(c).length === 0
            }
            if (ok) run(c, generation, nowUnix)
            else pick(candidates, i + 1, generation, nowUnix)
        }, () => pick(candidates, i + 1, generation, nowUnix))
    }
    function run(due, generation, nowUnix) {
        // Quiet as well: a blocked login is simply not synced (the banner explains why).
        // The screen may have been locked during the checks: asked once more right before the fetch.
        // A lock in the moment between answer and start is not noticed.
        AppModel.withFreshBankingPolicy(() => whenUnlocked(generation, () => {
            // switched off while a status check was pending: no fetch any more
            if (generation !== AppModel.vaultGeneration) return
            const c = AppModel.connections.find(x => x.id === due.id)
            if (!idle() || !c || AppModel.bankingGate(c) !== null || schedule(c) <= 0) { keepCatchingUp(); return }
            catchingUp = false
            AppModel.quietSyncConnectionID = c.id
            store.setValue(attemptKey(c.id), nowUnix)
            AppModel.startSync(c, "")
        }))
    }
}
