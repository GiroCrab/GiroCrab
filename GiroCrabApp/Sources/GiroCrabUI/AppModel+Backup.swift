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
        do {
            try await trackBackupWork {
                try await Self.offMain {
                    let scoped = url.startAccessingSecurityScopedResource()
                    defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                    try FileManager.default.copyItem(at: url, to: copy)
                    try UsedCreditDisplay.withVaultReplacement(defaults: AppDefaults.store) {
                        try v.restoreBackup(backupPath: copy.path, password: password)
                    }
                }
            }
        } catch {
            toast = describe(error)
            return false
        }
        // Discard any changes made while the restore was in progress.
        AppDefaults.store.removeObject(forKey: ViewLayout.usedCreditAccountsKey)
        AppDefaults.store.removeObject(forKey: ViewLayout.legacyAmazonVisaUsedCreditKey)
        // also from the demo an empty vault shows on a new device
        useVault(v, demo: false)
        // The restored state wins in the merge (#1090) and goes to the other
        // devices with the next sync; say so instead of syncing silently, but
        // only once that sync has started (it waits for one still running).
        toast = String(localized: "Tresor aus der Sicherung wiederhergestellt")
        Task {
            await syncRestoredVault { [weak self] in
                self?.toast = String(localized: "Tresor aus der Sicherung wiederhergestellt. Der Stand wird mit Ihren anderen Geräten abgeglichen; das Ergebnis sehen Sie unter Einstellungen › Sicherheit › Abgleich zwischen Geräten.")
            }
        }
        return true
    }
}

extension UsedCreditDisplay {
    // A restore can reuse account IDs. Flush both preferences before Core can
    // replace the database, even if the app never returns from the restore.
    static func withVaultReplacement(defaults: UserDefaults, restore: () throws -> Void) throws {
        let cards = ViewLayout.usedCreditAccountsKey
        let legacy = ViewLayout.legacyAmazonVisaUsedCreditKey
        let previous = defaults.object(forKey: cards)
        let oldSwitch = defaults.object(forKey: legacy)
        guard previous != nil || oldSwitch != nil else { return try restore() }
        defaults.removeObject(forKey: cards)
        defaults.removeObject(forKey: legacy)
        func undo() {
            defaults.set(previous, forKey: cards)
            defaults.set(oldSwitch, forKey: legacy)
        }
        guard defaults.synchronize() else {
            undo()
            throw CocoaError(.fileWriteUnknown)
        }
        do {
            try restore()
        } catch {
            // Invalid input and unsupported schemas are rejected before the copy.
            // A database error can occur after replacement, so leave IDs cleared.
            switch error {
            case CoreError.InvalidInput, CoreError.SchemaTooNew: undo()
            default: break
            }
            throw error
        }
    }
}
