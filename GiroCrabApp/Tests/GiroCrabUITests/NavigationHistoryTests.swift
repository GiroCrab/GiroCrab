import XCTest
@testable import GiroCrabUI

final class NavigationHistoryTests: XCTestCase {
    private func view(_ item: SidebarItem) -> ViewLocation { ViewLocation(item: item) }

    func testBackAndForwardBetweenVisitedViews() {
        var history = NavigationHistory(current: view(.allAccounts))
        XCTAssertFalse(history.canMove(back: true) { _ in true })
        history.visit(view(.planned))
        history.visit(view(.wealth))
        XCTAssertEqual(history.move(back: true) { _ in true }, view(.planned))
        XCTAssertEqual(history.move(back: true) { _ in true }, view(.allAccounts))
        XCTAssertNil(history.move(back: true) { _ in true })
        XCTAssertEqual(history.move(back: false) { _ in true }, view(.planned))
    }

    func testNewVisitEndsForwardStackAndRepeatsAreNotRecorded() {
        var history = NavigationHistory(current: view(.allAccounts))
        history.visit(view(.planned))
        history.visit(view(.planned))
        _ = history.move(back: true) { _ in true }
        XCTAssertNil(history.move(back: true) { _ in true })
        history.visit(view(.subscriptions))
        XCTAssertFalse(history.canMove(back: false) { _ in true })
    }

    func testRemovedViewsAreSkipped() {
        var history = NavigationHistory(current: view(.account(1)))
        history.visit(view(.account(2)))
        history.visit(view(.account(1)))
        history.visit(view(.wealth))
        let exists: (ViewLocation) -> Bool = { $0.item != .account(2) }
        XCTAssertEqual(history.move(back: true, where: exists), view(.account(1)))
        // the removed account left the same view twice in a row: one step, not two
        XCTAssertFalse(history.canMove(back: true, where: exists))
    }

    func testHistoryIsLimited() {
        var history = NavigationHistory(current: view(.allAccounts))
        for id in 0..<500 { history.visit(view(.account(Int64(id)))) }
        XCTAssertEqual(history.backStack.count, NavigationHistory.limit)
    }
}

@MainActor
final class AppModelNavigationTests: XCTestCase {
    private func demoModel() -> AppModel {
        AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    }

    func testDemoStartHasNoHistory() {
        let model = demoModel()
        XCTAssertFalse(model.canGoBack)
        XCTAssertFalse(model.canGoForward)
    }

    func testBackRestoresSidebarEntryAndWealthTab() {
        let model = demoModel()
        model.sidebarSelection = .wealth
        model.wealthScope = .securities
        model.sidebarSelection = .planned
        model.goBack()
        XCTAssertEqual(model.sidebarSelection, .wealth)
        XCTAssertEqual(model.wealthScope, .securities)
        model.goBack()
        XCTAssertEqual(model.wealthScope, .all)
        model.goBack()
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
        XCTAssertFalse(model.canGoBack)
        model.goForward()
        model.goForward()
        model.goForward()
        XCTAssertEqual(model.sidebarSelection, .planned)
        XCTAssertFalse(model.canGoForward)
    }

    func testDepotTabsAreViewsOfTheirOwn() throws {
        let model = demoModel()
        let depot = try XCTUnwrap(model.allAccounts.first { model.depotKind(of: $0.id) == .securities })
        model.sidebarSelection = .account(depot.id)
        model.depotTab = .activities
        model.sidebarSelection = .documents
        model.depotTab = .positions // not on screen: no visit
        model.goBack()
        XCTAssertEqual(model.sidebarSelection, .account(depot.id))
        XCTAssertEqual(model.depotTab, .activities)
        model.goBack()
        XCTAssertEqual(model.depotTab, .positions)
    }

    func testCreatedCryptoAccountIsOneVisit() throws {
        let model = demoModel()
        let depots = model.allAccounts.filter { model.depotKind(of: $0.id) == .securities }
        let previous = try XCTUnwrap(depots.first)
        let created = try XCTUnwrap(depots.dropFirst().first)
        model.sidebarSelection = .account(previous.id)
        model.depotTab = .activities
        model.cryptoAccountCreated(created.id)
        XCTAssertEqual(model.depotTab, .positions)
        model.goBack()
        XCTAssertEqual(model.sidebarSelection, .account(previous.id))
        XCTAssertEqual(model.depotTab, .activities)
    }

    func testDeletedAccountIsSkipped() throws {
        let model = demoModel()
        let account = try XCTUnwrap(model.allAccounts.first)
        model.sidebarSelection = .planned
        model.sidebarSelection = .account(account.id)
        model.deleteAccount(account.id, archiveFirst: true)
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
        model.goBack()
        XCTAssertEqual(model.sidebarSelection, .planned)
    }

    func testDiagramSwitchOnlyWhereThereIsADiagram() throws {
        let model = demoModel()
        XCTAssertTrue(model.hasDiagram)
        model.sidebarSelection = .wealth
        XCTAssertTrue(model.hasDiagram)
        model.wealthScope = .tangibles
        XCTAssertFalse(model.hasDiagram)
        for view in [SidebarItem.planned, .newBookings, .documents, .directDebits, .subscriptions] {
            model.sidebarSelection = view
            XCTAssertFalse(model.hasDiagram, "\(view)")
        }
        let depot = try XCTUnwrap(model.allAccounts.first { model.depotKind(of: $0.id) == .securities })
        model.sidebarSelection = .account(depot.id)
        model.depotTab = .positions
        XCTAssertTrue(model.hasDiagram)
        model.depotTab = .activities
        XCTAssertFalse(model.hasDiagram)
    }
}
