import GiroCrabCore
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
            let pick = DistributionPick(year: nil, month: String(t.bookingDate.prefix(7)))
            model.navigationHistory.keep(pick)
            model.revealActivity(t)
            XCTAssertEqual(model.sidebarSelection, .account(t.accountId))
            XCTAssertEqual(model.depotTab, .activities)
            XCTAssertEqual(model.activityReveal?.id, t.id)
            // one step back, not over the depot's previous tab
            model.goBack()
            XCTAssertEqual(model.sidebarSelection, .wealth)
            XCTAssertTrue(model.wealthShowsDistributions)
            XCTAssertEqual(model.distributionReturn, pick)
        }
    }

    /// iPhone: the tab bar is the way back.
    func testReturningByTheTabBarPicksTheMonthOnce() throws {
        let model = demoModel()
        let t = try XCTUnwrap(try payments(model).first)
        model.sidebarSelection = .wealth
        model.wealthScope = .securities
        model.wealthShowsDistributions = true
        let pick = DistributionPick(year: 2026, month: "2026-05")
        model.navigationHistory.keep(pick)
        model.revealActivity(t)
        model.sidebarSelection = .wealth
        model.pickDistributionsAgain()
        XCTAssertEqual(model.distributionReturn, pick)
        // left and opened again without a jump: nothing to pick
        model.sidebarSelection = .documents
        model.sidebarSelection = .wealth
        model.pickDistributionsAgain()
        XCTAssertNil(model.distributionReturn)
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

    func testBookingOfAPaymentLeavesWealth() throws {
        let model = demoModel()
        let id = try XCTUnwrap(try payments(model).lazy.compactMap(\.cashTransactionId).first)
        model.sidebarSelection = .wealth
        model.revealBookingFromHoldings(id)
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
        model.goBack()
        XCTAssertEqual(model.sidebarSelection, .wealth)
    }

    func testAnActivityOfNoDepotGoesNowhere() throws {
        let model = demoModel()
        var t = try XCTUnwrap(try payments(model).first)
        t.accountId = -1
        model.revealActivity(t)
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
        XCTAssertNil(model.activityReveal)
    }
}
