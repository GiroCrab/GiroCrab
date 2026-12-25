import Foundation
import SwiftUI
import GiroCrabCore

extension AppModel {
    /// Mirrors the core's FinTS registration choice. New users start with GiroCrab's
    /// registration; users who already entered their own are asked once.
    func reloadProductIDState(_ vault: Vault) {
        var mode = (try? vault.fintsProductIdMode()) ?? ""
        if fintsBuiltinAvailable, mode != "builtin", !isDemo {
            try? vault.setFintsProductIdMode(mode: "builtin")
            mode = "builtin"
        }
        fintsProductIDMode = mode
        fintsProductIDSource = (try? vault.fintsProductIdSource()) ?? ""
        offerProductIDChoice = false
    }

    /// Stores the choice. The user's own ID always stays in the vault.
    func setFintsProductIDMode(_ mode: String) {
        guard let vault else { return }
        runCore { try vault.setFintsProductIdMode(mode: mode) }
        offerProductIDChoice = false
        reloadSettings()
    }

    func saveSetting(_ key: String, _ value: String) {
        guard let vault else { return }
        runCore { try vault.setSetting(key: key, value: value) }
        reloadSettings()
        enableBankingSettingSaved(key)
    }

    /// Same as `saveSetting`, but the write and the list reload run off the main
    /// thread (they hold the vault mutex). For edits made in the Settings window,
    /// where nothing right after depends on the value being stored; flows that
    /// continue with the vault straight away (add-bank, import) keep `saveSetting`.
    func saveSettingInBackground(_ key: String, _ value: String) {
        guard let vault else { return }
        let previous = settingsWriteTask
        settingsWriteTask = Task { @MainActor [weak self] in
            await previous?.value
            do {
                let result: SettingsSnapshot = try await Self.offMain { () throws -> SettingsSnapshot in
                    try vault.setSetting(key: key, value: value)
                    let entries = try vault.listSettings()
                    let provider = try vault.onlineLogoProvider()
                    let recognition = try vault.merchantRecognitionEnabled()
                    return SettingsSnapshot(entries: entries, logoProvider: provider, merchantRecognition: recognition)
                }
                // The vault may have been switched or locked meanwhile.
                guard let self, self.vault === vault else { return }
                self.settings = result.entries
                self.logoProvider = result.logoProvider
                self.merchantRecognitionEnabled = result.merchantRecognition
                self.reloadProductIDState(vault)
                self.enableBankingSettingSaved(key)
            } catch {
                guard let self else { return }
                self.errorMessage = describe(error)
            }
        }
    }

    private struct SettingsSnapshot: Sendable {
        let entries: [SettingEntry]
        let logoProvider: String
        let merchantRecognition: Bool
    }

    /// Adds a bank login. While demo data is shown, the login goes into the
    /// personal vault (switching to it), then setup / PIN entry starts.
    func addConnection(_ kind: ConnectorKind, login: String) {
        // taken now: adding may wait for the policy or an unlock, after the assistant closed
        let history = newLoginHistory
        withFreshBankingPolicy { [self] in
            guard Self.isMagicDemoLogin(login) || bankingAllowsAdding(bankingGate(forNew: kind)) else { return }
            addConnectionChecked(kind, login: login, history: history)
        }
    }

    private func addConnectionChecked(_ kind: ConnectorKind, login: String, history: String?) {
        // also while demo data is shown: the login goes into the personal vault (only a magic
        // demo login is a demo connection)
        if kind == .bitcoinCore, !Self.isMagicDemoLogin(login) {
            addBitcoinCore(login: login, history: history)
            return
        }
        addConnectionStored(kind, login: login, history: history)
    }

    /// Bitcoin Core: stored only once the node answers (RPC server on, `.cookie` found, wallet
    /// there); otherwise its error says what is missing and nothing is added. The data
    /// directory Bitcoin-Qt uses is taken over when none is set. Runs in the personal vault, so
    /// the check uses its settings and the detected directory is saved there, not in the demo.
    private func addBitcoinCore(login: String, history: String?) {
        runInOwnVault { [self] in checkAndAddBitcoinCore(login: login, history: history) }
    }

