#if os(macOS)
import GiroCrabCore
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// Depot, Sachwerte account and Vermögen show the same positions table: at the same place in the page.
@MainActor
final class HoldingsPageEdgesTests: XCTestCase {
    func testPositionsTableHasTheSameEdgesInAnAccountAndInVermoegen() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let depot = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage && !model.isTangible($0.id) })
        let tangible = try XCTUnwrap(model.allAccounts.first { model.isTangible($0.id) })

        model.wealthScope = .securities
        let securities = try await tableEdges(WealthView(), model)
        XCTAssertEqual(securities, ViewLayout.sectionInset + 1, "control: the table of Vermögen, inside its border")
        let inDepot = try await tableEdges(DepotDetailView(account: depot), model)
        XCTAssertEqual(inDepot, securities)

        model.wealthScope = .tangibles
        let tangibles = try await tableEdges(WealthView(), model)
        let inAccount = try await tableEdges(TangibleAccountDetailView(account: tangible), model)
        XCTAssertEqual(inAccount, tangibles)
    }

    /// Distance of the column heads' band from the left edge of the page; the right one has to be the same.
    private func tableEdges(_ page: some View, _ model: AppModel) async throws -> CGFloat {
        let drawn = DrawnPage(page, model, defaults: try XCTUnwrap(UserDefaults(suiteName: testDefaultsSuite("PageEdges"))))
        defer { drawn.close() }
        let band = Theme.surfaces(.tinted).dayBand.light
        let edges = try await drawn.wait { page -> (left: Int, right: Int)? in
            // the rows that are mostly band or tint; the widest ones, not those at the rounded corners
            let rows = (0..<page.height).compactMap { y -> (Int, Int)? in
                let xs = (0..<page.width).filter { page.has(band, $0, y) }
                return xs.count > page.width / 2 ? (xs[0], page.width - 1 - xs[xs.count - 1]) : nil
            }
            return rows.count > 30 ? (rows.map(\.0).min() ?? 0, rows.map(\.1).min() ?? 0) : nil
        }
        XCTAssertEqual(edges.left, edges.right)
        return CGFloat(edges.left)
    }
}
#endif
