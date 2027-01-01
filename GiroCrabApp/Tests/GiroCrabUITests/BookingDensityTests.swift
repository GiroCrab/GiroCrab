import XCTest
import SwiftUI
#if os(macOS)
import AppKit
#endif
@testable import GiroCrabUI

@MainActor
final class BookingDensityTests: XCTestCase {
    #if os(macOS)
    func testNewBookingsHeadingStartsAfterSignetWithoutDateColumn() {
        for size in AppTextSize.allCases {
            let scale = size.scale
            let standard = NewBookingsHeaderLayout(density: .standard, scale: scale)
            let spacious = NewBookingsHeaderLayout(density: .spacious, scale: scale)
            let compact = NewBookingsHeaderLayout(density: .compact, scale: scale)
            XCTAssertEqual(standard.textStart, 16 + 32 * scale + 12, accuracy: 0.01)
            XCTAssertEqual(spacious.textStart, 16 + 36 * scale + 12, accuracy: 0.01)
            XCTAssertEqual(compact.textStart, 16 + 26 * scale + 8, accuracy: 0.01)
            XCTAssertEqual(standard.amountTextInset, 0)
            XCTAssertEqual(compact.amountTextInset, 8)
            XCTAssertEqual(spacious.amountTextInset, 8)
            let widthWithoutAmountInset = compact.textStart + ViewLayout.streamRowInset + 320 * scale
            XCTAssertTrue(compact.stacksSummary(width: widthWithoutAmountInset + 4))
            XCTAssertFalse(compact.stacksSummary(width: widthWithoutAmountInset + 12))
            XCTAssertFalse(compact.stacksSummary(width: 420 * scale))
            XCTAssertTrue(compact.stacksSummary(width: 360))
            XCTAssertFalse(compact.stacksSummary(width: 850))
        }
    }
    #endif

    func testPreferenceDefaultsAndPersistsAcrossReaders() throws {
        let domain = testDefaultsSuite("BookingDensityTests")
        let defaults = try XCTUnwrap(UserDefaults(suiteName: domain))
        defer { defaults.removePersistentDomain(forName: domain) }
        let preference = AppStorage(wrappedValue: BookingDensity.standard, BookingDensity.defaultsKey, store: defaults)
        XCTAssertEqual(preference.wrappedValue, .standard)
        for density in BookingDensity.allCases {
            preference.wrappedValue = density
            let reopened = AppStorage(wrappedValue: BookingDensity.standard, BookingDensity.defaultsKey,
                                      store: try XCTUnwrap(UserDefaults(suiteName: domain)))
            XCTAssertEqual(reopened.wrappedValue, density)
        }
        defaults.set("unknown-future-value", forKey: BookingDensity.defaultsKey)
        let fallback = AppStorage(wrappedValue: BookingDensity.standard, BookingDensity.defaultsKey, store: defaults)
        XCTAssertEqual(fallback.wrappedValue, .standard)
    }

    /// #3062: only the iPhone is tighter, and only with the default density.
    func testOnlyThePhoneTightensTheStandardList() {
        XCTAssertEqual(BookingDensity.standard.verticalPadding(phone: true), 2)
        XCTAssertEqual(BookingDensity.standard.verticalPadding(phone: false), 4)
        for density in [BookingDensity.compact, .spacious] {
            XCTAssertEqual(density.verticalPadding(phone: true), density.verticalPadding(phone: false))
        }
        XCTAssertEqual(ViewLayout.dayHeaderPadding(.standard, phone: true), 3)
        XCTAssertEqual(ViewLayout.dayHeaderPadding(.standard, phone: false), 6)
        XCTAssertEqual(ViewLayout.dayHeaderPadding(.compact, phone: false), 3)
    }

    /// The short day header drops the weekday and abbreviates the month, in the device's locale.
    func testShortDayHeaderDropsTheWeekday() throws {
        let day = "2020-09-16"
        let date = try XCTUnwrap(DateText.date(day))
        let template = DateFormatter()
        template.locale = .autoupdatingCurrent
        template.setLocalizedDateFormatFromTemplate("dMMMyyyy")
        XCTAssertEqual(DateText.dayHeader(day, short: true), template.string(from: date))
        template.setLocalizedDateFormatFromTemplate("EEEE")
        let weekday = template.string(from: date)
        XCTAssertTrue(DateText.dayHeader(day).contains(weekday))
        XCTAssertFalse(DateText.dayHeader(day, short: true).contains(weekday))
    }

