import Foundation
import LocalAuthentication
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Starts the lock screen's automatic unlock at the right moment (#3729).
///
/// macOS can keep Touch ID locked until the Mac password was entered once, seen after an update.
/// Prompting then goes straight to the password dialog, so the automatic unlock waits
/// until Touch ID is usable again. The unlock button is not affected.
@MainActor
struct AutoUnlock {
    enum Biometry {
        case usable
        /// Locked by the system until the password is entered; ends by itself.
        case lockedOut
        /// None, not enrolled or out of reach (closed lid, keyboard disconnected).
        case unavailable
    }

    var biometry: () -> Biometry
    /// The app is in front (never behind the Mac's lock screen).
    var appActive: () -> Bool
    /// One element whenever `biometry` or `appActive` may have changed.
    var changes: () -> AsyncStream<Void>

    /// Returns once `unlock` was called, the vault is no longer locked, or the task was cancelled.
    func run(stillLocked: () -> Bool, onWaiting: (Bool) -> Void, unlock: () -> Void) async {
        // Observing starts before the first check: no change in between is lost.
        let changes = changes()
        // Without biometry there is nothing to wait for.
        guard biometry() == .lockedOut else { return unlock() }
        onWaiting(true)
        defer { onWaiting(false) }
        for await _ in changes {
            guard !Task.isCancelled, stillLocked() else { return }
            let biometry = biometry()
            onWaiting(biometry == .lockedOut)
            // Anything but `usable` would open the password dialog unasked. In the
            // background the prompt would interrupt the user in another app.
            if biometry == .usable && appActive() { return unlock() }
        }
    }

    static func biometry(canEvaluate: Bool, error: Error?) -> Biometry {
        if canEvaluate { return .usable }
        return (error as? LAError)?.code == .biometryLockout ? .lockedOut : .unavailable
    }

    static let system = AutoUnlock(
        biometry: {
            guard VaultKeyManager.unlockAsksForBiometry else { return .usable }
            var error: NSError?
            let canEvaluate = LAContext().canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error)
            return biometry(canEvaluate: canEvaluate, error: error)
        },
        appActive: {
            #if os(macOS)
            NSApplication.shared.isActive
            #else
            UIApplication.shared.applicationState == .active
            #endif
        },
        changes: {
            let (stream, continuation) = AsyncStream.makeStream(of: Void.self, bufferingPolicy: .bufferingNewest(1))
            let observer = EnvironmentObserver { continuation.yield() }
            LAEnvironment.currentUser.addObserver(observer)
            #if os(macOS)
            let didBecomeActive = NSApplication.didBecomeActiveNotification
            #else
            let didBecomeActive = UIApplication.didBecomeActiveNotification
            #endif
            let activation = Task {
                for await _ in NotificationCenter.default.notifications(named: didBecomeActive).map({ _ in () }) {
                    continuation.yield()
                }
            }
            // The environment does not keep its observers alive; this closure does.
            continuation.onTermination = { _ in
                activation.cancel()
                LAEnvironment.currentUser.removeObserver(observer)
            }
            return stream
        }
    )

    private final class EnvironmentObserver: NSObject, LAEnvironment.Observer, Sendable {
        private let onChange: @Sendable () -> Void
        init(onChange: @escaping @Sendable () -> Void) { self.onChange = onChange }
        func environment(_ environment: LAEnvironment, stateDidChangeFromOldState oldState: LAEnvironment.State) { onChange() }
    }
}
