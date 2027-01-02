import Foundation
import SwiftUI
import GiroCrabCore

extension AppModel {
    // MARK: - Sync (two-phase)

    /// Starts a sync (or the login it needs) once the banking policy is fresh
    /// and allows this login; otherwise explains why not. Without `targets` it goes on with
    /// those in the model (a retry, an answered prompt).
    func requestSync(_ connection: BankConnection, by origin: FetchOrigin, selectedAccountID: Int64? = nil, targets: SyncTargets? = nil) {
        // kept here: another request may replace those in the model before this one starts,
        // and while a fetch runs they are that one's
        var asked = targets ?? (syncingConnectionID == nil ? syncTargets : SyncTargets())
        if let selectedAccountID {
            let ownFlow = connection.connector == .advanzia && !isDemo && !Self.isMagicDemoLogin(connection.loginName)
            asked = ownFlow ? SyncTargets(advanziaAccountID: selectedAccountID)
                : SyncTargets(syncAccountID: selectedAccountID, strictConnectionID: connection.id)
        }
        let targets = asked
        // iOS: the main view presents what a sync asks or reports (PIN, TAN, setup form,
        // browser login, error), and none of it can appear over the Einstellungen sheet
        // (#1831). Close the sheet; the sync starts once it is gone.
        if showSettings {
            let id = connection.id
            let current = vault
            afterSettingsDismiss = { [weak self] in
                // locked or another vault meanwhile: the id may name another login there
                guard let self, let current, self.vault === current,
                      let c = self.connections.first(where: { $0.id == id }) else { return }
                if self.syncingConnectionID == nil { self.syncTargets = targets }  // as below
                self.requestSync(c, by: origin, selectedAccountID: selectedAccountID, targets: targets)
            }
            showSettings = false
            return
        }
        // Not open in the run that goes on (left out, failed or not part of it): into its queue at once, so that
        // "Alle abbrechen" ends it like the others. The policy is checked when it is its turn.
        let inRun = syncRunActive
        if inRun, syncRun?.entries.first(where: { $0.connectionID == connection.id })?.isOpen != true {
            if refusesFetch(connection) { return }
            _ = waitsForBankDialog(connection, targets)
            // as in `startFetch`, if the run takes it: not a login it has fetched
            if origin == .user, syncRun?.isOpen(connection.id) == true { dropStoppedFetch() }
            return
        }
        // A login of a run waits here for the policy check: "Alle abbrechen", a lock or a
        // closed window meanwhile must not start it afterwards (#2055 review).
        let generation = syncGeneration
        let runGeneration = inRun ? generation : nil
        let currentVaultRevision = vaultRevision
        let stillWanted = { [self] in
            // locked or another vault meanwhile: the ids may name another login or account there.
            // A run keeps its queue (dropWaitingSync), so it goes on; a lock ends it below.
            guard vaultRevision == currentVaultRevision || runGeneration != nil else { return false }
            // a run that began meanwhile fetches its logins whole; any other login comes after them
            return !syncRunActive || inRun || syncRun?.contains(connection.id) == false
        }
        startFetch(connection, by: origin, targets: targets, if: stillWanted) { [self] in
            // behind a fetch or prompt that began meanwhile it waits like any other request
            if let selectedAccountID, syncRun != nil || (syncingConnectionID == nil && promptedLogin == nil) {
                guard let selected = selectedAccountForSync, selected.id == selectedAccountID,
                      selected.connectionId == connection.id else { return resumeAfterScheduledSync() }
            }
            if let runGeneration {
                guard syncGeneration == runGeneration,
                      let status = syncRun?.status(of: connection.id), status == .waiting || status == .running
                else { return }
            }
            if waitsForBankDialog(connection, targets) { return }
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
            if syncingConnectionID == nil {  // a running sync still needs its own for its result
                // a run fetches every login whole; startSync drops one that is not of exactly this login
                syncTargets = syncRunActive ? runTargets(targets, for: connection) : targets
            }
            requestSyncChecked(connection, advanziaAccountID: targets.advanziaAccountID)
        }
    }

    /// Waits for the banking policy with a fetch asked for by hand: not beside an order, neither now nor after the wait.
    /// `connection`: nil for "Alle abrufen". `stillWanted` is asked after the wait and first: a request that is void
    /// says nothing and leaves what others asked for alone.
    private func startFetch(_ connection: BankConnection?, by origin: FetchOrigin, targets: SyncTargets = SyncTargets(),
                            if stillWanted: @escaping @MainActor () -> Bool = { true },
                            _ action: @escaping @MainActor () -> Void) {
        let refused = { [self] in refusesFetch(connection) || (connection == nil && refusesRunBehindOrderForm()) }
        if refused() { return }
        if origin == .user { dropStoppedFetch() }
        let id = UUID()
        var fetch = RequestedFetch(login: connection?.id, targets: targets, vaultRevision: vaultRevision)
        if connection == nil { fetch.start = { [weak self] in self?.startFetch(nil, by: .app, if: stillWanted, action) } }
        fetchesStarting.append((id, fetch))
        withFreshBankingPolicy { [self] in
            guard let i = fetchesStarting.firstIndex(where: { $0.id == id }) else { return }  // stopped (`pauseFetch`)
            fetchesStarting.remove(at: i)
            if stillWanted(), !refused() { action() } else if !syncRunActive { resumeAfterScheduledSync() }
        }
    }

    /// The window of a run cannot show over an order form: its PIN prompt would wait unseen while the run keeps the
    /// order from being approved. A collection form left on another page is not on screen and in nobody's way.
    private func refusesRunBehindOrderForm() -> Bool {
        guard showsOrderSheet else { return false }
        showToast(String(localized: "Kein Abruf, solange ein Auftragsformular offen ist. Bitte danach erneut abrufen."), notice: true)
        return true
    }