    /// Adds only when, after the check, the same vault is open and the datadir and RPC URL are
    /// still the checked ones; otherwise nothing is written and the user adds it again.
    private func checkAndAddBitcoinCore(login: String, history: String?) {
        guard let pin = pinVault() else { return }
        let storedDatadir = settingEntry(BitcoinCoreDatadir.key)?.value ?? ""
        let rpcURL = settingEntry("bitcoin_core.rpc_url")?.value ?? ""
        let detected = storedDatadir.isEmpty ? BitcoinCoreDatadir.detected() : nil
        let datadir = storedDatadir.isEmpty ? detected ?? "" : storedDatadir
        Task { @MainActor [weak self] in
            let checkError: Error?
            do {
                _ = try await checkBitcoinCore(datadir: datadir, rpcUrl: rpcURL, wallet: login)
                checkError = nil
            } catch {
                checkError = error
            }
            guard let self else { return }
            // also before a node error: one about values no longer set would mislead
            guard isCurrent(pin),
                  (settingEntry(BitcoinCoreDatadir.key)?.value ?? "") == storedDatadir,
                  (settingEntry("bitcoin_core.rpc_url")?.value ?? "") == rpcURL else {
                showError(String(localized: "Bitcoin Core nicht hinzugefügt"),
                          String(localized: "Tresor oder Einstellungen haben sich während der Prüfung geändert. Bitte füge Bitcoin Core noch einmal hinzu."))
                return
            }
            if let checkError {
                showError(String(localized: "Bitcoin Core nicht erreichbar"), describe(checkError))
                return
            }
            if let detected { saveSetting(BitcoinCoreDatadir.key, detected) }
            addConnectionStored(.bitcoinCore, login: login, history: history)
        }
    }

    /// `history`: period of the first fetch chosen in "Bank hinzufügen" (nil = the setting).
    private func addConnectionStored(_ kind: ConnectorKind, login: String, history: String? = nil) {
        runInOwnVault(allowDemo: Self.isMagicDemoLogin(login)) { [self] in
            guard let vault else { return }
            var newID: Int64?
            runCore {
                let id = try vault.addBankConnection(connector: kind, displayName: "", loginName: login)
                try Self.requestNewLoginHistory(history, for: id, in: vault)
                newID = id
            }
            reloadAccounts()
            if let id = newID, let conn = connections.first(where: { $0.id == id }) {
                toast = String(localized: "\(conn.displayName) hinzugefügt")
                requestSync(conn)
            }
        }
    }

    /// Adds a login at any FinTS 3.0 bank (BLZ + https URL), then starts setup / PIN entry.
    func addFinTsConnection(name: String, blz: String, url: String, login: String, tanMedium: String = "") {
        let history = newLoginHistory
        withFreshBankingPolicy { [self] in
            guard Self.isMagicDemoLogin(login) || bankingAllowsAdding(bankingGate(forNewFinTS: blz)) else { return }
            addFinTsConnectionChecked(name: name, blz: blz, url: url, login: login, tanMedium: tanMedium, history: history)
        }
    }

    private func addFinTsConnectionChecked(name: String, blz: String, url: String, login: String, tanMedium: String, history: String?) {
        runInOwnVault(allowDemo: Self.isMagicDemoLogin(login)) { [self] in
            guard let vault else { return }
            var newID: Int64?
            runCore {
                let id = try vault.addFintsConnection(blz: blz, url: url, displayName: name, loginName: login, tanMedium: tanMedium)
                try Self.requestNewLoginHistory(history, for: id, in: vault)
                newID = id
            }
            reloadSettings()
            reloadAccounts()
            if let id = newID, let conn = connections.first(where: { $0.id == id }) {
                toast = String(localized: "\(conn.displayName) hinzugefügt")
                requestSync(conn)
            }
        }
    }

    func beginPsd2Enrollment(bank: BankSearchResult, label: String, applicationID: String?, pem: String?) async throws -> (VaultPin, EnableBankingEnrollment) {
        guard !demoActive, let pin = pinVault() else {
            throw CoreError.InvalidInput(message: String(localized: "Öffnen Sie Ihren eigenen Tresor, um einen PSD2-Bankzugang einzurichten."))
        }
        let historyRange = newLoginHistory.map { HistoryRange(setting: $0) }
        if bankingPolicy.isEnabled { await bankingPolicy.refresh() }
        try Task.checkCancellation()
        guard isCurrent(pin) else { throw CoreError.SessionClosed }
        let pending = try await pin.runAsync {
            try await $0.beginEnableBankingEnrollment(
                aspsp: bank.aspsp, country: bank.country, displayName: bank.name, label: label,
                applicationId: applicationID, privateKeyPem: pem, historyRange: historyRange)
        }
        return (pin, pending)
    }

