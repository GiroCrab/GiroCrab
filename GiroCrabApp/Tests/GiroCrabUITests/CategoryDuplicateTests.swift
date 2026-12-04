import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Category context menu › Duplizieren (#510).
@MainActor
final class CategoryDuplicateTests: XCTestCase {
    func testDuplicateCopiesSubtreeNextToOriginal() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let main = try XCTUnwrap(model.categories.first { c in
            c.depth == 0 && model.categories.contains { $0.parentId == c.id }
        })
        let subs = model.categories.filter { $0.parentId == main.id }
        let before = model.categories.count
        let newID = try XCTUnwrap(model.duplicateCategory(main.id))
        let copy = try XCTUnwrap(model.categories.first { $0.id == newID })
        XCTAssertEqual(copy.parentId, main.parentId)
        XCTAssertEqual(copy.sfSymbol, main.sfSymbol)
        XCTAssertTrue(copy.name.hasPrefix(main.name))
        XCTAssertNotEqual(copy.name, main.name)
        let copySubs = model.categories.filter { $0.parentId == newID }
        XCTAssertEqual(copySubs.map(\.name), subs.map(\.name))
        XCTAssertEqual(model.categories.count, before + 1 + copySubs.count)
        XCTAssertEqual(model.categories.filter { $0.parentId == main.id }.count, subs.count)
    }

    /// A copy counts like its original (#931): an explicit role is copied, an inherited one stays inherited.
    func testDuplicateKeepsRoles() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let main = try XCTUnwrap(model.categories.first { c in
            c.depth == 0 && model.categories.filter { $0.parentId == c.id && $0.role == nil }.count >= 2
        })
        let subs = model.categories.filter { $0.parentId == main.id && $0.role == nil }
        let (own, inheriting) = (subs[0], subs[1])
        model.setCategoryRole(main.id, .investment)
        model.setCategoryRole(own.id, .neutral)

        let newID = try XCTUnwrap(model.duplicateCategory(main.id))
        let copy = try XCTUnwrap(model.categories.first { $0.id == newID })
        XCTAssertEqual(copy.role, .investment)
        let copySubs = model.categories.filter { $0.parentId == newID }
        let ownCopy = try XCTUnwrap(copySubs.first { $0.name == own.name })
        XCTAssertEqual(ownCopy.role, .neutral)
        let inheritingCopy = try XCTUnwrap(copySubs.first { $0.name == inheriting.name })
        XCTAssertNil(inheritingCopy.role, "a sub-category that inherits keeps inheriting")
        XCTAssertEqual(inheritingCopy.effectiveRole, .investment)
    }
}