    /// No fetch beside an order. Says so and drops what was asked for; a login of a run is left out with this
    /// reason and the run goes on. `connection`: nil for a run that has not begun.
    func refusesFetch(_ connection: BankConnection?) -> Bool {
        guard orderUsesBankDialog else { return false }
        // scheduled and not started yet: silent, a later tick tries again
        if let connection, quietSyncConnectionID == connection.id, syncingConnectionID != connection.id {
            quietSyncConnectionID = nil
            return true
        }
        if let connection, pendingLogin?.connection.id == connection.id { pendingLogin = nil }
        if syncingConnectionID == nil { clearSyncTargets() }  // else those of the running sync
        if let connection, syncRunActive, syncRun?.contains(connection.id) == true {
            if portalBatchConnectionID == connection.id { portalBatchConnectionID = nil }
            syncRun?.skip(connection.id, reason: Self.skippedByOrder)
            syncNextInQueue()
        } else {
            if !syncRunActive { syncQueue = [] }
            // no alert: it could keep the order's TAN sheet from opening
            showToast(Self.skippedByOrder, notice: true)
        }
        return true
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

    private func requestSyncChecked(_ connection: BankConnection, advanziaAccountID: Int64? = nil) {
        syncRun?.start(connection.id)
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
            startAdvanzia(connection, by: .app, refreshAccountID: advanziaAccountID)  // `startFetch` knows who asked
            resumeAfterScheduledSync()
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
            }
            webLoginConnection = connection
            return
        }
        // Trade Republic: AWS WAF blocks raw logins – without a stored
        // session the in-app browser login is the default flow.
        if needsTradeRepublicBrowserLogin(connection) {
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
        requestSync(connection, by: .user, targets: SyncTargets())
    }

    /// "<Konto> abrufen": only this account of its login (#1124; a Trade
    /// Republic depot brings its cash account along). Login prompts
    /// and retries of this sync keep to it.
    func requestSyncAccount(_ account: Account, by origin: FetchOrigin) {
        guard syncingConnectionID == nil, !account.isArchived, let cid = account.connectionId,
              let connection = connections.first(where: { $0.id == cid }) else { return }
        requestSync(connection, by: origin, targets: SyncTargets(syncAccountID: supportsAccountSync(connection) ? account.id : nil))
    }

    /// Nothing runs or asks for input that a fetch of the selection would collide with.
    private var canStartSelectedSync: Bool {
        isUnlocked && syncingConnectionID == nil && syncRun == nil && !bankingPolicyChecking
            && pendingLogin == nil && setupRequest == nil && webLoginConnection == nil
            && activeChallenge == nil && !transferBusy && advanziaWorkflow == nil
    }

    /// Both macOS entry points require a real single-account fetch. The sidebar
    /// context menu may still open a login-wide portal, as it did before.
    var selectedAccountForSync: Account? {
        guard canStartSelectedSync,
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
        requestSync(connection, by: .user, selectedAccountID: account.id)
    }

    /// The accounts picked together with ⌘/⇧ click (#3884); empty for any other selection.
    private var pickedAccounts: [Account] {
        guard case .accounts(let ids) = sidebarSelection else { return [] }
        return ids.compactMap { account(for: $0) }
    }

    /// Whether "Ausgewählte Konten abrufen" can start. Menus read this while they render, so it
    /// never opens the vault: a card whose route needs a lookup counts until the click.
    var canSyncPickedAccounts: Bool {
        guard canStartSelectedSync else { return false }
        let ids = Self.fetchableLoginIDs(pickedAccounts)
        return connections.contains {
            ids.contains($0.id) && portalWithoutAppLookup($0) != true && !usesFileImport($0) && bankingGate(for: $0) == nil
        }
    }

    /// "Ausgewählte Konten abrufen": the logins behind the picked accounts, each once, as
    /// "Konten abrufen" of a group would. Keeps to the accounts picked at the click.
    func requestPickedAccountsSync() {
        guard canSyncPickedAccounts else { return }
        let picked = pickedAccounts
        guard !syncConnections(of: picked).isEmpty else {
            showError(String(localized: "Für die ausgewählten Konten ist kein Abruf möglich."), "")
            return
        }
        let revision = vaultRevision
        requestSyncBatch { [self] in vaultRevision == revision ? syncConnections(of: picked) : [] }
    }

    /// ⇧⌘R and "Aktualisieren": the selected account, or all accounts picked together.
    var canSyncSelection: Bool { selectedAccountForSync != nil || canSyncPickedAccounts }

    func requestSelectionSync() {
        if case .accounts = sidebarSelection { requestPickedAccountsSync() } else { requestSelectedAccountSync() }
    }

    private static func fetchableLoginIDs(_ accounts: [Account]) -> Set<Int64> {
        Set(accounts.filter { !$0.isArchived && !$0.accessRevoked }.compactMap(\.connectionId))
    }

    private func syncConnections(of accounts: [Account]) -> [BankConnection] {
        let ids = Self.fetchableLoginIDs(accounts)
        return connections.filter {
            ids.contains($0.id) && !usesPortal($0) && !usesFileImport($0) && !needsTradeRepublicBrowserLogin($0)
        }
    }