    func finishAddingPsd2Connection(_ id: Int64) {
        let hadDefaultKey = settingEntry("enablebanking.private_key_pem")?.hasValue == true
        reloadSettings()
        if !hadDefaultKey { enableBankingSettingSaved("enablebanking.private_key_pem") }
        reloadAccounts()
        if let connection = connections.first(where: { $0.id == id }) {
            syncEnableBankingLogins(.force(id))
            requestSync(connection)
        }
    }

    func trackPsd2Enrollment(_ enrollment: EnableBankingEnrollment) {
        cancelPsd2Enrollment()
        pendingPsd2Enrollment = enrollment
    }

    func cancelPsd2Enrollment(_ enrollment: EnableBankingEnrollment? = nil) {
        if let enrollment, pendingPsd2Enrollment !== enrollment { return }
        pendingPsd2Enrollment?.cancel()
        pendingPsd2Enrollment = nil
    }

    /// Adds a login at a bank reached via Enable Banking (PSD2), then starts the
    /// setup (Enable Banking credentials, if missing) and the consent redirect.
    func addEnableBankingConnection(aspsp: String, country: String, name: String, label: String) {
        let history = newLoginHistory
        withFreshBankingPolicy { [self] in
            guard Self.isMagicDemoLogin(label) || bankingAllowsAdding(bankingGate(forNew: .enableBanking)) else { return }
            addEnableBankingConnectionChecked(aspsp: aspsp, country: country, name: name, label: label, history: history)
        }
    }

    private func addEnableBankingConnectionChecked(aspsp: String, country: String, name: String, label: String, history: String?) {
        runInOwnVault(allowDemo: Self.isMagicDemoLogin(label)) { [self] in
            guard let vault else { return }
            var newID: Int64?
            runCore {
                let id = try vault.addEnableBankingConnection(aspsp: aspsp, country: country, displayName: name, loginName: label)
                try Self.requestNewLoginHistory(history, for: id, in: vault)
                newID = id
            }
            reloadAccounts()
            if let id = newID, let conn = connections.first(where: { $0.id == id }) {
                toast = String(localized: "\(conn.displayName) hinzugefügt")
                requestSync(conn)
            }
        }
    }

    /// Loads the live ASPSP list when the user's Enable Banking credentials are set.
    func loadLivePsd2Banks() {
        guard let vault, livePsd2Banks.isEmpty, !isDemo,
              settingEntry("enablebanking.application_id")?.hasValue == true,
              settingEntry("enablebanking.private_key_pem")?.hasValue == true else { return }
        Task { [weak self] in
            let list = (try? await vault.listEnableBankingAspsps(country: "")) ?? []
            await MainActor.run { self?.livePsd2Banks = list }
        }
    }

    /// Setting keys a bank still needs (FinTS product ID, API keys …).
    func missingSettings(for connection: BankConnection) -> [String] {
        if Self.isMagicDemoLogin(connection.loginName) { return [] }
        guard let d = bankCatalog().first(where: { $0.kind == connection.connector }) else { return [] }
        if connection.connector == .payPal {
            // this login's own credentials, else the default ones (#1846), as the core reads them
            let creds = payPalCredentials(connection.id)
            let has = { (key: String) in !(creds[key] ?? "").trimmingCharacters(in: .whitespaces).isEmpty }
            if Self.payPalSignatureKeys.contains(where: has) { return Self.payPalSignatureKeys.filter { !has($0) } }
            return userRequiredKeys(for: d).filter { key in
                Self.payPalCredentialKeys.contains(key) ? !has(key) : !(settingEntry(key)?.hasValue ?? false)
            }
        }
        return userRequiredKeys(for: d).filter { key in !(settingEntry(key)?.hasValue ?? false) }
    }

    /// REST app and API signature of PayPal: stored per login (`<key>.conn.<id>`, #1846), the
    /// global keys are the default for logins without their own.
    nonisolated static let payPalCredentialKeys = ["paypal.client_id", "paypal.client_secret"] + payPalSignatureKeys

