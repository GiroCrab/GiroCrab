#if os(macOS)
import AppKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// A key or password in clear text (`SecretText`) is hidden in every privacy
/// scope, and the backup sheet with its suggested password goes when the vault locks.
@MainActor
final class SecretVisibilityTests: XCTestCase {
    /// Without the underscore of a real key: PDFKit ends the line there.
    private static let secret = "gcapi4711"

    private func secret(_ redaction: ReportRedaction, hasSecret: Bool = true) -> some View {
        SecretText(text: Self.secret, hasSecret: hasSecret).environment(\.reportRedaction, redaction)
    }

    func testASecretIsHiddenInEveryPrivacyScope() throws {
        XCTAssertEqual(try DrawnContent(secret([])).text, Self.secret, "precondition: visible without privacy mode")
        for scope in PrivacyMode.Scope.allCases {
            try assertMasked(secret(PrivacyMode.redaction(enabled: true, scope: scope)))
        }
    }

    func testAnEntryWithoutAKeyStaysReadable() throws {
        for scope in PrivacyMode.Scope.allCases {
            let shown = secret(PrivacyMode.redaction(enabled: true, scope: scope), hasSecret: false)
            XCTAssertEqual(try DrawnContent(shown).text, Self.secret, "scope \(scope)")
        }
    }

    @Observable final class Presentation { var shown = true }

    private struct Host: View {
        @Bindable var presentation: Presentation
        var body: some View {
            Color.clear.frame(width: 400, height: 300)
                .sheet(isPresented: $presentation.shown) { BackupPasswordSheet(restoring: false) { _ in } }
        }
    }

    private func wait(for what: String, _ condition: () -> Bool) async throws {
        for _ in 0..<300 {
            if condition() { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("timed out: \(what)")
    }

    func testLockingClosesTheBackupSheet() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--fresh-vault"], environment: [:]))
        XCTAssertTrue(model.isUnlocked && model.holdsRealData, "precondition: own vault, unlocked")
        let presentation = Presentation()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0 // nothing flashes up on the developer's screen
        window.contentView = NSHostingView(rootView: Host(presentation: presentation).environment(model))
        window.orderFront(nil)
        defer {
            window.attachedSheet.map(window.endSheet)
            window.orderOut(nil)
            window.contentView = nil
        }
        try await wait(for: "sheet") { window.attachedSheet != nil }
        window.attachedSheet?.alphaValue = 0
        XCTAssertTrue(presentation.shown)
        model.lock()
        XCTAssertFalse(model.isUnlocked)
        try await wait(for: "sheet closed") { !presentation.shown }
    }
}
#endif
