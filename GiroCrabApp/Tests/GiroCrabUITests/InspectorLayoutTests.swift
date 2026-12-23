import XCTest
@testable import GiroCrabUI
#if os(macOS)
import AppKit
import GiroCrabCore
import SwiftUI
#endif

/// Anpassbare rechte Seitenleiste (#448): order, hiding and the stored form of `InspectorLayout`.
final class InspectorLayoutTests: XCTestCase {
    func testDocumentPreviewDoesNotSelectTheFirstAttachment() {
        var selection = InspectorDocumentSelection()
        XCTAssertNil(selection.previewID(first: nil))
        XCTAssertEqual(selection.previewID(first: 7), 7)
        XCTAssertNil(selection.selectedID)
        selection.toggle(7)
        XCTAssertEqual(selection.selectedID, 7)
        // A linked receipt has a negative ID. Selecting it must not fall back to the first file.
        let linkedID: Int64 = -9
        selection.toggle(linkedID)
        XCTAssertEqual(selection.selectedID, linkedID)
        XCTAssertEqual(selection.previewID(first: 7), linkedID)
        selection.toggle(linkedID)
        XCTAssertNil(selection.selectedID)
        XCTAssertEqual(selection.previewID(first: 7), 7)
    }

    func testStandardShowsEverySectionInDefaultOrder() {
        let layout = InspectorLayout(storageValue: "")
        XCTAssertEqual(layout, .standard)
        XCTAssertEqual(layout.visible, InspectorSection.allCases)
        XCTAssertTrue(layout.hiddenSections.isEmpty)
        #if os(macOS)
        XCTAssertEqual(Array(layout.visible.prefix(4)), [.receipt, .merchantHistory, .tags, .categories])
        #endif
    }

    func testHideAndShow() {
        var layout = InspectorLayout.standard
        layout.hide(.note)
        layout.hide(.rawData)
        XCTAssertFalse(layout.visible.contains(.note))
        XCTAssertEqual(layout.hiddenSections, [.note, .rawData])

        layout.show(.note)
        XCTAssertEqual(layout.visible.last, .note, "shown again at the bottom of the visible list")
        XCTAssertEqual(layout.hiddenSections, [.rawData])
        XCTAssertFalse(layout.isStandard)
    }

    func testInsertAtGapAccountsForTheDraggedCardItself() {
        var layout = InspectorLayout.standard
        let original = layout.visible
        // Receipt (index 0) dropped into gap 2 lands just after the next section.
        layout.insert(.receipt, atGap: 2)
        XCTAssertEqual(Array(layout.visible.prefix(3)), [original[1], .receipt, original[2]])

        // Raw data (last) dropped above the first card.
        layout.insert(.rawData, atGap: 0)
        XCTAssertEqual(layout.visible.first, .rawData)

        // Dropping a card into one of its own neighbouring gaps changes nothing.
        let before = layout
        let index = layout.visible.firstIndex(of: .salary)!
        layout.insert(.salary, atGap: index)
        XCTAssertEqual(layout, before)
        layout.insert(.salary, atGap: index + 1)
        XCTAssertEqual(layout, before)

        // Below the last card.
        layout.insert(.note, atGap: layout.visible.count)
        XCTAssertEqual(layout.visible.last, .note)
    }

    func testDraggingAHiddenSectionIntoTheListShowsIt() {
        var layout = InspectorLayout.standard
        layout.hide(.documents)
        layout.insert(.documents, atGap: 1)
        XCTAssertEqual(layout.visible[1], .documents)
        XCTAssertTrue(layout.hiddenSections.isEmpty)
    }

    func testStorageRoundTrip() {
        var layout = InspectorLayout.standard
        layout.insert(.categories, atGap: 0)
        layout.hide(.salary)
        layout.hide(.rawData)
        let restored = InspectorLayout(storageValue: layout.storageValue)
        XCTAssertEqual(restored, layout)
        XCTAssertEqual(restored.visible.first, .categories)
        XCTAssertEqual(restored.hiddenSections, [.salary, .rawData])
    }

