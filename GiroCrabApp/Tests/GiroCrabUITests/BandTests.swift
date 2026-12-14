import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The header band's figure and the one „Diagramm“ setting (`docs/KOPFBAND_UI.md`).
@MainActor
final class BandTests: XCTestCase {
    private func demoModel() -> AppModel {
        AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    }

    func testNewBookingsStateTheirCount() throws {
        let model = demoModel()
        model.sidebarSelection = .newBookings
        let figure = try XCTUnwrap(model.bookingBandFigure)
        XCTAssertEqual(figure.value, "\(model.newCount)")
    }

    func testOverviewBandNamesTheSelectedBookingScope() {
        let model = demoModel()
        XCTAssertEqual(model.bookingBandTitle, model.title)
        model.scope = .everyday
        XCTAssertEqual(model.bookingBandTitle, BookingScope.everyday.title)
        model.scope = .investments
        XCTAssertEqual(model.bookingBandTitle, BookingScope.investments.title)
    }

    func testAccountFilterStatesTheSumOfTheChosenAccounts() throws {
        let model = demoModel()
        model.sidebarSelection = .allAccounts
        let chosen = Array(model.allAccounts.filter { $0.currency == "EUR" }.prefix(2))
        XCTAssertEqual(chosen.count, 2)
        model.categoryAccountFilter = Set(chosen.map(\.id))
        let figure = try XCTUnwrap(model.bookingBandFigure)
        XCTAssertEqual(figure.value, Money.format(chosen[0].balanceCents + chosen[1].balanceCents, currency: "EUR"))
    }

    func testFoldedChartStaysHiddenAfterTheUpdate() {
        let defaults = UserDefaults(suiteName: testDefaultsSuite("BandTests"))!
        defaults.set(true, forKey: ViewLayout.headerChartCollapsedKey)
        ViewLayout.migrateDiagramSwitch(defaults)
        XCTAssertTrue(defaults.bool(forKey: ViewLayout.compactHeaderKey))
        XCTAssertNil(defaults.object(forKey: ViewLayout.headerChartCollapsedKey))
        // switched on again by the user: a later start leaves it on
        defaults.set(false, forKey: ViewLayout.compactHeaderKey)
        ViewLayout.migrateDiagramSwitch(defaults)
        XCTAssertFalse(defaults.bool(forKey: ViewLayout.compactHeaderKey))
    }
}
