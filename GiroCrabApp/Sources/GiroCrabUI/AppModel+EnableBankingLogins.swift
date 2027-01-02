import Foundation
import GiroCrabCore

// MARK: Enable Banking application per bank login via iCloud Keychain (#962)

extension AppModel {
    /// What to do with the logins' assignments.
    enum EnableBankingLoginShare {
        /// The vault opened: take over what other devices changed, share what changed here.
        case open
        /// Something was saved here: only share, never take over (the store still holds the old state).
        case shareOnly
        /// Enrollment finished. Its initial choice must not override a newer re-add.
        case enrolled(Int64)
        /// The user saved this login's application: share it even over a change from another device.
        case force(Int64)
    }

    /// Same condition as the default application (`sharesEnableBankingKey`).
    var sharesEnableBankingLogins: Bool {
        VaultKeyManager.shared.syncViaICloudKeychain && !VaultKeyManager.keychainBypassed && !demoActive && vault != nil
    }

    /// Reconciles the logins' applications with the store. Runs after the
    /// default application was reconciled: taking over a new default pins the
    /// logins to the old one first (`pin_default_app`), and that is what gets shared.
    ///
    /// One sync at a time, from loading the store to marking what was shared:
    /// an older snapshot must never be applied over a newer sync's result.
    func syncEnableBankingLogins(_ mode: EnableBankingLoginShare) {
        guard sharesEnableBankingLogins, let vault else { return }
        let store = enableBankingLoginStore
        let previous = enableBankingLoginTask
        // the keychain query can block (iCloud Keychain): never on the main thread
        enableBankingLoginTask = Task { [weak self] in
            await previous?.value
            // Catch up after a deletion, including one merged just before the vault was locked.
            if case .open = mode { await self?.removeForgottenEnableBankingLogins(vault: vault) }
            let loaded = await Task.detached(priority: .utility) { () -> ([String: EnableBankingLoginEntry], [String: EnableBankingApp])? in
                // a failed read is no empty store: uploading over it could replace another device's choice
                guard let logins = store.loadLogins() else { return nil }
                var apps: [String: EnableBankingApp] = [:]
                for id in Set(logins.values.map(\.applicationID)) where !id.isEmpty {
                    if let app = store.loadApp(id: id), app.isComplete { apps[id] = app }
                }
                return (logins, apps)
            }.value
            guard let (stored, apps) = loaded, !Task.isCancelled,
                  let self, self.vault === vault, self.sharesEnableBankingLogins else { return }
            await self.applyEnableBankingLogins(mode, stored: stored, apps: apps, vault: vault)
        }
    }

