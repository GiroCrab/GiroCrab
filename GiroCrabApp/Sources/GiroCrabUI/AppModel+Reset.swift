import Foundation

/// „App zurücksetzen“ (GitHub #241): deletes the vault, its key, settings and
/// caches and starts over at the welcome screen (the demo vault).
extension AppModel {
    /// Neither a reset is running nor something that opens the vault.
    var canResetApp: Bool { !isResettingApp && vaultState != .unlocking && !isOpeningOwnVault }

    /// Asks the device owner, then deletes everything `VaultResources` lists.
    /// Failures are reported as a toast; a cancelled prompt does nothing.
    func resetApp(resources: VaultResources? = nil, authenticate: Bool = true) async {
        // while the vault is being opened it would be there again after the reset
        guard canResetApp else { return }
        isResettingApp = true
        defer { isResettingApp = false }
        cancelKeyAdoption()  // it would open the vault and store its key again
        if authenticate {
            do {
                try await VaultKeyManager.shared.authenticateOwner(
                    reason: String(localized: "GiroCrab zurücksetzen und alle Daten löschen"))
            } catch VaultKeyManager.KeyError.cancelled {
                return
            } catch {
                toast = error.localizedDescription
                return
            }
        }
        releaseVaultState()
        // the file of a vault locked just before may still be written
        await waitForBackupWork(patience: .zero)
        // a dropped key paste may still create the file or store its key
        while keyAdoptionsRunning > 0 { try? await Task.sleep(for: .milliseconds(10)) }
        pendingOwnVaultAction = nil  // asked for during the wait
        dropForms()
        keySharingNotice = nil
        allAccountsCollapsed = false
        expandedCategories = []
        let logProblem: String?
        do {
            logProblem = try AppReset.perform(resources ?? .current())
        } catch {
            toast = String(localized: "Zurücksetzen fehlgeschlagen: \(error.localizedDescription)")
            vaultState = Self.vaultMayHoldRealData ? .locked : .starting
            if vaultState == .starting { restartAfterReset() }
            return
        }
        vaultKeyChanged()
        // A queued re-setup notice belongs to the vault just deleted; a later
        // fresh vault must not show it as if a backup had been restored into it.
        pendingRestoreNotices = [:]
        #if os(macOS)
        if !VaultKeyManager.isThrowAwayRun { ViewSets().startSimple() }
        prepareViewSets()
        #endif
        demoDismissedLock = false
        lockPreview = false
        restartAfterReset()
        showToast([String(localized: "GiroCrab wurde zurückgesetzt"), logProblem]
            .compactMap { $0 }.joined(separator: "\n"))
    }

    private func restartAfterReset() {
        vaultState = .starting
        bootstrapped = false
        bootstrap()
    }
}
