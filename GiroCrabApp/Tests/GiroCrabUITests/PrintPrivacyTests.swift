// test: serial-defaults
import XCTest
#if os(macOS)
import WebKit
#endif
@testable import GiroCrabUI

/// Main-actor flag for permission closures (Sendable as a main-actor class).
@MainActor
private final class Gate {
    var open = true
}

@MainActor
final class PrintPrivacyTests: XCTestCase {
    /// `PrintSheet.print()` is gated by `exportAllowed`: allowed with an unlocked vault and privacy
    /// mode off, false with privacy mode on, so the print panel (and its "Save as PDF") is never reached.
    func testPrivacyModeBlocksPrintAndExport() {
        let previous = AppDefaults.store.object(forKey: PrivacyMode.enabledKey)
        defer {
            if let previous {
                AppDefaults.store.set(previous, forKey: PrivacyMode.enabledKey)
            } else {
                AppDefaults.store.removeObject(forKey: PrivacyMode.enabledKey)
            }
        }
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        AppDefaults.store.set(false, forKey: PrivacyMode.enabledKey)
        XCTAssertTrue(model.isUnlocked)
        XCTAssertTrue(model.exportAllowed, "baseline: unlocked demo vault without privacy mode")

        AppDefaults.store.set(true, forKey: PrivacyMode.enabledKey)
        XCTAssertFalse(model.exportAllowed)
    }

    #if os(macOS)
    /// Without permission the printer does not even load the report.
    func testPrinterDoesNotLoadWithoutPermission() {
        let printer = HTMLPrinter()
        printer.print(html: "<p>Report</p>", jobName: "Test", paper: .a4, allowed: { false })
        XCTAssertFalse(printer.isPending)
    }

    /// Permission lost while the report loads (privacy mode on / vault locked): the finished load
    /// is dropped and the print panel is not opened.
    func testPrinterDropsJobWhenPermissionIsLostDuringLoad() {
        let printer = HTMLPrinter()
        let gate = Gate()
        printer.print(html: "<p>Report</p>", jobName: "Test", paper: .a4, allowed: { gate.open })
        XCTAssertTrue(printer.isPending)

        gate.open = false
        printer.webView(WKWebView(), didFinish: nil)
        XCTAssertFalse(printer.isPending)
    }
    #endif
}
