import Foundation
import Security

// Which Enable Banking application each bank login signs with, shared between
// devices through the iCloud Keychain (#962). The default application keeps its
// own entry and logic (`EnableBankingKeySync`); this only adds the logins'
// own applications next to it.

/// The same login can be added again under the same sync key, even with the
/// same application. A late upload of the old login still has its old creation
/// stamp. Only older versions of the app leave us just the keychain write date.
struct EnableBankingLoginEntry: Equatable, Sendable {
    let applicationID: String
    var createdMs: Int64?
    var previousDeletedMs: Int64?
    var modified: Date?

    /// Two devices may create the same login independently. A later creation
    /// alone does not supersede the other device. Preserve both high marks.
    static func sharing(_ applicationID: String, createdMs: Int64, previousDeletedMs: Int64?, replacing old: Self?) -> Self {
        Self(applicationID: applicationID, createdMs: max(old?.createdMs ?? createdMs, createdMs),
             previousDeletedMs: [old?.previousDeletedMs, previousDeletedMs].compactMap { $0 }.max())
    }

    var attribute: Data? {
        guard let createdMs else { return nil }
        let suffix = previousDeletedMs.map { ":\($0)" } ?? ""
        return Data("\(createdMs)\(suffix)".utf8)
    }

    static func fromKeychain(applicationID: String, modified: Date, attribute: Any?) -> Self? {
        var entry = Self(applicationID: applicationID, modified: modified)
        // A missing or empty attribute is a legacy assignment. Fail closed if
        // another version has written a stamp we do not understand.
        guard let attribute else { return entry }
        guard let stamp = attribute as? Data else { return nil }
        guard !stamp.isEmpty else { return entry }
        let parts = String(decoding: stamp, as: UTF8.self).split(separator: ":", omittingEmptySubsequences: false)
        guard let first = parts.first, let ms = Int64(first), ms >= 0 else { return nil }
        entry.createdMs = ms
        if parts.count == 2 {
            guard let deleted = Int64(parts[1]), deleted >= 0, deleted < ms else { return nil }
            entry.previousDeletedMs = deleted
        }
        // The conditional update/delete must match the exact bytes read.
        guard entry.attribute == stamp else { return nil }
        return entry
    }

    func belongsToDeletedLogin(deletedMs: Int64?) -> Bool {
        // A pending request from an older app has no stamp. Never let it
        // remove an assignment written by an app that knows the login's age.
        guard let deletedMs else { return createdMs == nil }
        if let createdMs { return createdMs <= deletedMs }
        guard let modified else { return false }
        return modified.timeIntervalSince1970 * 1000 <= Double(deletedMs)
    }
}

/// Where the logins' applications are shared between devices.
protocol EnableBankingLoginStore {
    /// An application by its ID (with its key), saved by any device.
    func loadApp(id: String) -> EnableBankingApp?
    func saveApp(_ app: EnableBankingApp) throws
    /// A repair must not overwrite a key that arrived since the last read.
    func addMissingApp(_ app: EnableBankingApp) throws
    /// Login (`sync_key` from the core) → application ID; `""` = back to the default application.
    /// `nil` when the store could not be read (not the same as no entries).
    func loadLogins() -> [String: EnableBankingLoginEntry]?
    /// One login's assignment only: never touches what other logins (or devices) wrote.
    func saveLogin(syncKey: String, entry: EnableBankingLoginEntry, replacing: EnableBankingLoginEntry?) throws
    /// The assignment of a login that was deleted here.
    func deleteLogin(syncKey: String, matching: EnableBankingLoginEntry) throws
    /// The stored applications (ID → last written); `nil` when the store could not be read.
    func loadAppEntries() -> [String: Date]?
    /// An application no login refers to any more (`EnableBankingLoginSync.unusedApps`).
    func deleteApp(id: String) throws
}

extension EnableBankingLoginStore {
    func deleteLogin(syncKey: String, matching: EnableBankingLoginEntry) throws {}
    func loadAppEntries() -> [String: Date]? { nil }
    func deleteApp(id: String) throws {}
}

/// The iCloud Keychain: same service as the default application, one item per
/// application (`app.<id>`) and one per login assignment (`login.<sync key>`).
struct KeychainEnableBankingLoginStore: EnableBankingLoginStore {
    private static let loginPrefix = "login."

