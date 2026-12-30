import Foundation
import SwiftUI
import GiroCrabCore

extension AppModel {
    // MARK: - Sync (two-phase)

    /// Starts a sync (or the login it needs) once the banking policy is fresh
    /// and allows this login; otherwise explains why not. Without `targets` it goes on with
    /// those in the model (a retry, an answered prompt).
    func requestSync(_ connection: BankConnection, selectedAccountID: Int64? = nil, targets: SyncTargets? = nil) {
        if webLoginConnection?.connector == .dab, webLoginConnection?.id == connection.id { return }
        guard !dabConflictsWithActiveSync(connection) else {
            refuseDABConflict(connection)
            return
        }
        // kept here: another request may replace those in the model before this one starts
        let targets = targets ?? syncTargets
        // iOS: the main view presents what a sync asks or reports (PIN, TAN, setup form,
        // browser login, error), and none of it can appear over the Einstellungen sheet
        // (#1831). Close the sheet; the sync starts once it is gone.
        if showSettings {
            let id = connection.id
            let current = vault
            let revision = vaultRevision
            afterSettingsDismiss = { [weak self] in
                // locked or another vault meanwhile: the id may name another login there
                guard let self, let current, self.vault === current,
                      self.vaultRevision == revision,
                      let c = self.connections.first(where: { $0.id == id }) else { return }
                if self.syncingConnectionID == nil { self.syncTargets = targets }  // as below
                self.requestSync(c, selectedAccountID: selectedAccountID, targets: targets)
            }
            showSettings = false
            return
        }
        // A login of a run waits here for the policy check: "Alle abbrechen", a lock or a
        // closed window meanwhile must not start it afterwards (#2055 review).
        let generation = syncGeneration, inRun = syncRunActive
        let runGeneration = inRun && syncRun?.contains(connection.id) == true ? generation : nil
        let currentVaultRevision = vaultRevision
        withFreshBankingPolicy { [self] in
            // A standalone request or a batch entry can wait for policy.
            // Its connection ID belongs to the revision at the original click.
            guard vaultRevision == currentVaultRevision else { return }
            // a run that began meanwhile fetches its logins whole and takes none from outside
            if syncRunActive, !inRun { return }
            if let selectedAccountID {
                guard let selected = selectedAccountForSync, selected.id == selectedAccountID,
                      selected.connectionId == connection.id else { return }
            }
            if let runGeneration {
                guard syncGeneration == runGeneration,
                      let status = syncRun?.status(of: connection.id), status == .waiting || status == .running
                else { return }
            }
            if waitsForBankDialog(connection, targets, selectedAccountID: selectedAccountID, askedAt: generation) { return }
            if webLoginConnection?.connector == .dab, webLoginConnection?.id == connection.id { return }
            guard !dabConflictsWithActiveSync(connection) else {
                refuseDABConflict(connection)
                return
            }
            if let gate = bankingGate(for: connection) {
                if syncingConnectionID == nil { clearSyncTargets() }  // else those of the running sync
                if syncRunActive {
                    // A lock published while "Alle abrufen" runs: skip this login and go on
                    // with the rest; a lock of all logins skips them all. The window says why.
                    if gate.all {
                        syncQueue = []
                        syncRun?.skipRemaining(reason: String(localized: "Übersprungen: \(gate.title)"))
                        syncNextInQueue()   // the run is over: announce its summary
                    } else {
                        syncRun?.skip(connection.id, reason: Self.skippedByLock)
                        syncNextInQueue()
                    }
                } else {
                    if gate.all { syncQueue = [] }
                    showSingleSyncError(gate.title, gate.detail)
                }
                return
            }
            if let selectedAccountID {
                clearSyncTargets()
                if connection.connector != .advanzia || isDemo || Self.isMagicDemoLogin(connection.loginName) {
                    syncAccountID = selectedAccountID
                    strictAccountSyncConnectionID = connection.id
                }
            } else if syncingConnectionID == nil {  // a running sync still needs its own for its result
                syncTargets = targets  // startSync drops one that is not of exactly this login
            }
            requestSyncChecked(connection, selectedAccountID: selectedAccountID)
        }
    }

    /// The Einstellungen sheet is gone (its `onDismiss`): starts the sync that waited for it,
    /// or completes an empty-vault fallback adoption that waited for the sheet to close.
    func settingsDismissed() {
        let next = afterSettingsDismiss
        afterSettingsDismiss = nil
        if let next {
            next()
        } else {
            adoptPopulatedOwnVaultIfDeferred()
        }
    }

    private func dabConflictsWithActiveSync(_ connection: BankConnection) -> Bool {
        if webLoginConnection?.connector == .dab { return true }
        return connection.connector == .dab
            && (syncRunPromptShown
                || (syncRun?.running != nil && syncRun?.running?.connectionID != connection.id)
                || (webLoginConnection != nil && webLoginConnection?.id != connection.id)
                || (syncingConnectionID != nil && syncingConnectionID != connection.id))
    }

    /// Check before a browser button saves any form edits. The actual request
    /// rechecks after the synchronous save in case the connection changed.
    func canRequestBrowserLogin(_ connection: BankConnection) -> Bool {
        guard closingSyncDialogs == 0 else {
            toast = String(localized: "Abruf läuft")
            return false
        }
        #if !os(macOS)
        if connection.connector == .dab {
            toast = String(localized: "Der DAB-Abruf ist in dieser Version nicht verfügbar.")
            return false
        }
        #endif
        if let gate = bankingGate(for: connection) {
            showError(gate.title, gate.detail)
            return false
        }
        if webLoginConnection?.connector == .dab, webLoginConnection?.id == connection.id { return true }
        // A direct browser button must not take over a waiting batch entry,
        // including the idle interval while its policy check is outstanding.
        if connection.connector == .dab, syncRunActive,
           syncRun?.running?.connectionID != connection.id {
            toast = String(localized: "Abruf läuft")
            return false
        }
        guard !dabConflictsWithActiveSync(connection) else {
            toast = String(localized: "Abruf läuft")
            return false
        }
        return true
    }

    /// Direct browser buttons in settings must respect the same DAB interlock.
    @discardableResult
    func requestBrowserLogin(_ connection: BankConnection) -> Bool {
        guard canRequestBrowserLogin(connection) else { return false }
        if webLoginConnection?.connector == .dab, webLoginConnection?.id == connection.id { return true }
        webLoginConnection = connection
        return webLoginConnection?.id == connection.id
    }

    private func refuseDABConflict(_ connection: BankConnection) {
        let reason = String(localized: "Abruf läuft")
        // A scheduled head may already have been removed from the queue.
        // Leave the unrelated active prompt untouched; never strand its waiting row.
        if syncRunActive, syncRun?.status(of: connection.id) == .waiting,
           !syncQueue.contains(where: { $0.id == connection.id }) {
            syncRun?.skip(connection.id, reason: reason)
            if syncRun?.running == nil, !syncQueue.isEmpty, let browserID = webLoginConnection?.id {
                // Only this prompt (not an unrelated standalone close while
                // a policy check is pending) can resume the paused queue.
                dabConflictPausedByBrowserID = browserID
            }
        }
        toast = reason
    }

    private func requestSyncChecked(_ connection: BankConnection, selectedAccountID: Int64? = nil) {
        if webLoginConnection?.connector == .dab, webLoginConnection?.id == connection.id { return }
        guard !dabConflictsWithActiveSync(connection) else {
            refuseDABConflict(connection)
            return
        }
        syncRun?.start(connection.id)
        #if !os(macOS)
        if connection.connector == .dab, !isDemo, !Self.isMagicDemoLogin(connection.loginName) {
            let message = String(localized: "Der DAB-Abruf ist in dieser Version nicht verfügbar.")
            if syncRunActive {
                syncRun?.skip(connection.id, reason: message)
                syncNextInQueue()
            } else {
                resetSyncBatch()
                toast = message
            }
            return
        }
        #endif
        // a new attempt: an import an earlier browser window reported does not count for it
        syncRunBrowserImports[connection.id] = nil
        // Bitcoin Core on a Mac without a node (the vault came over iCloud): not fetched here,
        // its balance comes from the Mac running the node
        if connection.connector == .bitcoinCore, !isDemo,
           !BitcoinCoreDatadir.nodeOnThisMac(configured: settingEntry(BitcoinCoreDatadir.key)?.value) {
            if syncRunActive {
                syncRun?.skip(connection.id, reason: String(localized: "Übersprungen: wird per iCloud-Sync vom Mac mit Bitcoin Core aktualisiert"))
            } else {
                toast = String(localized: "\(connection.displayName): wird per iCloud-Sync vom Mac mit Bitcoin Core aktualisiert.")
            }
            syncNextInQueue()
            return
        }
        // Bitcoin Core: the data directory Bitcoin-Qt uses, unless one is set (stored, so it
        // shows in the connection's settings and can be changed there)
        if connection.connector == .bitcoinCore, !isDemo, settingEntry(BitcoinCoreDatadir.key)?.hasValue != true,
           let dir = BitcoinCoreDatadir.detected() {
            saveSetting(BitcoinCoreDatadir.key, dir)
        }
        if connection.connector == .advanzia, !isDemo, !Self.isMagicDemoLogin(connection.loginName) {
            // Its own window and flow, which cannot run inside the sync window.
            if syncRunActive {
                syncRun?.skip(connection.id, reason: String(localized: "Übersprungen: eigener Abruf-Ablauf, bitte einzeln abrufen"))
                syncNextInQueue()
                return
            }
            startAdvanzia(connection, refreshAccountID: selectedAccountID)
            return
        }
        // Finpension: no sync, the export file is imported from the connection's sheet.
        if usesFileImport(connection) {
            if syncRunActive {
                syncRun?.skip(connection.id, reason: String(localized: "Übersprungen: wird per Datei-Import aktualisiert"))
                syncNextInQueue()
                return
            }
            resetSyncBatch()
            toast = String(localized: "\(connection.displayName): Bitte den Export in den Einstellungen der Verbindung importieren.")
            return
        }
        // Amex / Amazon Visa: embedded web-portal login (no API keys needed).
        if usesPortal(connection) {
            guard strictAccountSyncConnectionID != connection.id else {
                refuseScopedSync()
                return
            }
            // in "Alle Konten abrufen" closing the window goes on with the next login
            if syncRunActive {
                portalBatchConnectionID = connection.id
                portalBatchOpenedAt = Int64(Date().timeIntervalSince1970)
            }
            webLoginConnection = connection
            return
        }
        // Trade Republic: AWS WAF blocks raw logins – without a stored
        // session the in-app browser login is the default flow.
        let magicDemo = Self.isMagicDemoLogin(connection.loginName)
        if !isDemo, !magicDemo, connection.connector == .tradeRepublic, !(connectionStatus(connection.id)?.hasSession ?? false) {
            guard strictAccountSyncConnectionID != connection.id else {
                refuseScopedSync()
                return
            }
            webLoginConnection = connection
            return
        }
        if !isDemo, let st = connectionStatus(connection.id), (st.hasPin || ([.tradeRepublic, .kontist].contains(connection.connector) && st.hasSession)),
           missingSettings(for: connection).isEmpty {
            startSync(connection, secret: "")
            return
        }
        if !isDemo {
            let missing = missingSettings(for: connection)
            if !missing.isEmpty {
                setupRequest = SetupRequest(connection: connection, keys: missing)
                return
            }
        }
        let needsSecret = !(bankCatalog().first { $0.kind == connection.connector }?.secretLabel.hasPrefix("(") ?? false)
        if isDemo || !needsSecret {
            startSync(connection, secret: isDemo ? "demo" : "")
        } else {
            pendingLogin = PendingLogin(connection: connection)
        }
    }

