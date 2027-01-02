#if os(iOS)
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// „Ansicht anpassen“ › „Kopfleiste“ on iPhone and iPad (#4126).
@MainActor
final class BookingHeaderItemsTests: XCTestCase {
    func testAllButtonsShowInTheUsualOrderAtFirst() {
        let layout = BookingHeaderLayout()
        XCTAssertEqual(layout.customizableItems, [.categorySums, .period, .filters, .tags, .accounts, .amount, .uncategorized,
                                                  .unchecked, .documents, .analytics])
        XCTAssertTrue(layout.customizableItems.allSatisfy(layout.isShown))
    }

    func testHiddenAndMovedButtonsSurviveReopening() {
        let defaults = InMemoryDefaults()
        let store = BookingHeaderLayoutStore(defaults: defaults)
        store.layout.setShown(false, for: .tags)
        store.layout.moveItems(fromOffsets: [8], toOffset: 0) // documents to the front

        let reopened = BookingHeaderLayoutStore(defaults: defaults).layout
        XCTAssertEqual(reopened.customizableItems, [.documents, .categorySums, .period, .filters, .tags, .accounts, .amount,
                                                    .uncategorized, .unchecked, .analytics])
        XCTAssertFalse(reopened.isShown(.tags))
        XCTAssertFalse(reopened.visibleRows.contains(.item(.tags)))
    }

    /// The search chip and the reset button are not in the list and stay where they are.
    func testMovingLeavesSearchAndResetInPlace() {
        var layout = BookingHeaderLayout()
        let before = layout.rows
        layout.moveItems(fromOffsets: [0], toOffset: 10)
        XCTAssertEqual(layout.customizableItems.last, .categorySums)
        for item in [BookingHeaderLayout.Item.search, .reset] {
            XCTAssertEqual(layout.rows.firstIndex(of: .item(item)), before.firstIndex(of: .item(item)), item.rawValue)
        }
        XCTAssertEqual(layout.rows.count, before.count)
    }

    func testAHiddenFilterShowsWhileItHasAnEffect() {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var layout = BookingHeaderLayout()
        for item in layout.customizableItems where item != .filters { layout.setShown(false, for: item) }
        XCTAssertEqual(model.headerItemsInEffect(header: layout, analytics: false), [])
        model.amountFilter = AmountFilter(minCents: 100, maxCents: nil)
        let inEffect = model.headerItemsInEffect(header: layout, analytics: false)
        XCTAssertEqual(inEffect, [.amount])
        XCTAssertTrue(layout.visibleRows(inEffect: inEffect).contains(.item(.amount)))
        model.amountFilter = AmountFilter()
        XCTAssertEqual(model.headerItemsInEffect(header: layout, analytics: false), [])
        XCTAssertEqual(model.headerItemsInEffect(header: layout, analytics: true), [.analytics])
    }
}
#endif
