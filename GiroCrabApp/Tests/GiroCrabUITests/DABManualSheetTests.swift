#if os(macOS)
import XCTest
import Foundation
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
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: folder) }
        let vault = try Vault.open(path: folder.appendingPathComponent("test.girocrab").path,
                                   key: Data(repeating: 0x54, count: 32))
        let id = try vault.addBankConnection(connector: .dab, displayName: "DAB test", loginName: "demo")
        let token = try vault.dabSyncIncarnation(connectionId: id)
        let product = try XCTUnwrap(DABManualCapture(cash()))
        // The core's synthetic fixture uses the same production entry point.
        let summary = try vault.importDabSnapshot(connectionId: id, incarnation: token, snapshotJson: product.json)
        XCTAssertEqual(summary.accountsUpdated, 1)
        XCTAssertNil(try vault.listBankConnections().first { $0.id == id }?.lastSyncUnix)
        XCTAssertThrowsError(try vault.importDabSnapshot(connectionId: id, incarnation: token + 1, snapshotJson: product.json))
    }

    func testDABIsManualOnly() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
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
        // The policy may block a real connection in this isolated test; a stale
        // revision is nevertheless always rejected even if the sheet opens.
        XCTAssertFalse(model.dabManualSessionCurrent(c, pin: pin, revision: revision - 1))
        model.webLoginConnection = nil
        model.demoActive = true
    }
}
#endif
