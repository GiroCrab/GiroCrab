#if os(macOS)
import XCTest
import Foundation
import WebKit
import GiroCrabCore
@testable import GiroCrabUI

// Synthetic data only. No WebKit login or bank contact.
@MainActor
final class DABManualSheetTests: XCTestCase {
    private let number = "000000001234"

    private func cash(_ currency: String = "EUR", balance: String = "12,34", opening: String? = nil,
                      number: String? = nil) -> [String: Any] {
        ["number": number ?? self.number,
         "cash": [["Saldo per 09.01.2026", balance, currency],
                  ["Buchungssaldo per 01.01.2026", opening ?? balance, currency]]]
    }

    private func depot(_ rows: [[String]] = [], total: String = "0,00 EUR") -> [String: Any] {
        ["number": number, "depot": ["positions": rows, "total": total]]
    }

    func testConfirmationBindsExactSelectionAndCurrency() throws {
        let expected = try XCTUnwrap(DABManualCapture(cash()))
        XCTAssertEqual(expected.reference, "cash:" + number)
        XCTAssertEqual(expected, DABManualCapture(cash()))
        XCTAssertNotEqual(expected, DABManualCapture(cash("CHF")))
        XCTAssertNotEqual(expected, DABManualCapture(cash(balance: "12,35")))
        XCTAssertNotEqual(expected, DABManualCapture(cash(number: "000000001235")))
        XCTAssertNotEqual(expected, DABManualCapture(depot()))
        let payload = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(expected.json.utf8)) as? [String: Any])
        XCTAssertEqual(payload["currency"] as? String, "EUR")
        XCTAssertEqual(payload["balance"] as? String, "12,34")
        XCTAssertEqual(payload["date"] as? String, "09.01.2026")
        XCTAssertEqual(payload["rows"] as? [[String]], [])
    }

    func testUnreconciledOrAmbiguousSelectionCannotBeConfirmed() {
        XCTAssertNil(DABManualCapture(cash(opening: "12,33")))
        XCTAssertNil(DABManualCapture(cash("ZZZ")))
        XCTAssertNil(DABManualCapture(cash(number: "123")))
        var both = cash()
        both["depot"] = depot()["depot"]
        XCTAssertNil(DABManualCapture(both))
        XCTAssertNil(DABManualCapture(["number": number, "depot": ["error": "D12"]]))
        XCTAssertNil(DABManualCapture(depot([["malformed"]])))
    }

    func testManualImportDoesNotMarkWholeConnectionAsFresh() async throws {
        // Only a local fixture is imported, without a bank or policy download.
        clearBankingBlock()
        defer { clearBankingBlock() }
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: folder) }
        let vault = try Vault.open(path: folder.appendingPathComponent("test.girocrab").path,
                                   key: Data(repeating: 0x54, count: 32))
        let id = try vault.addBankConnection(connector: .dab, displayName: "DAB test", loginName: "DAB fixture")
        let token = try vault.dabSyncIncarnation(connectionId: id)
        let product = try XCTUnwrap(DABManualCapture(cash()))
        // Even a confirmed local snapshot must obey the production policy gate.
        setBankingBlock(all: false, connectorIds: ["dab"], message: "Blocked in test")
        XCTAssertThrowsError(try vault.importDabSnapshot(connectionId: id, incarnation: token, snapshotJson: product.json)) { error in
            guard let core = error as? CoreError, case .BankingBlocked = core else {
                return XCTFail("Expected the banking policy to block import: \(error)")
            }
        }
        clearBankingBlock()
        // The core's synthetic fixture uses the same production entry point.
        let summary = try vault.importDabSnapshot(connectionId: id, incarnation: token, snapshotJson: product.json)
        XCTAssertEqual(summary.accountsUpdated, 1)
        XCTAssertNil(try vault.listBankConnections().first { $0.id == id }?.lastSyncUnix)
        XCTAssertThrowsError(try vault.importDabSnapshot(connectionId: id, incarnation: token + 1, snapshotJson: product.json))
    }

    func testCancelledNavigationOnlyRestoresAllowedIdlePage() {
        let bank = URL(string: "https://b2b.dab-bank.de/Tradingcenter/")
        XCTAssertTrue(DABManualBrowser.canCapturePage(sessionAllowed: true, loading: false, url: bank))
        XCTAssertFalse(DABManualBrowser.canCapturePage(sessionAllowed: true, loading: true, url: bank))
        XCTAssertFalse(DABManualBrowser.canCapturePage(sessionAllowed: false, loading: false, url: bank))
        XCTAssertFalse(DABManualBrowser.canCapturePage(sessionAllowed: true, loading: false, url: nil))
        XCTAssertFalse(DABManualBrowser.canCapturePage(sessionAllowed: true, loading: false,
                                                        url: URL(string: "https://example.invalid/")))
    }

    func testReportAndPrivacyMaskPreserveLocalDemoPage() async throws {
        let browser = DABManualBrowser()
        defer { browser.stop() }
        browser.showDemo()
        var loaded = false
        for _ in 0..<200 {
            if (try? await browser.web.evaluateJavaScript("document.querySelector('h1')?.textContent")) as? String
                == "DAB Tradingcenter · Demo", !browser.web.isLoading { loaded = true; break }
            try await Task.sleep(for: .milliseconds(50))
        }
        XCTAssertTrue(loaded)
        browser.setReportMasked(true)
        XCTAssertTrue(browser.web.isHidden)
        let maskedCapture = try await browser.capture()
        XCTAssertNil(maskedCapture)
        browser.setReportMasked(false)
        XCTAssertFalse(browser.web.isHidden)
        let text = try await browser.web.evaluateJavaScript("document.querySelector('h1')?.textContent") as? String
        XCTAssertEqual(text, "DAB Tradingcenter · Demo")
    }

    func testCommittedImportRefreshesOnlyOriginalVaultAfterCancellation() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let pin = try XCTUnwrap(model.pinVault())
        let oldRevision = model.vaultRevision
        let privacy = AppDefaults.store.object(forKey: PrivacyMode.enabledKey)
        defer { AppDefaults.store.set(privacy, forKey: PrivacyMode.enabledKey) }
        AppDefaults.store.set(true, forKey: PrivacyMode.enabledKey)
        let logVersion = model.syncLogVersion
        let job = Task { @MainActor in model.refreshDABManualImport(pin: pin, revision: oldRevision) }
        job.cancel()
        let refreshed = await job.value
        XCTAssertTrue(refreshed)
        XCTAssertEqual(model.syncLogVersion, logVersion + 1)

        // Restoring the same handle advances the revision too.
        model.useVault(try XCTUnwrap(model.vault), demo: true)
        let afterRestore = model.syncLogVersion
        XCTAssertFalse(model.refreshDABManualImport(pin: pin, revision: oldRevision))
        XCTAssertEqual(model.syncLogVersion, afterRestore)
        let other = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let otherPin = try XCTUnwrap(other.pinVault())
        XCTAssertFalse(model.refreshDABManualImport(pin: otherPin, revision: model.vaultRevision))
        XCTAssertEqual(model.syncLogVersion, afterRestore)
    }

    func testDABIsManualOnly() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        // The fixture uses no online policy or bank transport. Keep the
        // process-wide gate deterministic rather than relying on network access.
        model.bankingPolicy = BankingPolicy(publicKeys: [], store: MemoryBankingPolicyStore(),
                                            fetcher: nil, bundled: nil, distribution: .developerID,
                                            bundleVersion: "1")
        defer { clearBankingBlock() }
        let privacy = AppDefaults.store.object(forKey: PrivacyMode.enabledKey)
        defer { AppDefaults.store.set(privacy, forKey: PrivacyMode.enabledKey) }
        AppDefaults.store.set(false, forKey: PrivacyMode.enabledKey)
        let vault = try XCTUnwrap(model.vault)
        let id = try vault.addBankConnection(connector: .dab, displayName: "DAB Test", loginName: "DAB-Label")
        model.reloadAccounts()
        model.demoActive = false
        let c = try XCTUnwrap(model.connections.first { $0.id == id })
        XCTAssertTrue(model.usesPortal(c))
        XCTAssertFalse(model.offersSyncAllPortal(c))
        XCTAssertFalse(model.supportsSyncSchedule(c))
        XCTAssertFalse(model.syncAllConnections().contains { $0.id == id })
        XCTAssertFalse(model.supportsAccountSync(c))
        let pin = try XCTUnwrap(model.pinVault())
        let revision = model.vaultRevision
        XCTAssertFalse(model.dabManualSessionCurrent(c, pin: pin, revision: revision))
        model.webLoginConnection = c
        // A current session is allowed; the otherwise identical stale one is not.
        XCTAssertTrue(model.dabManualSessionCurrent(c, pin: pin, revision: revision))
        XCTAssertTrue(model.dabManualCaptureAllowed(c, pin: pin, revision: revision))
        // Privacy mode must not lose the bank page or allow a capture.
        AppDefaults.store.set(true, forKey: PrivacyMode.enabledKey)
        XCTAssertTrue(model.dabManualSessionCurrent(c, pin: pin, revision: revision))
        XCTAssertFalse(model.dabManualCaptureAllowed(c, pin: pin, revision: revision))
        XCTAssertFalse(model.dabManualSessionCurrent(c, pin: pin, revision: revision - 1))
        AppDefaults.store.set(false, forKey: PrivacyMode.enabledKey)
        XCTAssertTrue(model.dabManualCaptureAllowed(c, pin: pin, revision: revision))
        model.webLoginConnection = nil
        XCTAssertFalse(model.dabManualSessionCurrent(c, pin: pin, revision: revision))
        XCTAssertFalse(model.dabManualCaptureAllowed(c, pin: pin, revision: revision))
        model.demoActive = true
    }
}
#endif