    /// "Abrufen" of a login: all its accounts, also after an earlier
    /// "<Konto> abrufen" of it ended in an error.
    func requestFullSync(_ connection: BankConnection) {
        syncAccountID = nil
        requestSync(connection, targets: SyncTargets())
    }

    /// "<Konto> abrufen": only this account of its login (#1124). Login
    /// prompts and retries of this sync keep to it.
    func requestSyncAccount(_ account: Account) {
        guard syncingConnectionID == nil, !account.isArchived, let cid = account.connectionId,
              let connection = connections.first(where: { $0.id == cid }) else { return }
        requestSync(connection, targets: SyncTargets(syncAccountID: supportsAccountSync(connection) ? account.id : nil))
    }

    /// Both macOS entry points require a real single-account fetch. The sidebar
    /// context menu may still open a login-wide portal, as it did before.
    var selectedAccountForSync: Account? {
        guard isUnlocked, syncingConnectionID == nil, syncRun == nil, !bankingPolicyChecking,
              pendingLogin == nil, setupRequest == nil, webLoginConnection == nil,
              activeChallenge == nil, !transferBusy, advanziaWorkflow == nil,
              case .account(let id) = sidebarSelection, let account = account(for: id),
              !account.isArchived, !account.accessRevoked, let cid = account.connectionId,
              let connection = connections.first(where: { $0.id == cid }),
              bankingGate(for: connection) == nil else { return nil }
        return eligibleSelectedSyncAccountID == id ? account : nil
    }

    /// Menu and palette read this snapshot. Vault access must never happen while they render.
    func refreshSelectedAccountEligibility() {
        #if os(macOS)
        selectedAccountEligibilityTask?.cancel()
        eligibleSelectedSyncAccountID = nil
        guard case .account(let id) = sidebarSelection, let account = account(for: id),
              !account.isArchived, !account.accessRevoked, let cid = account.connectionId,
              let connection = connections.first(where: { $0.id == cid }), let pin = pinVault(),
              !usesFileImport(connection) else { return }
        let revision = vaultRevision
        let advanzia = connection.connector == .advanzia
        let live = !isDemo && !Self.isMagicDemoLogin(connection.loginName)
        if advanzia, !Self.refreshableAdvanziaCard(id, connectionID: cid, in: allAccounts) { return }
        let portal = portalWithoutAppLookup(connection)
        if !advanzia, portal == true { return }
        let optInKey = Self.enableBankingOptInKey(connection.connector)
        selectedAccountEligibilityTask = Task { [weak self] in
            let allowed = (try? await pin.run { vault in
                if advanzia, live { return try vault.advanziaHasSavedCard(connectionId: cid) }
                if portal == nil {
                    let app = try vault.connectionEnableBankingApp(connectionId: cid)
                    guard Self.cardUsesEnableBanking(optIn: try vault.getSetting(key: optInKey),
                        hasApp: !(app?.applicationId.isEmpty ?? true), hasKey: app?.hasKey ?? false) else { return false }
                }
                if live, connection.connector == .tradeRepublic,
                   try !vault.connectionStatus(connectionId: cid).hasSession { return false }
                return try vault.accountHasScopedSync(accountId: id, connectionId: cid)
            }) ?? false
            guard let self, !Task.isCancelled, self.isCurrent(pin), self.vaultRevision == revision,
                  self.sidebarSelection == .account(id), self.account(for: id)?.connectionId == cid else { return }
            if allowed { self.eligibleSelectedSyncAccountID = id }
        }
        #endif
    }

    private func refuseScopedSync() {
        clearSyncTargets()
        refreshSelectedAccountEligibility()
        showSingleSyncError(String(localized: "Für dieses Konto ist kein Einzelabruf möglich."), "")
    }

    func requestSelectedAccountSync(expectedAccountID: Int64? = nil) {
        guard let account = selectedAccountForSync,
              expectedAccountID == nil || account.id == expectedAccountID,
              let connection = connections.first(where: { $0.id == account.connectionId }) else { return }
        requestSync(connection, selectedAccountID: account.id)
    }

    /// Logins with their own flow (web portal, file import, Advanzia) fetch
    /// everything, also for "<Konto> abrufen".
    func supportsAccountSync(_ connection: BankConnection) -> Bool {
        !usesPortal(connection) && !usesFileImport(connection) && connection.connector != .advanzia
    }

    /// Whether the sidebar shows `account` as being fetched: its login syncs,
    /// and the sync is not limited to another of its accounts (#1572).
    func isSyncing(_ account: Account) -> Bool {
        guard let cid = syncingConnectionID, cid == account.connectionId else { return false }
        return syncingAccountID == nil || syncingAccountID == account.id
    }

    func requestSyncAll() {
        requestSyncBatch { [self] in syncAllConnections() }
    }

    /// Setting key per login: "Alle Konten abrufen" also opens this login's browser sign-in.
    static func syncAllPortalKey(_ connectionID: Int64) -> String { "sync.all_includes_portal.\(connectionID)" }

    /// An interactive login that can join "Alle Konten abrufen" when switched on in its
    /// sheet (Abruf). FNZ remains a normal direct/PIN sync: its browser login is only the
    /// fallback already offered by the manual flow. Advanzia has its own workflow.
    func offersSyncAllPortal(_ connection: BankConnection) -> Bool {
        let fnzBrowserFallback = connection.connector == .fnz && !Self.isMagicDemoLogin(connection.loginName)
        return (usesPortal(connection) || fnzBrowserFallback)
            && !usesFileImport(connection) && connection.connector != .advanzia
    }

    /// Off by default; stored in the vault like the login's sync interval.
    func syncAllIncludesPortal(_ id: Int64) -> Bool {
        revealSetting(Self.syncAllPortalKey(id)) == "1"
    }

    @discardableResult
    func setSyncAllIncludesPortal(_ id: Int64, _ on: Bool) -> Bool {
        guard let vault, connections.contains(where: { $0.id == id && offersSyncAllPortal($0) }) else { return false }
        do {
            try vault.setSetting(key: Self.syncAllPortalKey(id), value: on ? "1" : "")
            return true
        } catch {
            errorMessage = describe(error)
            return false
        }
    }

    /// Setting key per login: "Alle Konten abrufen" leaves out this login although its
    /// interval fetches it in the background ("1" = left out).
    static func syncAllExcludedKey(_ connectionID: Int64) -> String { "sync.all_excluded.\(connectionID)" }

    /// A login without a sign-in window whose part in "Alle Konten abrufen" can be switched
    /// off apart from its interval (a slow wallet that only the background should fetch).
    func offersSyncAllExclusion(_ connection: BankConnection) -> Bool {
        supportsSyncSchedule(connection) && !offersSyncAllPortal(connection)
    }

    /// On by default, so logins keep joining "Alle Konten abrufen" until switched off.
    func syncAllIncludes(_ id: Int64) -> Bool {
        revealSetting(Self.syncAllExcludedKey(id)) != "1"
    }

    @discardableResult
    func setSyncAllIncludes(_ id: Int64, _ on: Bool) -> Bool {
        guard let vault, connections.contains(where: { $0.id == id && offersSyncAllExclusion($0) }) else { return false }
        do {
            try vault.setSetting(key: Self.syncAllExcludedKey(id), value: on ? "" : "1")
            return true
        } catch {
            errorMessage = describe(error)
            return false
        }
    }

    /// The logins of "Alle Konten abrufen": ordinary syncs first, then the interactive
    /// logins explicitly opted in. FNZ is started through requestSyncChecked just like a
    /// manual update, so its direct PIN flow remains the primary path.
    func syncAllConnections() -> [BankConnection] {
        let live = connections.filter { !$0.allAccountsArchived }
        let unattended = live.filter {
            supportsSyncSchedule($0) && syncSchedule($0.id) != AutoSync.never
                && !($0.connector == .fnz && offersSyncAllPortal($0)) && syncAllIncludes($0.id)
        }
        return unattended + live.filter { offersSyncAllPortal($0) && syncAllIncludesPortal($0.id) }
    }

    /// A browser login opened by "Alle Konten abrufen" was closed (imported or closed
    /// without import): on with the next login, unless a sync runs meanwhile. Closed without
    /// an import (the login was not fetched since its window opened), it is named in the
    /// closing "Übersprungen" notice like a skipped PIN or setup prompt.
    func continueSyncBatchAfterPortal(generation: Int, connection: BankConnection, openedAt: Int64) {
        guard generation == syncBatchGeneration, syncingConnectionID == nil, syncRunActive else { return }
        let id = connection.id
        Task { @MainActor [weak self] in
            guard let self else { return }
            // -1: never fetched, or the vault is gone
            let lastSync = (try? await self.vaultOffMain {
                try $0.listBankConnections().first { $0.id == id }?.lastSyncUnix ?? -1
            }) ?? -1
            guard generation == self.syncBatchGeneration, self.syncingConnectionID == nil,
                  self.syncRun?.running?.connectionID == id else { return }  // not yet moved on by webLoginClosedInSyncRun
            if lastSync < openedAt { self.syncRun?.skip(id, reason: Self.browserClosed) }
            self.syncNextInQueue()
        }
    }

