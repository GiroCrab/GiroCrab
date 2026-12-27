import Foundation
import os

/// „Tresor-Schlüssel kopieren“ and the reminder to do so (#3032).
extension AppModel {
    /// Remembers only that the current key was copied once on this device: never the key,
    /// a hash of it or whose it is. The developer vault has a key (and an answer) of its own.
    nonisolated static var vaultKeyCopiedKey: String {
        VaultKeyManager.keychainBypassed ? "girocrab.vaultKeyCopied.dev" : "girocrab.vaultKeyCopied"
    }

    /// Only the own, open vault: in the demo the export would hand out the real key.
    /// Never in privacy mode (`--privacy` / `--redact` included), like every other secret.
    var canCopyVaultKey: Bool {
        let privacy = AppDefaults.store.bool(forKey: PrivacyMode.enabledKey) || !options.redaction.isEmpty
        return !isDemo && !SecretClipboard.actionsBlocked(privacyEnabled: privacy, isUnlocked: isUnlocked)
    }

    /// The reminder goes with the first copy; the copy button in Settings stays.
    func showsVaultKeyHint(copied: Bool) -> Bool { isUnlocked && !isDemo && !copied }

    /// Exports the key (asks for Touch ID / Face ID) and puts it on the clipboard.
    /// Returns the error to show; nil when it worked, was cancelled or the vault was
    /// locked or changed meanwhile. Only a copy that worked is remembered.
    func copyVaultKey() async -> String? {
        guard canCopyVaultKey, !isCopyingVaultKey else { return nil }
        isCopyingVaultKey = true
        defer { isCopyingVaultKey = false }
        // no pin: it would keep the vault's file locked while the prompt is open
        let revision = vaultRevision
        let generation = vaultKeyGeneration
        // Privacy mode drops the copy also when it is off again before the prompt returns.
        // The notification arrives synchronously with the change.
        let privacySeen = OSAllocatedUnfairLock(initialState: false)
        let observer = NotificationCenter.default.addObserver(forName: UserDefaults.didChangeNotification, object: nil, queue: nil) { _ in
            if AppDefaults.store.bool(forKey: PrivacyMode.enabledKey) { privacySeen.withLock { $0 = true } }
        }
        defer { NotificationCenter.default.removeObserver(observer) }
        do {
            let key = try await exportVaultKey()
            guard !Task.isCancelled, revision == vaultRevision, canCopyVaultKey, generation == vaultKeyGeneration,
                  !privacySeen.withLock({ $0 }) else { return nil }
            guard putVaultKeyOnClipboard(key) else {
                vaultKeyCopiedUntil = nil // an earlier copy is gone from the clipboard as well
                return String(localized: "Der Schlüssel ließ sich nicht in die Zwischenablage kopieren. Bitte versuchen Sie es noch einmal.")
            }
            vaultKeyCopiedUntil = Date().addingTimeInterval(VaultKeyManager.keyClipboardLifetime)
            AppDefaults.store.set(true, forKey: Self.vaultKeyCopiedKey)
            return nil
        } catch VaultKeyManager.KeyError.cancelled {
            return nil
        } catch {
            return describe(error)
        }
    }

    /// This device has another key now (created, taken over, reset): remind again.
    func forgetVaultKeyCopy() {
        vaultKeyGeneration += 1
        vaultKeyCopiedUntil = nil
        AppDefaults.store.removeObject(forKey: Self.vaultKeyCopiedKey)
    }
}