    /// Trade Republic without a stored session signs in through the in-app browser (AWS WAF
    /// blocks raw logins). Reads the vault: call it on a click, never while a menu renders.
    private func needsTradeRepublicBrowserLogin(_ connection: BankConnection) -> Bool {
        !isDemo && !Self.isMagicDemoLogin(connection.loginName) && connection.connector == .tradeRepublic
            && !(connectionStatus(connection.id)?.hasSession ?? false)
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
            requestSyncAccount(account, by: .user)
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
        // a batch waiting for its browser login keeps its queue: no second batch over it, and none over the prompt
        // of a single fetch (⌘R works over a sheet) or the requests that wait: they would be lost
        guard syncingConnectionID == nil, syncRun == nil, portalBatchConnectionID == nil,
              promptedLogin == nil, syncQueue.isEmpty else { return }
        // iOS: the sync window cannot appear over the Einstellungen sheet (#1831)
        if showSettings {
            let current = vault
            afterSettingsDismiss = { [weak self] in
                guard let self, let current, self.vault === current else { return }  // as in `requestSync`
                self.requestSyncBatch(logins)
            }
            showSettings = false
            return
        }
        refreshAssetPrices()
        let revision = vaultRevision  // not the logins of another vault opened meanwhile
        startFetch(nil, by: .user, if: { [self] in vaultRevision == revision }) { [self] in
            guard syncingConnectionID == nil, syncRun == nil, portalBatchConnectionID == nil,
                  promptedLogin == nil, syncQueue.isEmpty else { return }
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
            syncQueue = Array(allowed.dropFirst())
            clearSyncTargets()  // every login whole, also when a click for one of them still waits
            syncRunActions = [:]
            if batch.count > 1 {
                var run = SyncRun(logins: batch.map { ($0.id, $0.displayName) }, vaultRevision: vaultRevision)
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
        guard syncRunActive, promptedOrder == nil else { cancelSync(); return }
        if let id = activeChallenge?.connection.id ?? syncingConnectionID {
            syncRun?.skip(id, reason: Self.skippedByUser)
            syncRunBrowserImports[id] = nil
        }
        pollTask?.cancel()
        let s = promptedFetch
        let givenUp = syncToGiveUp
        activeSession = nil
        activeChallenge = nil
        clearSyncTargets()
        syncGeneration &+= 1
        let generation = syncGeneration
        Task {
            // end the bank dialog first: the next login may be the same bank.
            // syncingConnectionID stays set until then, so neither a scheduled
            // sync nor a new "Alle abrufen" can start in between.
            await self.end(s, givenUp, outcome: .skipped, message: Self.skippedByUser)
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
    /// Reason for a login an order kept from being fetched; also the notice outside a run.
    static var skippedByOrder: String { String(localized: "Während eines Auftrags ist kein Abruf möglich. Bitte danach erneut abrufen.") }

    /// "Alle abbrechen": ends the running sync and closes whichever prompt of
    /// the batch is open (PIN, setup, browser login, TAN). The sync window stays
    /// with every login not yet fetched as skipped.
    func cancelAllSync() {
        advanziaWorkflow?.cancel()
        setupRequest = nil
        portalBatchConnectionID = nil  // closing the window below must not go on with the batch
        webLoginConnection = nil   // in a batch the Trade Republic login or a portal login
        syncQueue = []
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

    /// "Abbrechen" / "Überspringen" in the Trade Republic browser login.
    func cancelWebLogin() {
        let c = webLoginConnection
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

    /// Ends a fetch outside a run. A request that waited for it stays in the queue (`waitsForBankDialog`).
    private func endSingleSync() {
        let waiting = syncQueue
        resetSyncBatch()
        syncQueue = waiting
    }

    /// The alert of a fetch outside a run: a request that waited is next once it is closed, or after the retry.
    func showSingleSyncError(_ title: String, _ message: String, retry: (@MainActor () -> Void)? = nil) {
        endSingleSync()
        showError(title, message, retry: retry)
        resumeOnceErrorIsClosed()
    }

    func resumeOnceErrorIsClosed() {
        if !syncRunActive, !syncQueue.isEmpty { errorOnClose = { [weak self] in self?.resumeAfterScheduledSync() } }
    }

    /// Ends a run at once, its window included (lock, off to Settings).
    func resetSyncBatch() {
        syncBatchGeneration &+= 1
        syncQueue = []
        syncRun = nil
        syncRunActions = [:]
        syncRunBrowserImports = [:]
        portalBatchConnectionID = nil
    }

    /// "Fertig" in the sync window once the run is over.
    func closeSyncRun() {
        guard let run = syncRun, run.isFinished else { return }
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
        guard run.retry(id) else { return }
        // Like "Alle abrufen", a run does not start over a single fetch that asks for a PIN or still closes, nor over a
        // request for statements, the Postbox or one account that waits: it would fetch that login whole. This one
        // comes after it, outside the run.
        if over, promptedLogin != nil || (idle && fetchesEnding > 0)
            || syncQueue.contains(where: { queuedSyncTargets[$0.id]?.contains { $0 != SyncTargets() } == true }) {
            requestFullSync(c)
            return
        }
        // logins asked for outside the run (waitsForBankDialog) come with it
        if over { syncQueue.removeAll { $0.id == id || !run.add($0.id, name: $0.displayName) } }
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

    /// The browser window of a run's login stored an import: every portal window reports each of
    /// its imports (`scripts/lint-connectors.sh`). Its row is done once the window closes, which
    /// moves the run on, and keeps what the imports left out.
    func webLoginImportedInSyncRun(_ connection: BankConnection, _ s: SyncSummary) {
        guard syncRun?.status(of: connection.id) == .running else { return }
        var stored = syncRunBrowserImports[connection.id] ?? (imported: 0, notes: [])
        stored.imported += Int(s.transactionsImported)
        stored.notes += syncRunNotes(s, connection).filter { !stored.notes.contains($0) }
        syncRunBrowserImports[connection.id] = stored
    }

    /// A browser login of the run closed without a sync of its own: the run goes on. Only an
    /// import the window reported (`webLoginImportedInSyncRun`) counts as fetched; any other
    /// close leaves the login out.
    func webLoginClosedInSyncRun(_ connection: BankConnection) {
        guard syncRunActive else { return }
        let generation = syncGeneration
        Task { @MainActor [weak self] in
            // a skip, a sync started from the browser session or a cancel acts first
            guard let self, self.syncGeneration == generation, self.syncingConnectionID == nil,
                  self.syncRun?.running?.connectionID == connection.id,
                  self.pendingLogin == nil, self.setupRequest == nil, self.activeChallenge == nil,
                  self.webLoginConnection == nil else { return }
            if let stored = self.syncRunBrowserImports.removeValue(forKey: connection.id) {
                self.syncRun?.finish(connection.id, imported: stored.imported,
                                     detail: stored.notes.isEmpty ? nil : stored.notes.joined(separator: " · "))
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
        if c.connector == .scalableCapital {
            guard let n = s.postboxDocuments else {
                return ([String(localized: "Scalable-Postfach nicht abgerufen.")] + s.warnings).joined(separator: " ")
            }
            return n == 0
                ? String(localized: "keine neuen Dokumente aus dem Scalable-Postfach")
                : String(localized: "\(n) neue Dokumente aus dem Scalable-Postfach")
        }
        guard let n = s.postboxDocuments else {
            if c.connector != .finTsGeneric {
                return ([String(localized: "Kontoauszüge von C24 nicht abgerufen.")] + s.warnings).joined(separator: " ")
            }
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
        if !syncRunActive { syncQueue.removeAll { waiting in !connections.contains { $0.id == waiting.id } } }  // deleted
        guard syncQueue.isEmpty else {
            // outside a run an open prompt and a bank dialog that still closes come first: their end goes on here
            if !syncRunActive, promptedLogin != nil || fetchesEnding > 0 { return }
            let (next, targets) = takeNextInQueue()
            requestSync(next, by: .app, targets: targets)
            return
        }
        // run over: the window stays with its summary until "Fertig"
        if let run = syncRun, run.isFinished {
            forcedPostboxInRun = []
            AccessibilityNotification.Announcement(Self.syncRunSummary(run)).post()
        }
    }

    /// In a run every login is fetched whole; only the Postbox a fresh Scalable web session asked for stays forced.
    private func runTargets(_ targets: SyncTargets, for connection: BankConnection) -> SyncTargets {
        guard targets.postboxConnectionID == connection.id, forcedPostboxInRun.remove(connection.id) != nil else { return SyncTargets() }
        return SyncTargets(postboxConnectionID: connection.id)
    }

    /// Takes the next login that waits out of the queue, with what it was asked for; in a run every login whole.
    private func takeNextInQueue() -> (BankConnection, SyncTargets) {
        let next = syncQueue.removeFirst()
        if syncRunActive, forcedPostboxInRun.contains(next.id) { return (next, SyncTargets(postboxConnectionID: next.id)) }
        guard !syncRunActive, queuedSyncTargets[next.id]?.isEmpty == false else { return (next, SyncTargets()) }
        return (next, queuedSyncTargets[next.id]!.removeFirst())
    }

    /// One login at a time, or a TAN typed for one bank could reach another (#4388): while a fetch runs, still
    /// closes its bank dialog or asks for a PIN, `connection` is fetched after it. A PIN typed for it is not kept,
    /// but asked for again. "Alle abrufen" takes a login it does not have in at its end, whole and visible in its window.
    private func waitsForBankDialog(_ connection: BankConnection, _ targets: SyncTargets) -> Bool {
        let queued = syncQueue.contains { $0.id == connection.id }
        let status = syncRunActive ? syncRun?.status(of: connection.id) : nil
        // taken from the queue of the run, or its prompt was answered
        let itsTurn = !queued && (status == .waiting || status == .running)
        // Outside a run a cancelled fetch still closes its bank dialog. A scheduled one asks nothing and starts beside
        // it, and an answered prompt keeps its PIN.
        let isClosing = fetchesEnding > 0 && quietSyncConnectionID != connection.id && promptedLogin == nil
        // an open prompt is for the fetch it was opened for, not for something else of the same login
        let isPrompted = promptedLogin.map { $0.id == connection.id && targets == syncTargets } ?? true
        let isNext = syncRunActive ? itsTurn : !isClosing && isPrompted
        if syncingConnectionID == nil, isNext {
            if !syncRunActive { dropWaiting(connection, targets) }
            return false
        }
        if runningFetchBrings(targets, of: connection) { return true }
        if syncRunActive {
            if itsTurn { syncQueue.insert(connection, at: 0) }
            guard syncRun?.add(connection.id, name: connection.displayName) == true else { return true }
            syncRunActions[connection.id] = nil  // those of its failure
            syncQueue.append(connection)
        } else {
            addToQueue(connection, targets)
        }
        showToast(String(localized: "\(connection.displayName) wird abgerufen, sobald der laufende Abruf fertig ist."),
                  hiding: [connection.displayName], notice: true)
        return true
    }

    /// Outside a run. The same button twice is one fetch, statements and the bookings are two.
    private func addToQueue(_ connection: BankConnection, _ targets: SyncTargets) {
        if syncQueue.isEmpty { queuedSyncTargets = [:] }  // of requests that were dropped
        guard queuedSyncTargets[connection.id]?.contains(targets) != true else { return }
        queuedSyncTargets[connection.id, default: []].append(targets)
        syncQueue.append(connection)
    }

    /// It starts now: the same button clicked before, which still waits (an alert is open), is not another fetch.
    private func dropWaiting(_ connection: BankConnection, _ targets: SyncTargets) {
        guard let nth = queuedSyncTargets[connection.id]?.firstIndex(of: targets) else { return }
        let places = syncQueue.indices.filter { syncQueue[$0].id == connection.id }
        guard places.indices.contains(nth) else { return }  // of requests that were dropped
        queuedSyncTargets[connection.id]?.remove(at: nth)
        syncQueue.remove(at: places[nth])
    }

    /// A second click on the same button: no second login at the bank. A scheduled fetch leaves out what needs an
    /// approval, and one that was given up or began in another vault brings nothing.
    private func runningFetchBrings(_ targets: SyncTargets, of connection: BankConnection) -> Bool {
        syncingConnectionID == connection.id && quietSyncConnectionID == nil && fetchGeneration == syncGeneration
            && syncVaultRevision == vaultRevision && (syncRunActive || syncTargets == targets)
    }

    /// The login asked for its PIN, missing settings or browser login: its fetch comes once that is answered.
    var promptedLogin: BankConnection? { pendingLogin?.connection ?? setupRequest?.connection ?? webLoginConnection }

    /// The sheet of such a prompt is gone, answered or not (its `onDismiss`): a login that waited is next, unless
    /// the answered one still waits for the banking policy or failed at once. Its end or its alert goes on with the queue.
    func loginPromptDismissed() {
        if !syncRunActive, fetchesStarting.isEmpty, errorOnClose == nil { resumeAfterScheduledSync() }
    }

    /// After a scheduled fetch, or one that failed or was cancelled: a login asked for while it ran
    /// is next, unless another one runs (its end goes on with the queue). Without one nothing
    /// is left to do; the end of a finished run was announced already.
    func resumeAfterScheduledSync() {
        if syncingConnectionID == nil, promptedLogin == nil, !syncQueue.isEmpty { syncNextInQueue() }
    }

    /// "Abruf abgeschlossen: 4 abgerufen, 1 übersprungen, 0 fehlgeschlagen".
    static func syncRunSummary(_ run: SyncRun) -> String {
        String(localized: "Abruf abgeschlossen: \(run.doneCount) abgerufen, \(run.skippedCount) übersprungen, \(run.failedCount) fehlgeschlagen")
    }

    /// Forgets what the next sync was asked to fetch besides (or instead of)
    /// the login's bookings: statements, Postbox, one account.
    func clearSyncTargets() {
        syncTargets = SyncTargets()
        clearScalableJustApplied()
    }

    /// Forgets the "session just handed over" marker, unless that login's handoff fetch still waits in the queue:
    /// a fetch that failed or was cancelled before it must not make the handoff reopen the browser (#4543).
    func clearScalableJustApplied() {
        guard let id = scalableWebSessionJustAppliedID, !syncQueue.contains(where: { $0.id == id }) else { return }
        scalableWebSessionJustAppliedID = nil
    }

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

    func startSync(_ connection: BankConnection, secret: String, targets: SyncTargets? = nil) {
        // while a fetch runs those in the model are that one's
        let asked = targets ?? (syncingConnectionID == nil ? syncTargets : SyncTargets())
        guard let vault, !refusesFetch(connection), !waitsForBankDialog(connection, asked) else { return }
        syncTargets = asked
        if connection.connector == .advanzia, !isDemo, !Self.isMagicDemoLogin(connection.loginName) {
            startAdvanzia(connection, by: .app); return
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
        syncVaultRevision = vaultRevision
        syncGeneration &+= 1
        let generation = syncGeneration
        fetchGeneration = generation
        Task {
            guard syncGeneration == generation else { return }  // cancelled before it began: no session for it
            var started: SyncSession?
            do {
                let session: SyncSession
                if let accountID = statementsFor {
                    session = try vault.fetchAccountStatements(accountId: accountID, secret: secret, demo: isDemo)
                } else if postboxNow {
                    session = try vault.fetchComdirectPostbox(connectionId: connection.id, secret: secret, demo: isDemo)
                } else if strict, let accountID = accountOnly {
                    let demo = isDemo, cid = connection.id
                    session = try await Self.offMain {
                        try vault.beginStrictAccountSync(accountId: accountID, connectionId: cid, secret: secret, demo: demo)
                    }
                    guard syncingConnectionID == cid, syncGeneration == generation, self.vault === vault else {
                        await session.cancel()
                        dropFetch(generation)
                        return
                    }
                } else if let accountID = accountOnly {
                    session = try vault.beginAccountSync(accountId: accountID, secret: secret, demo: isDemo)
                } else if quiet {
                    // no new approval in the background (e.g. the comdirect Postbox, #838)
                    session = try vault.beginQuietSync(connectionId: connection.id, secret: secret, demo: isDemo)
                } else {
                    session = try vault.beginSync(connectionId: connection.id, secret: secret, demo: isDemo)
                }
                started = session
                self.activeSession = session
                let step = try await session.start()
                guard self.activeSession === session else { return }  // skipped / cancelled meanwhile
                // a TAN or skip answered meanwhile owns the sheet, unless the sync ended with .finished
                if self.activeChallenge?.busy == true {
                    guard case .finished = step else { return }
                }
                self.handle(step, connection: connection)
            } catch {
                if strict, self.syncGeneration != generation || self.vault !== vault { dropFetch(generation); return }
                if let started, self.activeSession !== started { return }
                // Kept for the "use GiroCrab's registration" retry of a rejected product ID,
                // so the login is not asked again; finishSync takes it and clears it.
                if statementsFor == nil { self.failedSyncSecret = secret }
                self.finishSync(error: error)
            }
        }
    }

    /// The vault was swapped under a fetch: nothing to report, but without this it would count as running for good.
    private func dropFetch(_ generation: Int) {
        guard syncGeneration == generation else { return }  // a cancel or a newer fetch owns the state
        activeSession = nil
        endFetchPrompt()
        syncingConnectionID = nil
        clearSyncTargets()
        resumeAfterScheduledSync()  // the swap emptied the queue (dropWaitingSync): this one was asked for in the new vault
    }

    func handle(_ step: SyncStep, connection: BankConnection) {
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
                syncGeneration &+= 1
                let generation = syncGeneration
                // as in skipCurrentSync: the bank dialog ends before the next login starts
                Task {
                    await s?.cancel()
                    guard self.syncGeneration == generation else { return }
                    self.syncingConnectionID = nil
                    self.continueAfterScheduledSync()
                }
                checkConsentExpiry()
                return
            case .finished:
                break
            }
        }
        switch step {
        case .needsChallenge(let c):
            activeChallenge = ActiveChallenge(connection: connection, challenge: c, waiting: false,
                                              canSkipOrder: activeSession?.isFetching() ?? false, session: activeSession)
            if c.kind == .decoupledPush || c.kind == .progress { schedulePoll(connection: connection, interval: c.pollIntervalSeconds) }
        case .stillWaiting(let c):
            // Never carry the login deadline into a new approval or the fetch (#2660).
            let fetching = activeSession?.isFetching() ?? false
            if activeChallenge?.canSkipOrder != fetching || activeChallenge?.challenge.kind != c.kind
                || activeChallenge?.challenge.title != c.title || activeChallenge?.challenge.methodName != c.methodName {
                activeChallenge = ActiveChallenge(connection: connection, challenge: c, waiting: true,
                                                  canSkipOrder: fetching, session: activeSession)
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
            if promptedOrder == nil { activeChallenge = nil }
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
                let report = { [self] (unplaced: Int) in
                    documentsVersion += 1
                    let n = max(0, accountDocuments(accountID).count - before)
                    let elsewhere = finTS ? Int(s.documentsElsewhere) : 0
                    var note = Self.statementsNote(name, added: n, hints: hints, finTS: finTS && elsewhere == 0)
                    if elsewhere == 1 { note += " · " + String(localized: "1 weiteres Dokument liegt unter „Belege & Postbox“.") }
                    if elsewhere > 1 { note += " · " + String(localized: "\(elsewhere) weitere Dokumente liegen unter „Belege & Postbox“.") }
                    // a partial download or a failed placement must not look like a finished fetch
                    if !warnings.isEmpty { note += " · " + warnings.joined(separator: " / ") }
                    if unplaced > 0 { note += " · " + String(localized: "\(unplaced) Dokumente konnten keinem Konto zugeordnet werden.") }
                    toast = note
                }
                if connection.connector == .bhw {
                    // BHW: mailbox PDFs reach their account only once their text was read.
                    Task { @MainActor in
                        report(await self.placeBhwDocuments().failed)
                    }
                } else {
                    report(0)
                }
            } else if postboxConnectionID == connection.id {
                postboxConnectionID = nil
                let justApplied = scalableWebSessionJustAppliedID == connection.id
                if justApplied { scalableWebSessionJustAppliedID = nil }
                documentsVersion += 1
                // Scalable web session rejected by the server (purged during store_fetch): open the
                // browser login window directly unless we just came from it (#4543).
                if connection.connector == .scalableCapital,
                   s.postboxDocuments == nil,
                   !hasScalableWebSession(connection.id),
                   !justApplied,
                   webLoginConnection == nil {
                    toast = Self.postboxNote(s, connection)
                    webLoginConnection = connection
                } else if quietSyncConnectionID != connection.id, syncRun?.status(of: connection.id) == .running {
                    // the forced Postbox of a handover inside "Alle abrufen": its row ends like the others
                    let detail = (syncRunNotes(s, connection) + [Self.postboxNote(s, connection)]).joined(separator: " · ")
                    syncRun?.finish(connection.id, imported: Int(s.transactionsImported), detail: detail)
                } else {
                    toast = syncNotice(connection, s) + " · " + Self.postboxNote(s, connection)
                }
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
            if wasQuiet { continueAfterScheduledSync() } else { syncNextInQueue() }
        }
    }

    /// The notes of a stored fetch in the row of the sync window, which tells them instead of a notice.
    private func syncRunDetail(_ s: SyncSummary, _ connection: BankConnection) -> String? {
        let parts = syncRunNotes(s, connection)
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private func syncRunNotes(_ s: SyncSummary, _ connection: BankConnection) -> [String] {
        var parts = syncNoticeDetails(s)
        // both notes start with " · " for the toast
        for note in [Self.skippedArchivedNote(s), Self.historyNote(s)] where !note.isEmpty {
            parts.append(String(note.dropFirst(" · ".count)))
        }
        if let n = s.postboxDocuments, n > 0 { parts.append(Self.postboxNote(s, connection)) }
        return parts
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
        let login = promptedOrder == nil && activeChallenge?.canSkipOrder == false
            && activeChallenge?.challenge.kind == .decoupledPush
        if login, activeChallenge?.pollDeadline == nil, let seconds = activeChallenge?.challenge.expiresInSeconds {
            activeChallenge?.pollDeadline = ContinuousClock.now + .seconds(Int(seconds))
        }
        let wake = login ? activeChallenge?.nextPoll(at: ContinuousClock.now) : nil
        let asked = promptedFetch
        pollTask = Task { [weak self] in
            if let wake {
                try? await Task.sleep(until: wake, clock: .continuous)
            } else {
                try? await Task.sleep(nanoseconds: UInt64(max(interval, 1)) * 1_000_000_000)
            }
            guard !Task.isCancelled, let self else { return }
            if let transfer = self.promptedOrder {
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
            guard let session = asked, self.promptedFetch === session else { return }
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
        if let transfer = promptedOrder, let ch = activeChallenge {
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
        guard let session = promptedFetch, let ch = activeChallenge else { return }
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
        guard let session = promptedFetch, let ch = activeChallenge, ch.canSkipOrder, !ch.busy else { return }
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

    /// The running order, unless the prompt on screen is a fetch's. The one rule for whom a poll, a code, a cancel and
    /// the end of a fetch are for. Without a prompt it is the order: its approval may still come in the bank's app.
    private var promptedOrder: TransferSession? { activeChallenge?.forOrder == false ? nil : activeTransfer }

    /// The same among fetches: the one that asked what is on screen, without a prompt the running one.
    private var promptedFetch: (any SyncSessionDriving)? { activeChallenge?.session ?? activeSession }

    /// `pausing`: for an order (`pauseFetch`). The fetch then counts as running until its bank dialog is closed; this is
    /// told what it stored, if it was just being stored and is complete after all.
    func cancelSync(pausing: (@MainActor (_ stored: SyncSummary?) -> Void)? = nil) {
        pollTask?.cancel()
        if let t = promptedOrder {
            endOrder(t, message: activeTransferIsDebit
                ? String(localized: "Einzug abgebrochen – die TAN wurde nicht bestätigt. Bereits freigegebene Dateien bitte unter „Geplant“ prüfen, bevor Sie erneut einreichen.")
                : activeTransferIsBatch
                ? String(localized: "Sammelüberweisung abgebrochen – es wurde nichts gesendet, solange die TAN nicht bestätigt wurde.")
                : activeTransferIsStanding
                ? String(localized: "Dauerauftrag abgebrochen – es wurde nichts gesendet, solange die TAN nicht bestätigt wurde.")
                : String(localized: "Überweisung abgebrochen – es wurde nichts gesendet, solange die TAN nicht bestätigt wurde."))
            return
        }
        dropStoppedFetch()
        let s = promptedFetch
        let givenUp = syncToGiveUp
        let message = String(localized: "Vom Benutzer abgebrochen")
        quietSyncConnectionID = nil
        activeSession = nil
        activeChallenge = nil
        pendingLogin = nil
        clearSyncTargets()
        // "Alle abbrechen": the window stays and shows the rest as skipped. Outside a run a login that waits is next.
        let inRun = syncRunActive
        if inRun { syncQueue = [] }
        syncRun?.skipRemaining(reason: Self.syncRunCancelled)
        syncRunBrowserImports = [:]
        // The bank dialog of a login given up before still closes: whoever ended it goes on after it.
        if inRun || fetchGeneration != syncGeneration, s == nil, syncingConnectionID != nil { return }
        syncGeneration &+= 1
        let generation = syncGeneration
        guard inRun || pausing != nil, let session = s else {
            syncingConnectionID = nil
            if s != nil { fetchesEnding += 1 }  // without a session there is nothing to wait for
            Task {
                await self.end(s, givenUp, message: message)
                if s != nil { self.fetchesEnding -= 1 }
                if self.fetchesEnding == 0, !self.syncRunActive { self.resumeAfterScheduledSync() }
            }
            // no bank dialog to wait for (a PIN or setup prompt was open): the run is over now
            if inRun, pausing == nil { syncNextInQueue() }
            return
        }
        // As in skipCurrentSync: the bank dialog ends first, so an "Erneut versuchen" in the
        // window (queued meanwhile) never meets it still open at the same bank.
        Task {
            await self.end(session, givenUp, message: message)
            guard self.syncGeneration == generation else { return }
            pausing?(session.stored())
            self.syncingConnectionID = nil
            self.syncNextInQueue()
        }
    }

    // MARK: Abruf unterbrechen

    /// Not while a session is only being built, or still closes after the first press.
    var canPauseFetch: Bool {
        guard !orderUsesBankDialog else { return false }
        return syncingConnectionID != nil ? activeSession != nil
            : !fetchesStarting.isEmpty || syncRunActive || advanziaWorkflow?.usesBank == true
    }

    /// Nothing is repeated any more. While one cancelled before still closes, an empty one stays to keep the order back.
    func dropStoppedFetch() {
        if let stopped = stoppedFetch { stoppedFetch = fetchesEnding > 0 ? StoppedFetch(vaultRevision: stopped.vaultRevision) : nil }
    }

    /// „Abruf unterbrechen“ in an order's form: ends what keeps the order from being approved and asks for it again
    /// once the order is over (`repeatStoppedFetch`). Never sends the order.
    func pauseFetch() {
        guard canPauseFetch else { return }
        var stopped = stoppedFetch ?? StoppedFetch(vaultRevision: vaultRevision)
        stopped.quiet = quietSyncConnectionID ?? stopped.quiet
        if let flow = advanziaWorkflow, flow.usesBank { stopped.add(flow.pause(in: self)) }
        // the one a finished bank dialog completes; nil: a scheduled one, or none has begun
        let running = syncingConnectionID.flatMap { id in
            quietSyncConnectionID == id ? nil : RequestedFetch(login: id, targets: syncTargets, vaultRevision: syncVaultRevision)
        }
        let starting = fetchesStarting.map(\.fetch)
        if let run = syncRun { stopped.add(run) }
        if let run = syncRun, syncRunActive {
            // Beside a login of the run that was retried, an earlier fetch goes on: of a login that is not open in the
            // run, or of only a part of one. The run fetches its own whole.
            if let running, running.login.map(run.isOpen) != true || running.targets != SyncTargets() { stopped.add(running) }
            // without a stop, the run drops what waits for a login it contains (`requestSync`)
            for s in starting where s.login.map(run.contains) != true { stopped.add(s) }
            setupRequest = nil
            portalBatchConnectionID = nil  // as in cancelAllSync
            webLoginConnection = nil
        } else {
            if let running { stopped.add(running) }
            // what starts while nothing holds up the queue came out of it, else it was asked for last
            let queueHeldUp = syncingConnectionID != nil || promptedLogin != nil || fetchesEnding > 0
            if !queueHeldUp { starting.forEach { stopped.add($0) } }
            while !syncQueue.isEmpty {
                let (next, targets) = takeNextInQueue()
                stopped.add(RequestedFetch(login: next.id, targets: targets, vaultRevision: vaultRevision))
            }
            if queueHeldUp { starting.forEach { stopped.add($0) } }
        }
        fetchesStarting = []
        if syncingConnectionID != nil || syncRunActive {
            cancelSync(pausing: { [self] stored in
                if let stored, let running {
                    let detail = connections.first { $0.id == running.login }.flatMap { syncRunDetail(stored, $0) }
                    stoppedFetch?.finish(running, imported: Int(stored.transactionsImported), detail: detail)
                } else if stored != nil { stoppedFetch?.quiet = nil }
                fetchPaused()
            })
        } else if promptedLogin == nil { clearSyncTargets() }  // else an open prompt needs them
        stoppedFetch = stopped  // after `cancelSync`, which drops it
        syncRun = nil  // from now on only the one in `stopped` counts; its window would take the order's TAN prompt
        if syncingConnectionID == nil { fetchPaused() }
        repeatStoppedFetch()
    }

    /// The bank dialog is closed.
    private func fetchPaused() {
        guard let stopped = stoppedFetch else { return }  // dropped meanwhile
        if let id = stopped.quiet { AppDefaults.store.removeObject(forKey: AutoSync.attemptKey(id)) }  // due again
        if stopped.isEmpty { dropStoppedFetch() }
    }

    /// No order is on screen, on its way or has an outcome nobody has read: a prompt of the fetch would cover it.
    /// Nor is any other sheet open, which would cover that prompt.
    private var mayRepeatFetch: Bool {
        !fetchUsesBankDialog && !orderUsesBankDialog && !showsOrderSheet && !transferKindSwitching && !transferBusy
            && transferCancelNotice == nil && transferUnknown == nil && standingUnknown == nil
            && errorMessage == nil && toast == nil && !showSettings && OpenSheets.shared.ids.isEmpty
            && !syncRunPromptShown && webLoginConnection == nil  // asked for, but its sheet is not up yet
            && syncQueue.isEmpty && fetchesEnding == 0  // others are still to come
            && syncRun == nil  // its window is still to be read, also before its sheet is up
    }

    /// Gives the stopped fetch back to the queue as soon as `mayRepeatFetch`, whatever makes it true: first the run, and
    /// the rest once its window is closed.
    private func repeatStoppedFetch() {
        guard var stopped = stoppedFetch else { return }
        let free = withObservationTracking { mayRepeatFetch } onChange: { [weak self] in
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(600))  // iOS drops a sheet asked for while another one closes
                self?.repeatStoppedFetch()
            }
        }
        guard free else { return }
        if var run = stopped.takeRun() {
            stoppedFetch = stopped.isEmpty ? nil : stopped
            let open = run.entries.filter(\.isOpen)
            syncQueue = open.compactMap { e in connections.first { $0.id == e.connectionID } }
            for e in open where !syncQueue.contains(where: { $0.id == e.connectionID }) {
                run.skip(e.connectionID, reason: Self.syncRunCancelled)  // deleted
            }
            syncRun = run
            syncNextInQueue()
            repeatStoppedFetch()
            return
        }
        if stopped.starts.isEmpty {
            stoppedFetch = nil
            if stopped.quiet != nil { autoSyncTick() }
            return
        }
        let next = stopped.takeNext()
        stoppedFetch = stopped.isEmpty ? nil : stopped
        for s in next {
            let connection = connections.first { $0.id == s.login }
            if s.login != nil, connection == nil { continue }  // deleted
            if let start = s.start { start() } else if let connection { addToQueue(connection, s.targets) }
        }
        if !syncRunActive { resumeAfterScheduledSync() }
        repeatStoppedFetch()
    }

    private func endFetchPrompt() {
        guard promptedOrder == nil else { return }
        pollTask?.cancel()
        activeChallenge = nil
    }

    /// What is needed to log a sync after its state is cleared.
    private struct GivenUpSync {
        let connection: BankConnection?
        let source: SyncLogSource
        /// Not only one account of the login.
        let wholeLogin: Bool
        /// The vault the sync started in; nil if another one was opened before the user gave up.
        let vault: Vault?
        /// As they were when the user gave up: what changed since belongs to a newer fetch.
        let reports: Int?
        let scaBlock: Double?
    }

    private var syncToGiveUp: GivenUpSync {
        GivenUpSync(connection: connections.first { $0.id == syncingConnectionID }, source: syncLogSource(for: syncingConnectionID),
                    wholeLogin: syncingAccountID == nil, vault: syncVaultRevision == vaultRevision ? vault : nil,
                    reports: syncingConnectionID.flatMap { historyReports[$0] },
                    scaBlock: syncingConnectionID.map { AutoSync.scaBlock(connectionID: $0, defaults: AppDefaults.store) })
    }

    /// Ends the bank dialog of a sync the user gave up and logs how it ended: a fetch that was just
    /// being stored runs to its end (ADR 0002), so it is a finished one and its data shows (#4114).
    private func end(_ session: (any SyncSessionDriving)?, _ sync: GivenUpSync, outcome: SyncLogOutcome = .cancelled,
                     message: String) async {
        guard let session else { return }
        await session.cancel()
        // locked or swapped meanwhile: the log of this vault is out of reach
        guard let vault = sync.vault, self.vault === vault, let connection = sync.connection else { return }
        guard let summary = session.stored() else {
            logSync(connectionID: connection.id, source: sync.source, outcome: outcome, message: message)
            return
        }
        logFinishedSync(summary, connection: connection, source: sync.source)
        syncRun?.storedAfterAll(connection.id, imported: Int(summary.transactionsImported), detail: syncRunDetail(summary, connection))
        // a newer fetch of this login may have ended meanwhile: its state stays
        if sync.wholeLogin, historyReports[connection.id] == sync.reports { rememberHistory(summary, of: connection) }
        documentsVersion += 1
        followUpStoredSync(summary, of: connection, quiet: sync.source == .automatic, statements: sync.source == .statements,
                           setsBackOff: AutoSync.scaBlock(connectionID: connection.id, defaults: AppDefaults.store) == sync.scaBlock)
        if sync.source == .statements, connection.connector == .bhw, await placeBhwDocuments().placed > 0 { documentsVersion += 1 }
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
            Task { @MainActor in
                if await self.placeBhwDocuments().placed > 0 { self.documentsVersion += 1 }
            }
        }
        // its sheet cannot show over the sync window: asked once that is closed, also if it comes back after an order
        if syncRun == nil, stoppedFetch?.run == nil { checkPendingAccountSelection() }
    }

    /// What the bank would not give is no success (#1627).
    private func logFinishedSync(_ s: SyncSummary, connection: BankConnection, source: SyncLogSource) {
        logSync(connectionID: connection.id, source: source, outcome: s.warnings.isEmpty ? .ok : .partial,
                message: connection.connector == .tradeRepublic ? Self.syncLogMessage(s) : Self.syncLogNotes(s),
                imported: Int(s.transactionsImported))
    }

    func finishSync(error: Error) {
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
            endFetchPrompt()
            activeSession = nil
            syncingConnectionID = nil
            let name = connections.first { $0.id == quietID }?.displayName ?? ""
            toast = String(localized: "\(name): automatischer Abruf fehlgeschlagen – \(describe(error))")
            autoSyncStatus.failureDetail = describe(error)
            continueAfterScheduledSync()
            return
        }
        let asked = syncTargets  // what a retry keeps to
        statementsAccountID = nil
        postboxConnectionID = nil
        clearScalableJustApplied()
        // syncAccountID stays: the prompts below keep to the account
        syncingConnectionIDBeforeError = syncingConnectionID
        endFetchPrompt()
        activeSession = nil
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
            let alternatives = productIDAlternatives(for: conn, error: error, secret: nil, targets: SyncTargets())
            syncRunActions[conn.id] = alternatives.isEmpty ? nil : alternatives
            syncNextInQueue()
            return
        }
        // A prompt (browser login, setup form, retry with GiroCrab's registration) keeps
        // the batch: done, it syncs this login and goes on; cancelled, it skips it.
        if let ce = error as? CoreError, case .BrowserLoginRequired(let m) = ce,
           let conn = connections.first(where: { $0.id == syncingConnectionIDBeforeError }) {
            // A portal window fetches the whole login. Trade Republic's only brings a new session: the
            // fetch after it keeps to the account (#4497).
            guard strictAccountSyncConnectionID != conn.id || conn.connector == .tradeRepublic else {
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
                requestSync(conn, by: .app, targets: asked)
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
                guard let self else { return }
                guard let c = self.connections.first(where: { $0.id == conn.id }) else { return self.resumeAfterScheduledSync() }
                self.requestSync(c, by: .app, targets: asked)
            }
            errorAlternatives = productIDAlternatives(for: conn, error: error, secret: retrySecret, targets: asked)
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
        reason == skippedByUser || reason == syncRunCancelled || reason == browserClosed || reason == skippedByOrder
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
        var run = SyncRun(logins: logins.map { ($0.id, $0.displayName) }, vaultRevision: vaultRevision)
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
