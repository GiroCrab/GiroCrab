import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Settings edited in the Settings window are written off the main thread.
@MainActor
final class SettingsSaveTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        XCTAssertNil(model.errorMessage)
    }

    override func tearDown() async throws { model = nil }

    private func awaitProvider(_ expected: String) async {
        for _ in 0..<300 {
            if model.logoProvider == expected { return }
            try? await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("The background save did not publish logo provider \(expected)")
    }

    func testBackgroundSaveReachesVaultAndPublishes() async throws {
        model.saveSettingInBackground("merchants.online_logos", "duckduckgo")
        await awaitProvider("duckduckgo")
        XCTAssertEqual(try XCTUnwrap(model.vault).onlineLogoProvider(), "duckduckgo")
        XCTAssertNil(model.errorMessage)
    }

    func testQuickEditsKeepTheirOrder() async throws {
        model.saveSettingInBackground("merchants.online_logos", "google")
        model.saveSettingInBackground("merchants.online_logos", "off")
        model.saveSettingInBackground("merchants.online_logos", "duckduckgo")
        await awaitProvider("duckduckgo")
        // let a possibly out-of-order earlier write finish, then check the final state
        try await Task.sleep(for: .milliseconds(200))
        XCTAssertEqual(try XCTUnwrap(model.vault).onlineLogoProvider(), "duckduckgo")
        XCTAssertEqual(model.logoProvider, "duckduckgo")
    }

    #if os(macOS)
    func testDocumentFolderIsCreatedOffMainAndSwitchOffClears() async throws {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("girocrab-mirror-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: url) }
        model.setDocumentMirror(url)
        XCTAssertEqual(model.documentMirrorPath, url.path)  // the switch reacts at once
        for _ in 0..<300 where !FileManager.default.fileExists(atPath: url.path) {
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertTrue(FileManager.default.fileExists(atPath: url.path))
        XCTAssertNil(model.errorMessage)
        model.setDocumentMirror(nil)
        XCTAssertNil(model.documentMirrorPath)
    }

    /// #1742: a copy requested while one is running (a sync finishing in between) is not lost:
    /// the running one is followed by another, so a document that arrived meanwhile reaches the folder.
    func testACopyRequestedDuringARunFollowsIt() async throws {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("girocrab-mirror-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: url) }
        let vault = try XCTUnwrap(model.vault)
        let booking = try XCTUnwrap(vault.listTransactions(filter: model.currentFilter).transactions.first)
        _ = try vault.attachDocumentToBooking(bookingId: booking.id, fileName: "beleg.pdf",
                                              bytes: Data("%PDF-1.4 beleg".utf8))
        model.demoActive = false  // stands in for the own vault: the demo never copies
        model.documentMirrorPath = url.path
        func head(_ status: String?) -> String? { status?.components(separatedBy: " (").first }

        model.mirrorDocumentsIfEnabled()  // starts a run that copies the receipt
        model.mirrorDocumentsIfEnabled()  // requested while it runs
        for _ in 0..<500 where model.mirrorRunning || model.documentMirrorStatus == nil {
            try await Task.sleep(for: .milliseconds(10))
        }
        for _ in 0..<50 { try await Task.sleep(for: .milliseconds(10)) }  // a follow-up run, if any
        let afterBoth = head(model.documentMirrorStatus)

        // what a run says when nothing is left to copy
        model.mirrorDocumentsIfEnabled()
        for _ in 0..<500 where model.mirrorRunning { try await Task.sleep(for: .milliseconds(10)) }
        for _ in 0..<50 { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(afterBoth, head(model.documentMirrorStatus), "the second request was dropped")
    }
    #endif
}
