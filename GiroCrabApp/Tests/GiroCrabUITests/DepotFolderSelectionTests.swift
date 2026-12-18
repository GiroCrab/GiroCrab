import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// When a selection counts as a folder of only securities depots (`DepotGroupChart.depotIDs`): only
/// then the header shows the depots' value history and offers line and bars, no pie.
@MainActor
final class DepotFolderSelectionTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    private var securities: [Account] {
        model.allAccounts.filter { model.depotKind(of: $0.id) == .securities && !$0.isArchived }
    }

    private func account(_ kind: DepotKind?) throws -> Account {
        try XCTUnwrap(model.allAccounts.first { model.depotKind(of: $0.id) == kind && !$0.isArchived && $0.inTotal })
    }

    /// A new group holding `accounts`, selected and loaded.
    private func select(groupOf accounts: [Account]) async throws -> String {
        let first = try XCTUnwrap(accounts.first)
        let uuid = try XCTUnwrap(model.createUserGroup(name: "Depot-Ordner \(UUID().uuidString)", moving: first.id))
        for a in accounts.dropFirst() { model.moveAccount(a.id, to: uuid) }
        model.sidebarSelection = .userGroup(uuid)
        try await settleSelection()
        return uuid
    }

    func testAGroupOfOnlyDepotsIsADepotFolder() async throws {
        let depots = Array(securities.prefix(2))
        XCTAssertEqual(depots.count, 2, "demo has two securities depots")
        _ = try await select(groupOf: depots)
        XCTAssertEqual(Set(try XCTUnwrap(DepotGroupChart.depotIDs(model))), Set(depots.map(\.id)))
        XCTAssertEqual(DepotGroupChart.chartStyles(model), [.line, .bars])
    }

    func testAMixedGroupIsNoDepotFolder() async throws {
        _ = try await select(groupOf: [try XCTUnwrap(securities.first), try account(nil)])
        XCTAssertNil(DepotGroupChart.depotIDs(model))
        XCTAssertEqual(DepotGroupChart.chartStyles(model), BalanceChartStyle.allCases)
    }

    func testATangibleAccountMakesItNoDepotFolder() async throws {
        _ = try await select(groupOf: [try XCTUnwrap(securities.first), try account(.tangible)])
        XCTAssertNil(DepotGroupChart.depotIDs(model), "Sachwerte are no securities depot")
    }

    /// The chart follows the header's sum: an account kept out of the total does not count.
    func testAnAccountOutsideTheTotalDoesNotCount() async throws {
        let depot = try XCTUnwrap(securities.first)
        let giro = try account(nil)
        _ = try await select(groupOf: [depot, giro])
        XCTAssertNil(DepotGroupChart.depotIDs(model))

        model.setAccountIncludeInTotal(giro, false)
        try await settleSelection()
        XCTAssertEqual(DepotGroupChart.depotIDs(model), [depot.id])
    }

    func testASingleDepotIsNoFolder() async throws {
        model.sidebarSelection = .account(try XCTUnwrap(securities.first).id)
        try await settleSelection()
        XCTAssertNil(DepotGroupChart.depotIDs(model), "a single depot has its own depot view")
    }

    private func settleSelection(timeout: TimeInterval = 3) async throws {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if model.selectionSettled && model.shownSelection == model.sidebarSelection { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("background selection load did not finish in time")
    }
}