    func testPurposeOmitsEmptyTextAndDuplicateTitle() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var booking = try XCTUnwrap(model.bookings.first)
        booking.cleanPurpose = "  \n "
        booking.purpose = " "
        XCTAssertEqual(BookingDensity.spacious.purpose(for: booking), "")
        booking.cleanPurpose = booking.merchant.name.isEmpty ? booking.bookingText : booking.merchant.name
        XCTAssertEqual(BookingDensity.standard.purpose(for: booking), "")
        booking.cleanPurpose = "  Rechnung für erfundene Gartenarbeiten  "
        XCTAssertEqual(BookingDensity.spacious.purpose(for: booking), "Rechnung für erfundene Gartenarbeiten")
    }

    func testPurposeUsesUpstreamFallbackAndDuplicateNormalization() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var booking = try XCTUnwrap(model.bookings.first)
        booking.merchant.name = "Fiktive Gartenwerkstatt"
        booking.cleanPurpose = ""
        booking.purpose = "Rechnung DEMO-42\nfür Pflanzen"
        XCTAssertEqual(BookingDensity.compact.purpose(for: booking), "Rechnung DEMO-42 für Pflanzen")
        booking.cleanPurpose = "FIKTIVE-GARTENWERKSTATT"
        XCTAssertEqual(BookingDensity.standard.purpose(for: booking), "")
    }

    func testOnlyActiveCompactRowsExpandAndStandardStaysTwoLines() {
        XCTAssertFalse(BookingDensity.compact.showsDetails(isActive: false))
        XCTAssertTrue(BookingDensity.compact.showsDetails(isActive: true))
        XCTAssertFalse(BookingDensity.standard.showsDetails(isActive: false))
        XCTAssertFalse(BookingDensity.standard.showsDetails(isActive: true))
        XCTAssertTrue(BookingDensity.spacious.showsDetails(isActive: false))
    }

    func testOnlyNonCompactStreamsHaveDatedDayHeaders() {
        XCTAssertEqual(BookingDensity.allCases.filter(\.showsDatedDayHeaders), [.standard, .spacious])
    }

    #if os(macOS)
    func testLedgerDoesNotRepeatTypeOrLosePurpose() {
        let details = BookingInlineDetails.ledgerDetails
        let plan = details("Sparplan", "sparplan")
        XCTAssertEqual(plan.type, "Sparplan")
        XCTAssertTrue(plan.purpose.isEmpty)
        let card = details("Kartenzahlung", "Kartenzahlung girocard")
        XCTAssertEqual(card.type, "Kartenzahlung girocard")
        XCTAssertTrue(card.purpose.isEmpty)
        let narrative = details("Lastschrift", "Lastschrift Rechnung 4711")
        XCTAssertTrue(narrative.type.isEmpty)
        XCTAssertEqual(narrative.purpose, "Lastschrift Rechnung 4711")
        let distinct = details("Karte", "Kartenzahlung")
        XCTAssertEqual(distinct.type, "Karte")
        XCTAssertEqual(distinct.purpose, "Kartenzahlung")
        XCTAssertEqual(details("", "Einkauf").purpose, "Einkauf")
    }

    func testLedgerColumnsAdaptToTheViewportAndScaledText() {
        let normal = BookingLedgerColumns(width: 472, scale: 1)
        XCTAssertFalse(normal.stacksCategory)
        XCTAssertTrue(BookingLedgerColumns(width: 471, scale: 1).stacksCategory)
        XCTAssertEqual(normal.detailInset, 20 + 4 + 36 + 12)
        XCTAssertEqual(normal.standardCategoryWidth, normal.categoryWidth)
        let large = BookingLedgerColumns(width: 460, scale: AppTextSize.larger.scale)
        XCTAssertTrue(large.stacksCategory)
        XCTAssertNil(large.standardCategoryWidth)

        for size in AppTextSize.allCases {
            let wide = BookingLedgerColumns(width: 850, scale: size.scale)
            XCTAssertFalse(wide.stacksCategory)
            XCTAssertEqual(wide.standardCategoryWidth, wide.categoryWidth)
            XCTAssertEqual(wide.detailInset, (20 + 36) * size.scale + 16, accuracy: 0.01)
        }
    }

    func testCompactDoesNotRepeatTypeFromVisiblePurposeOrTitle() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var booking = try XCTUnwrap(model.bookings.first)
        booking.merchant.name = "Fiktive Gärtnerei"
        booking.paymentMethod = "Karte"
        XCTAssertTrue(BookingInlineDetails.compactShowsType(for: booking, purpose: "KARTE girocard"))
        XCTAssertFalse(BookingInlineDetails.compactShowsType(for: booking, purpose: "Kartenzahlung"))
        XCTAssertFalse(BookingInlineDetails.compactShowsType(for: booking, purpose: ""))
        booking.merchant.name = ""
        booking.paymentMethod = ""
        booking.bookingText = "Lastschrift"
        XCTAssertTrue(BookingInlineDetails.compactShowsType(for: booking, purpose: "Rechnung"))
    }

    func testCompactDetailsStartAtTheCollapsedMerchantColumn() {
        for size in AppTextSize.allCases {
            let scale = size.scale
            let merchantStart = (20 + 80 + 26) * scale + 3 * 8
            XCTAssertEqual(CompactBookingColumns.textInset(scale: scale), merchantStart, accuracy: 0.01)
        }
    }

    func testCompactColumnsGiveUpOptionalWidthsBeforeTheAmount() {
        let scale = AppTextSize.larger.scale
        let tiny = CompactBookingColumns(width: 520, scale: scale, hasBalance: true)
        XCTAssertFalse(tiny.showsBalance)
        XCTAssertFalse(tiny.showsCategory)
        XCTAssertTrue(tiny.packsTrailingColumns)

        for width in [560, 670, 700] {
            let columns = CompactBookingColumns(width: CGFloat(width), scale: scale, hasBalance: true)
            XCTAssertTrue(columns.showsCategory)
            XCTAssertFalse(columns.packsTrailingColumns)
            XCTAssertEqual(columns.categoryWidth, 24 * scale, accuracy: 0.01)
            XCTAssertGreaterThanOrEqual(columns.merchantMinimum, 48 * scale)
            XCTAssertEqual(columns.showsBalance, width == 700)
        }

        let wide = CompactBookingColumns(width: 850, scale: scale, hasBalance: true)
        XCTAssertTrue(wide.showsBalance)
        XCTAssertTrue(wide.showsCategory)
        let withoutBalance = CompactBookingColumns(width: 850, scale: scale, hasBalance: false)
        XCTAssertFalse(withoutBalance.showsBalance)
        XCTAssertTrue(withoutBalance.showsCategory)
    }

    func testCompactCategoryChipsKeepOneHeightWithAndWithoutText() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var booking = try XCTUnwrap(model.bookings.first)
        for size in AppTextSize.allCases {
            for (name, symbol) in [("Wohnen", "house"), ("Lebensmittel und Getränke", "cart"), ("", "")] {
                booking.categoryName = name
                booking.categorySymbol = symbol
                for iconOnly in [true, false] {
                    let chip = BookingCategoryLabel(booking: booking, asTag: true, onSelection: iconOnly,
                                                    iconOnly: iconOnly, compactScale: size.scale)
                        .environment(model).appTextSize(size).fixedSize()
                    let measured = NSHostingView(rootView: chip).fittingSize
                    XCTAssertEqual(measured.height, 20 * size.scale, accuracy: 1)
                    if iconOnly {
                        XCTAssertEqual(measured.width, 24 * size.scale, accuracy: 1)
                    } else {
                        XCTAssertGreaterThan(measured.width, 24 * size.scale)
                    }
                }
            }
        }
    }

    func testCompactCategoryKeepsItsSlotBeforePurposeAndBalance() throws {
        for size in AppTextSize.allCases {
            let scale = size.scale
            let columns = CompactBookingColumns(width: 1080, scale: scale, hasBalance: true)
            XCTAssertTrue(columns.showsBalance)
            XCTAssertEqual(columns.categoryWidth, 136 * scale, accuracy: 0.01)
            let purpose = try XCTUnwrap(columns.purposeWidth(includesCategory: true))
            XCTAssertGreaterThanOrEqual(purpose, 80 * scale)
            let hidden = try XCTUnwrap(columns.purposeWidth(includesCategory: false))
            XCTAssertGreaterThan(hidden, purpose)
        }
        let narrow = CompactBookingColumns(width: 650, scale: 1, hasBalance: true)
        XCTAssertTrue(narrow.showsCategory)
        XCTAssertNil(narrow.purposeWidth(includesCategory: true))
        let unknown = CompactBookingColumns(width: .infinity, scale: 1, hasBalance: false)
        XCTAssertNil(unknown.purposeWidth(includesCategory: true))
    }

    func testCompactLongCategoryUsesPurposeSpaceBeforeFallingBackToSymbol() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var booking = try XCTUnwrap(model.bookings.first { !$0.isPending && $0.splitCount == 0 })
        booking.categorySymbol = "house"
        booking.cleanPurpose = "Gartenarbeiten auf dem Grundstück"
        model.selectedBookingID = nil

        // The texts of the drawn row exercise the actual chip and its fallback, including
        // padding, rather than a width estimate.
        func shows(_ category: String) throws -> (category: Bool, purpose: Bool) {
            booking.categoryName = category
            let row = try DrawnContent(BookingRow(booking: booking, hasRunningBalanceColumn: true)
                .environment(model).environment(\.bookingDensity, .compact)
                .environment(\.compactBookingWidth, 1080).appTextSize(.standard).frame(width: 1080))
            return (row.contains(category), row.contains("Gartenarbeiten"))
        }

        // At 1080 pt the category starts with 136 pt and shares 377 pt with the purpose.
        let long = String(repeating: "W", count: 30)
        XCTAssertTrue(try shows("Wohnen, Energie und Versicherungen") == (category: true, purpose: true))
        XCTAssertTrue(try shows(long) == (category: true, purpose: false))
        XCTAssertTrue(try shows(long + long) == (category: false, purpose: false))
    }

    func testCompactMerchantRemainsReadableWithReceiptAtMinimumWindowWidth() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var booking = try XCTUnwrap(model.bookings.first { !$0.isPending && $0.splitCount == 0 })
        booking.merchant.name = "REWX"
        booking.amountCents = -4_782
        booking.shownCents = nil
        booking.documentCount = 1
        booking.note = ""
        booking.tags = []
        model.selectedBookingID = nil

        // The whole name, even in the narrower account card in New Bookings with the inspector open.
        for width: CGFloat in [452, 484] {
            let row = try DrawnContent(BookingRow(booking: booking)
                .environment(model).environment(\.bookingDensity, .compact)
                .environment(\.compactBookingWidth, width).appTextSize(.larger).frame(width: width))
            let name = try row.frame(of: "REWX")
            let start = ViewLayout.streamRowInset + CompactBookingColumns.textInset(scale: AppTextSize.larger.scale)
            XCTAssertGreaterThanOrEqual(name.minX, start - 2)
            XCTAssertLessThanOrEqual(name.maxX, start + 65)
        }
    }

    func testCompactBalanceFallbackLeavesTheBookedAmountVisible() throws {
        let defaults = InMemoryDefaults() // a suite on disk lost writes on CI runners
        defaults.set(BookingDensity.compact.rawValue, forKey: BookingDensity.defaultsKey)
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var booking = try XCTUnwrap(model.bookings.first { !$0.isPending && $0.splitCount == 0 })
        booking.shownCents = nil
        booking.amountCents = 12_345
        model.selectedBookingID = booking.id
        func drawn(width: CGFloat, showsBalance: Bool, cents: Int64 = 23_456) throws -> DrawnContent {
            let balance = RunningBalance(cents: cents, currency: booking.currency)
            return try DrawnContent(BookingRow(booking: booking, balance: showsBalance ? balance : nil,
                                               hasRunningBalanceColumn: showsBalance)
                .environment(model).listSettingsEnvironment().defaultAppStorage(defaults)
                .environment(\.compactBookingWidth, width).appTextSize(.larger).frame(width: width))
        }

        /// `last`: nothing is right of this amount, so it ends the row.
        func amountFrame(_ cents: Int64, in row: DrawnContent, last: Bool = true) throws -> CGRect {
            let formatted = Money.format(cents, currency: booking.currency)
            XCTAssertTrue(row.contains(formatted), row.text)
            // Exclude the currency and its nonbreaking space when looking up the PDF selection.
            let start = try XCTUnwrap(formatted.firstIndex(where: \.isNumber))
            let end = try XCTUnwrap(formatted.lastIndex(where: \.isNumber))
            let frame = try row.frame(of: String(formatted[start...end]))
            if last { XCTAssertGreaterThan(frame.midX, row.size.width - 180) }
            return frame
        }
        let narrow = try drawn(width: 560, showsBalance: true)
        _ = try amountFrame(12_345, in: narrow)
        let balance = Money.format(23_456, currency: booking.currency)
        XCTAssertFalse(narrow.contains(balance))
        try narrow.assertSameLayout(as: drawn(width: 560, showsBalance: false))
        let without = try drawn(width: 850, showsBalance: false)
        XCTAssertFalse(without.contains(balance))
        _ = try amountFrame(12_345, in: without)
        for cents: Int64 in [23_456, 98_765] {
            let wide = try drawn(width: 850, showsBalance: true, cents: cents)
            let amount = try amountFrame(12_345, in: wide, last: false)
            let running = try amountFrame(cents, in: wide)
            XCTAssertLessThan(amount.maxX, running.minX)
        }
        booking.amountCents = 0
        let changed = try drawn(width: 560, showsBalance: true)
        XCTAssertFalse(changed.contains(Money.format(12_345, currency: booking.currency)))
        _ = try amountFrame(0, in: changed)
    }

    func testBookingRowReservesTheSameTextInsetsForDebitsAndCredits() {
        for cents: Int64 in [-12345, 0, 12345] {
            let label = AmountLabel(cents: cents)
            let raw = NSHostingView(rootView: label.fixedSize()).fittingSize.width
            let width = NSHostingView(rootView: label.bookingRowInsets().fixedSize()).fittingSize.width
            XCTAssertEqual(width - raw, cents > 0 ? 0 : 16, accuracy: 0.5)
        }
    }

    func testSixDigitAmountsShareAColumnAndExceptionalAmountsStayWhole() {
        for size in AppTextSize.allCases {
            for currency in ["EUR", "CHF", "JPY"] {
                let small = amountColumnWidth(0, currency: currency, scale: size.scale)
                XCTAssertEqual(amountColumnWidth(99_999_999, currency: currency, scale: size.scale), small, accuracy: 1)
                XCTAssertEqual(amountColumnWidth(-99_999_999, currency: currency, scale: size.scale), small, accuracy: 1)
                let wide = amountColumnWidth(9_000_000_000_000_000_000, currency: currency, scale: size.scale)
                let unframed = NSHostingView(rootView: AmountLabel(cents: 9_000_000_000_000_000_000, currency: currency)
                    .fixedSize().environment(\.textScale, size.scale)).fittingSize.width
                XCTAssertGreaterThan(wide, small)
                XCTAssertEqual(wide, unframed, accuracy: 1)
            }
        }
    }

    private func amountColumnWidth(_ cents: Int64, currency: String, scale: CGFloat) -> CGFloat {
        NSHostingView(rootView: AmountLabel(cents: cents, currency: currency)
            .modifier(BookingAmountColumn()).environment(\.textScale, scale)).fittingSize.width
    }
    #endif

    func testReferenceValuesKeepSpacesAndIgnoreMissingReferences() {
        let fields = BookingInlineDetails.sepaFields(in: "SVWZ+Erfundene Pflanzen 🌱 EREF+DEMO 123 MREF+Mandat Beispiel CRED+DE00ZZZDEMO KREF+NOTPROVIDED")
        XCTAssertEqual(fields["EREF"], "DEMO 123")
        XCTAssertEqual(fields["MREF"], "Mandat Beispiel")
        XCTAssertEqual(fields["CRED"], "DE00ZZZDEMO")
        XCTAssertNil(fields["KREF"])
        XCTAssertTrue(BookingInlineDetails.sepaFields(in: "Eine normale Buchung ohne Referenz").isEmpty)
    }

    func testExpandedFieldsIncludeAllAvailableDetailsWithoutDuplicateBookingText() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var booking = try XCTUnwrap(model.bookings.first)
        booking.purpose = "EREF+DEMO-123 MREF+DEMO-MANDAT SVWZ+Erfundene Rechnung"
        booking.cleanPurpose = "Erfundene Rechnung"
        booking.note = "Vollständige fiktive Notiz"
        booking.paymentMethod = "Lastschrift"
        booking.bookingText = "Lastschrift"
        booking.valueDate = booking.bookingDate
        booking.counterpartyIban = ""
        let fields = BookingInlineDetails.fields(for: booking)
        XCTAssertEqual(fields.first { $0.id == "reference" }?.value, "DEMO-123")
        XCTAssertEqual(fields.first { $0.id == "mandate" }?.value, "DEMO-MANDAT")
        XCTAssertEqual(fields.first { $0.id == "note" }?.value, booking.note)
        XCTAssertNotNil(fields.first { $0.id == "valueDate" }, "Value date is useful even when equal to the booking date")
        XCTAssertNotNil(fields.first { $0.id == "type" })
        let remaining = BookingInlineDetails.fields(for: booking, typeInSummary: true)
        XCTAssertEqual(remaining.map(\.id), fields.filter { $0.id != "type" }.map(\.id))
        XCTAssertNil(fields.first { $0.id == "bookingText" })
        XCTAssertNil(fields.first { $0.id == "iban" })
        XCTAssertTrue(fields.allSatisfy { !$0.value.isEmpty })
    }

    func testExpandedRowHasCategoryControlForUncategorizedBooking() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var booking = try XCTUnwrap(model.bookings.first { !$0.isPending && $0.splitCount == 0 })
        booking.categoryId = nil
        booking.categoryName = ""
        booking.categoryPath = ""
        let field = BookingInlineDetails.fields(for: booking, includesUncategorized: true)
            .first { $0.id == "category" }
        XCTAssertEqual(field?.value, String(localized: "Ohne Kategorie"))
        XCTAssertEqual(field?.redaction, .labels)
        XCTAssertFalse(BookingInlineDetails.fields(for: booking, includesUncategorized: true, categoryInSummary: true)
            .contains { $0.id == "category" })
        booking.categoryName = "Fiktive Einkäufe"
        XCTAssertFalse(BookingInlineDetails.fields(for: booking, categoryInSummary: true).contains { $0.id == "category" })
        XCTAssertTrue(BookingInlineDetails.fields(for: booking).contains { $0.id == "category" })
    }

    func testFullPurposePreservesOriginalCardTextAndMovesOnlyTaggedReferences() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var booking = try XCTUnwrap(model.bookings.first)
        booking.purpose = "EREF+DEMO 123 SVWZ+Erfundener Einkauf\nDebitk.1 2026-11-02 PP.DEMO.PP MREF+FIKTIVES MANDAT"
        booking.cleanPurpose = "Erfundener Einkauf"
        XCTAssertEqual(BookingInlineDetails.fullPurpose(for: booking), "Erfundener Einkauf\nDebitk.1 2026-11-02 PP.DEMO.PP")
        XCTAssertEqual(BookingDensity.standard.purpose(for: booking), "Erfundener Einkauf")
    }

    #if os(macOS)
    func testNoteDoubleClickOnlyOpensOutsideOccupiedAreasAndTextSequences() {
        let text = BookingRowClickRect(bounds: CGRect(x: 12, y: 4, width: 120, height: 18), region: .occupied)
        let amount = BookingRowClickRect(bounds: CGRect(x: 320, y: 4, width: 60, height: 18), region: .occupied)
        let regions = [text, amount]
        let gap = CGPoint(x: 200, y: 12)

        XCTAssertFalse(BookingRowClicks.opensNote(at: CGPoint(x: 20, y: 12), regions: regions, textClick: false))
        XCTAssertFalse(BookingRowClicks.opensNote(at: CGPoint(x: 330, y: 12), regions: regions, textClick: false))
        XCTAssertTrue(BookingRowClicks.opensNote(at: gap, regions: regions, textClick: false))
        XCTAssertFalse(BookingRowClicks.opensNote(at: gap, regions: regions, textClick: true))
    }

    func testNoteDoubleClickWorksOnLabelsButNotControlsWhileDetailsShowOnClick() {
        let label = BookingRowClickRect(bounds: CGRect(x: 12, y: 4, width: 120, height: 18), region: .occupied)
        let control = BookingRowClickRect(bounds: CGRect(x: 320, y: 4, width: 60, height: 18), region: .control)
        func opens(_ x: CGFloat, textClick: Bool = false) -> Bool {
            BookingRowClicks.opensNote(at: CGPoint(x: x, y: 12), regions: [label, control],
                                       textClick: textClick, onLabels: true)
        }
        XCTAssertTrue(opens(20))
        XCTAssertFalse(opens(330))
        XCTAssertFalse(opens(20, textClick: true))
    }

    func testUnrelatedDoubleClickDoesNotRepeatRowClickSequence() {
        var sequence = ClickSequence()
        sequence.record(clickCount: 1)
        let rowClick = sequence.id
        XCTAssertFalse(sequence.isSecondClick(after: rowClick))

        // A double-click elsewhere starts its own sequence; it does not block the row's collapse.
        sequence.record(clickCount: 1)
        sequence.record(clickCount: 2)
        XCTAssertFalse(sequence.isSecondClick(after: rowClick))

        // Two clicks in the same place repeat the row's own sequence and keep it open.
        sequence.record(clickCount: 1)
        let ownClick = sequence.id
        sequence.record(clickCount: 2)
        XCTAssertTrue(sequence.isSecondClick(after: ownClick))
        XCTAssertFalse(sequence.isSecondClick(after: rowClick))
    }

    func testRowControlsHandleTheirClicksWithoutInvokingRowGestures() {
        let category = BookingRowClickRect(bounds: CGRect(x: 30, y: 4, width: 60, height: 18), region: .control)
        let orderItems = BookingRowClickRect(bounds: CGRect(x: 130, y: 4, width: 16, height: 18), region: .control)
        let note = BookingRowClickRect(bounds: CGRect(x: 290, y: 4, width: 18, height: 16), region: .control)
        let regions = [category, orderItems, note]

        for control in regions {
            let click = CGPoint(x: control.bounds.midX, y: control.bounds.midY)
            XCTAssertFalse(BookingRowClicks.selectsRow(at: click, regions: regions, textClick: false))
            XCTAssertFalse(BookingRowClicks.opensNote(at: click, regions: regions, textClick: false))
        }

        let gap = CGPoint(x: 100, y: 12)
        XCTAssertTrue(BookingRowClicks.selectsRow(at: gap, regions: regions, textClick: false))
        XCTAssertTrue(BookingRowClicks.opensNote(at: gap, regions: regions, textClick: false))
    }

    /// Exercises real SwiftUI layout with narrow widths, long text and large type.
    /// Optional local QA images contain only the fictional fixture below.
    func testNarrowRowsGrowForDetailsAndLargeText() throws {
        let defaults = InMemoryDefaults() // a suite on disk lost writes on CI runners
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var booking = try XCTUnwrap(model.bookings.first { !$0.isPending && $0.splitCount == 0 })
        model.selectedBookingID = nil
        booking.merchant.name = "Fiktive Gartenwerkstatt am langen Beispielweg"
        booking.counterparty = booking.merchant.name
        booking.categoryName = "Gartenbedarf"
        booking.categoryPath = "Wohnen › Gartenbedarf"
        booking.categorySymbol = "leaf"
        booking.categoryColorHex = "#228855"
        booking.cleanPurpose = "Rechnung DEMO-2026-12345 für Gartenarbeiten und die Lieferung erfundener Pflanzen an die Beispielstraße. Ausschließlich fiktive Testdaten."
        booking.note = "Fiktive Notiz: Material und Arbeitszeit getrennt auf dem Beleg prüfen."
        booking.purpose = "EREF+DEMO-2026-12345 MREF+FIKTIVES MANDAT SVWZ+" + booking.cleanPurpose
        booking.paymentMethod = "Lastschrift"
        booking.valueDate = "2026-11-02"
        booking.amountCents = -123456789
        var expandedHeights: [Double: Int] = [:]
        for width in [360.0, 600.0, 1000.0] {
            for size in [AppTextSize.standard, .larger] {
                var heights: [Int] = []
                for density in BookingDensity.allCases {
                    defaults.set(density.rawValue, forKey: BookingDensity.defaultsKey)
                    let row = BookingRow(booking: booking)
                        .environment(model).listSettingsEnvironment().defaultAppStorage(defaults)
                        .environment(\.compactBookingWidth, density == .compact ? .infinity : width)
                        .appTextSize(size).frame(width: width)
                    let renderer = ImageRenderer(content: row)
                    let image = try XCTUnwrap(renderer.cgImage)
                    XCTAssertEqual(image.width, Int(width))
                    heights.append(image.height)
                    if density != .compact {
                        model.selectedBookingID = booking.id
                        let selected = ImageRenderer(content: row)
                        XCTAssertEqual(try XCTUnwrap(selected.cgImage).height, image.height,
                                       "Selection must not move the following rows")
                        model.selectedBookingID = nil
                    }
                    if let directory = ProcessInfo.processInfo.environment["GIROCRAB_DENSITY_SHOTS"] {
                        let bitmap = NSBitmapImageRep(cgImage: image)
                        let url = URL(fileURLWithPath: directory).appendingPathComponent("row-\(density.rawValue)-\(Int(width))-\(size.rawValue).png")
                        try bitmap.representation(using: .png, properties: [:])?.write(to: url)
                    }
                }
                XCTAssertLessThan(heights[0], heights[2], "Collapsed compact rows must stay shorter than full details")
                XCTAssertLessThan(heights[1], heights[2], "Spacious must have room for additional content")
                defaults.set(BookingDensity.compact.rawValue, forKey: BookingDensity.defaultsKey)
                model.selectedBookingID = booking.id
                let expanded = ImageRenderer(content: BookingRow(booking: booking)
                    .environment(model).listSettingsEnvironment().defaultAppStorage(defaults).appTextSize(size).frame(width: width))
                let image = try XCTUnwrap(expanded.cgImage)
                if size == .standard { expandedHeights[width] = image.height }
                XCTAssertGreaterThan(image.height, heights[0], "Compact details grow the selected row")
                let collapsed = ImageRenderer(content: BookingRow(booking: booking, compactDetailsCollapsed: true)
                    .environment(model).listSettingsEnvironment().defaultAppStorage(defaults).appTextSize(size).frame(width: width))
                XCTAssertEqual(try XCTUnwrap(collapsed.cgImage).height, heights[0],
                               "Closing details keeps selection but restores the single-line height")
                if let directory = ProcessInfo.processInfo.environment["GIROCRAB_DENSITY_SHOTS"] {
                    let bitmap = NSBitmapImageRep(cgImage: image)
                    try bitmap.representation(using: .png, properties: [:])?.write(to:
                        URL(fileURLWithPath: directory).appendingPathComponent("row-selected-compact-\(Int(width))-\(size.rawValue).png"))
                }
                model.selectedBookingID = nil
            }
        }
        XCTAssertLessThan(try XCTUnwrap(expandedHeights[1000]), try XCTUnwrap(expandedHeights[360]),
                          "Wide details use fewer lines while preserving all fields")
    }

    /// „Mehr Abstand zwischen den Zeilen“ adds space above and below and moves nothing else.
    func testRoomyRowsOnlyAddSpaceAboveAndBelow() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let booking = try XCTUnwrap(model.bookings.first { !$0.isPending && $0.splitCount == 0 })
        model.selectedBookingID = nil
        for density in BookingDensity.allCases {
            for size in [AppTextSize.standard, .larger] {
                func height(_ roomy: Bool) throws -> CGFloat {
                    let row = NSHostingView(rootView: BookingRow(booking: booking)
                        .environment(model).environment(\.bookingDensity, density).environment(\.roomyBookingRows, roomy)
                        .appTextSize(size).frame(width: 900))
                    return row.fittingSize.height
                }
                XCTAssertEqual(try height(true) - height(false), 8 * size.scale, accuracy: 1, "\(density) \(size)")
            }
        }
    }

    /// The rows stand without a line; „Kontrast erhöhen“ brings it back and moves nothing.
    func testRowTintsReplaceTheLineWithoutMovingARow() throws {
        XCTAssertFalse(DayCardRow.showsLine(contrast: .standard))
        XCTAssertTrue(DayCardRow.showsLine(contrast: .increased))

        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let booking = try XCTUnwrap(model.bookings.first)
        func height(_ contrast: ColorSchemeContrast, isLast: Bool = false) -> CGFloat {
            NSHostingView(rootView: DayCardRow(booking: booking, isLast: isLast, striped: true)
                .environment(model).environment(\._colorSchemeContrast, contrast).environment(\.bookingDensity, .standard).frame(width: 900)).fittingSize.height
        }
        XCTAssertEqual(height(.standard), height(.increased))
        XCTAssertGreaterThan(height(.standard), height(.standard, isLast: true), "control: the line has its own height")
    }

    /// Depot and wealth tables: the same rule, and the line takes no room.
    func testTableRowsGetALineOnlyWithIncreasedContrast() throws {
        func lines(_ contrast: ColorSchemeContrast) throws -> (count: Int, height: CGFloat) {
            let view = NSHostingView(rootView: VStack(spacing: 0) {
                ForEach(0..<3, id: \.self) { Color.clear.frame(height: 20).modifier(TableRowGround(index: $0)) }
            }
            .environment(\.surfaceStyle, .tinted).environment(\._colorSchemeContrast, contrast).frame(width: 100))
            view.appearance = NSAppearance(named: .aqua)
            view.frame.size = view.fittingSize
            view.layoutSubtreeIfNeeded()
            let rep = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
            view.cacheDisplay(in: view.bounds, to: rep)
            let grounds = try [Theme.surfaces(.tinted).row, Theme.surfaces(.tinted).rowAlternate].map {
                try XCTUnwrap(NSColor(Color(hex: $0.light)).usingColorSpace(.sRGB))
            }
            var count = 0, inLine = false
            for y in 0..<rep.pixelsHigh {
                let color = try XCTUnwrap(rep.colorAt(x: rep.pixelsWide / 2, y: y)?.usingColorSpace(.sRGB))
                let isGround = grounds.contains { abs($0.redComponent - color.redComponent) < 0.008 && abs($0.blueComponent - color.blueComponent) < 0.008 }
                if !isGround && !inLine { count += 1 }
                inLine = !isGround
            }
            return (count, view.frame.height)
        }
        let standard = try lines(.standard), increased = try lines(.increased)
        XCTAssertEqual(standard.count, 0)
        XCTAssertEqual(increased.count, 2, "between three rows, none above the first")
        XCTAssertEqual(standard.height, increased.height)
    }

    /// What the rows draw at their right edge, where no text stands.
    func testTheListDrawsTintsInsteadOfLines() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let bookings = Array(model.bookings.filter { !$0.isPending && $0.id != model.selectedBookingID }.prefix(3))
        XCTAssertEqual(bookings.count, 3)
        for style in AppSurfaceStyle.allCases {
            let surfaces = Theme.surfaces(style)
            func edge(_ contrast: ColorSchemeContrast) throws -> (tint: Bool, line: Bool) {
                let view = NSHostingView(rootView: VStack(spacing: 0) {
                    ForEach(0..<3, id: \.self) { i in
                        DayCardRow(booking: bookings[i], isLast: i == 2, striped: i == 1)
                    }
                }
                .background(surfaces.row.color).environment(model).environment(\.surfaceStyle, style)
                .environment(\.bookingDensity, .standard).environment(\._colorSchemeContrast, contrast).frame(width: 900))
                view.appearance = NSAppearance(named: .aqua)
                view.frame.size = view.fittingSize
                view.layoutSubtreeIfNeeded()
                let rep = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
                view.cacheDisplay(in: view.bounds, to: rep)
                func isNear(_ color: NSColor, _ hex: String) throws -> Bool {
                    let wanted = try XCTUnwrap(NSColor(Color(hex: hex)).usingColorSpace(.sRGB))
                    return abs(color.redComponent - wanted.redComponent) < 0.008 && abs(color.greenComponent - wanted.greenComponent) < 0.008
                        && abs(color.blueComponent - wanted.blueComponent) < 0.008
                }
                var seen = (tint: false, line: false)
                for y in 0..<rep.pixelsHigh {
                    let color = try XCTUnwrap(rep.colorAt(x: rep.pixelsWide - 4, y: y)?.usingColorSpace(.sRGB))
                    if try isNear(color, surfaces.rowAlternate.light) { seen.tint = true }
                    else if try !isNear(color, surfaces.row.light) { seen.line = true }
                }
                return seen
            }
            let list = try edge(.standard)
            XCTAssertTrue(list.tint, "\(style)")
            XCTAssertFalse(list.line, "\(style)")
            XCTAssertTrue(try edge(.increased).line, "\(style), Kontrast erhöhen")
        }
    }
    #endif
}