    private func query(_ account: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: KeychainEnableBankingKeyStore.service,
            kSecAttrAccount as String: account,
            kSecAttrSynchronizable as String: true,
            kSecUseDataProtectionKeychain as String: true,
        ]
    }

    private func load(_ account: String) -> Data? {
        var q = query(account)
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: CFTypeRef?
        let status = SecItemCopyMatching(q as CFDictionary, &out)
        enableBankingKeyLog.info("keychain load (login): status \(status, privacy: .public)")
        guard status == errSecSuccess else { return nil }
        return out as? Data
    }

    private func save(_ data: Data, _ account: String) throws {
        try KeychainEnableBankingKeyStore.write(data, query(account))
    }

    private static func appAccount(_ id: String) -> String {
        "app." + id.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    func loadApp(id: String) -> EnableBankingApp? {
        load(Self.appAccount(id)).flatMap { try? JSONDecoder().decode(EnableBankingApp.self, from: $0) }
    }

    func saveApp(_ app: EnableBankingApp) throws {
        try save(JSONEncoder().encode(app), Self.appAccount(app.applicationID))
    }

    func addMissingApp(_ app: EnableBankingApp) throws {
        var q = query(Self.appAccount(app.applicationID))
        q[kSecValueData as String] = try JSONEncoder().encode(app)
        q[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlocked
        let status = SecItemAdd(q as CFDictionary, nil)
        // A duplicate may be a concurrent write or a failed read. Retry on open.
        guard status == errSecSuccess else {
            throw NSError(domain: NSOSStatusErrorDomain, code: Int(status))
        }
    }

    func loadLogins() -> [String: EnableBankingLoginEntry]? {
        var q = query("")
        q.removeValue(forKey: kSecAttrAccount as String)
        q[kSecReturnAttributes as String] = true
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitAll
        var out: CFTypeRef?
        let status = SecItemCopyMatching(q as CFDictionary, &out)
        enableBankingKeyLog.info("keychain load (logins): status \(status, privacy: .public)")
        if status == errSecItemNotFound { return [:] }
        guard status == errSecSuccess, let items = out as? [[String: Any]] else { return nil }
        var logins: [String: EnableBankingLoginEntry] = [:]
        for item in items {
            guard let account = item[kSecAttrAccount as String] as? String else { return nil }
            guard account.hasPrefix(Self.loginPrefix) else { continue }
            guard let entry = Self.loginEntry(item) else { return nil }
            logins[String(account.dropFirst(Self.loginPrefix.count))] = entry
        }
        return logins
    }

    private static func loginEntry(_ item: [String: Any]) -> EnableBankingLoginEntry? {
        guard let data = item[kSecValueData as String] as? Data,
              let id = String(data: data, encoding: .utf8),
              let modified = item[kSecAttrModificationDate as String] as? Date else { return nil }
        return EnableBankingLoginEntry.fromKeychain(applicationID: id, modified: modified,
                                                    attribute: item[kSecAttrGeneric as String])
    }

    private static func readLogin(_ query: [String: Any]) -> [String: Any]? {
        var out: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &out) == errSecSuccess else { return nil }
        return out as? [String: Any]
    }

    /// macOS can drop the modification date from update and delete queries.
    /// Re-read just this assignment before either operation. The read and
    /// write are not atomic, so also match the generation in the write itself.
    func matchingLogin(_ key: String, _ entry: EnableBankingLoginEntry,
                       read: ([String: Any]) -> [String: Any]? = KeychainEnableBankingLoginStore.readLogin) throws -> [String: Any] {
        var q = query(Self.loginPrefix + key)
        var lookup = q
        lookup[kSecReturnAttributes as String] = true
        lookup[kSecReturnData as String] = true
        lookup[kSecMatchLimit as String] = kSecMatchLimitOne
        guard let item = read(lookup), Self.loginEntry(item) == entry else { throw CocoaError(.fileReadUnknown) }
        if let stamp = entry.attribute { q[kSecAttrGeneric as String] = stamp }
        return q
    }

    func saveLogin(syncKey: String, entry: EnableBankingLoginEntry, replacing: EnableBankingLoginEntry?) throws {
        // Keep the value readable by older versions and write the stamp in the same operation.
        guard let stamp = entry.attribute else { throw CocoaError(.fileWriteUnknown) }
        let attributes: [String: Any] = [
            kSecValueData as String: Data(entry.applicationID.trimmingCharacters(in: .whitespacesAndNewlines).utf8),
            kSecAttrGeneric as String: stamp,
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlocked,
        ]
        let status: OSStatus
        if let replacing {
            let q = try matchingLogin(syncKey, replacing)
            status = SecItemUpdate(q as CFDictionary, attributes as CFDictionary)
        } else {
            let q = query(Self.loginPrefix + syncKey).merging(attributes) { $1 }
            status = SecItemAdd(q as CFDictionary, nil)
        }
        guard status == errSecSuccess else {
            throw NSError(domain: NSOSStatusErrorDomain, code: Int(status))
        }
    }

    func deleteLogin(syncKey: String, matching entry: EnableBankingLoginEntry) throws {
        let q = try matchingLogin(syncKey, entry)
        let status = SecItemDelete(q as CFDictionary)
        // Not found can mean a concurrent write. Re-read on the next pass.
        guard status == errSecSuccess else {
            throw NSError(domain: NSOSStatusErrorDomain, code: Int(status))
        }
    }

    func deleteApp(id: String) throws {
        let status = SecItemDelete(query(Self.appAccount(id)) as CFDictionary)
        enableBankingKeyLog.info("keychain delete (login): status \(status, privacy: .public)")
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw NSError(domain: NSOSStatusErrorDomain, code: Int(status))
        }
    }

    func loadAppEntries() -> [String: Date]? {
        var q = query("")
        q.removeValue(forKey: kSecAttrAccount as String)
        q[kSecReturnAttributes as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitAll
        var out: CFTypeRef?
        let status = SecItemCopyMatching(q as CFDictionary, &out)
        if status == errSecItemNotFound { return [:] }
        guard status == errSecSuccess, let items = out as? [[String: Any]] else { return nil }
        var apps: [String: Date] = [:]
        for item in items {
            guard let account = item[kSecAttrAccount as String] as? String, account.hasPrefix("app."),
                  let written = item[kSecAttrModificationDate as String] as? Date else { continue }
            apps[String(account.dropFirst("app.".count))] = written
        }
        return apps
    }
}