    nonisolated static func payPalOwnKey(_ key: String, _ connectionID: Int64) -> String { "\(key).conn.\(connectionID)" }

    /// The PayPal credentials a login fetches with: its own set if it has one, else the default
    /// set (same rule as the core's `paypal_logins::overlay`).
    func payPalCredentials(_ connectionID: Int64) -> [String: String] {
        let own = Dictionary(uniqueKeysWithValues: Self.payPalCredentialKeys.map {
            ($0, revealSetting(Self.payPalOwnKey($0, connectionID)))
        })
        if own.values.contains(where: { !$0.trimmingCharacters(in: .whitespaces).isEmpty }) { return own }
        return Dictionary(uniqueKeysWithValues: Self.payPalCredentialKeys.map {
            ($0, settingEntry($0)?.hasValue == true ? revealSetting($0) : "")
        })
    }

    /// Before the default credentials change for a new PayPal login: every PayPal login still
    /// fetching with the default keeps it as its own set, so the new one does not move it.
    func keepPayPalCredentialsOfExistingLogins() {
        for c in connections where c.connector == .payPal {
            let ownSet = Self.payPalCredentialKeys.contains {
                !revealSetting(Self.payPalOwnKey($0, c.id)).trimmingCharacters(in: .whitespaces).isEmpty
            }
            if !ownSet { savePayPalCredentials(payPalCredentials(c.id), for: c.id) }
        }
    }

    /// Stores the login's own PayPal credentials (all of them, so the set is complete); the
    /// default and the other logins stay as they are.
    func savePayPalCredentials(_ values: [String: String], for connectionID: Int64) {
        for key in Self.payPalCredentialKeys {
            saveSetting(Self.payPalOwnKey(key, connectionID), (values[key] ?? "").trimmingCharacters(in: .whitespaces))
        }
    }

    /// PayPal via API signature (classic NVP API, #752): all three are required.
    nonisolated static let payPalSignatureKeys = ["paypal.api_username", "paypal.api_password", "paypal.api_signature"]

    /// One of the API signature fields is filled in: PayPal is set up that way, not via a REST app.
    var payPalUsesSignature: Bool {
        Self.payPalSignatureKeys.contains { settingEntry($0)?.hasValue == true }
    }

    /// The API signature fields still empty (none: complete).
    var missingPayPalSignatureKeys: [String] {
        Self.payPalSignatureKeys.filter { !(settingEntry($0)?.hasValue ?? false) }
    }

    /// A setting to enter masked: the core's flag, else guessed from the key (not loaded yet).
    nonisolated static func isSecretSetting(_ key: String, _ entry: SettingEntry?) -> Bool {
        entry?.isSecret ?? (key.contains("secret") || key.hasSuffix("password") || key.hasSuffix("signature"))
    }

    /// Settings the core lists as required that are only an optional override for the user.
    /// A custom FinTS product ID is one: GiroCrab ships its own, and a value entered once is a
    /// global setting that covers every bank.
    nonisolated static let optionalSettingKeys: Set<String> = ["fints.product_id"]

    /// The ONLY place that turns `requiredSettings` into what the user must provide
    /// (`scripts/lint-required-settings.sh`). Add-bank forms, the assistant and setup use it.
    nonisolated static func userRequiredKeys(_ requiredSettings: [String]) -> [String] {
        requiredSettings.filter { !optionalSettingKeys.contains($0) }
    }

    /// The core's `MissingSetting` for a key that is only an optional override.
    nonisolated static func isMissingProductID(_ error: Error) -> Bool {
        guard let ce = error as? CoreError, case .MissingSetting(let key) = ce else { return false }
        return optionalSettingKeys.contains(key)
    }

    func userRequiredKeys(for descriptor: BankDescriptor) -> [String] {
        Self.userRequiredKeys(descriptor.requiredSettings)
    }

    /// The core could not resolve a FinTS registration (no embedded ID and no own one).
    /// Never a setup form: with an embedded ID the mode returns to `builtin` and the caller
    /// retries once; otherwise the user is offered the own-ID alternative in an alert.
    /// Returns true when a retry should follow.
    func recoverFromMissingProductID(_ vault: Vault) -> Bool {
        guard fintsBuiltinAvailable, fintsProductIDMode != "builtin" else { return false }
        try? vault.setFintsProductIdMode(mode: "builtin")
        reloadProductIDState(vault)
        return true
    }

