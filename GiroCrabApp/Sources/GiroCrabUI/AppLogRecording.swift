import Foundation
import GiroCrabCore
import Security

// Diagnostics log outside the vault (ADR 0007, GiroCrab/GiroCrab#2171). The core owns the
// file and its texts; the app only names the failed step and its cause.

/// Keeps a record that was queued before the log was deleted out of the new, empty log (ADR 0007).
final class AppLogClearGate: @unchecked Sendable {
    private let lock = NSLock()
    private var generation = 0

    /// The generation a record is queued in.
    var current: Int { lock.withLock { generation } }

    /// Runs `work` unless the log was deleted since `generation`; never during a deletion.
    func record(ifGeneration generation: Int, _ work: () -> Void) {
        lock.withLock { if self.generation == generation { work() } }
    }

    /// Runs the deletion; records queued before it are dropped.
    func cleared(_ work: () throws -> Void) rethrows {
        try lock.withLock {
            generation += 1
            try work()
        }
    }
}

extension AppLog {
    static let clearGate = AppLogClearGate()

    /// This device's log, next to the vault. The first use and every call read or
    /// write the file: not on the main actor, except where files are deleted anyway.
    static let shared = AppLog.open(dataDir: sharedDirectory.path)

    /// Unit tests, demo and `--fresh-vault` runs get a folder per process and never touch the user's log.
    private static var sharedDirectory: URL {
        guard AppModel.runningUnitTests || VaultKeyManager.isThrowAwayRun else { return AppModel.vaultURL.deletingLastPathComponent() }
        return FileManager.default.temporaryDirectory
            .appendingPathComponent("GiroCrab-AppLog-\(ProcessInfo.processInfo.processIdentifier)", isDirectory: true)
    }

    static func recordSyncFailure(_ step: AppLogSyncStep, _ error: Error) {
        shared.record(event: .vaultSyncFailed(step: step, cause: .of(error)))
    }

    /// Records from the main actor without waiting for the file.
    @discardableResult
    static func recordInBackground(_ event: AppLogEvent) -> Task<Void, Never> {
        let generation = clearGate.current
        return Task.detached(priority: .utility) {
            clearGate.record(ifGeneration: generation) { shared.record(event: event) }
        }
    }

    /// The error of a failed unlock. Cancelling the prompt is no failure.
    @discardableResult
    static func recordUnlockFailure(_ error: Error) -> Task<Void, Never>? {
        if case VaultKeyManager.KeyError.cancelled = error { return nil }
        return recordInBackground(.vaultUnlockFailed(cause: .of(error)))
    }

    /// Runs `work`; an error is recorded and thrown on. A wrong password or a file
    /// that is no backup (`InvalidInput`) is an input to correct, not a failure.
    static func recordingRestoreFailure<T>(_ work: () throws -> T) throws -> T {
        do { return try work() } catch {
            if case CoreError.InvalidInput = error { throw error }
            shared.record(event: .backupRestoreFailed(cause: .of(error)))
            throw error
        }
    }

    /// Runs `work`; an error is recorded as a failure of `step` and thrown on.
    static func recordingSyncFailure<T>(of step: AppLogSyncStep, _ work: () throws -> T) throws -> T {
        do { return try work() } catch {
            recordSyncFailure(step, error)
            throw error
        }
    }

    /// Deletes the log after the vault was reset or replaced. Returns the text to
    /// show when that failed: it must not undo or fail what was done to the vault.
    static func clearShared() -> String? {
        do {
            try clearGate.cleared { try shared.clear() }
            return nil
        } catch CoreError.InvalidInput(let message) {
            return message
        } catch {
            return describe(error)
        }
    }
}

extension AppLogCause {
    /// What is known about `error`, without its text: that can name folders and files.
    static func of(_ error: Error) -> AppLogCause {
        switch error {
        case CoreError.WrongKey: return .wrongKey
        case CoreError.SchemaTooNew(let vaultVersion, let appVersion):
            return .schemaTooNew(vaultVersion: vaultVersion, appVersion: appVersion)
        case CoreError.Database: return .database
        case is CoreError: return .unknown
        case let error as VaultKeyManager.KeyError: return ofKey(error)
        case is CancellationError: return .interrupted
        default: return ofSystem(error as NSError)
        }
    }

    private static func ofKey(_ error: VaultKeyManager.KeyError) -> AppLogCause {
        switch error {
        case .keyMissing: return .keyMissing
        case .keychain(let status), .keyNotRestored(let status): return .keyStore(code: status)
        case .biometryUnavailable: return .deviceAuthUnavailable
        case .vaultNotOpened: return .keyStore(code: errSecNotAvailable)
        case .iCloudSyncUnavailable: return .keyStore(code: errSecMissingEntitlement)
        case .otherKeyInICloud, .otherOwnCopy: return .keyStore(code: errSecDuplicateItem)
        case .throwAwayKey: return .keyStore(code: errSecNotAvailable)
        case .cancelled: return .interrupted
        }
    }

    private static func ofSystem(_ error: NSError) -> AppLogCause {
        switch error.domain {
        case "CloudSync": // `CloudSyncManager`: 2 = no folder picked yet, 5 = the picked one is gone
            if let underlying = error.userInfo[NSUnderlyingErrorKey] as? Error { return of(underlying) }
            return error.code == 2 || error.code == 5 ? .notFound : .unknown
        case NSCocoaErrorDomain:
            switch CocoaError.Code(rawValue: error.code) {
            case .fileReadNoPermission, .fileWriteNoPermission: return .accessDenied
            case .fileNoSuchFile, .fileReadNoSuchFile: return .notFound
            case .userCancelled: return .interrupted
            default: return .file(code: Int32(exactly: error.code))
            }
        case NSOSStatusErrorDomain: // the key stores (`EnableBankingKeyStore`)
            return Int32(exactly: error.code).map { .keyStore(code: $0) } ?? .unknown
        case NSPOSIXErrorDomain:
            let code = Int32(exactly: error.code)
            if code == EACCES || code == EPERM { return .accessDenied }
            return code == ENOENT ? .notFound : .file(code: code)
        default:
            return .unknown
        }
    }
}
