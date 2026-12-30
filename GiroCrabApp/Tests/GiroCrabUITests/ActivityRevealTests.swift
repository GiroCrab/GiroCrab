import GiroCrabCore
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// The jump from a payment in the distributions to its activity in the depot, and back.
@MainActor
final class ActivityRevealTests: XCTestCase {
    private func demoModel() -> AppModel {
        AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    }

    /// One distribution of each demo depot that has any.
    private func payments(_ model: AppModel) throws -> [SecurityTransaction] {
        let vault = try XCTUnwrap(model.vault)
        return try model.allAccounts.filter { model.depotKind(of: $0.id) == .securities }
            .compactMap { try vault.listSecurityTransactions(accountId: $0.id).first { $0.direction == .dividend } }
    }

    /// Leaves the distributions by the arrow of a payment, with `pick` chosen.
    private func jump(_ model: AppModel, _ t: SecurityTransaction, _ pick: DistributionPick) {
        model.navigationHistory.leavingPick = pick
        model.revealActivity(t)
        model.navigationHistory.leavingPick = nil
    }

    func testOnlyWhatHidesTheActivityIsLifted() throws {
        let t = try XCTUnwrap(try payments(demoModel()).first)
        let year = try XCTUnwrap(Int(t.bookingDate.prefix(4)))
        let fitting = DepotActivities.Narrowing(filter: .distributions, year: year, query: t.isin)
        XCTAssertEqual(DepotActivities.revealing(t, fitting), fitting)
        func lifted(_ change: (inout DepotActivities.Narrowing) -> Void) -> DepotActivities.Narrowing {
            var n = fitting
            change(&n)
            return DepotActivities.revealing(t, n)
        }
        XCTAssertEqual(lifted { $0.filter = .buys }, .init(filter: .all, year: year, query: t.isin))
        XCTAssertEqual(lifted { $0.year = year - 1 }, .init(filter: .distributions, year: nil, query: t.isin))
        XCTAssertEqual(lifted { $0.query = "gibt es nicht" }, .init(filter: .distributions, year: year, query: ""))
    }

    func testJumpFromWealthOpensThePaymentsOwnDepotAndBackPicksTheMonth() throws {
        let model = demoModel()
        let payments = try payments(model)
        XCTAssertGreaterThan(payments.count, 1, "several depots come together in Vermögen")
        for t in payments {
            model.sidebarSelection = .wealth
            model.wealthScope = .securities
            model.wealthShowsDistributions = true
            // the list with every payment, sorted by amount: found again like the month
            var settings = DistributionSettings(compares: true, single: true)
            settings.paymentSort.toggle(.net)
            let pick = DistributionPick(year: nil, month: String(t.bookingDate.prefix(7)), settings: settings)
            jump(model, t, pick)
            XCTAssertEqual(model.sidebarSelection, .account(t.accountId))
            XCTAssertEqual(model.depotTab, .activities)
            XCTAssertEqual(model.arrival?.activity?.id, t.id)
            // one step back, not over the depot's previous tab
            model.goBack()
            XCTAssertEqual(model.sidebarSelection, .wealth)
            XCTAssertTrue(model.wealthShowsDistributions)
            XCTAssertEqual(model.arrival?.pick, pick)
        }
    }

    /// Shows the distributions in „Vermögen“ and leaves them by the jump of a payment.
    private func jumpFromWealth(_ model: AppModel, _ t: SecurityTransaction, _ pick: DistributionPick) {
        model.sidebarSelection = .wealth
        model.wealthScope = .securities
        model.wealthShowsDistributions = true
        jump(model, t, pick)
    }

    /// iPhone: the tab bar is the way back, but only straight from the jump.
    func testTheTabBarPicksTheMonthOnlyRightAfterTheJump() throws {
        let model = demoModel()
        let t = try XCTUnwrap(try payments(model).first)
        let pick = DistributionPick(year: 2026, month: "2026-05")
        jumpFromWealth(model, t, pick)
        model.sidebarSelection = .wealth
        model.pickDistributionsAgain()
        XCTAssertEqual(model.arrival?.pick, pick)
        // left and opened again without a jump
        model.sidebarSelection = .documents
        XCTAssertNil(model.arrival, "left before it was shown")
        model.sidebarSelection = .wealth
        model.pickDistributionsAgain()
        XCTAssertNil(model.arrival)
        // another view in between
        jumpFromWealth(model, t, pick)
        model.sidebarSelection = .documents
        model.sidebarSelection = .wealth
        model.pickDistributionsAgain()
        XCTAssertNil(model.arrival)
    }

