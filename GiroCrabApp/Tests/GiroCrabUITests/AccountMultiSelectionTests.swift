import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// ⌘/⇧ click picks several accounts in the sidebar and shows their total (#3884).
@MainActor
final class AccountMultiSelectionTests: XCTestCase {
    func testOnlyAccountsCombine() {
        let one = SidebarItem.account(1), two = SidebarItem.account(2)
        XCTAssertEqual(SidebarItem.combining([two, one], previous: one), .accounts([1, 2]))
        XCTAssertEqual(SidebarItem.combining([one], previous: .accounts([1, 2])), one)
        XCTAssertEqual(SidebarItem.combining([one, two, .wealth], previous: .accounts([1, 2])), .wealth)
        XCTAssertEqual(SidebarItem.combining([.wealth, one], previous: .wealth), one)
        XCTAssertNil(SidebarItem.combining([], previous: one))
    }

    func testRangeAcrossAHeaderKeepsItsAccounts() {
        let rows: Set<SidebarItem> = [.account(1), .bank("x"), .account(2)]
        XCTAssertEqual(SidebarItem.combining(rows, previous: .account(1)), .accounts([1, 2]))
    }

    #if os(macOS)
    func testPickingSeveralAccountsMarksNothingAsRead() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let previous = model.autoReviewDelay
        defer { model.autoReviewDelay = previous }
        model.autoReviewDelay = .onAccountSwitch
        let ids = model.allAccounts.filter { $0.newCount > 0 }.prefix(2).map(\.id)
        XCTAssertEqual(ids.count, 2)
        let unread = model.newCount

        model.selectFromSidebar(.account(ids[0]))
        model.selectFromSidebar(.accounts(ids.sorted()))
        XCTAssertNil(model.checkedWriteTask)
        model.selectFromSidebar(.account(ids[1]))
        XCTAssertNil(model.checkedWriteTask)

        XCTAssertEqual(model.newCount, unread)
    }
    #endif

    func testDeletedMemberResetsTheSelectionAtOnce() {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let ids = model.allAccounts.prefix(2).map(\.id).sorted()
        model.sidebarSelection = .accounts(ids + [Int64.max])
        model.applyAccountGroups(model.groups, model.userGroups)
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
    }

    func testAccountFilterNarrowsTheTotal() {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let picked = Array(model.allAccounts.filter { $0.currency == "EUR" }.prefix(2))
        model.sidebarSelection = .accounts(picked.map(\.id).sorted())
        model.categoryAccountFilter = [picked[0].id]
        XCTAssertEqual(model.bookingBandFigure(showUsedCredit: [])?.value, Money.format(picked[0].balanceCents))
        XCTAssertTrue(model.showsCategorySumsSwitch)
    }

    func testTotalAndBookingsCoverExactlyThePickedAccounts() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let picked = Array(model.allAccounts.filter { $0.currency == "EUR" }.prefix(2))
        XCTAssertEqual(picked.count, 2)
        let ids = picked.map(\.id).sorted()

        model.sidebarSelection = .accounts(ids)

        XCTAssertEqual(model.headerBalance?.cents, picked.reduce(0) { $0 + $1.balanceCents })
        XCTAssertEqual(model.currentFilter.accountIds, ids)
        XCTAssertFalse(model.bookings.isEmpty)
        XCTAssertTrue(model.bookings.allSatisfy { ids.contains($0.accountId) })
        XCTAssertTrue(ids.allSatisfy { model.sidebarRowSelection(for: .account($0)).isSelected })

        model.sidebarSelection = .account(ids[0])
        XCTAssertFalse(model.sidebarRowSelection(for: .account(ids[1])).isSelected)
    }

    func testAccountFilterNarrowsOrderSummaries() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        let a = try vault.createOfflineAccount(name: "Order A", kind: .order, currency: "EUR", openingCents: 0)
        let b = try vault.createOfflineAccount(name: "Order B", kind: .order, currency: "EUR", openingCents: 0)
        model.offlineStore.accountIDs.formUnion([a, b])
        model.reloadAccounts()
        model.sidebarSelection = .accounts([a, b].sorted())
        XCTAssertEqual(model.orderSelectionAccountIDs?.sorted(), [a, b].sorted())

        model.categoryAccountFilter = [a]
        XCTAssertEqual(model.orderSelectionAccountIDs, [a])
    }
}
