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

    /// The booking card grows with a long purpose instead of scrolling inside the sidebar (#4156).
    @MainActor
    func testLongPurposeGrowsStandardReceiptCard() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var short = try XCTUnwrap(model.bookings.first { !$0.counterpartyIban.isEmpty })
        short.cleanPurpose = "Miete"
        var long = short
        long.cleanPurpose = String(repeating: "Miete und Nebenkosten für die Wohnung im 3. Obergeschoss. ", count: 8)

        for scale: CGFloat in [1, 1.3] {
            func height(_ view: some View) -> CGFloat {
                NSHostingView(rootView: view.environment(model).environment(\.textScale, scale)
                    .frame(width: InspectorWidth.minimum * scale)).fittingSize.height
            }
            func card(_ booking: Booking) -> CGFloat {
                height(InspectorSectionCard(section: .receipt, booking: booking, standardLayout: true))
            }
            func content(_ booking: Booking) -> CGFloat {
                height(ReceiptCard(booking: booking).fixedSize(horizontal: false, vertical: true))
            }
            XCTAssertGreaterThanOrEqual(card(long) + 0.5, content(long), "scale \(scale): nothing is cut off")
            XCTAssertGreaterThan(card(long), card(short) + 20, "scale \(scale)")
        }
    }

    /// „Anpassen“: the round buttons stick out of the cards. They end before the edge of the sidebar
    /// instead of being cut off there, and the content of a card stays where it was (#4358).
    @MainActor
    func testEditModeShowsItsRoundButtonsInFull() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let booking = try XCTUnwrap(model.bookings.first)
        var someHidden = InspectorLayout.standard
        someHidden.hide(.note)
        var allHidden = InspectorLayout.standard
        InspectorSection.allCases.forEach { allHidden.hide($0) }

        for scale: CGFloat in [1, 1.3] {
            func sidebar(_ view: some View) -> some View {
                view.environment(model).environment(\.textScale, scale).frame(width: InspectorWidth.minimum * scale)
            }
            func editor(_ layout: InspectorLayout) -> some View {
                sidebar(InspectorLayoutEditor(booking: booking, layout: layout, update: { _ in })
                    .environment(\.inspectorGrouped, false))
            }
            for layout in [someHidden, allHidden] {
                let picture = try hostedPicture(editor(layout))
                XCTAssertTrue(try drawsColor(in: picture.columns(0..<16)), "scale \(scale): the buttons are there")
                XCTAssertFalse(try drawsColor(in: picture.columns(0..<1)), "scale \(scale): a button reaches over the edge")
            }

            let title = String(localized: InspectorSection.recurring.title)
            let usual = try DrawnContent(sidebar(InspectorSectionCard(section: .recurring, booking: booking))).frame(of: title)
            XCTAssertEqual(try DrawnContent(editor(.standard)).frame(of: title).minX, usual.minX, accuracy: 0.5, "scale \(scale)")
        }
    }

    @MainActor
    func testSwitchingDemoBookingsKeepsTagAndCategoryPositions() async throws {
        try await assertTagAndCategoryPositionsStay(scale: 1)
    }

    /// Usually runs in the same process as the test above (one process per class). After a 13 pt
    /// text field was measured, a new 17 pt one could now and then get the 13 pt height, which moved
    /// the category card by 1 pt (#4046); `PillSearchField` no longer takes its height from the field.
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
        // a SEPA booking has a counter account on top of the purpose (#4156)
        let rent = try XCTUnwrap(model.bookings.first { $0.counterparty.hasPrefix("Hausverwaltung Nord") && !$0.counterpartyIban.isEmpty })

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
        for booking in [bakery, supermarket, security, rent, bakery] {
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
