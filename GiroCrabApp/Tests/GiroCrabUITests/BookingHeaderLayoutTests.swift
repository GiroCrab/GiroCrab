#if os(macOS)
import XCTest
@testable import GiroCrabUI

@MainActor
final class BookingHeaderLayoutTests: XCTestCase {
    func testDocumentsCanMoveToFrontAndHiddenControlsStayInPlaceAfterReopening() {
        let defaults = InMemoryDefaults()
        let store = BookingHeaderLayoutStore(defaults: defaults)

        let documents = BookingHeaderLayout.Row.item(.documents)
        let filters = BookingHeaderLayout.Row.item(.filters)
        XCTAssertEqual(store.layout.rows.first, .item(.categorySums))
        while store.layout.canMove(documents, by: -1) { store.layout.move(documents, by: -1) }
        store.layout.setShown(false, for: .filters)

        let reopened = BookingHeaderLayoutStore(defaults: defaults)
        XCTAssertEqual(reopened.layout.visibleRows.first, documents)
        XCTAssertFalse(reopened.layout.visibleRows.contains(filters))
        let previousPosition = reopened.layout.rows.firstIndex(of: filters)
        reopened.layout.setShown(true, for: .filters)
        XCTAssertEqual(reopened.layout.rows.firstIndex(of: filters), previousPosition)
        XCTAssertTrue(reopened.layout.visibleRows.contains(filters))
        reopened.layout = BookingHeaderLayout()
        XCTAssertEqual(BookingHeaderLayoutStore(defaults: defaults).layout, BookingHeaderLayout())
    }

    func testCardAvailabilityPlacementOffersBothBalancePositions() {
        XCTAssertEqual(CardAvailabilityPlacement.allCases, [.trailing, .belowBalance])
        XCTAssertNil(CardAvailabilityPlacement(rawValue: "leading"))
    }