    func testBackForwardBackKeepsTheLatestPick() throws {
        let model = demoModel()
        let t = try XCTUnwrap(try payments(model).first)
        let may = DistributionPick(year: 2026, month: "2026-05"), june = DistributionPick(year: nil, month: "2026-06")
        jumpFromWealth(model, t, may)
        for _ in 0..<2 {
            model.goBack()
            XCTAssertEqual(model.arrival?.pick, may)
            model.goForward()
            XCTAssertNil(model.arrival)
        }
        model.goBack()
        model.navigationHistory.repick(june)
        model.goForward()
        model.goBack()
        XCTAssertEqual(model.arrival?.pick, june)
    }

    func testWhatIsStillToShowEndsWhenAnotherViewOpens() throws {
        let model = demoModel()
        let t = try XCTUnwrap(try payments(model).first)
        // „Zurück“ to a depot, on to „Vermögen“ before its distributions are loaded
        model.sidebarSelection = .account(t.accountId)
        model.depotTab = .distributions
        jump(model, t, DistributionPick(year: 2026, month: "2026-05"))
        XCTAssertNotNil(model.arrival?.activity)
        model.goBack()
        XCTAssertEqual(model.arrival?.view.item, .account(t.accountId))
        XCTAssertNotNil(model.arrival?.pick)
        model.sidebarSelection = .wealth
        XCTAssertNil(model.arrival)
        model.goBack()
        XCTAssertNil(model.arrival, "left by the sidebar, not by a jump")
        // a jump left before the depot is loaded
        for leave in [{ model.sidebarSelection = .documents }, { model.depotTab = .positions }] {
            model.revealActivity(t)
            XCTAssertNotNil(model.arrival?.activity)
            leave()
            XCTAssertNil(model.arrival)
        }
    }

    func testJumpInsideADepotIsOneStepBack() throws {
        let model = demoModel()
        let t = try XCTUnwrap(try payments(model).first)
        model.sidebarSelection = .account(t.accountId)
        model.depotTab = .distributions
        model.revealActivity(t)
        XCTAssertEqual(model.depotTab, .activities)
        model.goBack()
        XCTAssertEqual(model.sidebarSelection, .account(t.accountId))
        XCTAssertEqual(model.depotTab, .distributions)
    }

    /// Also when the booking is still loaded behind „Vermögen“ or the depot, where no list shows it.
    func testBookingOfAPaymentOpensTheList() throws {
        let model = demoModel()
        model.period = .all
        let t = try XCTUnwrap(try payments(model).first { $0.cashTransactionId != nil })
        let id = try XCTUnwrap(t.cashTransactionId)
        model.listLimit = 100_000
        model.reloadAll()
        let loaded = model.bookings
        XCTAssertNotNil(model.booking(withID: id))
        for view in [SidebarItem.wealth, .account(t.accountId)] {
            model.sidebarSelection = view
            model.bookings = loaded
            XCTAssertNotNil(model.booking(withID: id))
            model.revealBooking(id)
            XCTAssertEqual(model.sidebarSelection, .allAccounts)
            XCTAssertEqual(model.presentation, .bookings)
            model.goBack()
            XCTAssertEqual(model.sidebarSelection, view)
        }
    }

    func testAnActivityOfNoDepotGoesNowhere() throws {
        let model = demoModel()
        var t = try XCTUnwrap(try payments(model).first)
        t.accountId = -1
        model.revealActivity(t)
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
        XCTAssertNil(model.arrival)
    }

    #if os(macOS)
    /// The page is new and still loads when the pick arrives: the comparison comes on, the month stays picked.
    func testTheComparedMonthIsStillPickedOnThePageLoadingAfterTheWayBack() async throws {
        let model = demoModel()
        let t = try XCTUnwrap(payments(model).first)
        let depot = try XCTUnwrap(model.account(for: t.accountId))
        let month = String(t.bookingDate.prefix(7))
        let pick = DistributionPick(year: Int(month.prefix(4)), month: month, settings: DistributionSettings(compares: true))
        model.sidebarSelection = .account(depot.id)
        model.depotTab = .distributions
        model.arrival = ViewArrival(view: try XCTUnwrap(model.viewLocation), pick: pick)

        let state = DistributionsState()
        let page = DistributionsView(page: .account(depot.id), depots: [depot], until: nil, assets: [], state: state,
                                     wide: true, yearPick: .constant(pick.year))
        let host = NSHostingView(rootView: page.environment(model).frame(width: 1000, height: 2000))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1000, height: 2000), styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        defer { window.close() }
        for _ in 0..<500 where state.loadedKey == nil {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(20))
        }
        host.layoutSubtreeIfNeeded()
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertNotNil(state.loadedKey)
        XCTAssertNil(model.arrival, "taken by the page")
        XCTAssertTrue(state.settings.compares)
        XCTAssertEqual(state.pickedMonth, month)
    }
    #endif
}