    /// A portal login of the batch the banking policy blocks: skipped and named at the end.
    func skipPortalInSyncBatch(_ connection: BankConnection) {
        guard syncRunActive else { return }
        syncRun?.skip(connection.id, reason: Self.skippedByLock)
        // only this batch goes on: "Alle abbrechen" or a new batch meanwhile own the queue
        let generation = syncBatchGeneration
        Task { @MainActor [weak self] in
            guard let self, generation == self.syncBatchGeneration else { return }
            self.syncNextInQueue()
        }
    }

    /// The sheet shows the batch's progress and "Alle abbrechen" (RootView).
    func isPortalInSyncBatch(_ connection: BankConnection) -> Bool {
        portalBatchConnectionID == connection.id && syncBatchProgress != nil
    }

    /// "Konten abrufen" in a group's menu: the logins behind the group's
    /// accounts, subgroups included, each once – as "Alle abrufen" would, but never the
    /// logins with a browser sign-in (those join only "Alle Konten abrufen", when chosen).
    func groupSyncConnections(_ group: UserGroup) -> [BankConnection] {
        let ids = Set(userGroupSubtree(group.uuid).flatMap(\.accounts)
            .filter { !$0.isArchived }.compactMap(\.connectionId))
        return connections.filter { ids.contains($0.id) && !usesPortal($0) && !usesFileImport($0) }
    }

    func requestSyncGroup(_ group: UserGroup) {
        requestSyncBatch { [self] in groupSyncConnections(group) }
    }

    /// What a pull-to-refresh starts besides the iCloud merge.
    enum RefreshSyncAction: Equatable {
        case none
        case account(Int64)
        case group(String)
        case all
    }

    /// Context-aware bank sync of the current sidebar selection. Import-only
    /// and portal accounts (interactive login) need no bank sync: the iCloud
    /// merge and reload cover them.
    func refreshSyncAction() -> RefreshSyncAction {
        switch sidebarSelection {
        case .account(let id):
            guard let account = accountsByID[id], !account.isArchived,
                  let c = connections.first(where: { $0.id == account.connectionId }),
                  !usesPortal(c), !usesFileImport(c) else { return .none }
            return .account(id)
        case .userGroup(let uuid) where !uuid.isEmpty:
            return .group(uuid)
        case .documents, .wealth:
            return .none
        default:
            return .all
        }
    }

    /// Pull-to-refresh: merges the iCloud snapshots first (bookings synced on
    /// the Mac), then syncs what the current selection shows. Returns when the
    /// work is done, so the native spinner stays up. While a sync runs it only
    /// waits for it instead of starting a second one.
    func refreshCurrentView() async {
        if let v = ownVault, CloudSyncManager.shared.isEnabled {
            await CloudSyncManager.shared.sync(vault: v)
            reloadAll()
        }
        guard syncingConnectionID == nil else {
            await awaitSyncSettled()
            return
        }
        let action = refreshSyncAction()
        guard action != .none else { return }
        if let hook = refreshSyncOverride { hook(action); return }
        switch action {
        case .none: return
        case .account(let id):
            guard let account = accountsByID[id] else { return }
            requestSyncAccount(account)
        case .group(let uuid):
            guard let g = userGroups.first(where: { $0.uuid == uuid }) else { return }
            requestSyncGroup(g)
        case .all:
            requestSyncAll()
        }
        await awaitSyncSettled()
    }

    /// Waits until the running sync (batch included) is over and its bookings are shown, or stops
    /// at a PIN / TAN / setup prompt, which only the user can answer.
    func awaitSyncSettled() async {
        var waited = 0
        // the banking policy check may delay the start a moment
        try? await Task.sleep(for: .milliseconds(150))
        while !Task.isCancelled, waited < 600 {
            // an error alert of "Alle abrufen" waits for the user too (#1041)
            let prompting = pendingLogin != nil || setupRequest != nil || webLoginConnection != nil || activeChallenge != nil
                || errorMessage != nil
            // a finished sync reloads the list in the background (#2128): the spinner waits for it
            let settled = syncingConnectionID == nil && syncQueue.isEmpty && selectionLoadTask == nil
            // the sync window shows the rest of "Alle abrufen" (#1041)
            if prompting || syncRun != nil || settled { return }
            try? await Task.sleep(for: .milliseconds(200))
            waited += 1
        }
    }

    /// Runs `logins` one after another; read once the banking policy is fresh.
    private func requestSyncBatch(_ logins: @escaping @MainActor () -> [BankConnection]) {
        // a batch waiting for its browser login keeps its queue: no second batch over it
        guard closingSyncDialogs == 0, webLoginConnection?.connector != .dab, !syncRunPromptShown else {
            toast = String(localized: "Abruf läuft")
            return
        }
        guard syncingConnectionID == nil, syncRun == nil, portalBatchConnectionID == nil else { return }
        // iOS: the sync window cannot appear over the Einstellungen sheet (#1831)
        let revision = vaultRevision
        if showSettings {
            afterSettingsDismiss = { [weak self] in
                guard let self, self.vaultRevision == revision else { return }
                self.requestSyncBatch(logins)
            }
            showSettings = false
            return
        }
        refreshAssetPrices()
        withFreshBankingPolicy { [self] in
            guard vaultRevision == revision else { return }
            guard closingSyncDialogs == 0, webLoginConnection?.connector != .dab, !syncRunPromptShown else {
                toast = String(localized: "Abruf läuft")
                return
            }
            guard syncingConnectionID == nil, syncRun == nil, portalBatchConnectionID == nil else { return }
            let batch = logins()
            // Logins the banking policy blocks are skipped; the window names them.
            let blocked = batch.filter { bankingGate(for: $0) != nil }
            let allowed = batch.filter { bankingGate(for: $0) == nil }
            guard let head = allowed.first else {
                if let gate = blocked.first.flatMap({ bankingGate(for: $0) }) {
                    showError(gate.title, gate.detail)
                }
                return
            }
            syncBatchGeneration &+= 1
            dabConflictPausedByBrowserID = nil
            syncQueue = Array(allowed.dropFirst())
            clearSyncTargets()  // every login whole, also when a click for one of them still waits
            syncRunActions = [:]
            if batch.count > 1 {
                var run = SyncRun(logins: batch.map { ($0.id, $0.displayName) })
                for b in blocked { run.skip(b.id, reason: Self.skippedByLock) }
                syncRun = run
            }
            requestSyncChecked(head)
        }
    }

    /// Position in a running "Alle abrufen" over several logins, e.g. (2, 5).
    var syncBatchProgress: (current: Int, total: Int)? {
        guard let run = syncRun, !run.isFinished else { return nil }
        return (run.position, run.total)
    }

    /// A run over several logins is under way (its window is open and not yet over).
    var syncRunActive: Bool { syncRun.map { !$0.isFinished } ?? false }

    /// In a run, cancelling a PIN or TAN prompt skips this login (the window
    /// keeps it as "übersprungen") instead of stopping the whole run.
    var canSkipInSyncBatch: Bool { syncRunActive }

    /// Cancel button of the TAN sheet. In a batch it drops this login and goes
    /// on with the next one (on the last one it ends the batch with its notice).
    func skipCurrentSync() {
        guard syncRunActive, activeTransfer == nil else { cancelSync(); return }
        if let id = activeChallenge?.connection.id ?? syncingConnectionID {
            syncRun?.skip(id, reason: Self.skippedByUser)
            syncRunBrowserImports[id] = nil
        }
        pollTask?.cancel()
        let s = activeSession
        let givenUp = syncToGiveUp
        activeSession = nil
        activeChallenge = nil
        clearSyncTargets()
        syncGeneration &+= 1
        let generation = syncGeneration
        closeSyncDialog(s, afterCancel: {
            await self.logEndedSync(s, givenUp, outcome: .skipped, message: Self.skippedByUser)
        }) {
            // End the bank dialog first; syncingConnectionID stays set for this vault.
            // "Alle abbrechen", a lock or a new sync meanwhile own the state now:
            // never end a session this skip did not start.
            guard self.syncGeneration == generation else { return }
            self.syncingConnectionID = nil
            self.syncNextInQueue()
        }
    }

    /// Reason in the sync window for a login the user skipped.
    static var skippedByUser: String { String(localized: "Von Ihnen übersprungen") }
    /// Reason for a login the banking policy blocks (security lock).
    static var skippedByLock: String { String(localized: "Wegen Sicherheitssperre übersprungen") }

    /// "Alle abbrechen": ends the running sync and closes whichever prompt of
    /// the batch is open (PIN, setup, browser login, TAN). The sync window stays
    /// with every login not yet fetched as skipped.
    func cancelAllSync() {
        advanziaWorkflow?.cancel()
        setupRequest = nil
        portalBatchConnectionID = nil  // closing the window below must not go on with the batch
        webLoginConnection = nil   // in a batch the Trade Republic login or a portal login
        cancelSync()
    }

    /// "Abbrechen" / "Überspringen" in the PIN sheet.
    func cancelPendingLogin() {
        let c = pendingLogin?.connection
        pendingLogin = nil
        skipPrompt(for: c)
    }

    /// "Abbrechen" / "Überspringen" in the setup sheet (missing settings).
    func cancelSetupRequest() {
        let c = setupRequest?.connection
        setupRequest = nil
        skipPrompt(for: c)
    }

    /// The inline web login of `connection` is done and imported: it is no longer the
    /// connection the batch waits for (no outer sheet will fire `afterWebLoginDismiss`).
    func endPortalBatch(for connection: BankConnection) {
        if portalBatchConnectionID == connection.id { portalBatchConnectionID = nil }
        if connection.connector == .dab, webLoginConnection?.id == connection.id {
            // Inline DAB never drains a sheet-dismiss callback. Do not retain
            // a continuation from an earlier browser presentation.
            afterWebLoginDismiss = nil
        }
    }

