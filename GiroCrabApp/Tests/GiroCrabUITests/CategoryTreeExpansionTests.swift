// test: serial-defaults (shares UserDefaults.standard across xctest processes)
import XCTest
import UniformTypeIdentifiers
import GiroCrabCore
@testable import GiroCrabUI

/// Which sidebar categories are open is remembered across launches (#633).
@MainActor
final class CategoryTreeExpansionTests: XCTestCase {
    override func setUp() async throws {
        clearStoredState()
    }

    override func tearDown() async throws {
        clearStoredState()
    }

    private func clearStoredState() {
        for demo in [false, true] {
            AppDefaults.store.removeObject(forKey: AppModel.expandedCategoriesKey(demo: demo))
        }
    }

    private func demoModel() -> AppModel {
        AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    }

    func testExpandedCategoriesAreRemembered() throws {
        let model = demoModel()
        XCTAssertTrue(model.expandedCategories.isEmpty, "a fresh install starts folded")
        let parent = try XCTUnwrap(model.categoryTree.first { $0.children != nil }, "demo vault has sub-categories")
        model.expandedCategories.insert(parent.id)

        let again = demoModel()
        XCTAssertEqual(again.expandedCategories, [parent.id])

        again.expandedCategories.remove(parent.id)
        XCTAssertTrue(demoModel().expandedCategories.isEmpty)
    }

    #if os(macOS)
    func testPrivateBookingHoverRevealsTargetButOnlyDropAssigns() async throws {
        let model = demoModel()
        let parent = try XCTUnwrap(model.categoryTree.first { $0.children?.contains { $0.children == nil } == true })
        let leaf = try XCTUnwrap(parent.children?.first { $0.children == nil })
        let row = try XCTUnwrap(model.bookings.first { $0.categoryId == nil && $0.splitCount == 0 })
        let provider = model.dragItem(for: row).itemProvider(json: ReportRedaction.labels.allowsWholeBookingCopy)
        XCTAssertFalse(provider.hasItemConformingToTypeIdentifier(UTType.girocrabTransactions.identifier))
        let payload: String = try await withCheckedThrowingContinuation { continuation in
            _ = provider.loadObject(ofClass: NSString.self) { object, error in
                if let error { continuation.resume(throwing: error) }
                else { continuation.resume(returning: object as? String ?? "") }
            }
        }
        XCTAssertEqual(payload, BookingDrag.payload([row.id]))
        var waited: Duration?
        await model.expandCategoryForBookingDrag(parent.id, hoveredPayload: { payload }) { delay in
            XCTAssertFalse(model.expandedCategories.contains(parent.id))
            waited = delay
        }
        XCTAssertEqual(waited, Duration.milliseconds(500))
        XCTAssertTrue(model.expandedCategories.contains(parent.id))
        XCTAssertNil(model.booking(withID: row.id)?.categoryId)
        XCTAssertTrue(model.dropBookings([payload], onCategory: leaf.id))
        XCTAssertEqual(model.booking(withID: row.id)?.categoryId, leaf.id)
    }

    func testLeavingOrCancellingBookingHoverKeepsBranchClosed() async throws {
        let model = demoModel()
        let parent = try XCTUnwrap(model.categoryTree.first { $0.children != nil })
        var hovered: String? = BookingDrag.payload([1])
        await model.expandCategoryForBookingDrag(parent.id, hoveredPayload: { hovered }) { _ in hovered = nil }
        XCTAssertFalse(model.expandedCategories.contains(parent.id))
        await model.expandCategoryForBookingDrag(parent.id, hoveredPayload: { BookingDrag.payload([1]) }) { _ in
            throw CancellationError()
        }
        XCTAssertFalse(model.expandedCategories.contains(parent.id))
        await model.expandCategoryForBookingDrag(parent.id, hoveredPayload: { GroupDrag.account(1) }) { _ in }
        XCTAssertFalse(model.expandedCategories.contains(parent.id))
    }
    #endif

    /// Moving into a sub-category also opens the main category above it.
    func testMoveOpensEveryParentAbove() throws {
        let model = demoModel()
        let tree = model.categoryTree
        let main = try XCTUnwrap(tree.first { $0.children != nil })
        let target = try XCTUnwrap(main.children?.first)
        let moved = try XCTUnwrap(tree.last { $0.id != main.id }?.children?.first)

        model.moveCategory(moved.id, to: target.id)
        XCTAssertEqual(model.expandedCategories, [main.id, target.id])
    }

    /// Category ids overlap between the demo and the own vault: each keeps its own set.
    func testDemoAndOwnVaultKeepSeparateSets() {
        let model = demoModel()
        model.expandedCategories = [1]
        model.demoActive = false
        XCTAssertTrue(model.expandedCategories.isEmpty)
        model.expandedCategories = [2]
        model.demoActive = true
        XCTAssertEqual(model.expandedCategories, [1])
        XCTAssertEqual(AppModel.storedExpandedCategories(demo: false), [2])
    }
}
