import Foundation
import GiroCrabCore

/// Einstellungen › Sicherheit › „Tresor sichern …“ / „Tresor wiederherstellen …“:
/// a copy of the own vault encrypted with a password of the user's choice
/// (core `write_backup` / `restore_backup`). It opens on any device, also
/// without this device's keychain.
extension AppModel {
    /// Remembers only that a backup was saved on this device, never where or its password.
    /// The developer vault has an answer of its own.
    nonisolated static var vaultBackedUpKey: String {
        VaultKeyManager.keychainBypassed ? "girocrab.vaultBackedUp.dev" : "girocrab.vaultBackedUp"
    }

    /// The reminder (#3032) goes with the first saved backup, not with a copied key.
    func showsBackupHint(backedUp: Bool) -> Bool { isUnlocked && !isDemo && !backedUp }

    /// The file from `makeBackup` was saved. A backup without accounts, or of a vault that got
    /// another key meanwhile, does not end the reminder.
    func backupSaved() {
        if backupGeneration == vaultKeyGeneration { AppDefaults.store.set(true, forKey: Self.vaultBackedUpKey) }
        backupGeneration = nil
    }

    /// The backup's bytes for the file exporter; nil (with a toast) when it failed.
    func makeBackup(password: String) async -> Data? {
        guard let v = ownVault else { return nil }
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("GiroCrab-Sicherung-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: url) }
        backupGeneration = nil
        let generation = vaultKeyGeneration
        do {
            let (data, hasAccounts) = try await trackBackupWork {
                try await Self.offMain {
                    try v.writeBackup(destPath: url.path, password: password)
                    return (try Data(contentsOf: url), try v.accountCount() > 0)
                }
            }
            if hasAccounts { backupGeneration = generation }
            return data
        } catch {
            toast = describe(error)
            return nil
        }
    }

    /// Replaces the own vault's contents with the backup at `url` (a picked,
    /// possibly security-scoped file) and shows it. False (with a toast) when
    /// the password is wrong or the file is no backup; then nothing changed.
    func restoreBackup(from url: URL, password: String) async -> Bool {
        guard let v = ownVault else {
            toast = String(localized: "Bitte zuerst Ihren eigenen Tresor öffnen, dann die Sicherung wiederherstellen.")
            return false
        }
        let copy = FileManager.default.temporaryDirectory.appendingPathComponent("GiroCrab-Wiederherstellung-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: copy) }
        let logProblem: String?
        do {
            logProblem = try await trackBackupWork {
                try await Self.offMain { () throws -> String? in
                    let scoped = url.startAccessingSecurityScopedResource()
                    defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                    try AppLog.recordingRestoreFailure {
                        try FileManager.default.copyItem(at: url, to: copy)
                        try UsedCreditDisplay.withVaultReplacement(defaults: AppDefaults.store) {
                            try v.restoreBackup(backupPath: copy.path, password: password)
                        }
                    }
                    return AppLog.clearShared()
                }
            }
        } catch {
            toast = describe(error)
            return false
        }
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
        showToast(withLogProblem(String(localized: "Tresor aus der Sicherung wiederhergestellt")))
        Task {
            await syncRestoredVault { [weak self] in
                self?.showToast(withLogProblem(String(localized: "Tresor aus der Sicherung wiederhergestellt. Der Stand wird mit Ihren anderen Geräten abgeglichen; das Ergebnis sehen Sie unter Einstellungen › Sicherheit › Abgleich zwischen Geräten.")))
            }
        }
        return true
    }
}