    /// Inline DAB has no outer sheet dismissal. Make the receipt terminal
    /// before releasing the browser, so a competing browser cannot strand it.
    func completeDABLogin(_ connection: BankConnection, imported: Int) {
        finishDABLogin(connection, failure: nil, skipReason: Self.skippedByUser, imported: imported)
    }

    /// A partial browser import stays retryable even if earlier products committed.
    func failDABLogin(_ connection: BankConnection,
                      message: String = String(localized: "DAB-Abruf unvollständig. Bitte Zugang prüfen.")) {
        finishDABLogin(connection, failure: message, skipReason: Self.skippedByUser)
    }

    /// No active product needed a fetch. Close as an intentional skip, not as imported.
    func skipDABLogin(_ connection: BankConnection) {
        finishDABLogin(connection, failure: nil, skipReason: String(localized: "DAB: Alle Produkte bewusst übersprungen."))
    }

    private func finishDABLogin(_ connection: BankConnection, failure: String?, skipReason: String, imported: Int? = nil) {
        guard connection.connector == .dab, webLoginConnection?.id == connection.id else { return }
        let running = syncRun?.running?.connectionID
        endPortalBatch(for: connection)
        syncRunBrowserImports[connection.id] = nil
        // A standalone successful selection must not consume a waiting row
        // of a different run. Only the running batch login owns that receipt.
        if imported == nil || running == connection.id { syncQueue.removeAll { $0.id == connection.id } }
        if let imported {
            if running == connection.id {
                syncRun?.finish(connection.id, imported: imported,
                                detail: String(localized: "Im Browser-Fenster abgerufen"))
            }
        } else if let failure {
            logSync(connectionID: connections.contains(where: { $0.id == connection.id && $0.connector == .dab }) ? connection.id : nil,
                    source: syncLogSource(for: connection.id), outcome: .error, message: failure)
            syncRun?.fail(connection.id, message: failure)
        }
        else { syncRun?.skip(connection.id, reason: skipReason) }
        // The synchronous advancement below consumes the pause in syncNextInQueue.
        // If a competing prompt is present, preserve the explicit pause until
        // that prompt closes or its own continuation advances the queue.
        let pausedThisBrowser = dabConflictPausedByBrowserID == connection.id
        webLoginConnection = nil
        // An idle run may be waiting for another policy check. Only resume
        // it if this browser explicitly paused its dequeued entry.
        guard running == connection.id
            || (running == nil && (!syncRunActive || pausedThisBrowser)
                && !syncRunPromptShown && syncingConnectionID == nil) else { return }
        clearSyncTargets()
        if syncRun != nil { syncNextInQueue() } else { resetSyncBatch() }
    }

    /// "Abbrechen" / "Überspringen" in the Trade Republic browser login.
    func cancelWebLogin() {
        let c = webLoginConnection
        if let c, c.connector == .dab {
            finishDABLogin(c, failure: nil, skipReason: Self.skippedByUser)
            return
        }
        // the skip below goes on with the batch, not the closed window
        if c?.id == portalBatchConnectionID { portalBatchConnectionID = nil }
        webLoginConnection = nil
        skipPrompt(for: c)
    }

    /// A prompt before the bank dialog (PIN, setup, browser login) was
    /// cancelled: in a batch go on with the next login, otherwise end it and
    /// go on with a request that waited.
    private func skipPrompt(for connection: BankConnection?) {
        // A cancelled "Kontoauszüge abrufen" must never carry over to the next
        // sync – it would send that login's PIN for another bank's account.
        if syncingConnectionID == nil { clearSyncTargets() }  // else those of the running sync
        guard syncRunActive else {
            endSingleSync()
            resumeAfterScheduledSync()
            return
        }
        if let id = connection?.id {
            syncRun?.skip(id, reason: Self.skippedByUser)
            syncRunBrowserImports[id] = nil
        }
        syncNextInQueue()
    }

    /// Discard sync state rather than letting an old vault's cancellation or
    /// completion callback advance the new vault's queue or write its log.
    func invalidateSyncForVaultChange() {
        syncGeneration &+= 1
        let oldSession = activeSession
        activeSession = nil
        if activeTransfer == nil {
            pollTask?.cancel()
            pollTask = nil
            activeChallenge = nil
        }
        resetSyncBatch()
        queuedSyncTargets = SyncTargets()
        afterSettingsDismiss = nil
        afterWebLoginDismiss = nil
        webLoginConnection = nil
        setupRequest = nil
        pendingLogin = nil
        quietSyncConnectionID = nil
        syncingAccountID = nil
        syncingConnectionIDBeforeError = nil
        failedSyncSecret = nil
        strictAccountSyncConnectionID = nil
        clearSyncTargets()
        closeSyncDialog(oldSession)
        syncingConnectionID = nil
    }

    /// Count cancellation before detaching its UI state. An old generation
    /// may release the barrier, but only the current vault may resume its queue.
    func closeSyncDialog(_ session: (any SyncSessionDriving)?,
                         afterCancel: (@MainActor () async -> Void)? = nil,
                         completion: (@MainActor () -> Void)? = nil) {
        if session == nil, completion == nil, afterCancel == nil { return }
        closingSyncDialogs += 1
        let generation = syncGeneration
        Task {
            await session?.cancel()
            await afterCancel?()
            self.closingSyncDialogs -= 1
            completion?()
            // A vault switch or other cancellation discarded the old
            // continuation. Resume only the new queue, once the last dialog closes.
            if completion == nil || self.syncGeneration != generation {
                self.resumeAfterScheduledSync()
            }
        }
    }

    /// Ends a fetch outside a run. A request that waited for it stays in the queue (`waitsForBankDialog`).
    private func endSingleSync() {
        let waiting = syncQueue
        let selected = queuedSyncSelectedAccountID
        resetSyncBatch()
        syncQueue = waiting
        queuedSyncSelectedAccountID = selected
    }

    /// The alert of a fetch outside a run: a request that waited is next once it is closed, or after the retry.
    private func showSingleSyncError(_ title: String, _ message: String, retry: (@MainActor () -> Void)? = nil) {
        endSingleSync()
        showError(title, message, retry: retry)
        if !syncQueue.isEmpty { errorOnClose = { [weak self] in self?.resumeAfterScheduledSync() } }
    }

    /// Ends a run at once, its window included (lock, off to Settings).
    func resetSyncBatch() {
        syncBatchGeneration &+= 1
        dabConflictPausedByBrowserID = nil
        syncQueue = []
        queuedSyncSelectedAccountID = nil
        syncRun = nil
        syncRunActions = [:]
        syncRunBrowserImports = [:]
        portalBatchConnectionID = nil
    }

    /// "Fertig" in the sync window once the run is over.
    func closeSyncRun() {
        guard let run = syncRun, run.isFinished, webLoginConnection?.connector != .dab else { return }
        syncRun = nil
        syncRunActions = [:]
        syncRunBrowserImports = [:]
        // held back while the window was open: its sheet cannot show over it (#346)
        checkPendingAccountSelection()
    }

    /// "Erneut versuchen" of a failed or skipped login in the sync window: it is fetched
    /// again after the logins still waiting, or right away when the run is over.
    func retryInSyncRun(_ id: Int64) {
        guard var run = syncRun, let c = connections.first(where: { $0.id == id }) else { return }
        let over = run.isFinished
        let idle = over && syncingConnectionID == nil
        if over, webLoginConnection?.connector == .dab {
            toast = String(localized: "Abruf läuft")
            return
        }
        guard run.retry(id) else { return }
        if over { syncQueue = [] }  // a login asked for outside the run (waitsForBankDialog)
        syncRun = run
        syncRunActions[id] = nil
        syncRunBrowserImports[id] = nil
        syncQueue.append(c)
        if idle { syncNextInQueue() }
    }

    /// An extra action of a failed login (another FinTS registration …): closes the
    /// window, then runs it as a single sync would.
    func runSyncRunAction(_ id: Int64, _ index: Int) {
        guard let actions = syncRunActions[id], actions.indices.contains(index) else { return }
        let action = actions[index].action
        closeSyncRun()
        action()
    }

    /// The browser window of a run's login imported it itself (FNZ): its row is done.
    /// Counted when the window closes, which moves the run on.
    func webLoginImportedInSyncRun(_ id: Int64, imported: Int) {
        guard syncRun?.status(of: id) == .running else { return }
        syncRunBrowserImports[id] = imported
    }

    /// A browser login of the run closed without a sync of its own: the run goes on. Only an
    /// import the window reported (`webLoginImportedInSyncRun`) counts as fetched; any other
    /// close leaves the login out.
    func webLoginClosedInSyncRun(_ connection: BankConnection) {
        guard syncRunActive else { return }
        // Only an explicitly paused queue can resume here. A competing browser
        // may open before the scheduled continuation runs; retain the pause so
        // its later close can resume the same queue. Actual advancement/reset
        // consumes the marker, never the mere scheduling of a continuation.
        if let paused = dabConflictPausedByBrowserID, syncRun?.running == nil,
           let next = syncQueue.first?.id, afterWebLoginDismiss == nil {
            let generation = syncGeneration
            let batchGeneration = syncBatchGeneration
            let revision = vaultRevision
            Task { @MainActor [weak self] in
                guard let self, self.syncGeneration == generation, self.syncBatchGeneration == batchGeneration,
                      self.vaultRevision == revision,
                      self.dabConflictPausedByBrowserID == paused,
                      self.syncRunActive, self.syncRun?.running == nil, self.syncQueue.first?.id == next,
                      self.syncingConnectionID == nil, !self.syncRunPromptShown,
                      self.webLoginConnection == nil, self.afterWebLoginDismiss == nil else { return }
                self.syncNextInQueue()
            }
            return
        }
        // Explicit DAB failure/skip already made its row terminal before closing.
        guard syncRun?.running?.connectionID == connection.id else { return }
        let generation = syncGeneration
        let batchGeneration = syncBatchGeneration
        let revision = vaultRevision
        Task { @MainActor [weak self] in
            // a skip, a sync started from the browser session or a cancel acts first
            guard let self, self.syncGeneration == generation, self.syncBatchGeneration == batchGeneration,
                  self.vaultRevision == revision, self.syncingConnectionID == nil,
                  self.syncRun?.running?.connectionID == connection.id,
                  self.pendingLogin == nil, self.setupRequest == nil, self.activeChallenge == nil,
                  self.webLoginConnection == nil else { return }
            if let imported = self.syncRunBrowserImports.removeValue(forKey: connection.id) {
                self.syncRun?.finish(connection.id, imported: imported,
                                     detail: String(localized: "Im Browser-Fenster abgerufen"))
            } else {
                self.syncRun?.skip(connection.id, reason: Self.browserClosed)
            }
            self.syncNextInQueue()
        }
    }