    /// "Mit … erneut versuchen" after a bank rejected the FinTS registration in use.
    /// The bank refused the FinTS product registration (9078, or 9010 as some banks answer).
    /// The core reports the FIRST code of the reply (often 9050 "Nachricht enthält Fehler"),
    /// so 9078/9010 are also looked for in the joined message.
    nonisolated static func isProductIDRejection(_ error: Error) -> Bool {
        guard let ce = error as? CoreError, case .Bank(let code, let message) = ce else { return false }
        let codes = ["9010", "9078"]
        return codes.contains(code) || codes.contains { message.contains($0) }
    }

    func productIDAlternatives(for conn: BankConnection, error: Error, secret: String?) -> [(title: String, action: @MainActor () -> Void)] {
        guard Self.isProductIDRejection(error),
              bankCatalog().first(where: { $0.kind == conn.connector })?.requiredSettings.contains("fints.product_id") == true
        else { return [] }
        let hasOwn = settingEntry("fints.product_id")?.hasValue == true
        var out: [(title: String, action: @MainActor () -> Void)] = []
        switch fintsProductIDSource {
        case "builtin":
            // GiroCrab's registration was refused: the own one goes into Settings (no extra
            // field here), then the account is fetched again by hand.
            out.append((hasOwn ? String(localized: "Eigene Registrierung ersetzen …") : String(localized: "Eigene Registrierung eintragen …"),
                        { [weak self] in self?.enterOwnProductID() }))
        case "own":
            // The own registration is wrong: replace it, or use GiroCrab's instead.
            out.append((String(localized: "Eigene Registrierung ersetzen …"), { [weak self] in self?.enterOwnProductID() }))
            if fintsBuiltinAvailable {
                out.append((String(localized: "Mit GiroCrab-Registrierung erneut versuchen"), { [weak self] in
                    self?.setFintsProductIDMode("builtin")
                    guard let self, let c = self.connections.first(where: { $0.id == conn.id }) else { return }
                    // Same login and PIN as the failed attempt: only the registration changes.
                    if let secret, !secret.isEmpty, self.bankingGate(for: c) == nil {
                        self.startSync(c, secret: secret)
                    } else {
                        self.requestSync(c)
                    }
                }))
            }
        default: break
        }
        return out
    }

    /// After a rejected registration: switch to the own one, open Settings › Banks (FinTS registration)
    /// and put the cursor into its field (no extra field in the alert).
    func enterOwnProductID() {
        // Off to Settings: a waiting "Alle abrufen" ends here instead of stalling (#1041);
        // the login is fetched again by hand once the registration is in.
        resetSyncBatch()
        // Mode `own` only once an ID is stored (`OwnProductIDField.commit`), or an existing one is replaced:
        // an empty field must not leave the user in a mode without a registration.
        if settingEntry("fints.product_id")?.hasValue == true { setFintsProductIDMode("own") }
        focusOwnProductID = true
        openSettings(.banks)
    }

    func settingEntry(_ key: String) -> SettingEntry? { settings.first { $0.key == key } }

    /// Saves the setup form and continues with the sync.
    func completeSetup(_ request: SetupRequest, values: [String: String]) {
        let filled = values.filter { !$0.value.trimmingCharacters(in: .whitespaces).isEmpty }
        let payPal = request.connection.connector == .payPal
            ? filled.filter { Self.payPalCredentialKeys.contains($0.key) } : [:]
        if !payPal.isEmpty {
            // into the login's own set, completed from the set it fetches with (#1846)
            savePayPalCredentials(payPalCredentials(request.connection.id).merging(payPal) { $1 },
                                  for: request.connection.id)
        }
        for (k, v) in filled where payPal[k] == nil {
            saveSetting(k, v)
        }
        setupRequest = nil
        let still = missingSettings(for: request.connection)
        if still.isEmpty {
            requestSync(request.connection)
        } else {
            setupRequest = SetupRequest(connection: request.connection, keys: still)
        }
    }

    func holdings(for accountID: Int64) -> [Holding] {
        (try? vault?.listHoldings(accountId: accountID)) ?? []
    }