    private func applyEnableBankingLogins(_ mode: EnableBankingLoginShare, stored: [String: EnableBankingLoginEntry],
                                          apps: [String: EnableBankingApp], vault: Vault) async {
        guard let logins = try? vault.listEnableBankingLogins() else { return }
        // marked as shared only once the store has them (see `markUploadedEnableBankingLogins`)
        var uploads: [(login: EnableBankingLoginApp, entry: EnableBankingLoginEntry, key: EnableBankingApp?)] = []
        var assigned: [(bank: String, applicationID: String)] = []
        var conflicts: [String] = []
        // every login agrees with the store afterwards: only then may anything be removed from it
        var complete = true
        for login in logins {
            let entry = stored[login.syncKey]
            func shared(_ app: String) -> EnableBankingLoginEntry {
                .sharing(app, createdMs: login.createdMs, previousDeletedMs: login.previousDeletedMs, replacing: entry)
            }
            let refreshStamp = shared(login.applicationId).attribute != entry?.attribute
            let predatesDeletion = entry?.previousDeletedMs.map { login.createdMs <= $0 } ?? false
            let forced: Bool
            switch mode {
            case .force(let id): forced = id == login.connectionId
            case .enrolled(let id): forced = id == login.connectionId && !predatesDeletion
            case .open, .shareOnly: forced = false
            }
            var adopting = false
            if case .open = mode { adopting = true }
            var raw = EnableBankingLoginSync.reconcile(here: login.applicationId, synced: login.syncedApplicationId,
                                                       store: entry?.applicationID)
            // This may be a stale copy or an independent vault that never
            // merges. Never write back automatically across a peer's deletion.
            // A different choice needs an explicit save for this login.
            if predatesDeletion, let entry {
                // Matching assignments can still repair a missing key below.
                raw = entry.applicationID == login.applicationId ? .none : .conflict
            }
            // Do not silently adopt a former login's application into its replacement.
            if let deleted = login.previousDeletedMs, let entry,
               entry.belongsToDeletedLogin(deletedMs: deleted), case .adopt = raw { raw = .conflict }
            // remembered so that saving the kept application again resolves it; also when
            // forced: it stays until its upload succeeded (`markUploadedEnableBankingLogins`),
            // so a failed upload can be retried by saving again
            if raw == .conflict {
                enableBankingLoginConflicts.insert(login.connectionId)
            } else {
                enableBankingLoginConflicts.remove(login.connectionId)
            }
            var action = EnableBankingLoginSync.filter(raw, here: login.applicationId, forced: forced, adopting: adopting)
            // the store names this application, but its key is gone (another device tidied up
            // before this assignment reached it): share the key again
            if adopting, !login.applicationId.isEmpty, entry?.applicationID == login.applicationId, apps[login.applicationId] == nil {
                action = .upload(login.applicationId)
            }
            // A re-created login can use the same application. Refresh its
            // generation even when reconciliation would leave the value alone.
            if entry?.applicationID == login.applicationId, refreshStamp {
                action = .upload(login.applicationId)
            }
            let bank = connections.first { $0.id == login.connectionId }?.displayName ?? ""
            switch action {
            case .none:
                continue
            case .conflict:
                conflicts.append(bank)
            case .markSynced(let app):
                markEnableBankingLogin(login.connectionId, app, vault: vault)
            case .upload(let app):
                var key: EnableBankingApp?
                // Refreshing only the login's creation stamp must not replace
                // the key another device already shared for this application.
                if !app.isEmpty, entry?.applicationID != app || apps[app] == nil {
                    let pem = ((try? vault.connectionEnableBankingKey(connectionId: login.connectionId)) ?? nil) ?? ""
                    let full = EnableBankingApp(applicationID: app, pem: pem)
                    guard full.isComplete else { complete = false; continue }
                    key = full
                }
                uploads.append((login, shared(app), key))
            case .adopt(let app):
                guard adoptEnableBankingLogin(login.connectionId, app, apps: apps, vault: vault) else { complete = false; continue }
                markEnableBankingLogin(login.connectionId, app, vault: vault)
                if refreshStamp { uploads.append((login, shared(app), nil)) }
                assigned.append((bank, app))
            }
        }
        if !assigned.isEmpty { reloadSettings() }
        if !AppDefaults.store.bool(forKey: EnableBankingKeySync.noticeSuppressedKey),
           let notice = EnableBankingLoginSync.notice(assigned: assigned, conflicts: conflicts) {
            enableBankingLoginNotice = notice
        }
        var tidy = false
        if case .open = mode { tidy = complete && conflicts.isEmpty }
        guard !uploads.isEmpty else {
            if tidy { await removeUnusedEnableBankingApps(vault: vault) }
            return
        }
        let store = enableBankingLoginStore
        let gate = enableBankingUploadGate
        let pending = uploads
        let saved = await Task.detached(priority: .utility) { () -> [(id: Int64, app: String)] in
            var saved: [(id: Int64, app: String)] = []
            for upload in pending {
                do {
                    // locked or reset meanwhile: write nothing more
                    let written = try gate.run {
                        let syncKey = upload.login.syncKey
                        let observed = stored[syncKey]
                        if let key = upload.key, let observed, observed.applicationID == key.applicationID {
                            // Recheck after waiting for the gate. Repair only the
                            // missing key, never rewrite a peer's newer assignment.
                            guard store.loadLogins()?[syncKey] == observed,
                                  VaultKeyManager.shared.syncViaICloudKeychain else { throw CocoaError(.fileWriteUnknown) }
                            try store.addMissingApp(key)
                            if observed.attribute == upload.entry.attribute { return }
                        } else if let key = upload.key {
                            // The key must arrive before a new assignment.
                            try store.saveApp(key)
                        }
                        try store.saveLogin(syncKey: syncKey, entry: upload.entry, replacing: observed)
                    }
                    guard written else { break }
                    saved.append((upload.login.connectionId, upload.entry.applicationID))
                } catch {
                    // no iCloud Keychain here: the login keeps its application anyway. Not
                    // marked as shared, so the next sync uploads it again instead of taking
                    // over the store's older state.
                    enableBankingKeyLog.info("login upload failed: \((error as NSError).code, privacy: .public)")
                    AppLog.shared.record(event: .keySyncFailed(cause: .of(error)))
                }
            }
            return saved
        }.value
        markUploadedEnableBankingLogins(saved, vault: vault)
        // only with everything shared: an application still on its way stays
        if tidy, saved.count == pending.count { await removeUnusedEnableBankingApps(vault: vault) }
    }