    /// Errors answered with a prompt (setup form, browser login, FinTS registration)
    /// instead of a failure: in "Alle abrufen" the batch waits for the prompt, whose
    /// "Überspringen" goes on with the next login (#1041). The Trade Republic PIN
    /// prompt (#1128) depends on the login, so `finishSync` handles it before this.
    nonisolated static func errorOpensPrompt(_ error: Error) -> Bool {
        if isMissingProductID(error) { return true }
        guard let ce = error as? CoreError else { return false }
        switch ce {
        case .BrowserLoginRequired, .MissingSetting: return true
        default: return false
        }
    }

    /// Notice after "Kontoauszüge abrufen". The core says when the bank offers none for
    /// the account (#2280); without that, the FinTS caveat only for FinTS logins (#2413).
    static func statementsNote(_ name: String, added n: Int, hints: [String], finTS: Bool) -> String {
        if n > 0 { return String(localized: "\(name): \(n) neue Kontoauszüge") }
        if !hints.isEmpty { return "\(name): " + hints.joined(separator: " / ") }
        return finTS
            ? String(localized: "\(name): keine neuen Kontoauszüge. Falls die Bank keine elektronischen Kontoauszüge per FinTS anbietet, lassen sie sich hier nicht abrufen.")
            : String(localized: "\(name): keine neuen Kontoauszüge")
    }

    /// Toast suffix of a sync with the comdirect Postbox (#838), the
    /// Consorsbank Online-Archiv (#1024) or the ING Post-Box (#1465).
    static func postboxNote(_ s: SyncSummary, _ c: BankConnection) -> String {
        if c.connector == .finTsGeneric, c.bankCode == "50010517" {
            guard let n = s.postboxDocuments else {
                return String(localized: "Post-Box nicht abgerufen. Bitte PIN und Freigabe in der ING App prüfen.")
            }
            return n == 0
                ? String(localized: "keine neuen Dokumente aus der Post-Box")
                : String(localized: "\(n) neue Dokumente aus der Post-Box")
        }
        if c.connector == .finTsGeneric, c.bankCode == "76030080" {
            guard let n = s.postboxDocuments else {
                return String(localized: "Online-Archiv nicht abgerufen. Bitte PIN und Freigabe in der Consorsbank App prüfen.")
            }
            return n == 0
                ? String(localized: "keine neuen Dokumente aus dem Online-Archiv")
                : String(localized: "\(n) neue Dokumente aus dem Online-Archiv")
        }
        guard let n = s.postboxDocuments else {
            return String(localized: "Postbox nicht abgerufen. Bitte Client-ID und Client-Secret der comdirect-API prüfen.")
        }
        return n == 0
            ? String(localized: "keine neuen Postbox-Dokumente")
            : String(localized: "\(n) neue Postbox-Dokumente")
    }

    /// Shown after a sync that left history for the next one.
    static func historyNote(_ s: SyncSummary) -> String {
        guard s.historyIncomplete else { return "" }
        let progress = HistoryProgress(remaining: Int(s.historyRemaining), total: Int(s.historyTotal)).text
        return " · " + String(localized: "Historie noch nicht vollständig – bitte noch einmal abrufen")
            + (progress.isEmpty ? "" : " (\(progress))")
    }

    /// Toast suffix for bookings the bank delivered for archived accounts.
    static func skippedArchivedNote(_ s: SyncSummary) -> String {
        s.transactionsSkippedArchived == 0 ? "" : " · " + String(localized: "\(s.transactionsSkippedArchived) Buchungen archivierter Konten übersprungen")
    }

    private func syncNextInQueue() {
        guard closingSyncDialogs == 0 else { return }
        dabConflictPausedByBrowserID = nil
        guard syncQueue.isEmpty else {
            let selected = syncRunActive ? nil : queuedSyncSelectedAccountID
            queuedSyncSelectedAccountID = nil
            requestSync(syncQueue.removeFirst(), selectedAccountID: selected, targets: syncRunActive ? SyncTargets() : queuedSyncTargets)
            return
        }
        // run over: the window stays with its summary until "Fertig"
        if let run = syncRun, run.isFinished {
            AccessibilityNotification.Announcement(Self.syncRunSummary(run)).post()
        }
    }

    /// One login at a time: behind the finished sync window a scheduled fetch can run (#1997), the
    /// bank dialog of a login given up still closes, or another fetch began since `connection` was
    /// asked for (`askedAt`, a `syncGeneration`). It is fetched after that one; a PIN typed
    /// for it is not kept, but asked for again. The queue holds the logins of a run or this one, the
    /// last asked for: the browser window of a login outside the run does not go on with the queue.
    private func waitsForBankDialog(_ connection: BankConnection, _ targets: SyncTargets,
                                    selectedAccountID: Int64? = nil, askedAt: Int? = nil) -> Bool {
        let waitingForCurrent = syncingConnectionID.map { current in
            quietSyncConnectionID == current || activeSession == nil || (askedAt ?? syncGeneration) != syncGeneration
        } ?? false
        guard closingSyncDialogs > 0 || waitingForCurrent else { return false }
        if !syncRunActive {
            syncQueue = [connection]
            queuedSyncTargets = targets
            queuedSyncSelectedAccountID = selectedAccountID
        } else if let status = syncRun?.status(of: connection.id), status == .waiting || status == .running,
                  !syncQueue.contains(where: { $0.id == connection.id }) {
            syncQueue.insert(connection, at: 0)
        }
        return true
    }

    /// After a scheduled fetch, or one that failed or was cancelled: a login asked for while it ran
    /// is next, unless another one runs (its end goes on with the queue). Without one nothing
    /// is left to do; the end of a finished run was announced already.
    private func resumeAfterScheduledSync() {
        if closingSyncDialogs == 0, syncingConnectionID == nil, !syncQueue.isEmpty { syncNextInQueue() }
    }

    /// "Abruf abgeschlossen: 4 abgerufen, 1 übersprungen, 0 fehlgeschlagen".
    static func syncRunSummary(_ run: SyncRun) -> String {
        String(localized: "Abruf abgeschlossen: \(run.doneCount) abgerufen, \(run.skippedCount) übersprungen, \(run.failedCount) fehlgeschlagen")
    }

    /// Forgets what the next sync was asked to fetch besides (or instead of)
    /// the login's bookings: statements, Postbox, one account.
    func clearSyncTargets() { syncTargets = SyncTargets() }

    /// Another vault: the ids of a login asked for before may name another one there. A request that
    /// waits for the policy sees it by `vaultRevision`. A running fetch still needs its targets for
    /// its result, and an open prompt for the fetch it starts.
    func dropWaitingSync() {
        if syncingConnectionID == nil, pendingLogin == nil, setupRequest == nil, webLoginConnection == nil {
            clearSyncTargets()
        }
        if !syncRunActive { syncQueue = [] }
    }

    private var syncTargets: SyncTargets {
        get {
            SyncTargets(statementsAccountID: statementsAccountID, statementsCountBefore: statementsCountBefore,
                        postboxConnectionID: postboxConnectionID, syncAccountID: syncAccountID,
                        strictConnectionID: strictAccountSyncConnectionID)
        }
        set {
            statementsAccountID = newValue.statementsAccountID
            statementsCountBefore = newValue.statementsCountBefore
            postboxConnectionID = newValue.postboxConnectionID
            syncAccountID = newValue.syncAccountID  // clears the strict one
            strictAccountSyncConnectionID = newValue.strictConnectionID
        }
    }

    /// `accountID` when it is an account of exactly this login.
    private func account(_ accountID: Int64?, of connection: BankConnection) -> Int64? {
        accountID.flatMap { accountsByID[$0]?.connectionId == connection.id ? $0 : nil }
    }

    /// Like `account(_:of:)`, and never in a scheduled sync.
    private func ownAccount(_ accountID: Int64?, of connection: BankConnection) -> Int64? {
        quietSyncConnectionID == connection.id ? nil : account(accountID, of: connection)
    }

