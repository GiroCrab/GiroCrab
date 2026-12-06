// test: serial-defaults
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The category editor "Kategorien bearbeiten …" (#2596): list and search, cycles, creating and deleting.
@MainActor
final class CategoryManagerTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws { model = nil }

    /// A main category with a sub-category and a sub-sub-category, none of them unfolded in the sidebar.
    private func makeBranch() throws -> (top: Int64, mid: Int64, leaf: Int64) {
        func create(_ name: String, under parent: Int64?) throws -> Int64 {
            let before = Set(model.categories.map(\.id))
            model.createCategory(name: name, parent: parent, symbol: "tag", color: "#7A808A")
            return try XCTUnwrap(model.categories.map(\.id).first { !before.contains($0) })
        }
        let top = try create("Zzz Oben", under: nil)
        let mid = try create("Zzz Mitte", under: top)
        let leaf = try create("Zzz Blatt", under: mid)
        model.expandedCategories = []
        return (top, mid, leaf)
    }

    func testWithoutSearchEveryCategoryIsListedInTreeOrder() {
        XCTAssertEqual(CategoryManagerList.rows(model.categories, query: "  ").map(\.id), model.categories.map(\.id))
    }

    func testSearchFindsACategoryInAFoldedBranchAndKeepsItsParents() throws {
        let b = try makeBranch()
        let rows = CategoryManagerList.rows(model.categories, query: "blatt").map(\.id)
        XCTAssertEqual(rows, [b.top, b.mid, b.leaf])
    }

    func testSearchHidesWhatDoesNotMatch() throws {
        let b = try makeBranch()
        XCTAssertEqual(CategoryManagerList.rows(model.categories, query: "Zzz Mitte").map(\.id), [b.top, b.mid])
        XCTAssertTrue(CategoryManagerList.rows(model.categories, query: "Zzz Gibt Es Nicht").isEmpty)
    }

    func testACategoryCannotMoveBelowItself() throws {
        let b = try makeBranch()
        let targets = Set(model.categoryMoveTargets(for: b.top).map(\.id))
        XCTAssertFalse(targets.contains(b.top) || targets.contains(b.mid) || targets.contains(b.leaf))
        XCTAssertFalse(model.canDropCategory(b.top, on: b.leaf))
        XCTAssertFalse(model.dropCategory([GroupDrag.category(b.top)], onto: b.leaf, place: .into))
        XCTAssertNil(model.categories.first { $0.id == b.top }?.parentId)
    }

    func testMovingUpALevelWorksFromTheEditor() throws {
        let b = try makeBranch()
        model.moveCategory(b.leaf, to: nil)
        XCTAssertNil(model.categories.first { $0.id == b.leaf }?.parentId)
        XCTAssertEqual(model.categories.first { $0.id == b.leaf }?.depth, 0)
    }

    func testDeletingACategoryTakesItsSubCategoriesAlong() throws {
        let b = try makeBranch()
        model.deleteCategory(b.top)
        let left = Set(model.categories.map(\.id))
        XCTAssertTrue(left.isDisjoint(with: [b.top, b.mid, b.leaf]))
    }

    func testBudgetFieldMeaning() {
        XCTAssertNil(CategoryDetailEditor.parsedBudget("  ").cents)
        XCTAssertTrue(CategoryDetailEditor.parsedBudget("").valid)
        XCTAssertEqual(CategoryDetailEditor.parsedBudget("12,50").cents, 1250)
        XCTAssertFalse(CategoryDetailEditor.parsedBudget("0").valid)
        XCTAssertFalse(CategoryDetailEditor.parsedBudget("abc").valid)
    }

    func testOpeningTheEditorSetsTheSheetFlag() {
        XCTAssertFalse(model.showCategoryManager)
        model.openCategoryManager()
        XCTAssertTrue(model.showCategoryManager)
    }
}