    /// Archives ("Das Konto wurde aufgelöst") or reactivates an account. Archived accounts keep
    /// everything, but are skipped by syncs and rule runs and leave the overall total.
    func setAccountArchived(_ account: Account, _ archived: Bool) {
        guard let vault else { return }
        runCore {
            try vault.setAccountArchived(accountId: account.id, archived: archived)
            toast = archived
                ? String(localized: "„\(account.name)“ archiviert")
                : String(localized: "„\(account.name)“ reaktiviert")
        }
        reloadAll()
    }

    /// Deletes one archived account incl. bookings/documents/holdings (and its connection if it was the last account).
    ///
    /// The core deletes only accounts that are saved as archived. `archiveFirst` (account settings, where the
    /// archive toggle may still be unsaved) archives and deletes in one go; the archive step does not show in
    /// the UI. If the delete fails afterwards, the account stays archived and the error is shown as usual.
    func deleteAccount(_ id: Int64, archiveFirst: Bool = false) {
        guard let vault else { return }
        var deleted = false
        runCore {
            if archiveFirst { try vault.setAccountArchived(accountId: id, archived: true) }
            try vault.deleteAccount(accountId: id)
            deleted = true
        }
        if deleted, sidebarSelection == .account(id) { sidebarSelection = .allAccounts }
        // the last account takes its login along, and with it the login's portal session (#3001)
        if deleted { Task { await removeDeletedPortalStores() } }
        reloadAll()
    }

    func removeConnection(_ id: Int64) {
        guard let vault else { return }
        if advanziaWorkflow?.connection.id == id { advanziaWorkflow?.cancel() }
        // Trade Republic: also drop the browser session (tr_session, tr_refresh, website data).
        if connections.first(where: { $0.id == id })?.connector == .tradeRepublic {
            Task { await WebLoginSheet.clearAllTradeRepublicWebData() }
        }
        let portal = portalSignedOut(byRemoving: id)
        var deleted = false
        runCore { try vault.deleteBankConnection(connectionId: id); deleted = true }
        // its own portal session (#3001): the core listed the store with the deletion
        if deleted { Task { await removeDeletedPortalStores() } }
        // a sign-in still open in the main window would write the session back
        if deleted, webLoginConnection?.id == id { webLoginConnection = nil }
        if deleted, let portal { Task { await clearPortalSession(portal) } }
        reloadAll()
    }

    /// The portal whose session in the shared browser store goes with login `id`: a portal
    /// with a sheet of its own keeps one there, until its last login is removed. None in
    /// the demo: that store is the user's own.
    func portalSignedOut(byRemoving id: Int64) -> ConnectorKind? {
        guard !isDemo, let kind = connections.first(where: { $0.id == id })?.connector, !kind.portalHosts.isEmpty,
              !connections.contains(where: { $0.id != id && $0.connector == kind }) else { return nil }
        return kind
    }

    // MARK: - Connection details

    func connectionStatus(_ id: Int64) -> ConnectionStatus? {
        try? vault?.connectionStatus(connectionId: id)
    }

    func exportConnectionCapabilities(_ id: Int64) -> String? {
        guard exportAllowed, let vault else { return nil }
        do {
            return try vault.exportConnectionCapabilities(connectionId: id)
        } catch {
            errorMessage = describe(error)
            return nil
        }
    }

    func connectionEditGuard(_ id: Int64) -> ConnectionEditGuard? {
        var snapshot: ConnectionEditGuard?
        runCore { snapshot = try vault?.connectionEditGuard(connectionId: id) }
        return snapshot
    }

    func updateConnectionWithSecret(_ id: Int64, name: String, login: String, expected: ConnectionEditGuard,
                                    secret: String?, history: String?) -> Bool {
        guard let vault else {
            errorMessage = String(localized: "Tresor gesperrt")
            return false
        }
        do {
            try vault.updateBankConnectionWithSecret(connectionId: id, displayName: name, loginName: login,
                                                     expected: expected, secret: secret, history: history)
            reloadAccounts()
            return true
        } catch {
            errorMessage = describe(error)
            return false
        }
    }

    func updateConnection(_ id: Int64, name: String, login: String) {
        guard let vault else { return }
        runCore { try vault.updateBankConnection(connectionId: id, displayName: name, loginName: login) }
        reloadAccounts()
    }