    func startSync(_ connection: BankConnection, secret: String) {
        guard let vault, !waitsForBankDialog(connection, syncTargets) else { return }
        if connection.connector == .advanzia, !isDemo, !Self.isMagicDemoLogin(connection.loginName) {
            startAdvanzia(connection); return
        }
        let strict = quietSyncConnectionID != connection.id && strictAccountSyncConnectionID == connection.id
        if usesPortal(connection) {
            if strict { refuseScopedSync() } else { webLoginConnection = connection }
            return
        }
        if strict, ownAccount(syncAccountID, of: connection) == nil {
            refuseScopedSync()
            return
        }
        pendingLogin = nil
        // Statements only for an account of exactly this login: a stale value
        // would hand this login's PIN to another bank.
        if ownAccount(statementsAccountID, of: connection) == nil { statementsAccountID = nil }
        let statementsFor = statementsAccountID
        // "Postbox jetzt abrufen" only for exactly this login, never in an automatic sync
        if postboxConnectionID != connection.id || quietSyncConnectionID == connection.id {
            postboxConnectionID = nil
        }
        let postboxNow = postboxConnectionID != nil
        // kept when another login syncs first (e.g. a scheduled one)
        let accountOnly = ownAccount(syncAccountID, of: connection)
        let quiet = quietSyncConnectionID == connection.id
        syncingConnectionID = connection.id
        syncingAccountID = statementsFor ?? accountOnly
        let revision = vaultRevision
        let demo = isDemo
        syncGeneration &+= 1
        let generation = syncGeneration
        Task {
            // Even the task that opens a session can have been delayed until
            // after a vault switch, cancellation, or another login started.
            guard self.syncGeneration == generation, self.vaultRevision == revision,
                  self.vault === vault, self.syncingConnectionID == connection.id else { return }
            var started: SyncSession?
            do {
                let session: SyncSession
                if let accountID = statementsFor {
                    session = try vault.fetchAccountStatements(accountId: accountID, secret: secret, demo: demo)
                } else if postboxNow {
                    session = try vault.fetchComdirectPostbox(connectionId: connection.id, secret: secret, demo: demo)
                } else if strict, let accountID = accountOnly {
                    let cid = connection.id
                    session = try await Self.offMain {
                        try vault.beginStrictAccountSync(accountId: accountID, connectionId: cid, secret: secret, demo: demo)
                    }
                    guard syncingConnectionID == cid, syncGeneration == generation, self.vaultRevision == revision, self.vault === vault else {
                        await session.cancel()
                        return
                    }
                } else if let accountID = accountOnly {
                    session = try vault.beginAccountSync(accountId: accountID, secret: secret, demo: demo)
                } else if quiet {
                    // no new approval in the background (e.g. the comdirect Postbox, #838)
                    session = try vault.beginQuietSync(connectionId: connection.id, secret: secret, demo: demo)
                } else {
                    session = try vault.beginSync(connectionId: connection.id, secret: secret, demo: demo)
                }
                guard self.syncGeneration == generation, self.vaultRevision == revision,
                      self.vault === vault, self.syncingConnectionID == connection.id else {
                    await session.cancel()
                    return
                }
                started = session
                self.activeSession = session
                let step = try await session.start()
                guard self.activeSession === session, self.syncGeneration == generation,
                      self.vaultRevision == revision else { return }  // skipped / cancelled meanwhile
                // a TAN or skip answered meanwhile owns the sheet, unless the sync ended with .finished
                if self.activeChallenge?.busy == true {
                    guard case .finished = step else { return }
                }
                self.handle(step, connection: connection)
            } catch {
                guard self.syncGeneration == generation, self.vaultRevision == revision, self.vault === vault else { return }
                if let started, self.activeSession !== started { return }
                // Kept for the "use GiroCrab's registration" retry of a rejected product ID,
                // so the login is not asked again; finishSync takes it and clears it.
                if statementsFor == nil { self.failedSyncSecret = secret }
                self.finishSync(error: error)
            }
        }
    }

    func handle(_ step: SyncStep, connection: BankConnection) {
        guard syncVaultRevision == vaultRevision else { return }
        // A scheduled sync never asks for a login: the bank wants a new
        // consent, so stop quietly – the connection view shows it.
        if quietSyncConnectionID == connection.id {
            switch step {
            case .needsChallenge, .stillWaiting:
                logSync(connectionID: connection.id, source: .automatic, outcome: .skipped,
                        message: String(localized: "Automatischer Abruf übersprungen: Die Bank verlangt eine neue Freigabe."))
                // The bank cannot be fetched without a fresh approval (#1997): back off.
                // FinTS logins only: another connector's quiet challenge is no
                // app approval, and the back-off's hint speaks of one.
                if [.volksbankKasselGoettingen, .direkt1822, .finTsGeneric].contains(connection.connector) {
                    AutoSync.recordScaBlock(connectionID: connection.id, defaults: AppDefaults.store, now: Date())
                }
                quietSyncConnectionID = nil
                let s = activeSession
                activeSession = nil
                let generation = syncGeneration
                // as in skipCurrentSync: the bank dialog ends before the next login starts
                closeSyncDialog(s, completion: {
                    guard self.syncGeneration == generation else { return }
                    self.syncingConnectionID = nil
                    self.resumeAfterScheduledSync()
                })
                checkConsentExpiry()
                return
            case .finished:
                break
            }
        }
        switch step {
        case .needsChallenge(let c):
            activeChallenge = ActiveChallenge(connection: connection, challenge: c, waiting: false,
                                              canSkipOrder: activeSession?.isFetching() ?? false)
            if c.kind == .decoupledPush || c.kind == .progress { schedulePoll(connection: connection, interval: c.pollIntervalSeconds) }
        case .stillWaiting(let c):
            // Never carry the login deadline into a new approval or the fetch (#2660).
            let fetching = activeSession?.isFetching() ?? false
            if activeChallenge?.canSkipOrder != fetching || activeChallenge?.challenge.kind != c.kind
                || activeChallenge?.challenge.title != c.title || activeChallenge?.challenge.methodName != c.methodName {
                activeChallenge = ActiveChallenge(connection: connection, challenge: c, waiting: true,
                                                  canSkipOrder: fetching)
            } else {
                activeChallenge?.challenge = c  // progress steps bring a new text
                activeChallenge?.polling = false
                activeChallenge?.retrying = false
                activeChallenge?.waiting = true
                activeChallenge?.busy = false
            }
            schedulePoll(connection: connection, interval: c.pollIntervalSeconds)
        case .finished(let s):
            // a scheduled sync of another login leaves a pending "<Konto> abrufen" alone
            if account(syncAccountID, of: connection) != nil { syncAccountID = nil }
            logFinishedSync(s, connection: connection, source: syncLogSource(for: connection.id))
            activeChallenge = nil
            syncingConnectionID = nil
            activeSession = nil
            // Only a sync of the whole login in this vault tells the history's state: one account
            // ("<Konto> abrufen", statements) leaves the history and its documents for later.
            if syncingAccountID == nil, syncVaultRevision == vaultRevision { rememberHistory(s, of: connection) }
            let statementsFetch = statementsAccountID != nil
            if let accountID = statementsAccountID {
                statementsAccountID = nil
                let before = statementsCountBefore
                let name = connection.displayName
                let warnings = s.warnings
                let hints = s.hints
                let finTS = [.volksbankKasselGoettingen, .direkt1822, .finTsGeneric].contains(connection.connector)
                let revision = vaultRevision
                let report = { [self] (unplaced: Int) in
                    guard vaultRevision == revision else { return }
                    documentsVersion += 1
                    let n = max(0, accountDocuments(accountID).count - before)
                    var note = Self.statementsNote(name, added: n, hints: hints, finTS: finTS)
                    // a partial download or a failed placement must not look like a finished fetch
                    if !warnings.isEmpty { note += " · " + warnings.joined(separator: " / ") }
                    if unplaced > 0 { note += " · " + String(localized: "\(unplaced) Dokumente konnten keinem Konto zugeordnet werden.") }
                    toast = note
                }
                if connection.connector == .bhw {
                    // BHW: mailbox PDFs reach their account only once their text was read.
                    Task { @MainActor in
                        guard self.vaultRevision == revision else { return }
                        report(await self.placeBhwDocuments().failed)
                    }
                } else {
                    report(0)
                }
            } else if postboxConnectionID == connection.id {
                postboxConnectionID = nil
                documentsVersion += 1
                toast = syncNotice(connection, s) + " · " + Self.postboxNote(s, connection)
            } else {
                let quiet = quietSyncConnectionID == connection.id
                if !quiet, syncRun?.status(of: connection.id) == .running {
                    syncRun?.finish(connection.id, imported: Int(s.transactionsImported), detail: syncRunDetail(s, connection))
                } else if !quiet || s.transactionsImported > 0 || !s.newAccounts.isEmpty || !s.revokedAccounts.isEmpty
                    || !s.warnings.isEmpty {
                    var note = syncNotice(connection, s) + Self.skippedArchivedNote(s) + Self.historyNote(s)
                    if let n = s.postboxDocuments, n > 0 { note += " · " + Self.postboxNote(s, connection) }
                    toast = note
                }
                if s.postboxDocuments.map({ $0 > 0 }) ?? false { documentsVersion += 1 }
            }
            let wasQuiet = quietSyncConnectionID == connection.id
            quietSyncConnectionID = nil
            followUpStoredSync(s, of: connection, quiet: wasQuiet, statements: statementsFetch)
            if wasQuiet { resumeAfterScheduledSync() } else { syncNextInQueue() }
        }
    }

