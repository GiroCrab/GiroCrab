import LocalAuthentication
import XCTest
@testable import GiroCrabUI

/// #3729: macOS can keep Touch ID locked until the Mac password was entered once, seen
/// after an update. The automatic unlock then waits instead of falling through to the password prompt.
@MainActor
final class AutoUnlockTests: XCTestCase {
    /// What macOS and the lock screen would report; `run()` starts the automatic unlock.
    private final class Device {
        var biometry = AutoUnlock.Biometry.usable
        var lockedOut: Bool {
            get { biometry == .lockedOut }
            set { biometry = newValue ? .lockedOut : .usable }
        }
        var active = true
        var stillLocked = true
        private(set) var prompts = 0
        private(set) var waiting = false
        private let stream = AsyncStream<Void>.makeStream()
        private var job: Task<Void, Never>?

        @MainActor func run() async {
            let gate = AutoUnlock(biometry: { self.biometry }, appActive: { self.active }, changes: { self.stream.stream })
            job = Task { @MainActor in
                await gate.run(stillLocked: { self.stillLocked }, onWaiting: { self.waiting = $0 }, unlock: { self.prompts += 1 })
            }
            await settle()
        }

        /// macOS reports a change (Touch ID state, or the app came to the front).
        @MainActor func change() async {
            stream.continuation.yield()
            await settle()
        }

        /// The lock screen goes away.
        @MainActor func close() async {
            job?.cancel()
            await job?.value
        }

        @MainActor private func settle() async {
            for _ in 0..<50 { await Task.yield() }
        }
    }

    func testPromptsAtOnceWhenBiometryIsAvailable() async {
        let device = Device()
        await device.run()
        XCTAssertEqual(device.prompts, 1)
        XCTAssertFalse(device.waiting)
    }

    func testWaitsWhileBiometryIsLockedOut() async {
        let device = Device()
        device.lockedOut = true
        await device.run()
        XCTAssertEqual(device.prompts, 0)
        XCTAssertTrue(device.waiting)
        // some other change, Touch ID is still locked
        await device.change()
        XCTAssertEqual(device.prompts, 0)
        XCTAssertTrue(device.waiting)
        await device.close()
    }

    func testPromptsOnceBiometryIsBack() async {
        let device = Device()
        device.lockedOut = true
        await device.run()
        XCTAssertEqual(device.prompts, 0)
        device.lockedOut = false
        await device.change()
        XCTAssertEqual(device.prompts, 1)
        XCTAssertFalse(device.waiting)
        await device.change()
        XCTAssertEqual(device.prompts, 1, "only one automatic prompt")
    }

    /// Lid closed or keyboard disconnected while waiting: prompting would open the password dialog.
    func testNoPromptWhenBiometryDisappearsWhileWaiting() async {
        let device = Device()
        device.lockedOut = true
        await device.run()
        device.biometry = .unavailable
        await device.change()
        XCTAssertEqual(device.prompts, 0)
        XCTAssertFalse(device.waiting, "Touch ID is not locked any more: the hint would be wrong")
        device.biometry = .usable
        await device.change()
        XCTAssertEqual(device.prompts, 1)
    }

    /// No Touch ID, none enrolled: waiting would never end, so it prompts as before.
    func testPromptsAtOnceWithoutBiometry() async {
        let device = Device()
        device.biometry = .unavailable
        await device.run()
        XCTAssertEqual(device.prompts, 1)
        XCTAssertFalse(device.waiting)
    }

    /// The prompt would pull GiroCrab in front of whatever the user is typing in.
    func testInTheBackgroundItPromptsOnlyWhenTheAppComesToTheFront() async {
        let device = Device()
        device.lockedOut = true
        device.active = false
        await device.run()
        device.lockedOut = false
        await device.change()
        XCTAssertEqual(device.prompts, 0)
        XCTAssertFalse(device.waiting, "Touch ID is back: the hint would be wrong")
        device.active = true
        await device.change()
        XCTAssertEqual(device.prompts, 1)
    }

    func testNoPromptWhenTheUserUnlockedMeanwhile() async {
        let device = Device()
        device.lockedOut = true
        await device.run()
        device.stillLocked = false
        device.lockedOut = false
        await device.change()
        XCTAssertEqual(device.prompts, 0)
        XCTAssertFalse(device.waiting)
    }

    func testNoPromptAfterTheLockScreenIsGone() async {
        let device = Device()
        device.lockedOut = true
        await device.run()
        await device.close()
        XCTAssertEqual(device.prompts, 0)
        XCTAssertFalse(device.waiting)
    }

    func testOnlyALockoutCountsAsLockedOut() {
        func state(_ code: LAError.Code) -> AutoUnlock.Biometry { AutoUnlock.biometry(canEvaluate: false, error: LAError(code)) }
        XCTAssertEqual(state(.biometryLockout), .lockedOut)
        XCTAssertEqual(state(.biometryNotAvailable), .unavailable)
        XCTAssertEqual(state(.biometryNotEnrolled), .unavailable)
        XCTAssertEqual(AutoUnlock.biometry(canEvaluate: false, error: nil), .unavailable)
        XCTAssertEqual(AutoUnlock.biometry(canEvaluate: true, error: nil), .usable)
    }
}
