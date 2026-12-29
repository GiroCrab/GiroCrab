import Foundation
import GiroCrabCore

/// Einstellungen › Sicherheit › „Tresor sichern …“ / „Tresor wiederherstellen …“:
/// a copy of the own vault encrypted with a password of the user's choice
/// (core `write_backup` / `restore_backup`). It opens on any device, also
/// without this device's keychain.
extension AppModel {
    /// The backup's bytes for the file exporter; nil (with a toast) when it failed.
    func makeBackup(password: String) async -> Data? {
        guard let v = ownVault else { return nil }
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("GiroCrab-Sicherung-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: url) }
        do {
            return try await trackBackupWork {
                try await Self.offMain {
                    try v.writeBackup(destPath: url.path, password: password)
                    return try Data(contentsOf: url)
                }
            }
        } catch {
            toast = describe(error)
            return nil
        }
    }

    /// Copies a picked (possibly security-scoped) backup into a temporary file and asks
    /// the core for the localized RAH-10 confirmation prompt (GCI-FD-2). Returns the
    /// staged copy (the caller deletes it when done) and the prompt, empty when no
    /// confirmation is needed; nil (with a toast) on error.
    func stageBackupForRestore(from url: URL, password: String) async -> (staged: URL, prompt: String)? {
        guard let v = ownVault else {
            toast = String(localized: "Bitte zuerst Ihren eigenen Tresor öffnen, dann die Sicherung wiederherstellen.")
            return nil
        }
        return await stageBackupForRestore(from: url, password: password, vault: v)
    }

    private func stageBackupForRestore(
        from url: URL, password: String, vault v: Vault
    ) async -> (staged: URL, prompt: String)? {
        let copy = FileManager.default.temporaryDirectory.appendingPathComponent("GiroCrab-Wiederherstellung-\(UUID().uuidString)")
        do {
            let prompt = try await trackBackupWork {
                try await Self.offMain { () throws -> String in
                    let scoped = url.startAccessingSecurityScopedResource()
                    defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                    return try AppLog.recordingRestoreFailure {
                        try FileManager.default.copyItem(at: url, to: copy)
                        return try v.legacyRah10ConfirmationMessage(backupPath: copy.path, password: password)
                    }
                }
            }
            return (copy, prompt)
        } catch {
            try? FileManager.default.removeItem(at: copy)
            toast = describe(error)
            return nil
        }
    }

    /// Replaces the own vault's contents with a staged copy after an explicit decision
    /// on legacy RAH-10 key adoption (GCI-FD-2), and deletes `staged` in all cases.
    func restoreStagedBackup(_ staged: URL, password: String, confirmLegacyRah10: Bool) async -> Bool {
        guard let v = ownVault else {
            toast = String(localized: "Bitte zuerst Ihren eigenen Tresor öffnen, dann die Sicherung wiederherstellen.")
            return false
        }
        return await restoreStagedBackup(
            staged, password: password, confirmLegacyRah10: confirmLegacyRah10, vault: v)
    }

    private func restoreStagedBackup(
        _ staged: URL, password: String, confirmLegacyRah10: Bool, vault v: Vault
    ) async -> Bool {
        defer { try? FileManager.default.removeItem(at: staged) }
        let result: (String?, String)
        do {
            result = try await trackBackupWork {
                try await Self.offMain { () throws -> (String?, String) in
                    try AppLog.recordingRestoreFailure {
                        let notice = try UsedCreditDisplay.withVaultReplacement(defaults: AppDefaults.store) {
                            try v.restoreBackupWithLegacyRah10Confirmation(
                                backupPath: staged.path, password: password,
                                confirmLegacyRah10: confirmLegacyRah10)
                        }
                        return (AppLog.clearShared(), notice)
                    }
                }
            }
        } catch {
            toast = describe(error)
            return false
        }
        let (logProblem, notice) = result
        // Discard any changes made while the restore was in progress.
        AppDefaults.store.removeObject(forKey: ViewLayout.usedCreditAccountsKey)
        AppDefaults.store.removeObject(forKey: ViewLayout.legacyAmazonVisaUsedCreditKey)
        // locked meanwhile: the next unlock shows the restored state
        guard ownVault === v else { return true }
        // also from the demo an empty vault shows on a new device
        useVault(v, demo: false)
        // The restored state wins in the merge (#1090) and goes to the other
        // devices with the next sync; say so instead of syncing silently, but
        // only once that sync has started (it waits for one still running).
        let withLogProblem = { (text: String) in [text, logProblem].compactMap { $0 }.joined(separator: "\n") }
        let withNotice = { (text: String) in notice.isEmpty ? text : "\(text)\n\(notice)" }
        showToast(withLogProblem(withNotice(String(localized: "Tresor aus der Sicherung wiederhergestellt"))))
        Task {
            await syncRestoredVault { [weak self] in
                let text = String(localized: "Tresor aus der Sicherung wiederhergestellt. Der Stand wird mit Ihren anderen Geräten abgeglichen; das Ergebnis sehen Sie unter Einstellungen › Sicherheit › Abgleich zwischen Geräten.")
                self?.showToast(withLogProblem(withNotice(text)))
            }
        }
        return true
    }

    /// Replaces the own vault's contents with the backup at `url` (a picked,
    /// possibly security-scoped file) and shows it. False (with a toast) when
    /// the password is wrong or the file is no backup; then nothing changed.
    /// Without an explicit decision, legacy RAH-10 keys are never adopted (GCI-FD-2).
    func restoreBackup(from url: URL, password: String) async -> Bool {
        guard let v = ownVault else {
            toast = String(localized: "Bitte zuerst Ihren eigenen Tresor öffnen, dann die Sicherung wiederherstellen.")
            return false
        }
        guard let prepared = await stageBackupForRestore(from: url, password: password, vault: v) else {
            return false
        }
        return await restoreStagedBackup(
            prepared.staged, password: password, confirmLegacyRah10: false, vault: v)
    }
}