    /// The notes of a stored fetch in the row of the sync window, which tells them instead of a notice.
    private func syncRunDetail(_ s: SyncSummary, _ connection: BankConnection) -> String? {
        var parts = syncNoticeDetails(s)
        // both notes start with " · " for the toast
        for note in [Self.skippedArchivedNote(s), Self.historyNote(s)] where !note.isEmpty {
            parts.append(String(note.dropFirst(" · ".count)))
        }
        if let n = s.postboxDocuments, n > 0 { parts.append(Self.postboxNote(s, connection)) }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private struct ApprovalExpired: LocalizedError {
        var errorDescription: String? { String(localized: "Die Freigabe ist abgelaufen. Bitte den Abruf neu starten.") }
    }

    private func expireApprovalIfNeeded(_ session: any SyncSessionDriving) async -> Bool {
        guard let deadline = activeChallenge?.effectivePollDeadline, ContinuousClock.now >= deadline else { return false }
        let error: Error = activeChallenge?.pollDeadline == nil
            ? CoreError.Network(message: String(localized: "Zeitüberschreitung"))
            : ApprovalExpired()
        await closeApproval(session, error: error)
        return true
    }

    private func closeApproval(_ session: any SyncSessionDriving, error: Error) async {
        // A failed login poll leaves the bank dialog open (#3308). Close it before
        // offering a fresh login, unless the user skipped/cancelled in the meantime.
        activeChallenge?.busy = true
        activeChallenge?.retrying = false
        await session.cancel()
        guard activeSession === session, !Task.isCancelled else { return }
        finishSync(error: error)
    }

    func schedulePoll(connection: BankConnection, interval: UInt32) {
        pollTask?.cancel()
        let login = activeTransfer == nil && activeChallenge?.canSkipOrder == false
            && activeChallenge?.challenge.kind == .decoupledPush
        if login, activeChallenge?.pollDeadline == nil, let seconds = activeChallenge?.challenge.expiresInSeconds {
            activeChallenge?.pollDeadline = ContinuousClock.now + .seconds(Int(seconds))
        }
        let wake = login ? activeChallenge?.nextPoll(at: ContinuousClock.now) : nil
        pollTask = Task { [weak self] in
            if let wake {
                try? await Task.sleep(until: wake, clock: .continuous)
            } else {
                try? await Task.sleep(nanoseconds: UInt64(max(interval, 1)) * 1_000_000_000)
            }
            guard !Task.isCancelled, let self else { return }
            if let transfer = self.activeTransfer {
                do {
                    let step = try await transfer.poll()
                    guard self.activeTransfer === transfer else { return }  // cancelled meanwhile
                    self.handleTransfer(step, connection: connection)
                } catch {
                    guard self.activeTransfer === transfer else { return }
                    self.finishTransfer(error: error)
                }
                return
            }
            guard let session = self.activeSession else { return }
            if await self.expireApprovalIfNeeded(session) { return }
            if self.activeChallenge?.canSkipOrder == true { self.activeChallenge?.polling = true }
            do {
                let step = try await session.poll()
                guard self.activeSession === session else { return }  // skipped / cancelled meanwhile
                if Task.isCancelled || self.activeChallenge?.busy == true {
                    // a TAN or skip answered meanwhile owns the sheet, unless the sync ended with .finished
                    guard case .finished = step else { return }
                }
                self.handle(step, connection: connection)
            } catch {
                guard self.activeSession === session, !Task.isCancelled, self.activeChallenge?.busy != true else { return }
                // A poll can enter the fetch and fail there in the same call. Only a
                // login network failure keeps the session alive.
                if case .Network? = error as? CoreError, !session.isFetching() {
                    guard login else {
                        // A progress step can already be downloading documents.
                        await self.closeApproval(session, error: error)
                        return
                    }
                    self.activeChallenge?.retrying = true
                    if await self.expireApprovalIfNeeded(session) { return }
                    self.schedulePoll(connection: connection, interval: interval)
                    return
                }
                self.finishSync(error: error)
            }
        }
    }

    /// Consorsbank Online-Archiv (#1024): the approval dialog's link switches between the
    /// app approval and a typed TAN ("TAN" / "APP", handled in `consorsbank_archive.rs`).
    func switchApproval(_ word: String) {
        pollTask?.cancel()
        submitCode(word)
    }

    func submitCode(_ code: String) {
        if let transfer = activeTransfer, let ch = activeChallenge {
            activeChallenge?.busy = true
            activeChallenge?.error = nil
            Task {
                do {
                    let step = try await transfer.submitCode(code: code)
                    // cancelled while the TAN was on its way: the cancel notice owns the sheet
                    guard self.activeTransfer === transfer else { return }
                    self.handleTransfer(step, connection: ch.connection)
                } catch {
                    guard self.activeTransfer === transfer else { return }
                    self.finishTransfer(error: error)
                }
            }
            return
        }
        guard let session = activeSession, let ch = activeChallenge else { return }
        pollTask?.cancel()
        activeChallenge?.retrying = false
        activeChallenge?.busy = true
        activeChallenge?.error = nil
        Task {
            do {
                let step = try await session.submitCode(code: code)
                // "Überspringen" while the code was on its way: drop the late answer
                guard self.activeSession === session else { return }
                self.handle(step, connection: ch.connection)
            } catch {
                guard self.activeSession === session else { return }
                self.finishSync(error: error)
            }
        }
    }

    /// "TAN auslassen" (#1730): leaves out the order the bank wants a TAN for during the
    /// fetch; the sync goes on with the rest and reports the order as a warning.
    func skipOrder() {
        guard let session = activeSession, let ch = activeChallenge, ch.canSkipOrder, !ch.busy else { return }
        pollTask?.cancel()
        activeChallenge?.busy = true
        activeChallenge?.error = nil
        Task {
            do {
                let step = try await session.skip()
                guard self.activeSession === session else { return }
                self.handle(step, connection: ch.connection)
            } catch {
                guard self.activeSession === session else { return }
                self.finishSync(error: error)
            }
        }
    }

    func cancelSync() {
        pollTask?.cancel()
        if let t = activeTransfer {
            endOrder(t, message: activeTransferIsDebit
                ? String(localized: "Einzug abgebrochen – die TAN wurde nicht bestätigt. Bereits freigegebene Dateien bitte unter „Geplant“ prüfen, bevor Sie erneut einreichen.")
                : activeTransferIsBatch
                ? String(localized: "Sammelüberweisung abgebrochen – es wurde nichts gesendet, solange die TAN nicht bestätigt wurde.")
                : activeTransferIsStanding
                ? String(localized: "Dauerauftrag abgebrochen – es wurde nichts gesendet, solange die TAN nicht bestätigt wurde.")
                : String(localized: "Überweisung abgebrochen – es wurde nichts gesendet, solange die TAN nicht bestätigt wurde."))
            return
        }
        let s = activeSession
        let givenUp = syncToGiveUp
        let message = String(localized: "Vom Benutzer abgebrochen")
        quietSyncConnectionID = nil
        activeSession = nil
        activeChallenge = nil
        pendingLogin = nil
        clearSyncTargets()
        // "Alle abbrechen": the window stays and shows the rest as skipped
        syncQueue = []
        let inRun = syncRunActive
        syncRun?.skipRemaining(reason: Self.syncRunCancelled)
        syncRunBrowserImports = [:]
        // The bank dialog of a login given up before still closes: whoever ended it goes on after it.
        if inRun, s == nil, syncingConnectionID != nil { return }
        syncGeneration &+= 1
        let generation = syncGeneration
        guard inRun, s != nil else {
            if s != nil {
                closeSyncDialog(s, afterCancel: { await self.logEndedSync(s, givenUp, message: message) })
            }
            syncingConnectionID = nil
            // no bank dialog to wait for (a PIN or setup prompt was open): the run is over now
            if inRun { syncNextInQueue() }
            return
        }
        // As in skipCurrentSync: the bank dialog ends first, so an "Erneut versuchen" in the
        // window (queued meanwhile) never meets it still open at the same bank.
        closeSyncDialog(s, afterCancel: {
            await self.logEndedSync(s, givenUp, message: message)
        }) {
            guard self.syncGeneration == generation else { return }
            self.syncingConnectionID = nil
            self.syncNextInQueue()
        }
    }

    /// What is needed to log a sync after its state is cleared.
    private struct GivenUpSync {
        let connection: BankConnection?
        let source: SyncLogSource
        /// Not only one account of the login.
        let wholeLogin: Bool
        /// The vault the sync started in; nil if another one was opened before the user gave up.
        let vault: Vault?
        let revision: Int
        let batchGeneration: Int
        /// As they were when the user gave up: what changed since belongs to a newer fetch.
        let reports: Int?
        let scaBlock: Double?
    }

    private var syncToGiveUp: GivenUpSync {
        GivenUpSync(connection: connections.first { $0.id == syncingConnectionID }, source: syncLogSource(for: syncingConnectionID),
                    wholeLogin: syncingAccountID == nil, vault: syncVaultRevision == vaultRevision ? vault : nil,
                    revision: vaultRevision, batchGeneration: syncBatchGeneration,
                    reports: syncingConnectionID.flatMap { historyReports[$0] },
                    scaBlock: syncingConnectionID.map { AutoSync.scaBlock(connectionID: $0, defaults: AppDefaults.store) })
    }

    /// Report a sync after its dialog has closed: a fetch that was just being stored runs to its
    /// end (ADR 0002), so it is a finished one and its data shows (#4114).
    private func logEndedSync(_ session: (any SyncSessionDriving)?, _ sync: GivenUpSync,
                              outcome: SyncLogOutcome = .cancelled, message: String) async {
        // A restore can keep the same Vault object. Never log into its replacement data.
        guard let session, let vault = sync.vault, self.vault === vault,
              vaultRevision == sync.revision, let connection = sync.connection else { return }
        guard let summary = session.stored() else {
            logSync(connectionID: connection.id, source: sync.source, outcome: outcome, message: message)
            return
        }
        logFinishedSync(summary, connection: connection, source: sync.source)
        if syncBatchGeneration == sync.batchGeneration {
            syncRun?.storedAfterAll(connection.id, imported: Int(summary.transactionsImported), detail: syncRunDetail(summary, connection))
        }
        // a newer fetch of this login may have ended meanwhile: its state stays
        if sync.wholeLogin, historyReports[connection.id] == sync.reports { rememberHistory(summary, of: connection) }
        documentsVersion += 1
        followUpStoredSync(summary, of: connection, quiet: sync.source == .automatic, statements: sync.source == .statements,
                           setsBackOff: AutoSync.scaBlock(connectionID: connection.id, defaults: AppDefaults.store) == sync.scaBlock)
        if sync.source == .statements, connection.connector == .bhw, vaultRevision == sync.revision {
            let placed = await placeBhwDocuments().placed
            if vaultRevision == sync.revision, placed > 0 { documentsVersion += 1 }
        }
    }

    private func rememberHistory(_ s: SyncSummary, of connection: BankConnection) {
        historyReports[connection.id, default: 0] += 1
        historyIncomplete[connection.id] = s.historyIncomplete
            ? HistoryProgress(remaining: Int(s.historyRemaining), total: Int(s.historyTotal)) : nil
    }

    /// What every stored sync needs besides its log entry and notice.
    private func followUpStoredSync(_ s: SyncSummary, of connection: BankConnection, quiet: Bool, statements: Bool,
                                    setsBackOff: Bool = true) {
        // The bank allowed a quiet fetch again, or the user gave every approval it wanted in a manual
        // one: no back-off any more (#1997). A quiet sync that left an approval-demanded job out
        // (warnings, #1828) is not that: the next scheduled fetch stays backed off.
        if !setsBackOff {
            // a newer fetch of this login decided on the back-off meanwhile
        } else if quiet, s.approvalSkipped {
            AutoSync.recordScaBlock(connectionID: connection.id, defaults: AppDefaults.store, now: Date())
        } else {
            AutoSync.clearScaBlock(connectionID: connection.id, defaults: AppDefaults.store)
        }
        // Off the main thread for every sync: the first booking scan after a write rebuilds the
        // classes of every booking, which held the main thread for seconds after each sync (#2128).
        reloadAllInBackground()
        // A regular BHW sync can bring mailbox PDFs too (automatic statements).
        if connection.connector == .bhw && !statements {
            let revision = vaultRevision
            Task { @MainActor in
                guard self.vaultRevision == revision else { return }
                let placed = await self.placeBhwDocuments().placed
                if self.vaultRevision == revision, placed > 0 { self.documentsVersion += 1 }
            }
        }
        // its sheet cannot show over the sync window: asked once that is closed
        if syncRun == nil { checkPendingAccountSelection() }
    }

    /// What the bank would not give is no success (#1627).
    private func logFinishedSync(_ s: SyncSummary, connection: BankConnection, source: SyncLogSource) {
        logSync(connectionID: connection.id, source: source, outcome: s.warnings.isEmpty ? .ok : .partial,
                message: connection.connector == .tradeRepublic ? Self.syncLogMessage(s) : (s.warnings + s.hints).joined(separator: " / "),
                imported: Int(s.transactionsImported))
    }

    func finishSync(error: Error) {
        guard syncVaultRevision == vaultRevision else { return }
        let failedID = quietSyncConnectionID ?? syncingConnectionID
        logSync(connectionID: failedID, source: syncLogSource(for: failedID), outcome: .error, message: describe(error))
        // A scheduled fetch that died in an approval the bank demanded (FinTS:
        // TAN for a job, or an app approval that never came, #1997) cannot
        // succeed quietly: back off instead of logging in every interval.
        if let failedID, quietSyncConnectionID == failedID,
           let ce = error as? CoreError, case .Bank(let code, _) = ce,
           ["SCA", "0030", "3956"].contains(code) {
            AutoSync.recordScaBlock(connectionID: failedID, defaults: AppDefaults.store, now: Date())
        }
        let retrySecret = failedSyncSecret
        failedSyncSecret = nil
        if let quietID = quietSyncConnectionID {
            // scheduled sync: a notice instead of dialogs / login prompts
            quietSyncConnectionID = nil
            pollTask?.cancel()
            activeSession = nil
            activeChallenge = nil
            syncingConnectionID = nil
            let name = connections.first { $0.id == quietID }?.displayName ?? ""
            toast = String(localized: "\(name): automatischer Abruf fehlgeschlagen – \(describe(error))")
            autoSyncStatus.failureDetail = describe(error)
            resumeAfterScheduledSync()
            return
        }
        statementsAccountID = nil
        postboxConnectionID = nil
        // syncAccountID stays: the retry and the prompts below keep to the account
        syncingConnectionIDBeforeError = syncingConnectionID
        pollTask?.cancel()
        activeSession = nil
        activeChallenge = nil
        syncingConnectionID = nil
        if let failedID, strictAccountSyncConnectionID == failedID { refreshSelectedAccountEligibility() }
        // Trade Republic or Kontist on its stored session alone (no PIN given, none stored) whose
        // session expired (#1128): the core asks for the PIN/password, which only the PIN sheet
        // takes (for Trade Republic it also offers the browser login). FNZ: a failed direct
        // login with a saved PIN — rejected sign-in or changed portal — gets the same sheet
        // with the browser fallback (#1863), otherwise no window could reach it again.
        if let ce = error as? CoreError, retrySecret?.isEmpty ?? true,
           let conn = connections.first(where: { $0.id == syncingConnectionIDBeforeError }) {
            if [.tradeRepublic, .kontist].contains(conn.connector),
               case .Authentication = ce, connectionStatus(conn.id)?.hasPin != true {
                toast = describe(error)
                pendingLogin = PendingLogin(connection: conn)
                return
            }
            if conn.connector == .fnz {
                var fallback = false
                if case .Authentication = ce { fallback = true }
                if case .Protocol = ce { fallback = true }
                if fallback {
                    toast = describe(error)
                    pendingLogin = PendingLogin(connection: conn)
                    return
                }
            }
        }
        // "Alle abrufen" (#1041): an error ends only this login. Its row in the sync window
        // shows it with "Erneut versuchen", and the run goes on with the next login.
        if syncRunActive, !Self.errorOpensPrompt(error),
           let conn = connections.first(where: { $0.id == syncingConnectionIDBeforeError }) {
            syncRun?.fail(conn.id, message: describe(error))
            // without the PIN: the window may keep these until "Fertig"; a retry asks for it the normal way
            let alternatives = productIDAlternatives(for: conn, error: error, secret: nil)
            syncRunActions[conn.id] = alternatives.isEmpty ? nil : alternatives
            syncNextInQueue()
            return
        }
        // A prompt (browser login, setup form, retry with GiroCrab's registration) keeps
        // the batch: done, it syncs this login and goes on; cancelled, it skips it.
        if let ce = error as? CoreError, case .BrowserLoginRequired(let m) = ce,
           let conn = connections.first(where: { $0.id == syncingConnectionIDBeforeError }) {
            guard strictAccountSyncConnectionID != conn.id else {
                refuseScopedSync()
                return
            }
            toast = m
            webLoginConnection = conn
            return
        }
        if Self.isMissingProductID(error),
           let conn = connections.first(where: { $0.id == syncingConnectionIDBeforeError }) {
            // Never a setup form for the optional FinTS registration: it would be an empty,
            // seemingly mandatory field. Fall back to GiroCrab's registration (once), else offer the own ID.
            if let vault, recoverFromMissingProductID(vault) {
                requestSync(conn)
                return
            }
            if syncRunActive {
                syncRun?.fail(conn.id, message: String(localized: "Diese Version enthält keine FinTS-Registrierung von GiroCrab. Tragen Sie Ihre eigene Registrierung ein."))
                syncRunActions[conn.id] = [(String(localized: "Eigene Registrierung eintragen …"), { [weak self] in self?.enterOwnProductID() })]
                syncNextInQueue()
                return
            }
            showSingleSyncError(String(localized: "Abruf von „\(conn.displayName)“ fehlgeschlagen"),
                                String(localized: "Diese Version enthält keine FinTS-Registrierung von GiroCrab. Tragen Sie Ihre eigene Registrierung ein."))
            errorAlternatives = [(String(localized: "Eigene Registrierung eintragen …"), { [weak self] in self?.enterOwnProductID() })]
            return
        }
        if let ce = error as? CoreError, case .MissingSetting(let key) = ce,
           let conn = connections.first(where: { $0.id == syncingConnectionIDBeforeError }) {
            var keys = missingSettings(for: conn)
            if !keys.contains(key) { keys.insert(key, at: 0) }
            setupRequest = SetupRequest(connection: conn, keys: keys)
            return
        }
        if syncRunActive {
            // no login to name: the running one of the run failed
            if let id = syncRun?.running?.connectionID { syncRun?.fail(id, message: describe(error)) }
            syncNextInQueue()
            return
        }
        if let conn = connections.first(where: { $0.id == syncingConnectionIDBeforeError }) {
            showSingleSyncError(String(localized: "Abruf von „\(conn.displayName)“ fehlgeschlagen"), describe(error)) { [weak self] in
                guard let self, let c = self.connections.first(where: { $0.id == conn.id }) else { return }
                self.requestSync(c)
            }
            errorAlternatives = productIDAlternatives(for: conn, error: error, secret: retrySecret)
        } else {
            showSingleSyncError(String(localized: "Abruf fehlgeschlagen"), describe(error))
        }
    }
}

extension AppModel {
    /// Opens the account choice for the first login whose new accounts overlap with
    /// another login (#346). No-op while a choice is already shown.
    func checkPendingAccountSelection() {
        guard accountSelectionConnection == nil else { return }
        Task { [weak self] in
            guard let self,
                  let ids = try? await self.vaultOffMain({ try $0.pendingAccountSelectionConnections() }),
                  let first = ids.first,
                  self.accountSelectionConnection == nil else { return }
            self.accountSelectionConnection = self.connections.first { $0.id == first }
        }
    }
}

extension AppModel {
    // MARK: - Sync window (SyncRunSheet)

