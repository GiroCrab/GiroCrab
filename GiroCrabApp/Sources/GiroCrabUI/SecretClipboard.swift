import SwiftUI

/// Copying a secret to the clipboard — a vault access key, the local-API token,
/// a suggested backup password — must follow the same rule as showing it:
/// privacy mode (Ansicht › Privatmodus) and a locked vault both hide secrets on
/// screen, so handing one to the clipboard then would give out exactly what the
/// screen is withholding.
///
/// `.coderabbit.yaml` states this for `GiroCrabApp/**`: "Enforce privacy mode
/// consistently: both visual redaction AND blocking copy/export actions when
/// privacy mode is active or the vault is locked." The call sites pair this with
/// `.sensitiveSecret()` on the secret itself for the visual half.
enum SecretClipboard {
    /// Whether copy/export of a secret must be blocked right now. Matches the
    /// `fileActionsOff` idiom used elsewhere (e.g. `DocumentsUI`): any privacy
    /// scope counts, like `backupAllowed`.
    static func actionsBlocked(privacyEnabled: Bool, isUnlocked: Bool) -> Bool {
        privacyEnabled || !isUnlocked
    }

    /// Puts `secret` on the clipboard unless `actionsBlocked`. Returns whether it
    /// copied, so a caller can withhold its "Kopiert" feedback when it did not.
    /// `copy` is injectable so tests need no real pasteboard.
    @MainActor @discardableResult
    static func copy(_ secret: String, privacyEnabled: Bool, isUnlocked: Bool,
                     using copy: (String) -> Void = VaultKeyManager.copyToPasteboard) -> Bool {
        guard !actionsBlocked(privacyEnabled: privacyEnabled, isUnlocked: isUnlocked) else { return false }
        copy(secret)
        return true
    }
}

extension View {
    /// Marks a password or key in clear text: hidden in every privacy scope,
    /// also when only amounts are hidden, because copying it is blocked in every
    /// scope too (plain `.sensitive()` covers `.personal` only).
    func sensitiveSecret() -> some View { sensitive([.personal, .amounts]) }
}

/// A key or an entry that contains one, selectable. `hasSecret` is false for the
/// MCP entry without a key, which stays readable.
struct SecretText: View {
    let text: String
    var hasSecret = true

    var body: some View {
        let base = Text(text).textSelection(.enabled)
        if hasSecret { base.sensitiveSecret() } else { base }
    }
}