    /// After the logins were reconciled on opening the vault: removes applications from
    /// the store that no login has used for a while (`EnableBankingLoginSync.removeUnusedApps`).
    private func removeUnusedEnableBankingApps(vault: Vault) async {
        guard self.vault === vault, sharesEnableBankingLogins else { return }
        let since: [String: Date] = savedEnableBankingState(Self.unusedAppsKey, vault: vault)
        let store = enableBankingLoginStore
        let gate = enableBankingUploadGate
        let left = await Task.detached(priority: .utility) {
            EnableBankingLoginSync.removeUnusedApps(from: store, gate: gate, here: { Self.enableBankingUse(vault)?.apps },
                                                    since: since, now: Date())
        }.value
        if left != since, self.vault === vault { saveEnableBankingState(left, Self.unusedAppsKey, vault: vault) }
    }

    /// What this device uses at this moment, read again right before each deletion. Nil when the
    /// sharing was switched off meanwhile or the vault cannot tell: then nothing may be deleted.
    private nonisolated static func enableBankingUse(_ vault: Vault) -> (syncKeys: Set<String>, apps: Set<String>)? {
        guard VaultKeyManager.shared.syncViaICloudKeychain, let logins = try? vault.listEnableBankingLogins() else { return nil }
        do {
            let standard = try vault.getSetting(key: "enablebanking.application_id") ?? ""
            return (Set(logins.map(\.syncKey)), Set(logins.map(\.applicationId) + [standard]))
        } catch { return nil }
    }

    /// Run after any in-flight upload. Otherwise opening the vault on another
    /// device could put the assignment back after the merge removed the login.
    func removeDeletedEnableBankingLogins() {
        guard sharesEnableBankingLogins, let vault else { return }
        let previous = enableBankingLoginTask
        enableBankingLoginTask = Task { [weak self] in
            await previous?.value
            await self?.removeForgottenEnableBankingLogins(vault: vault)
        }
    }