    /// The login's current name, or the one it had when the run started.
    func connectionName(_ entry: SyncRunEntry) -> String {
        connections.first { $0.id == entry.connectionID }?.displayName ?? entry.name
    }

    /// The sync window shows a prompt of the running login below its list.
    var syncRunPromptShown: Bool { pendingLogin != nil || setupRequest != nil || activeChallenge != nil }

    /// Reason in the sync window for logins "Alle abbrechen" left out.
    static var syncRunCancelled: String { String(localized: "Abruf abgebrochen") }

    /// Skipped by the user or by "Alle abbrechen": worth another try (a lock is not).
    static func retryableSkip(_ reason: String) -> Bool {
        reason == skippedByUser || reason == syncRunCancelled || reason == browserClosed
    }

    /// Reason for a login whose browser window closed without a fetch.
    static var browserClosed: String { String(localized: "Browser-Fenster ohne Abruf geschlossen") }

    /// What the running login waits for, for its row.
    func syncRunPromptText(for id: Int64) -> String {
        if pendingLogin?.connection.id == id { return String(localized: "Anmeldung erforderlich") }
        if setupRequest?.connection.id == id { return String(localized: "Angaben fehlen") }
        if webLoginConnection?.id == id { return String(localized: "Anmeldung im Browser-Fenster") }
        if let ch = activeChallenge, ch.connection.id == id {
            if ch.retrying { return ActiveChallenge.retryNotice }
            switch ch.challenge.kind {
            case .decoupledPush: return String(localized: "Wartet auf Freigabe")
            case .progress: return String(localized: "Wird abgerufen …")
            default: return String(localized: "TAN erforderlich")
            }
        }
        return String(localized: "Wird abgerufen …")
    }

    /// `--demo-sheet sync-run[-done]` (screenshots): the sync window with fictional results,
    /// one login per status; nothing is fetched.
    func presentDemoSyncRun(finished: Bool) {
        let logins = connections.filter { !$0.allAccountsArchived }
        guard logins.count >= 2 else { return }
        var run = SyncRun(logins: logins.map { ($0.id, $0.displayName) })
        // running: fetched, fetched, the running one, waiting …; over: fetched, failed, skipped, fetched …
        for (i, c) in logins.enumerated() {
            switch (finished, i) {
            case (_, 0): run.finish(c.id, imported: 12, detail: nil)
            case (false, 1): run.finish(c.id, imported: 0, detail: nil)
            case (false, 2): run.start(c.id)
            case (true, 1): run.fail(c.id, message: String(localized: "Die Bank hat nicht geantwortet (Zeitüberschreitung)."))
            case (true, 2): run.skip(c.id, reason: Self.skippedByUser)
            case (true, _): run.finish(c.id, imported: 3, detail: nil)
            default: break
            }
        }
        syncRun = run
    }
}
