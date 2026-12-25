#if os(macOS)
import AppKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// A key or password in clear text (`SecretText`) is hidden in every privacy
/// scope, and the backup sheet with its suggested password goes when the vault locks.
@MainActor
final class SecretVisibilityTests: XCTestCase {
    private func pixels(_ view: some View, _ redaction: ReportRedaction) throws -> Data {
        let renderer = ImageRenderer(content: view.environment(\.reportRedaction, redaction)
            .frame(width: 300, height: 40).background(Color.white))
        return try XCTUnwrap(renderer.cgImage?.dataProvider?.data as Data?)
    }

    /// Two secrets of the same length in the same monospaced font leave the same picture.
    /// One step of 255 per channel is allowed: the first rendering of the smudge's
    /// gradient can be rounded differently, even for the same text.
    private func hides(_ redaction: ReportRedaction, hasSecret: Bool = true) throws -> Bool {
        let a = SecretText(text: "gcapi_aaaaaaaa", hasSecret: hasSecret).font(.system(.body, design: .monospaced))
        let b = SecretText(text: "gcapi_wwwwwwww", hasSecret: hasSecret).font(.system(.body, design: .monospaced))
        let (first, second) = (try pixels(a, redaction), try pixels(b, redaction))
        return first.count == second.count
            && zip(first, second).allSatisfy { abs(Int($0) - Int($1)) <= 1 }
    }

    func testASecretIsHiddenInEveryPrivacyScope() throws {
        XCTAssertFalse(try hides([]), "precondition: visible without privacy mode")
        for scope in PrivacyMode.Scope.allCases {
            XCTAssertTrue(try hides(PrivacyMode.redaction(enabled: true, scope: scope)), "scope \(scope)")
        }
    }

    func testAnEntryWithoutAKeyStaysReadable() throws {
        for scope in PrivacyMode.Scope.allCases {
            XCTAssertFalse(try hides(PrivacyMode.redaction(enabled: true, scope: scope), hasSecret: false), "scope \(scope)")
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
