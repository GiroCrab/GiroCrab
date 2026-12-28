import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The inspector's category search lists matching categories of the whole tree, parents before children.
@MainActor
final class CategoryRowSearchTests: XCTestCase {
    func testSearchFindsSubcategoriesAcrossTheTree() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let sub = try XCTUnwrap(model.categories.first { $0.parentId != nil })
        let found = CategoryGridCard.matches(model.categoryTree, query: sub.name)
        XCTAssertTrue(found.contains { $0.id == sub.id })
        XCTAssertTrue(found.allSatisfy { $0.category.name.localizedStandardContains(sub.name) })
    }

    func testSearchIgnoresCaseAndFindsNothingForUnknownText() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let any = try XCTUnwrap(model.categories.first)
        XCTAssertFalse(CategoryGridCard.matches(model.categoryTree, query: any.name.uppercased()).isEmpty)
        XCTAssertTrue(CategoryGridCard.matches(model.categoryTree, query: "zzzqqq-keine-kategorie").isEmpty)
    }
}