    private func removeForgottenEnableBankingLogins(vault: Vault) async {
        guard self.vault === vault, sharesEnableBankingLogins,
              let pending = try? await vaultOffMain({ try $0.enableBankingLoginRemovals() }),
              self.vault === vault, sharesEnableBankingLogins else { return }
        // Older versions saved a dictionary without deletion stamps. Finish
        // these requests too, but only against unversioned assignments.
        let legacy: [String: [String]] = savedEnableBankingState(Self.forgottenLoginsKey, vault: vault)
        guard !pending.isEmpty || !legacy.isEmpty else { return }
        let store = enableBankingLoginStore
        let gate = enableBankingUploadGate
        let (done, left) = await Task.detached(priority: .utility) {
            func settled(_ key: String, _ apps: [String], _ deletedMs: Int64?) -> Bool {
                var settled = false
                _ = try? gate.run {
                    // Read the local state last. Re-adding the login, locking
                    // the vault or switching sharing off must stop a deletion.
                    guard let assigned = store.loadLogins(), let here = Self.enableBankingUse(vault) else { return }
                    if !here.syncKeys.contains(key), let entry = assigned[key], apps.contains(entry.applicationID),
                       entry.belongsToDeletedLogin(deletedMs: deletedMs) {
                        try store.deleteLogin(syncKey: key, matching: entry)
                    }
                    settled = true
                }
                return settled
            }
            let done = pending.filter { settled($0.syncKey, $0.applicationIds, $0.deletedMs) }
            let left = legacy.filter { !settled($0.key, $0.value, nil) }
            return (done, left)
        }.value
        guard self.vault === vault else { return }
        if left != legacy { saveEnableBankingState(left, Self.forgottenLoginsKey, vault: vault) }
        if !done.isEmpty {
            try? await vaultOffMain { try $0.acknowledgeEnableBankingLoginRemovals(removals: done) }
        }
    }

    /// The legacy removal list and when each stored application was first seen unused.
    nonisolated static let forgottenLoginsKey = "enablebanking.forgotten_logins"
    nonisolated static let unusedAppsKey = "enablebanking.unused_apps"

    private func savedEnableBankingState<T: Decodable>(_ key: String, vault: Vault) -> [String: T] {
        let json = ((try? vault.getSetting(key: key)) ?? nil) ?? ""
        return (try? JSONDecoder().decode([String: T].self, from: Data(json.utf8))) ?? [:]
    }

    private func saveEnableBankingState<T: Encodable>(_ state: [String: T], _ key: String, vault: Vault) {
        guard let json = try? JSONEncoder().encode(state) else { return }
        try? vault.setSetting(key: key, value: state.isEmpty ? "" : String(decoding: json, as: UTF8.self))
    }

    /// The login's application was changed here and on another device: saving
    /// it again (even unchanged) keeps this one everywhere.
    func enableBankingLoginHasConflict(_ id: Int64) -> Bool {
        enableBankingLoginConflicts.contains(id)
    }

    /// The settings of a login were saved without changing its application: if it
    /// is in conflict with another device, the kept application now wins there too.
    func keepEnableBankingLoginApp(_ id: Int64) {
        guard enableBankingLoginConflicts.contains(id) else { return }
        syncEnableBankingLogins(.force(id))
    }

    /// Gives the login the application another device chose; false when its
    /// key has not arrived yet (iCloud lags) or does not sign.
    private func adoptEnableBankingLogin(_ id: Int64, _ app: String, apps: [String: EnableBankingApp], vault: Vault) -> Bool {
        var pem = ""
        if !app.isEmpty {
            guard let stored = apps[app] else { return false }
            pem = stored.pem
        }
        do {
            _ = try vault.setConnectionEnableBankingApp(connectionId: id, applicationId: app, privateKeyPem: pem)
            return true
        } catch {
            Self.debugLog("enablebanking login adopt failed: \(error)")
            AppLog.recordInBackground(.keySyncFailed(cause: .of(error)))
            return false
        }
    }

    /// After the store took the uploads: remembers them as shared, but only for
    /// logins that still use the uploaded application (changed meanwhile = the
    /// next sync shares the newer one).
    private func markUploadedEnableBankingLogins(_ marks: [(id: Int64, app: String)], vault: Vault) {
        guard !marks.isEmpty, self.vault === vault, let current = try? vault.listEnableBankingLogins() else { return }
        for mark in marks where current.first(where: { $0.connectionId == mark.id })?.applicationId == mark.app {
            markEnableBankingLogin(mark.id, mark.app, vault: vault)
            enableBankingLoginConflicts.remove(mark.id)
        }
    }

    private func markEnableBankingLogin(_ id: Int64, _ app: String, vault: Vault) {
        do {
            try vault.markEnableBankingLoginSynced(connectionId: id, applicationId: app)
        } catch {
            Self.debugLog("enablebanking login mark failed: \(error)")
        }
    }
}