    func testStoredValueToleratesUnknownDuplicateAndMissingSections() {
        // An older/newer app version or a damaged value: unknown names are dropped, duplicates
        // counted once, and sections missing from the value appear at the end, visible.
        let layout = InspectorLayout(storageValue: "rawData,futureCard,-note,rawData,receipt")
        XCTAssertEqual(Array(layout.visible.prefix(2)), [.rawData, .receipt])
        XCTAssertEqual(layout.hiddenSections, [.note])
        XCTAssertEqual(Set(layout.order), Set(InspectorSection.allCases))
        XCTAssertEqual(layout.order.count, InspectorSection.allCases.count)
    }

    func testDragPayloadOnlyAcceptsOwnPrefix() {
        XCTAssertEqual(InspectorSection(dragPayload: InspectorSection.note.dragPayload), .note)
        XCTAssertNil(InspectorSection(dragPayload: "note"))
        XCTAssertNil(InspectorSection(dragPayload: InspectorSection.dragPrefix + "unknown"))
    }

    /// Reset (or moving everything back) stores „standard“, not a fixed list:
    /// a card added later then takes its standard place (#228).
    func testStandardLayoutIsStoredEmpty() {
        var layout = InspectorLayout.standard
        XCTAssertEqual(layout.persistedValue, "")
        layout.hide(.rawData)
        XCTAssertFalse(layout.persistedValue.isEmpty)
        layout.show(.rawData)
        XCTAssertTrue(layout.isStandard)
        XCTAssertEqual(layout.persistedValue, "")
    }

    /// v0.7.5 stored the standard as a list without the tag card: read as today's standard.
    func testFormerStandardReadsAsCurrentStandard() {
        let old = InspectorLayout(storageValue: "receipt,note,salary,recurring,categories,documents,merchantHistory,rawData")
        XCTAssertTrue(old.isStandard)
        XCTAssertEqual(old, .standard)
        // a layout the user changed keeps its order; the new card goes to the bottom
        let own = InspectorLayout(storageValue: "note,receipt,salary,recurring,categories,documents,merchantHistory,rawData")
        XCTAssertEqual(own.visible.first, .note)
        XCTAssertTrue(own.visible.suffix(2).contains(.tags))
        XCTAssertTrue(own.visible.suffix(2).contains(.refunds))
    }

    #if os(macOS)
    @MainActor
    func testHistoryCardKeepsItsHeightWhenSelectionAndStatsChange() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let first = try XCTUnwrap(model.bookings.first { !$0.merchant.key.isEmpty })
        let second = try XCTUnwrap(model.bookings.first { !$0.merchant.key.isEmpty && $0.merchant.key != first.merchant.key })
        let all = MerchantStats(key: first.merchant.key, name: first.merchant.name, count: 4,
                                totalCents: -24_120, averageCents: -6_030, firstDate: "2026-11-05", lastDate: "2026-11-24")
        let own = MerchantStats(key: first.merchant.key, name: first.merchant.name, count: 1,
                                totalCents: -2_400, averageCents: -2_400, firstDate: "2026-11-05", lastDate: "2026-11-05")

        func historyHeight(for booking: Booking, width: CGFloat, textScale: CGFloat) -> CGFloat {
            NSHostingView(rootView: MerchantHistoryCard(booking: booking, presentation: .summary)
                .environment(model)
                .environment(\.textScale, textScale)
                .frame(width: width)).fittingSize.height
        }

