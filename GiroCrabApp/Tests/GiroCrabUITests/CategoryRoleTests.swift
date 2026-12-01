import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Category context menu › Rolle in Auswertungen (#931).
@MainActor
final class CategoryRoleTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws {
        model = nil
        // `period` remembers the period for the next launch (#840)
        AppDefaults.store.removeObject(forKey: AppModel.lastPeriodKey)
    }

    /// A main category that counts as spending and has a sub-category without a role of its own.
    private func spendingParent() throws -> (parent: GiroCrabCore.Category, child: GiroCrabCore.Category) {
        let parent = try XCTUnwrap(model.categories.first { c in
            c.depth == 0 && c.effectiveRole == .consumption
                && model.categories.contains { $0.parentId == c.id && $0.role == nil }
        })
        let child = try XCTUnwrap(model.categories.first { $0.parentId == parent.id && $0.role == nil })
        return (parent, child)
    }

    private func category(_ id: Int64) throws -> GiroCrabCore.Category {
        try XCTUnwrap(model.categories.first { $0.id == id })
    }

    func testSetRoleAndInheritAgain() throws {
        let (parent, _) = try spendingParent()
        model.setCategoryRole(parent.id, .investment)
        XCTAssertNil(model.errorMessage)
        XCTAssertEqual(try category(parent.id).role, .investment)
        XCTAssertEqual(try category(parent.id).effectiveRole, .investment)
        let main = try category(parent.id)
        let chosen = categoryRoleChoices(role: main.role, inheritedRole: main.inheritedRole, hasParent: main.parentId != nil)
        XCTAssertEqual(chosen.filter(\.selected).map(\.role), [.investment])

        model.setCategoryRole(parent.id, nil)
        XCTAssertNil(try category(parent.id).role)
        XCTAssertEqual(try category(parent.id).effectiveRole, .consumption, "a main category without a role counts as spending")
    }

    func testSubCategoryInheritsTheParentsRole() throws {
        let (parent, child) = try spendingParent()
        model.setCategoryRole(parent.id, .loan)
        let sub = try category(child.id)
        XCTAssertNil(sub.role)
        XCTAssertEqual(sub.inheritedRole, .loan)
        XCTAssertEqual(sub.effectiveRole, .loan)
        let choices = categoryRoleChoices(role: sub.role, inheritedRole: sub.inheritedRole, hasParent: sub.parentId != nil)
        XCTAssertEqual(choices.first?.role, nil, "inherit comes first")
        XCTAssertEqual(choices.filter(\.selected).count, 1)
        XCTAssertEqual(choices.first?.selected, true)
    }

    /// Neutral takes the category's bookings out of the spending KPI and marks them as transfers in the list.
    func testNeutralRoleReloadsTheFigures() async throws {
        let (parent, _) = try spendingParent()
        model.sidebarSelection = .allAccounts
        model.period = .all
        let before = try XCTUnwrap(model.selectionFlow).consumption
        let ids = Set(model.categories.filter { $0.id == parent.id || $0.parentId == parent.id }.map(\.id))
        func countedRows() -> Bool {
            model.bookings.contains { $0.categoryId.map(ids.contains) == true && $0.flow != .transfer }
        }
        XCTAssertTrue(countedRows(), "the demo has spending in the category")

        model.setCategoryRole(parent.id, .neutral)
        for _ in 0..<1500 where model.selectionFlow?.consumption == before || countedRows() {
            try await Task.sleep(for: .milliseconds(2))
        }
        let after = try XCTUnwrap(model.selectionFlow).consumption
        XCTAssertLessThan(abs(after), abs(before), "the category no longer counts as spending")
        XCTAssertFalse(countedRows(), "the list shows its bookings as transfers")
    }
}
