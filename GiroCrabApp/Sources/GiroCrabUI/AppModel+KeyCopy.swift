import Foundation

/// „Tresor-Schlüssel kopieren“ (#3032).
extension AppModel {
    /// Only the own, open vault: in the demo the export would hand out the real key.
    /// Never in privacy mode, like every other secret.
    var canCopyVaultKey: Bool {
        !isDemo && !SecretClipboard.actionsBlocked(privacyEnabled: AppDefaults.store.bool(forKey: PrivacyMode.enabledKey), isUnlocked: isUnlocked)
    }

    /// Exports the key (asks for Touch ID / Face ID) and puts it on the clipboard.
    /// Returns the error to show; nil when it worked, was cancelled or the vault was
    /// locked or changed meanwhile.
    func copyVaultKey() async -> String? {
        guard canCopyVaultKey, !isCopyingVaultKey, let pin = pinVault() else { return nil }
        isCopyingVaultKey = true
        defer { isCopyingVaultKey = false }
        do {
            let key = try await exportVaultKey()
            guard !Task.isCancelled, isCurrent(pin), canCopyVaultKey else { return nil }
            guard putVaultKeyOnClipboard(key) else {
                vaultKeyCopiedUntil = nil // an earlier copy is gone from the clipboard as well
                return String(localized: "Der Schlüssel ließ sich nicht in die Zwischenablage kopieren. Bitte versuchen Sie es noch einmal.")
            }
            vaultKeyCopiedUntil = Date().addingTimeInterval(VaultKeyManager.keyClipboardLifetime)
            return nil
        } catch VaultKeyManager.KeyError.cancelled {
            return nil
        } catch {
            return describe(error)
        }
    }
}