        let widthsAndScales: [(CGFloat, CGFloat)] = [(370, 1), (310, 1.3)]
        for (width, scale) in widthsAndScales {
            model.merchantStats = nil
            model.merchantAccountStats = nil
            let loading = historyHeight(for: first, width: width, textScale: scale)
            XCTAssertGreaterThan(loading, 0)
            model.merchantStats = all
            XCTAssertEqual(historyHeight(for: first, width: width, textScale: scale), loading, accuracy: 0.5)
            model.merchantAccountStats = (first.accountId, own)
            XCTAssertEqual(historyHeight(for: first, width: width, textScale: scale), loading, accuracy: 0.5)
            XCTAssertEqual(historyHeight(for: second, width: width, textScale: scale), loading, accuracy: 0.5)
        }
    }

    @MainActor
    func testSwitchingDemoBookingsKeepsTagAndCategoryPositions() async throws {
        try await assertTagAndCategoryPositionsStay(scale: 1)
    }

    /// Its own test, not a second pass of the one above: right after the text size changed in
    /// the same process, the tag card's text field (AppKit) could still measure at the old size
    /// on a busy machine, and CI saw the category card 3 pt off (530 instead of 533) for the
    /// first bookings at 1.3. The app never changes the text size while switching bookings;
    /// CI runs each test in a process of its own, so this one starts at 1.3.
    @MainActor
    func testSwitchingDemoBookingsKeepsTagAndCategoryPositionsAtLargerText() async throws {
        try await assertTagAndCategoryPositionsStay(scale: 1.3)
    }

    @MainActor
    private func assertTagAndCategoryPositionsStay(scale: CGFloat) async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let bakery = try XCTUnwrap(model.bookings.first { $0.counterparty.contains("Bäckerei") })
        let supermarket = try XCTUnwrap(model.bookings.first { $0.merchant.name == "REWE" })
        let security = try XCTUnwrap(model.bookings.first { !$0.merchant.isin.isEmpty && $0.tags.isEmpty })
        XCTAssertFalse(supermarket.tags.isEmpty)

        // Measure the real standard cards above each control, at a fixed inspector width.
        func top(of section: InspectorSection, booking: Booking) -> CGFloat {
            let preceding = InspectorLayout.standard.visible.prefix { $0 != section }
            let stack = VStack(alignment: .leading, spacing: 0) {
                ForEach(preceding) { item in
                    InspectorSectionCard(section: item, booking: booking, standardLayout: true)
                    Divider()
                }
            }
            return NSHostingView(rootView: stack.environment(model).environment(\.textScale, scale)
                .frame(width: 350)).fittingSize.height
        }

        var reference: [CGFloat]?
        for booking in [bakery, supermarket, security, bakery] {
            model.selectBooking(booking.id)
            let selected = try XCTUnwrap(model.selectedBooking)
            XCTAssertEqual(selected.id, booking.id)
            let sections: [InspectorSection] = [.tags, .categories]
            let before = sections.map { top(of: $0, booking: selected) }
            let deadline = ContinuousClock.now + .seconds(3)
            while model.merchantStats?.key != selected.merchant.key && ContinuousClock.now < deadline {
                try await Task.sleep(for: .milliseconds(20))
            }
            XCTAssertEqual(model.merchantStats?.key, selected.merchant.key)
            if selected.id == supermarket.id {
                let own = try XCTUnwrap(model.merchantAccountStats)
                XCTAssertLessThan(own.stats.count, try XCTUnwrap(model.merchantStats).count)
            }
            for (index, section) in sections.enumerated() {
                let position = top(of: section, booking: selected)
                XCTAssertEqual(position, before[index], accuracy: 0.5,
                               "\(section) for \(selected.merchant.name), scale \(scale), before and after the merchant statistics")
                XCTAssertEqual(position, reference?[index] ?? position, accuracy: 0.5,
                               "\(section) for \(selected.merchant.name), scale \(scale)")
            }
            reference = before
        }
    }
    #endif
}

/// Detailgrad des Inspektors: Einfach / Erweitert.
final class InspectorDetailTests: XCTestCase {
    func testNewInstallationStartsSimple() {
        let store = InMemoryDefaults()
        InspectorDetail.migrate(store: store, hasData: false)
        XCTAssertEqual(store.string(forKey: InspectorDetail.defaultsKey), "simple")
    }

    func testExistingVaultKeepsAdvanced() {
        let store = InMemoryDefaults()
        InspectorDetail.migrate(store: store, hasData: true)
        XCTAssertEqual(store.string(forKey: InspectorDetail.defaultsKey), "advanced")
    }

    func testStoredChoiceIsNeverOverwritten() {
        let store = InMemoryDefaults()
        store.set("simple", forKey: InspectorDetail.defaultsKey)
        InspectorDetail.migrate(store: store, hasData: true)
        XCTAssertEqual(store.string(forKey: InspectorDetail.defaultsKey), "simple")
    }
}