/// Lets uploads to the store run until the vault is locked or the app reset:
/// `close()` waits for a running write, and none starts after it, so nothing
/// recreates an item that the reset deletes next.
final class EnableBankingUploadGate: @unchecked Sendable {
    private let lock = NSLock()
    private var closed = false

    /// Runs `write` unless closed; false when it was skipped.
    func run(_ write: () throws -> Void) rethrows -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard !closed else { return false }
        try write()
        return true
    }

    func close() {
        lock.lock()
        closed = true
        lock.unlock()
    }
}

/// Shown after logins took over applications from another device (never a key).
struct EnableBankingLoginNotice: Identifiable, Equatable {
    let id = UUID()
    /// "Bank: shortened application ID" (or the default application).
    var assigned: [String]
    /// Logins changed here and on another device: this device kept its own.
    var conflicts: [String]

    var message: String {
        var lines: [String] = []
        if !assigned.isEmpty {
            lines.append(String(localized: "Ein anderes Gerät hat Bankzugängen eine eigene Enable-Banking-Anwendung gegeben. Beim nächsten Abruf ist auf diesem Gerät eine neue Zustimmung nötig."))
            lines.append(contentsOf: assigned)
        }
        if !conflicts.isEmpty {
            lines.append(String(localized: "Auf diesem und einem anderen Gerät wurde eine andere Anwendung gewählt. Hier bleibt die bisherige, bis Sie sie im Bankzugang erneut speichern: \(conflicts.joined(separator: ", "))"))
        }
        return lines.joined(separator: "\n")
    }
}

enum EnableBankingLoginSync {
    enum Action: Equatable {
        case none
        /// Already the same here and in the store; only remember it as shared.
        case markSynced(String)
        /// Store → this login (another device changed it).
        case adopt(String)
        /// This login → store (changed here).
        case upload(String)
        /// Changed here and on another device: keep it here, tell the user.
        case conflict
    }

