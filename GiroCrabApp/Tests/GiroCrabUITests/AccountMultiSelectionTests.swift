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

    func testAccountsLeavingTheSelectionAreReviewed() {
        XCTAssertEqual(SidebarItem.accountsLeft(from: .account(1), to: .account(2)), [1])
        XCTAssertEqual(SidebarItem.accountsLeft(from: .account(1), to: .accounts([1, 2])), [])
        XCTAssertEqual(SidebarItem.accountsLeft(from: .accounts([1, 2]), to: .account(2)), [1])
        XCTAssertEqual(SidebarItem.accountsLeft(from: .accounts([1, 2]), to: .wealth), [])
    }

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
}
