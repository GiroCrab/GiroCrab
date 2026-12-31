import Foundation
import GiroCrabCore

extension AppModel {
    /// After locking: gives the space of deleted documents back to the disk (core
    /// `free_unused_space`, #4113). `v` is no longer shown, so nobody waits for it, except an
    /// unlock for a moment (`waitForBackupWork`). A failure leaves the vault as it was and the
    /// next lock tries again: nothing to tell the user.
    func freeUnusedSpace(of v: Vault) {
        freeingVault = v
        #if os(iOS)
        let background = BackgroundTask(name: "GiroCrab storage") { [weak v] in v?.stopFreeingSpace() }
        #endif
        startBackupWork {
            #if os(iOS)
            defer { background.end() }
            #endif
            let cloud = CloudSyncManager.shared
            await cloud.waitForPendingFlush()
            guard !cloud.isSyncing else { return }
            try await Self.offMain {
                let folder = URL(fileURLWithPath: v.filePath()).deletingLastPathComponent()
                let free = try folder.resourceValues(forKeys: [.volumeAvailableCapacityKey]).volumeAvailableCapacity ?? 0
                _ = try v.freeUnusedSpace(freeDiskBytes: UInt64(max(0, free)))
            }
        }
    }
}