    func testRefreshIsAddedToSavedLayoutsAndCanBeMovedAndHidden() throws {
        let defaults = InMemoryDefaults()
        let data = Data(#"{"order":["documents","categorySums"],"hidden":["analytics"],"hasSeparateDividers":true}"#.utf8)
        defaults.set(data, forKey: BookingHeaderLayoutStore.defaultsKey)
        let store = BookingHeaderLayoutStore(defaults: defaults)
        let refresh = BookingHeaderLayout.Row.item(.refreshAccount)
        XCTAssertTrue(store.layout.visibleRows.contains(refresh))
        XCTAssertEqual(store.layout.rows.first, .item(.documents))
        while store.layout.canMove(refresh, by: -1) { store.layout.move(refresh, by: -1) }
        store.layout.setShown(false, for: .refreshAccount)
        let reopened = BookingHeaderLayoutStore(defaults: defaults)
        XCTAssertEqual(reopened.layout.rows.first, refresh)
        XCTAssertFalse(reopened.layout.visibleRows.contains(refresh))
        XCTAssertFalse(reopened.layout.visibleRows.contains(.item(.analytics)))
    }

    func testDirectionIsOffAtItsPlaceInNewAndSavedLayouts() throws {
        XCTAssertFalse(BookingHeaderLayout().isShown(.direction))
        let data = Data(#"{"order":["period","documents"],"hidden":["analytics"],"hasSeparateDividers":true}"#.utf8)
        var layout = try JSONDecoder().decode(BookingHeaderLayout.self, from: data)
        XCTAssertFalse(layout.isShown(.direction), "nothing new shows after the update")
        XCTAssertEqual(Array(layout.rows.prefix(3)), [.item(.period), .item(.direction), .item(.documents)])

        layout.setShown(true, for: .direction)
        let reopened = try JSONDecoder().decode(BookingHeaderLayout.self, from: JSONEncoder().encode(layout))
        XCTAssertTrue(reopened.isShown(.direction))
    }

    func testRestoringDefaultsResetsAllAccountDetailsAndTheLayout() throws {
        let suite = testDefaultsSuite("BookingHeaderDefaults")
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let store = BookingHeaderLayoutStore(defaults: defaults)
        let visibleByDefault = [ViewLayout.headerBankNameKey, ViewLayout.headerAccountIdentifierKey,
                                ViewLayout.headerAccountHolderKey, ViewLayout.headerAccountNoteKey,
                                ViewLayout.headerCardAvailabilityKey]
        for key in visibleByDefault { defaults.set(false, forKey: key) }
        defaults.set(true, forKey: ViewLayout.lastFetchKey)
        defaults.set(CardAvailabilityPlacement.belowBalance.rawValue, forKey: ViewLayout.headerCardAvailabilityPlacementKey)
        store.layout.setShown(false, for: .documents)

        ViewOption.restore(.header, to: .advanced, in: defaults)
        store.reload()

        let reopened = try XCTUnwrap(UserDefaults(suiteName: suite))
        for key in visibleByDefault { XCTAssertEqual(reopened.object(forKey: key) as? Bool, true, key) }
        XCTAssertEqual(reopened.object(forKey: ViewLayout.lastFetchKey) as? Bool, false)
        XCTAssertEqual(reopened.string(forKey: ViewLayout.headerCardAvailabilityPlacementKey),
                       CardAvailabilityPlacement.trailing.rawValue)
        XCTAssertEqual(BookingHeaderLayoutStore(defaults: reopened).layout, BookingHeaderLayout())
    }

    func testSeparatorsCanMoveAndBeRemovedIndependentlyAndKeepTheirOrder() throws {
        let defaults = InMemoryDefaults()
        let store = BookingHeaderLayoutStore(defaults: defaults)
        let standard = BookingHeaderLayout.Row.separator("standard")
        XCTAssertEqual(store.layout.rows[1], standard)

        store.layout.addSeparator()
        let first = try XCTUnwrap(store.layout.rows.first)
        store.layout.addSeparator()
        let second = try XCTUnwrap(store.layout.rows.first)
        XCTAssertNotEqual(first, second)
        store.layout.move(second, by: 1)
        XCTAssertEqual(Array(store.layout.visibleRows.prefix(2)), [first, second])

        let reopened = BookingHeaderLayoutStore(defaults: defaults)
        XCTAssertEqual(reopened.layout.visibleRows, store.layout.visibleRows)
        reopened.layout.removeSeparator(first)
        XCTAssertFalse(reopened.layout.visibleRows.contains(first))
        XCTAssertTrue(reopened.layout.visibleRows.contains(second))
        reopened.layout.removeSeparator(second)
        reopened.layout.removeSeparator(standard)
        XCTAssertEqual(
            BookingHeaderLayoutStore(defaults: defaults).layout.visibleRows,
            BookingHeaderLayout.Item.allCases.filter { $0 != .direction }.map(BookingHeaderLayout.Row.item)
        )
    }

    func testPreviousLayoutMovesTheCategorySeparatorIntoTheSavedOrder() throws {
        let data = Data(#"{"order":["documents","categorySums","filters"],"hidden":[]}"#.utf8)
        let layout = try JSONDecoder().decode(BookingHeaderLayout.self, from: data)
        XCTAssertEqual(
            Array(layout.rows.prefix(4)),
            [.item(.documents), .item(.categorySums), .separator("standard"), .item(.filters)]
        )
    }

    func testSavedLayoutIgnoresUnknownAndDuplicateControlsAndAddsMissingControls() throws {
        let data = Data(#"{"order":["documents","search","reset","lastFetch","notAnItem","documents"],"hidden":["analytics"]}"#.utf8)
        let layout = try JSONDecoder().decode(BookingHeaderLayout.self, from: data)
        XCTAssertEqual(layout.rows.first, .item(.documents))
        XCTAssertEqual(layout.rows.count, BookingHeaderLayout.Item.allCases.count)
        XCTAssertFalse(layout.visibleRows.contains(.item(.analytics)))
        XCTAssertTrue(layout.visibleRows.contains(.item(.period)))
    }
}
#endif
