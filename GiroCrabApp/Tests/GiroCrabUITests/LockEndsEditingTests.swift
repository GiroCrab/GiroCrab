#if os(macOS)
import AppKit
import XCTest
@testable import GiroCrabUI

/// Every way from the main view to the lock screen ends text editing first: AppKit crashes when the
/// toolbar goes away while its search field is being edited (`ToolbarSearch.endEditing`).
@MainActor
final class LockEndsEditingTests: XCTestCase {
    private var model: AppModel!
    private var window: NSWindow!
    private var editing: Bool { window.firstResponder is NSText }

    override func setUp() async throws {
        _ = NSApplication.shared
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        // no real unlock: neither Keychain nor vault file
        model.requestOwnVaultUnlock = {}
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 200, height: 60),
                          styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let field = NSTextField(string: "Miete")
        window.contentView?.addSubview(field)
        window.makeFirstResponder(field)
        XCTAssertTrue(editing)
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws {
        window.close()
        window = nil
        model = nil
    }

    /// Whether the field was still being edited at the moment `vaultState` changed; nil without a change.
    private func editingWhenLeaving(_ leave: () -> Void) -> Bool? {
        let seen = Seen()
        let window = window!
        withObservationTracking { _ = model.vaultState } onChange: {
            MainActor.assumeIsolated { seen.editing = window.firstResponder is NSText }
        }
        leave()
        return seen.editing
    }

    @MainActor private final class Seen { var editing: Bool? }

    func testLockScreenPreview() {
        AppDefaults.store.set(false, forKey: "girocrab.hasRealData")
        XCTAssertEqual(editingWhenLeaving { model.previewLock() }, false)
        XCTAssertEqual(model.vaultState, .locked)
    }

    func testActionInTheOwnVault() {
        XCTAssertEqual(editingWhenLeaving { model.runInOwnVault {} }, false)
        XCTAssertEqual(model.vaultState, .locked)
    }

    func testKeyAdoptionFromTheDemo() {
        XCTAssertEqual(editingWhenLeaving { model.adoptSyncKey(String(repeating: "ab", count: 32)) }, false)
        XCTAssertEqual(model.vaultState, .locked)
    }

    func testDemoVaultThatDoesNotOpen() {
        setenv("GIROCRAB_DEMO_VAULT", "/nonexistent-\(UUID().uuidString)", 1)
        defer { unsetenv("GIROCRAB_DEMO_VAULT") }
        XCTAssertEqual(editingWhenLeaving { model.loadDemoData() }, false)
        guard case .failed = model.vaultState else { return XCTFail("expected .failed, got \(model.vaultState)") }
    }

    func testLockAndReset() {
        model.releaseVaultState() // both go through it before they change `vaultState`
        XCTAssertFalse(editing)
    }
}
#endif