    /// comdirect: switches the login between FinTS and comdirect's own API,
    /// keeping accounts, categories and notes (see `Vault.switchComdirectAccess`).
    /// False when it did not run: the settings sheet then keeps its draft.
    @discardableResult
    func switchComdirectAccess(_ id: Int64) -> Bool {
        guard let vault else { return false }
        // A fetch still running the old way would store its result after the switch and
        // could clear the full fetch the switch asks for (#3252).
        guard syncingConnectionID == nil else {
            errorMessage = String(localized: "Während eines Abrufs lässt sich der Abrufweg nicht umstellen.")
            return false
        }
        runCore { _ = try vault.switchComdirectAccess(connectionId: id) }
        reloadAll()
        return true
    }

    /// Whether a portal supports storing its username and password in the vault.
    nonisolated static func supportsStoredPortalLogin(_ connector: ConnectorKind) -> Bool {
        [.americanExpress, .amazonVisa, .schwaebischHall, .airPlus].contains(connector)
    }

    /// Vault setting with the portal user name; the password is the login's PIN
    /// (`setConnectionPin`). `pin.` keys are stored as secrets.
    static func portalLoginKey(_ id: Int64) -> String { "pin.conn.\(id).login" }
    static func portalLoginAutofillDisabledKey(_ id: Int64) -> String { "portal.login.autofill.disabled.\(id)" }

    /// Amazon Visa's connection login is a card label, not a portal credential.
    /// Ignore legacy card labels written to the portal secret by older versions.
    static func amazonVisaPortalEmail(_ value: String) -> String? {
        let email = value.trimmingCharacters(in: .whitespacesAndNewlines)
        let parts = email.split(separator: "@", omittingEmptySubsequences: false)
        guard parts.count == 2, parts.allSatisfy({ !$0.isEmpty }),
              !email.contains(where: { $0.isWhitespace }) else { return nil }
        return email
    }

    /// Like the PIN write, report failure so autofill stays disabled until saved.
    func setPortalLoginUser(_ id: Int64, _ user: String) -> Bool {
        guard let vault else { return false }
        do {
            try vault.setSetting(key: Self.portalLoginKey(id), value: user)
            reloadSettings()
            return true
        } catch {
            errorMessage = describe(error)
            return false
        }
    }

    /// Stores or clears a connection PIN and reports whether the vault write succeeded.
    @discardableResult
    func setConnectionPin(_ id: Int64, _ pin: String?, expected: ConnectionEditGuard? = nil) -> Bool {
        guard let vault else {
            errorMessage = String(localized: "Tresor gesperrt")
            return false
        }
        do {
            if let expected {
                try vault.setConnectionPinForLogin(connectionId: id, expected: expected, pin: pin)
            } else {
                try vault.setConnectionPin(connectionId: id, pin: pin)
            }
            return true
        } catch {
            errorMessage = describe(error)
            return false
        }
    }

    func saveConnectionSecret(_ id: Int64, store: Bool, entered: String) -> Bool {
        if store && entered.isEmpty { return true }
        return setConnectionPin(id, store ? entered : nil)
    }

    func clearSession(_ id: Int64) {
        guard let vault else { return }
        runCore { try vault.clearConnectionSession(connectionId: id) }
        toast = String(localized: "Sitzung gelöscht")
    }

    /// Marks the just added login `id` for a full first fetch of the period chosen in
    /// "Bank hinzufügen" (#1043); nil leaves the default the core marked it with.
    nonisolated static func requestNewLoginHistory(_ setting: String?, for id: Int64, in vault: Vault) throws {
        guard let setting else { return }
        try vault.requestFullHistory(connectionId: id, range: HistoryRange(setting: setting))
    }

    /// Period of the full fetch pending for login `id` (`max` or days; "" = none, #1043).
    func pendingFullHistory(_ id: Int64) -> String {
        ((try? vault?.pendingFullHistory(connectionId: id)) ?? nil)?.setting ?? ""
    }

    /// Marks login `id` for a full fetch of `setting` at its next sync the user starts,
    /// or calls a pending one off (""). False when it was not stored (the error is shown).
    func setFullHistory(_ id: Int64, _ setting: String) -> Bool {
        guard let vault else { return false }
        do {
            if setting.isEmpty {
                try vault.cancelFullHistory(connectionId: id)
            } else {
                try vault.requestFullHistory(connectionId: id, range: HistoryRange(setting: setting))
            }
            return true
        } catch {
            errorMessage = describe(error)
            return false
        }
    }

