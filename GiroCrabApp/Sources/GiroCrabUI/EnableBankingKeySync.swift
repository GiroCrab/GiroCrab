import CryptoKit
import Foundation
import os
import Security

/// What the key sharing did (never the key itself).
let enableBankingKeyLog = Logger(subsystem: "net.24unix.girocrab", category: "enablebanking-key")

/// An own Enable Banking application: its ID and private key (`.pem`).
struct EnableBankingApp: Equatable, Codable {
    var applicationID: String
    var pem: String

    /// Only with both set it can be used (or synced).
    var isComplete: Bool {
        !applicationID.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && !pem.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Same application and key, whatever whitespace the copies picked up.
    func sameAs(_ other: EnableBankingApp) -> Bool {
        applicationID.trimmingCharacters(in: .whitespacesAndNewlines) == other.applicationID.trimmingCharacters(in: .whitespacesAndNewlines)
            && pem.trimmingCharacters(in: .whitespacesAndNewlines) == other.pem.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

/// Where the application is shared between devices.
protocol EnableBankingKeyStore {
    func load() -> EnableBankingApp?
    func save(_ app: EnableBankingApp) throws
}

/// The iCloud Keychain (synchronizable item, end-to-end encrypted by Apple).
/// Used only with the opt-in "Tresor-Schlüssel über iCloud-Schlüsselbund".
struct KeychainEnableBankingKeyStore: EnableBankingKeyStore {
    static let service = AppVariant.keychainService("de.girocrab.enablebanking")
    private let account = "application"

    fileprivate var query: [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.service,
            kSecAttrAccount as String: account,
            kSecAttrSynchronizable as String: true,
            kSecUseDataProtectionKeychain as String: true,
        ]
    }

    func load() -> EnableBankingApp? {
        var q = query
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: CFTypeRef?
        let status = SecItemCopyMatching(q as CFDictionary, &out)
        enableBankingKeyLog.info("keychain load: status \(status, privacy: .public)")
        guard status == errSecSuccess, let data = out as? Data else { return nil }
        return try? JSONDecoder().decode(EnableBankingApp.self, from: data)
    }

    func save(_ app: EnableBankingApp) throws {
        try Self.write(JSONEncoder().encode(app), query)
    }

    /// Update first, add only when there is none: a failed write (e.g. the device was locked
    /// meanwhile) never leaves the item deleted (on every device, it is synchronizable).
    static func write(_ data: Data, _ query: [String: Any],
                      update: (CFDictionary, CFDictionary) -> OSStatus = SecItemUpdate,
                      add: (CFDictionary) -> OSStatus = { SecItemAdd($0, nil) }) throws {
        let attributes: [String: Any] = [
            kSecValueData as String: data,
            // as the vault key shared the same way (`VaultKeyManager.store`)
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlocked,
        ]
        var status = update(query as CFDictionary, attributes as CFDictionary)
        if status == errSecItemNotFound {
            status = add(query.merging(attributes) { $1 } as CFDictionary)
        }
        enableBankingKeyLog.info("keychain save: status \(status, privacy: .public)")
        guard status == errSecSuccess else {
            throw NSError(domain: NSOSStatusErrorDomain, code: Int(status))
        }
    }

    /// „App zurücksetzen“ (#241): removes the stored applications, here and in iCloud Keychain:
    /// the default one and those of the bank logins (`KeychainEnableBankingLoginStore`, #962).
    static func deleteStoredApplication() {
        var all = KeychainEnableBankingKeyStore().query
        all.removeValue(forKey: kSecAttrAccount as String)
        SecItemDelete(all as CFDictionary)
    }
}

/// Shown after an application was taken over from another device (never the key).
struct EnableBankingAdoptNotice: Identifiable, Equatable {
    let id = UUID()
    var shortApplicationID: String
    var banks: [String]
    /// A different application was set up here before.
    var replaced: Bool

    var message: String {
        var lines = [replaced
            ? String(localized: "Ein anderes Gerät hat eine neue Enable-Banking-Anwendung gespeichert. Sie ist jetzt die Standard-Anwendung für neue Bankzugänge; bestehende Bankzugänge behalten ihre bisherige.")
            : String(localized: "Die Enable-Banking-Anwendung eines anderen Geräts wurde aus dem iCloud-Schlüsselbund übernommen.")]
        lines.append(String(localized: "Anwendungs-ID: \(shortApplicationID)"))
        if !banks.isEmpty {
            lines.append(String(localized: "Verwendet von: \(banks.joined(separator: ", "))"))
        }
        return lines.joined(separator: "\n")
    }
}

enum EnableBankingKeySync {
    /// "Nicht mehr anzeigen" for `EnableBankingAdoptNotice`.
    static let noticeSuppressedKey = "girocrab.enableBankingAdoptNoticeSuppressed"

    static func notice(for app: EnableBankingApp, replaced: Bool, banks: [String]) -> EnableBankingAdoptNotice {
        let id = app.applicationID.trimmingCharacters(in: .whitespacesAndNewlines)
        let short = id.count > 8 ? String(id.prefix(8)) + "…" : id
        return EnableBankingAdoptNotice(shortApplicationID: short, banks: banks, replaced: replaced)
    }

    enum Action: Equatable {
        case none
        /// Store → vault (another device saved it).
        case adopt(EnableBankingApp)
        /// Vault → store (set up here, not shared yet).
        case upload(EnableBankingApp)
    }

    /// Vault setting with the `fingerprint` of the application this device last
    /// shared or took over: tells a key saved here from one saved elsewhere.
    static let syncedSetting = "enablebanking.shared_fingerprint"

    /// Names an application (ID + key) without holding the key.
    static func fingerprint(_ app: EnableBankingApp) -> String {
        let text = app.applicationID.trimmingCharacters(in: .whitespacesAndNewlines) + "\n"
            + app.pem.trimmingCharacters(in: .whitespacesAndNewlines)
        return SHA256.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined()
    }

    /// What to do when a vault opens. A different application in the store wins: it
    /// is the one saved last on any device. Unless the store still holds what this
    /// device shared last (`synced`): then the change was made here, while the
    /// sharing was off or the keychain out of reach, and goes to the store.
    static func reconcile(vault: EnableBankingApp?, store: EnableBankingApp?, synced: String? = nil) -> Action {
        let v = vault.flatMap { $0.isComplete ? $0 : nil }
        let s = store.flatMap { $0.isComplete ? $0 : nil }
        switch (v, s) {
        case (nil, nil): return .none
        case (nil, let s?): return .adopt(s)
        case (let v?, nil): return .upload(v)
        case (let v?, let s?):
            if v.sameAs(s) { return .none }
            return synced == fingerprint(s) ? .upload(v) : .adopt(s)
        }
    }
}
