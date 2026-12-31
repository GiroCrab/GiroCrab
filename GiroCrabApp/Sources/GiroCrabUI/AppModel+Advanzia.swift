import Foundation
import GiroCrabCore

extension AppModel {
    nonisolated static func refreshableAdvanziaCard(_ accountID: Int64, connectionID: Int64, in accounts: [Account]) -> Bool {
        let connected = accounts.filter { $0.connectionId == connectionID }
        guard connected.count == 1, let card = connected.first else { return false }
        return card.id == accountID && card.kind == .creditCard && !card.isArchived && !card.accessRevoked
    }

    func startAdvanzia(_ connection: BankConnection, by origin: FetchOrigin, password: String? = nil, statementAccount: Int64? = nil,
                       months: UInt8 = 0, refreshAccountID: Int64? = nil) {
        guard !isDemo, !Self.isMagicDemoLogin(connection.loginName), let pin = pinVault() else {
            if Self.isMagicDemoLogin(connection.loginName) { requestSync(connection, by: origin) }
            return
        }
        if refusesFetch(connection) { return }
        if origin == .user { stoppedFetch = nil }
        if let running = advanziaWorkflow {
            if running.connection.id == connection.id && password == nil {
                running.showPrompt = true
                return
            }
            running.cancel()
        }
        let flow = AdvanziaWorkflow(connection: connection, model: self, pin: pin, password: password,
            statementAccount: statementAccount, months: months, refreshAccountID: refreshAccountID)
        advanziaWorkflow = flow
        if !showAddBank { flow.start() }
    }

    /// False during an order, and says so.
    func canRunAdvanzia(_ connection: BankConnection) -> Bool { !refusesFetch(connection) }
    /// Why no Advanzia fetch can go on right now.
    var advanziaRefusal: String? { orderUsesBankDialog ? Self.skippedByOrder : nil }

    /// Imports affect counters, the selected ledger and the dashboard. Keep the
    /// bulk queries off the main actor and bind every refresh to the imported vault.
    func advanziaDidImport(pin: VaultPin) async {
        await pin.checkpoint()
        guard isCurrent(pin), !Task.isCancelled else { return }
        let groupsVersion = accountGroupsVersion
        do {
            let metadata = try await pin.run { v in
                let connections = try v.listBankConnections()
                let keys = try connections.map { ($0.id, try v.connectionKey(connectionId: $0.id)) }
                return (try v.listAccountGroups(), try v.listUserGroups(), connections, keys, try v.listTags())
            }
            guard isCurrent(pin), !Task.isCancelled else { return }
            endSelectionLoad()
            let edited = categoryRefreshTask != nil
            categoryRefreshTask?.cancel()
            categoryRefreshTask = nil // a cancelled one does not clear itself
            if !edited, accountGroupsVersion == groupsVersion {
                applyAccountGroups(metadata.0, metadata.1)
                connections = metadata.2
                connectionKeys = Dictionary(uniqueKeysWithValues: metadata.3)
            } else {
                reloadAccounts() // a booking changed meanwhile: the balances read above may be older
            }
            tags = metadata.4
            refreshSelectedBookingHistory()
            refreshSidebarCounts()
            startSelectionLoad()
            loadDashboard()
        } catch {
            guard isCurrent(pin), !Task.isCancelled else { return }
            errorMessage = String(localized: "Daten gespeichert. Die Anzeige konnte nicht aktualisiert werden; bitte den Tresor erneut öffnen.")
        }
    }
}

extension AppModel {
    /// After a password was written under `profile`: false when its login was deleted
    /// meanwhile (another device). The password goes again then with the clean-up of deleted
    /// logins, which has it on its list: now or, if that fails, the next time. Throws when the
    /// vault cannot tell: the password stays then, and the caller reports the failed save.
    func keepsAdvanziaPassword(
        profile: String, pin: VaultPin, keychain: AdvanziaKeychainClient,
        removeStore: @escaping @MainActor (UUID) async -> Bool = { await removePortalDataStore($0) }
    ) async throws -> Bool {
        // Tasks of their own: closing the form cancels the save, not the check and the clean-up.
        let orphaned = try await Task { try await pin.run { try $0.advanziaPasswordWritten(profileId: profile) } }.value
        guard orphaned else { return true }
        let tools = PortalCleanupTools(keychain: keychain, removeStore: removeStore)
        await Task { await removeDeletedPortalStores(using: tools) }.value
        return false
    }

    func advanziaSettingsDidSave(pin: VaultPin) async {
        await pin.checkpoint()
        let groupsVersion = accountGroupsVersion
        do {
            let metadata = try await pin.run { v in
                (try v.listAccountGroups(), try v.listUserGroups(), try v.listBankConnections())
            }
            guard isCurrent(pin), !Task.isCancelled else { return }
            if accountGroupsVersion == groupsVersion {
                applyAccountGroups(metadata.0, metadata.1)
                connections = metadata.2
            } else {
                reloadAccounts() // as in `advanziaDidImport`
            }
        } catch {
            guard isCurrent(pin) else { return }
            errorMessage = String(localized: "Daten gespeichert. Die Anzeige konnte nicht aktualisiert werden; bitte den Tresor erneut öffnen.")
        }
    }
}