    /// TAN methods the bank allowed FinTS login `id` at its last sync (#2047); empty before it.
    func finTsTanFunctions(_ id: Int64) -> [FinTsTanFunction] {
        (try? vault?.fintsTanFunctions(connectionId: id)) ?? []
    }

    static func finTsTanChoiceKey(_ id: Int64) -> String { "fints.tan_function.\(id)" }

    /// The TAN method chosen for FinTS login `id` among `offered`, "" = automatic: also when the
    /// bank no longer offers the stored one, as the core then picks automatically (#2047).
    func finTsTanChoice(_ id: Int64, offered: [FinTsTanFunction]) -> String {
        let chosen = revealSetting(Self.finTsTanChoiceKey(id))
        return offered.contains { $0.code == chosen } ? chosen : ""
    }

    /// Stores the TAN method for FinTS login `id` ("" = automatic). False when it was not
    /// stored (the error is shown).
    func setFinTsTanChoice(_ id: Int64, _ code: String) -> Bool {
        guard let vault else { return false }
        do {
            try vault.setSetting(key: Self.finTsTanChoiceKey(id), value: code)
            return true
        } catch {
            errorMessage = describe(error)
            return false
        }
    }

    /// The connection's bank delivers documents (the switch is offered only then).
    func documentsFetchSupported(_ id: Int64) -> Bool {
        (try? vault?.documentsFetchSupported(connectionId: id)) ?? false
    }

    /// Syncs of this connection fetch documents (default on).
    func documentsFetchEnabled(_ id: Int64) -> Bool {
        (try? vault?.documentsFetchEnabled(connectionId: id)) ?? true
    }

    /// Sharinbox: syncs read the not yet allotted share rights (default on).
    func sharinboxRightsEnabled(_ id: Int64) -> Bool {
        (try? vault?.sharinboxRightsEnabled(connectionId: id)) ?? true
    }

    /// Off removes the position of the rights at once; on adds it with the next fetch.
    func setSharinboxRights(_ id: Int64, _ on: Bool) {
        guard let vault else { return }
        runCore { try vault.setSharinboxRights(connectionId: id, enabled: on) }
        reloadAll()
    }

    func setDocumentsFetch(_ id: Int64, _ on: Bool) {
        guard let vault else { return }
        runCore { try vault.setDocumentsFetch(connectionId: id, enabled: on) }
        refreshDocumentsOff()
    }

    /// Reads the retrieval switch of every connection once (not from a view body): on a change of the
    /// connections and of the switch.
    func refreshDocumentsOff() {
        documentsOffConnectionIDs = Set(connections.filter {
            documentsFetchSupported($0.id) && !documentsFetchEnabled($0.id)
        }.map(\.id))
    }

    /// Trade Republic: restarts the history in the next sync. Synchronous (a few settings rows): a sync
    /// started right after must read the cleared state, or it writes the old cursors back (#1660).
    func resetTradeRepublicHistory(_ id: Int64) {
        guard syncingConnectionID == nil, let vault else { return }
        do {
            try vault.resetTradeRepublicHistory(connectionId: id)
            let message = String(localized: "Historie wird neu aufgebaut")
            historyIncomplete[id] = HistoryProgress(remaining: 0, total: 0)
            toast = message
            logSync(connectionID: id, source: .manual, outcome: .ok, message: message)
        } catch {
            let message = describe(error)
            toast = message
            logSync(connectionID: id, source: .manual, outcome: .error, message: message)
        }
    }

    func revealSetting(_ key: String) -> String {
        ((try? vault?.getSetting(key: key)) ?? nil) ?? ""
    }

    /// Cookies from the in-app browser login -> vault -> sync without 2FA.
    func applyBrowserSession(_ connection: BankConnection, cookies: String) {
        guard let vault else { return }
        webLoginConnection = nil
        do {
            try vault.setConnectionSession(connectionId: connection.id, cookies: cookies)
            toast = String(localized: "Trade-Republic-Sitzung übernommen")
            startSync(connection, secret: "")
        } catch {
            if syncRunActive {
                // like any sync error in "Alle abrufen": its row tells it, the run goes on
                finishSync(error: error)
                return
            }
            resetSyncBatch()   // like any sync error: ends a single sync's batch state
            showError(String(localized: "Anmeldung konnte nicht übernommen werden"), describe(error))
        }
    }
}
