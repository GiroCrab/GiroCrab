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

    /// Distance of the column heads and tinted rows from the left edge of the page; the right one has to be the same.
    private func tableEdges(_ page: some View, _ model: AppModel) async throws -> CGFloat {
        let drawn = DrawnPage(page, model, defaults: try XCTUnwrap(UserDefaults(suiteName: testDefaultsSuite("PageEdges"))))
        defer { drawn.close() }
        let band = Theme.surfaces(.tinted).dayBand.light
        let edges = try await drawn.wait { page -> (left: Int, right: Int)? in
            var seen: [[Int]: Int] = [:]
            for y in 0..<page.height {
                let xs = (0..<page.width).filter { page.has(band, $0, y) }
                if xs.count > page.width / 2 { seen[[xs[0], page.width - 1 - xs[xs.count - 1]], default: 0] += 1 }
            }
            // Head, tinted rows and foot of the table. It loads after the card with the accounts, whose single tinted
            // row has the same colour but stands further in and is lower than this.
            return seen.max { $0.value < $1.value }.flatMap { $0.value > 80 ? ($0.key[0], $0.key[1]) : nil }
        }
        XCTAssertEqual(edges.left, edges.right)
        return CGFloat(edges.left)
    }
}
#endif
