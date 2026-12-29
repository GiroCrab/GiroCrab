import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Several categories picked together in the sidebar, also next to accounts (docs/BUCHUNGSLISTE_UI.md).
@MainActor
final class SidebarPickTests: XCTestCase {
    private func demo() -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.period = .all
        return model
    }

    private func picked(_ categories: [Int64], accounts: [Int64] = []) -> SidebarItem {
        .picked(SidebarPick(accounts: accounts, categories: categories.sorted()))
    }

    // MARK: clicks

    func testCategoriesAndAccountsCombine() {
        let food = SidebarItem.category(1), fun = SidebarItem.category(2), giro = SidebarItem.account(1)
        XCTAssertEqual(SidebarItem.combining([fun, food], previous: food), picked([1, 2]))
        XCTAssertEqual(SidebarItem.combining([food], previous: picked([1, 2])), food, "⌘ click takes one away again")
        XCTAssertEqual(SidebarItem.combining([giro, food], previous: giro), picked([1], accounts: [1]))
        XCTAssertEqual(SidebarItem.combining([food, fun, .uncategorized], previous: picked([1, 2])), .uncategorized)
        XCTAssertEqual(SidebarItem.combining([.wealth, food], previous: .wealth), food)
    }

    func testARangeStaysInTheKindItStartedWith() {
        let rows: Set<SidebarItem> = [.account(1), .category(1), .category(2), .uncategorized]
        XCTAssertEqual(SidebarItem.combining(rows, previous: .category(2)), picked([1, 2]))
        XCTAssertEqual(SidebarItem.combining(rows, previous: .account(1)), .account(1))
    }

    /// The list reports a selected row that is folded away as deselected; that is no click.
    func testFoldedRowsStayPicked() throws {
        let food = SidebarItem.category(1), fun = SidebarItem.category(2), car = SidebarItem.category(3), both = picked([1, 2])
        XCTAssertNil(SidebarItem.combining([fun], previous: both, hidden: [food]))
        XCTAssertNil(SidebarItem.combining([], previous: both, hidden: [food, fun]))
        XCTAssertEqual(SidebarItem.combining([fun, car], previous: both, hidden: [food], extends: true), picked([1, 2, 3]))
        XCTAssertEqual(SidebarItem.combining([car], previous: both, hidden: [food]), car, "a plain click replaces everything")

        let model = demo()
        let child = try XCTUnwrap(model.categories.first { $0.parentId != nil })
        let account = try XCTUnwrap(model.allAccounts.first { !$0.isArchived })
        model.expandedCategories = []
        XCTAssertFalse(model.isShownInSidebar(.category(child.id)))
        model.expandedCategories = [try XCTUnwrap(child.parentId)]
        XCTAssertTrue(model.isShownInSidebar(.category(child.id)))
        model.categoriesCollapsed = true
        XCTAssertFalse(model.isShownInSidebar(.category(child.id)))
        XCTAssertTrue(model.isShownInSidebar(.account(account.id)))
        model.collapsedUserGroups = Set(model.userGroups.map(\.uuid))
        model.accountView = .byGroup
        XCTAssertFalse(model.isShownInSidebar(.account(account.id)))
        XCTAssertTrue(model.isShownInSidebar(.wealth))
    }

    // MARK: bookings and sums

    func testAParentAndItsSubcategoryCountOnce() throws {
        let model = demo()
        let child = try XCTUnwrap(model.categories.first { $0.parentId != nil && $0.totalCents != 0 })
        let parent = try XCTUnwrap(model.categories.first { $0.id == child.parentId })
        let other = try XCTUnwrap(model.categories.first { $0.depth == 0 && $0.id != parent.id && $0.totalCents != 0 })

        model.sidebarSelection = picked([parent.id, child.id])
        XCTAssertEqual(model.headerBalance?.cents, parent.totalCents)
        model.sidebarSelection = picked([child.id, other.id])
        XCTAssertEqual(model.headerBalance?.cents, child.totalCents + other.totalCents)
        XCTAssertTrue([child.id, other.id].allSatisfy { model.sidebarRowSelection(for: .category($0)).isSelected })
        XCTAssertFalse(model.sidebarRowSelection(for: .category(parent.id)).isSelected)
        XCTAssertTrue(model.showsSubcategoryFilter)
    }

    func testAnAccountNarrowsTheCategoriesPickedNextToIt() throws {
        let model = demo()
        let ids = model.categories.filter { $0.depth == 0 && $0.totalCents < 0 }.prefix(2).map(\.id)
        model.sidebarSelection = picked(ids)
        let account = try XCTUnwrap(model.bookings.first?.accountId)
        let expected = Set(model.bookings.filter { $0.accountId == account }.map(\.id))
        XCTAssertLessThan(expected.count, model.bookings.count)
        model.sidebarSelection = picked(ids, accounts: [account])
        XCTAssertEqual(Set(model.bookings.map(\.id)), expected)
        XCTAssertFalse(model.showsAccountFilter, "the account is chosen in the sidebar already")
    }

    /// The filters are those all categories share, and nothing is saved for a selection of several rows.
    func testAPickSharesTheFiltersOfTheCategories() {
        let model = demo()
        let ids = model.categories.filter { $0.depth == 0 }.prefix(2).map(\.id)
        model.sidebarSelection = .category(ids[0])
        model.directionFilter = .expense
        model.sidebarSelection = picked(ids)
        XCTAssertEqual(model.directionFilter, .expense)
        XCTAssertFalse(model.offersHeaderItem(.categorySums), "no pin for several")
        let pinned = model.pinnedCategoryKeys
        model.toggleCategoryPin()
        XCTAssertEqual(model.pinnedCategoryKeys, pinned)
        model.sidebarSelection = .allAccounts
        XCTAssertEqual(model.directionFilter, .all)
    }

    func testADeletedCategoryEndsTheSelection() throws {
        let model = demo()
        let last = try XCTUnwrap(model.categories.last?.id), first = try XCTUnwrap(model.categories.first?.id)
        model.sidebarSelection = picked([first, last])
        model.deleteCategory(last)
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
    }

    /// The closing balance of a bank statement file covers every booking of the account.
    func testAStatementExportIgnoresThePickedCategories() throws {
        let model = demo()
        model.sidebarSelection = picked(model.categories.prefix(2).map(\.id))
        let account = try XCTUnwrap(model.allAccounts.first?.id)
        let filter = model.exportFilter(accountIDs: [account], period: .all, options: nil, ignoreListFilters: true)
        XCTAssertEqual(filter.accountIds, [account])
        XCTAssertTrue(filter.categoryIds.isEmpty)
    }

    // MARK: title

    /// Privacy mode and bug reports hide the account's name in the title.
    func testTheTitleNamesTheRowsAndHidesAccounts() throws {
        let model = demo()
        let tops = model.categories.filter { $0.depth == 0 }.prefix(3)
        let account = try XCTUnwrap(model.allAccounts.first { !$0.isArchived })
        model.sidebarSelection = picked(tops.prefix(2).map(\.id))
        XCTAssertTrue(tops.prefix(2).allSatisfy { model.title.contains($0.name) }, model.title)
        XCTAssertEqual(model.titlePrivacy, .labels)
        model.sidebarSelection = picked(tops.map(\.id))
        XCTAssertEqual(model.title, String(localized: "\(3) Kategorien"))
        model.sidebarSelection = picked([tops[0].id], accounts: [account.id])
        XCTAssertTrue(model.title.contains(account.name))
        XCTAssertEqual(model.titlePrivacy, .personal)
    }
}
