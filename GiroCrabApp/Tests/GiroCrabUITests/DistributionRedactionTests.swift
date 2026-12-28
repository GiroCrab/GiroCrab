import AppKit
import SwiftUI
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Privacy of the drawn distributions page: with amounts hidden, two sets of amounts look the same (chart
/// bars, table colours and figures included); with labels hidden, so do two securities' tiles.
@MainActor
final class DistributionRedactionTests: XCTestCase {
    private func demo() -> AppModel { AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:])) }

    /// `then` runs once the view is up, before the picture.
    private func pixels(_ view: some View, width: CGFloat, height: CGFloat,
                        then: () async throws -> Void = {}) async throws -> Data {
        let host = NSHostingView(rootView: view.frame(width: width, height: height, alignment: .top).background(Color.white))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: height),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.appearance = NSAppearance(named: .aqua)
        window.contentView = host
        defer { window.close() }
        host.layoutSubtreeIfNeeded()
        try await then()
        try await Task.sleep(for: .milliseconds(600))
        let bitmap = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: bitmap)
        return try XCTUnwrap(bitmap.tiffRepresentation)
    }

    private func page(_ model: AppModel, cents: (Int64, Int64), redaction: ReportRedaction) async throws -> Data {
        let depot = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage })
        func amounts(_ c: Int64) -> DistributionAmounts {
            DistributionAmounts(grossCents: c, taxesCents: 0, feesCents: 0, netCents: c, count: 1)
        }
        let months = [("2025-05", cents.0), ("2026-05", cents.1)]
        let euro = DistributionCurrency(
            currency: "EUR", amounts: amounts(cents.1),
            months: months.map { DistributionMonth(month: $0.0, amounts: amounts($0.1)) },
            cells: months.map { DistributionCell(month: $0.0, securityKey: "DE1", amounts: amounts($0.1)) },
            securities: [])
        let state = DistributionsState()
        let data = DistributionData(all: [euro], period: [euro], lastYear: [euro])
        let booked = months.enumerated().map { i, m in
            SecurityTransaction(id: Int64(i), accountId: depot.id, externalId: "d\(i)", bookingDate: m.0 + "-02",
                                settlementDate: "", isin: "DE1", wkn: "", name: "Aktie", direction: .dividend,
                                quantity: 10, priceCents: 0, currency: "EUR", valueCents: m.1, feesCents: 0,
                                taxesCents: 0, accruedInterestCents: 0, fxRate: nil, bookingText: "", cashTransactionId: nil)
        }
        // chart per year and table open, whatever this Mac remembers
        let defaults = try XCTUnwrap(UserDefaults(suiteName: testDefaultsSuite("redaction")))
        let view = DistributionsView(page: .account(depot.id), depots: [depot], assets: [], state: state, wide: true, yearPick: .constant(2026))
            .environment(model).environment(\.reportRedaction, redaction).defaultAppStorage(defaults)
        // the page loads from the demo vault first; its figures are then replaced by these
        return try await pixels(view, width: 1100, height: 1500) {
            for _ in 0..<200 where state.loadedKey == nil { try await Task.sleep(for: .milliseconds(20)) }
            XCTAssertNotNil(state.loadedKey)
            state.data = data
            state.transactions = booked
            state.pickedMonth = "2026-05"
        }
    }

    func testHiddenAmountsLeaveNoTraceOnThePage() async throws {
        let model = demo()
        let low = try await page(model, cents: (12_000, 15_000), redaction: .amounts)
        // same number of digits in every figure: the smudge is as wide as the text it covers
        let high = try await page(model, cents: (16_000, 19_500), redaction: .amounts)
        XCTAssertEqual(low, high)
        let plainLow = try await page(model, cents: (12_000, 15_000), redaction: [])
        let plainHigh = try await page(model, cents: (16_000, 19_500), redaction: [])
        XCTAssertNotEqual(plainLow, plainHigh, "the page is drawn at all")
    }

    nonisolated private static let sap = "DE0007164600"

    private func tile(_ model: AppModel, isin: String = sap, _ redaction: ReportRedaction = []) async throws -> Data {
        try await pixels(PaymentLogoIcon(isin: isin, wkn: "", name: "", classification: nil)
            .environment(model).environment(\.reportRedaction, redaction), width: 40, height: 40)
    }

    func testTheTileShowsAStoredLogoAndHidesItWithLabelsHidden() async throws {
        let model = demo()
        model.logoProvider = "duckduckgo"
        let domain = try XCTUnwrap(PositionLogoDomain.domain(isin: Self.sap, wkn: "", name: ""))
        model.institutionLogoCache[domain] = Image(systemName: "star.fill")
        let logo = try await tile(model), symbol = try await tile(model, isin: "XX0000000000")
        XCTAssertNotEqual(logo, symbol, "the stored logo is drawn")
        let hiddenLogo = try await tile(model, .labels), hiddenSymbol = try await tile(model, isin: "XX0000000000", .labels)
        XCTAssertEqual(hiddenLogo, hiddenSymbol)
    }

    /// A request already under way would hand its logo to a tile that may ask the provider; the page's tile
    /// keeps its symbol.
    func testTheTileDoesNotTakePartInALogoRequest() async throws {
        let model = demo()
        model.logoProvider = "duckduckgo"
        let symbol = try await tile(model)
        let domain = try XCTUnwrap(PositionLogoDomain.domain(isin: Self.sap, wkn: "", name: ""))
        model.institutionLogoInflight[domain] = (try XCTUnwrap(model.vault), Task { Image(systemName: "star.fill") })
        let during = try await tile(model)
        XCTAssertEqual(during, symbol)
    }
}