    /// One login, three-way: `here` its application (`""` = the default),
    /// `synced` what this device last shared (nil = never), `store` what the
    /// keychain holds (nil = no entry). A change on either side wins over an
    /// unchanged one; a change on both is never silently replaced.
    static func reconcile(here: String, synced: String?, store: String?) -> Action {
        let here = here.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let store = store?.trimmingCharacters(in: .whitespacesAndNewlines) else {
            return here.isEmpty ? .none : .upload(here)
        }
        if store == here { return synced == here ? .none : .markSynced(here) }
        // never shared and on the default: nothing was decided here yet
        if here == (synced ?? "") { return .adopt(store) }
        if store == synced { return .upload(here) }
        return .conflict
    }

    /// `action` for how the sync was triggered: only on opening a vault
    /// (`adopting`) is anything taken over; a login the user just saved
    /// (`forced`) is shared even over another device's change.
    static func filter(_ action: Action, here: String, forced: Bool, adopting: Bool) -> Action {
        switch action {
        case .none, .markSynced:
            return action
        case .upload:
            return action
        case .adopt, .conflict:
            if forced { return .upload(here.trimmingCharacters(in: .whitespacesAndNewlines)) }
            return adopting ? action : .none
        }
    }

    /// How long an application no login refers to stays in the store, counted from when
    /// this device first saw it unused and from when it was last written. Devices write the
    /// application before the login that uses it, and the keychain delivers the two in any order.
    static let unusedAppGrace: TimeInterval = 30 * 24 * 60 * 60

    /// The stored applications (ID → last written) that none of the store's logins and none
    /// of this device's (`here`, with the default application) uses.
    static func unusedApps(stored: [String: Date], storeLogins: [String: String], here: Set<String>) -> [String: Date] {
        let used = Set(storeLogins.values.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) })
            .union(here.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) })
        return stored.filter { id, _ in !used.contains(id.trimmingCharacters(in: .whitespacesAndNewlines)) }
    }

    /// Deletes the applications unused for `unusedAppGrace`. What goes here goes on every device, so
    /// the store is read again right before each one: another device may have written it meanwhile.
    /// `here`: the applications this device uses right now, nil = nothing may be deleted.
    /// `since`: when each was first seen unused; returned for the next time (used again = starts over).
    static func removeUnusedApps(from store: any EnableBankingLoginStore, gate: EnableBankingUploadGate, here: () -> Set<String>?,
                                 since: [String: Date], now: Date) -> [String: Date] {
        // nil: something could not be read, which is not the same as nothing in use
        func unused() -> [String: Date]? {
            guard let stored = store.loadAppEntries(), let logins = store.loadLogins(), let here = here() else { return nil }
            return unusedApps(stored: stored, storeLogins: logins.mapValues(\.applicationID), here: here)
        }
        func isOld(_ date: Date?) -> Bool { date.map { now.timeIntervalSince($0) >= unusedAppGrace } ?? false }
        guard let first = unused() else { return since }
        var left = first.reduce(into: [:]) { $0[$1.key] = since[$1.key] ?? now }
        for id in left.keys.sorted() where isOld(left[id]) {
            let open = try? gate.run {
                guard let current = unused() else { return }
                if isOld(current[id]) { try store.deleteApp(id: id) }
                // deleted, or in use again; one only written again meanwhile keeps its date
                if current[id] == nil || isOld(current[id]) { left[id] = nil }
            }
            guard open == true else { break }
        }
        return left
    }

    static func shortID(_ id: String) -> String {
        let id = id.trimmingCharacters(in: .whitespacesAndNewlines)
        return id.count > 8 ? String(id.prefix(8)) + "…" : id
    }

    static func notice(assigned: [(bank: String, applicationID: String)], conflicts: [String]) -> EnableBankingLoginNotice? {
        guard !assigned.isEmpty || !conflicts.isEmpty else { return nil }
        let lines = assigned.map { item in
            item.applicationID.isEmpty
                ? String(localized: "\(item.bank): Standard-Anwendung")
                : String(localized: "\(item.bank): Anwendung \(shortID(item.applicationID))")
        }
        return EnableBankingLoginNotice(assigned: lines, conflicts: conflicts)
    }
}
