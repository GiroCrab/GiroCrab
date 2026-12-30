#if os(macOS)
import AppKit
import XCTest
@testable import GiroCrabUI

@MainActor
final class VaultKeyPasteboardTests: XCTestCase {
    private let key = Data(repeating: 7, count: 32).base64EncodedString()

    private func scratchPasteboard() -> NSPasteboard {
        NSPasteboard(name: NSPasteboard.Name("de.girocrab.test.\(UUID().uuidString)"))
    }

    func testKeyIsNeverOfferedAsPlainText() {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        XCTAssertTrue(VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb), "reports that it worked")
        XCTAssertNil(pb.string(forType: .string), "the key must not be readable as text")
        XCTAssertEqual(VaultKeyManager.keyFromPasteboard(pb), key)
    }

    func testKeyIsMarkedConcealedForClipboardManagers() {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb)
        let types = pb.types?.map(\.rawValue) ?? []
        XCTAssertTrue(types.contains("org.nspasteboard.ConcealedType"))
    }

    /// Transient would keep the key off Universal Clipboard, the only way to the other device (#1138).
    func testKeyIsNotMarkedTransient() {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb)
        XCTAssertFalse((pb.types?.map(\.rawValue) ?? []).contains("org.nspasteboard.TransientType"))
    }

    func testPlainTextIsNeverTaken() {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        pb.clearContents()
        pb.setString(key, forType: .string)
        XCTAssertNil(VaultKeyManager.keyFromPasteboard(pb), "a hash or token on the clipboard must not pass as the key")
    }

    func testInvalidKeyTypeIsRejected() {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        VaultKeyManager.copyKeyToPasteboard("kein Schlüssel", pasteboard: pb)
        XCTAssertNil(VaultKeyManager.keyFromPasteboard(pb))
    }

    /// A copy received via Universal Clipboard has no timer here, so reading it removes it.
    func testReadingTheKeyClearsThePasteboard() {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb)
        XCTAssertEqual(VaultKeyManager.keyFromPasteboard(pb), key)
        XCTAssertNil(pb.data(forType: NSPasteboard.PasteboardType(VaultKeyManager.keyPasteboardType)))
    }

    /// Access key, MCP entry and backup password are pasted into other programs: text
    /// stays readable, but clipboard histories and the payment suggestion skip it.
    func testSecretTextIsMarkedForClipboardManagers() {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        VaultKeyManager.copySecretToPasteboard("gcapi_demo", pasteboard: pb)
        XCTAssertEqual(pb.string(forType: .string), "gcapi_demo")
        let types = pb.types?.map(\.rawValue) ?? []
        XCTAssertTrue(types.contains("org.nspasteboard.ConcealedType"))
        XCTAssertTrue(types.contains("org.nspasteboard.TransientType"))
        XCTAssertTrue(ClipboardPaymentCheck.isSkipped(types: types))
    }

    /// The 60 s timer dies with the app, so quitting removes the key; what was copied since stays.
    func testQuittingClearsTheKeyOnly() {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb)
        NotificationCenter.default.post(name: NSApplication.willTerminateNotification, object: nil)
        XCTAssertNil(VaultKeyManager.keyFromPasteboard(pb))

        VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb)
        pb.clearContents()
        pb.setString("später kopiert", forType: .string)
        NotificationCenter.default.post(name: NSApplication.willTerminateNotification, object: nil)
        XCTAssertEqual(pb.string(forType: .string), "später kopiert")
    }

    func testQuittingClearsTheSecretOnly() {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        VaultKeyManager.copySecretToPasteboard("gcapi_demo", pasteboard: pb)
        NotificationCenter.default.post(name: NSApplication.willTerminateNotification, object: nil)
        XCTAssertNil(pb.string(forType: .string))

        VaultKeyManager.copySecretToPasteboard("gcapi_demo", pasteboard: pb)
        pb.clearContents()
        pb.setString("später kopiert", forType: .string)
        NotificationCenter.default.post(name: NSApplication.willTerminateNotification, object: nil)
        XCTAssertEqual(pb.string(forType: .string), "später kopiert")
    }

    func testSecretIsClearedWhenItsTimeIsUp() async throws {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        VaultKeyManager.copySecretToPasteboard("gcapi_demo", pasteboard: pb, lifetime: .milliseconds(100))
        XCTAssertEqual(pb.string(forType: .string), "gcapi_demo")
        try await earlierTimersHaveRun()
        XCTAssertNil(pb.string(forType: .string))
    }

    /// Another app copies something while the secret is being written, or later.
    func testSecretTimerKeepsWhatWasCopiedSince() async throws {
        let (during, later) = (scratchPasteboard(), scratchPasteboard())
        defer { during.releaseGlobally(); later.releaseGlobally() }
        object_setClass(during, OvertakenPasteboard.self)
        VaultKeyManager.copySecretToPasteboard("gcapi_demo", pasteboard: during, lifetime: .milliseconds(100))
        VaultKeyManager.copySecretToPasteboard("gcapi_demo", pasteboard: later, lifetime: .milliseconds(100))
        later.clearContents()
        later.setString("später kopiert", forType: .string)
        try await earlierTimersHaveRun()
        XCTAssertEqual(during.string(forType: .string), "von einer anderen App")
        XCTAssertEqual(later.string(forType: .string), "später kopiert")
    }

    /// Returns once every timer that was due earlier has cleaned up: a copy on another pasteboard, due later, is gone.
    private func earlierTimersHaveRun() async throws {
        let later = scratchPasteboard()
        defer { later.releaseGlobally() }
        VaultKeyManager.copyKeyToPasteboard(key, pasteboard: later, lifetime: .milliseconds(200))
        for _ in 0..<250 where holdsKey(later) { try await Task.sleep(for: .milliseconds(20)) }
        XCTAssertFalse(holdsKey(later))
    }

    private func holdsKey(_ pb: NSPasteboard) -> Bool {
        pb.data(forType: NSPasteboard.PasteboardType(VaultKeyManager.keyPasteboardType)) != nil
    }

    /// The clean-up compares this count: writing the contents must not move it.
    func testWritingTheKeyKeepsTheChangeCount() {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        pb.clearContents()
        let count = pb.declareTypes([.init(VaultKeyManager.keyPasteboardType)], owner: nil)
        XCTAssertTrue(pb.setData(Data(key.utf8), forType: .init(VaultKeyManager.keyPasteboardType)))
        XCTAssertEqual(pb.changeCount, count)
    }

    func testKeyIsClearedWhenItsTimeIsUp() async throws {
        XCTAssertEqual(VaultKeyManager.keyClipboardLifetime, 60)
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        XCTAssertTrue(VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb, lifetime: .milliseconds(100)))
        XCTAssertTrue(holdsKey(pb))
        for _ in 0..<250 where holdsKey(pb) { try await Task.sleep(for: .milliseconds(20)) }
        XCTAssertFalse(holdsKey(pb))
    }

    func testTimerKeepsWhatWasCopiedSince() async throws {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb, lifetime: .milliseconds(100))
        pb.clearContents()
        pb.setString("später kopiert", forType: .string)
        try await earlierTimersHaveRun()
        XCTAssertEqual(pb.string(forType: .string), "später kopiert")
    }

    /// The timer of an earlier copy leaves the later one alone.
    func testEarlierTimerKeepsALaterCopy() async throws {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb, lifetime: .milliseconds(100))
        VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb)
        try await earlierTimersHaveRun()
        XCTAssertTrue(holdsKey(pb), "the first timer has run out by now")
    }

    /// The clean-up starts only after the time is up (the Mac slept): it must not wait for that long again.
    func testLateCleanUpDoesNotStartANewWait() async throws {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb, lifetime: .milliseconds(500))
        usleep(550_000) // holds up the main thread, so the clean-up cannot start
        XCTAssertTrue(holdsKey(pb))
        try await earlierTimersHaveRun()
        XCTAssertFalse(holdsKey(pb))
    }

    /// Once the time is up nothing is left that looks at the pasteboard on quitting.
    func testQuittingAfterTheTimerLeavesThePasteboardAlone() async throws {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        object_setClass(pb, WatchedPasteboard.self)
        VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb, lifetime: .milliseconds(100))
        WatchedPasteboard.reads = 0
        NotificationCenter.default.post(name: NSApplication.willTerminateNotification, object: nil)
        XCTAssertGreaterThan(WatchedPasteboard.reads, 0, "before that it does")
        // the timer of this copy: it stops watching for the quitting, then looks at the count
        WatchedPasteboard.reads = 0
        for _ in 0..<600 where WatchedPasteboard.reads == 0 { try await Task.sleep(for: .milliseconds(50)) }
        XCTAssertGreaterThan(WatchedPasteboard.reads, 0)
        WatchedPasteboard.reads = 0
        NotificationCenter.default.post(name: NSApplication.willTerminateNotification, object: nil)
        XCTAssertEqual(WatchedPasteboard.reads, 0)
    }

    func testQuittingClearsARepeatedCopy() {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb)
        VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb)
        NotificationCenter.default.post(name: NSApplication.willTerminateNotification, object: nil)
        XCTAssertFalse(holdsKey(pb))
    }

    /// Refused after the key itself was written: neither this key nor an earlier one stays.
    func testRefusedCopyLeavesNoKey() {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb)
        object_setClass(pb, RefusingPasteboard.self)
        XCTAssertFalse(VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb))
        XCTAssertFalse(holdsKey(pb))
    }

    /// Another app copies something while the key is being written.
    func testRefusedCopyKeepsWhatAnotherAppCopied() {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        object_setClass(pb, OvertakenPasteboard.self)
        XCTAssertFalse(VaultKeyManager.copyKeyToPasteboard(key, pasteboard: pb))
        XCTAssertFalse(holdsKey(pb))
        XCTAssertEqual(pb.string(forType: .string), "von einer anderen App")
    }

    func testNothingToReadFromAnEmptyPasteboard() {
        let pb = scratchPasteboard()
        defer { pb.releaseGlobally() }
        XCTAssertNil(VaultKeyManager.keyFromPasteboard(pb))
    }
}

/// Takes the key, but not the marker written after it. No stored properties: tests turn
/// an existing pasteboard into this class.
private final class RefusingPasteboard: NSPasteboard {
    override func setData(_ data: Data?, forType type: NSPasteboard.PasteboardType) -> Bool {
        type.rawValue == "org.nspasteboard.ConcealedType" ? false : super.setData(data, forType: type)
    }
}

/// Counts how often its change count is read. No stored properties, see above.
private final class WatchedPasteboard: NSPasteboard {
    nonisolated(unsafe) static var reads = 0
    override var changeCount: Int {
        Self.reads += 1
        return super.changeCount
    }
}

/// Like macOS once another app owns the pasteboard: its contents stay, the write is refused.
private final class OvertakenPasteboard: NSPasteboard {
    override func setData(_ data: Data?, forType type: NSPasteboard.PasteboardType) -> Bool {
        guard type.rawValue == "org.nspasteboard.ConcealedType" else { return super.setData(data, forType: type) }
        clearContents()
        setString("von einer anderen App", forType: .string)
        return false
    }
}
#endif
