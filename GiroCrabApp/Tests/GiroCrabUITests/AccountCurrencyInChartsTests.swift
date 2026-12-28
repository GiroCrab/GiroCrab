// test: serial-defaults (timing: hosted charts are read once they have settled)
#if os(macOS)
import AppKit
import GiroCrabCore
import SwiftUI
import Vision
import XCTest
@testable import GiroCrabUI

/// The core sums exactly one account in its own currency (`counts_in_sums`): the charts and the split
/// sheet of a dollar account show dollars. Read from the drawn views, as a person sees them.
@MainActor
final class AccountCurrencyInChartsTests: XCTestCase {
    private var model: AppModel!
    private var defaults: UserDefaults!
    private var windows: [NSWindow] = []
    private var usd: Int64 = 0
    private var category: Int64 = 0

    override func setUp() async throws {
        defaults = try XCTUnwrap(UserDefaults(suiteName: testDefaultsSuite("AccountCurrencyInCharts")))
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        usd = try vault.createOfflineAccount(name: "Reisekasse USA", kind: .cash, currency: "USD", openingCents: 0)
        category = try vault.createCategory(name: "Reisen USA", parentId: nil, sfSymbol: "airplane", colorHex: "#336699")
        model.offlineStore.accountIDs.insert(usd)
        model.reloadAccounts()
        try book(-123_45, "Hotel", on: usd)
        try book(500_00, "Umtausch", on: usd)
        model.reloadCategories()
    }

    override func tearDown() async throws {
        for window in windows {
            window.orderOut(nil)
            window.contentView = nil
        }
        windows = []
        model = nil
        defaults = nil
    }

    private func book(_ cents: Int64, _ who: String, on account: Int64) throws {
        _ = try model.saveManualBooking(accountId: account, bookingId: nil, setup: ManualBookingSetup(
            bookingDate: DateText.iso(Date()), amountCents: cents, counterparty: who, purpose: "",
            categoryId: cents < 0 ? category : nil, note: ""))
    }

    private func show(_ view: some View, height: CGFloat) -> NSView {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 760, height: height),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0 // nothing flashes up on the developer's screen
        let host = NSHostingView(rootView: view.padding(20).frame(width: 760, height: height).background(Theme.card)
            .environment(model).defaultAppStorage(defaults))
        window.contentView = host
        windows.append(window)
        window.orderFront(nil)
        return host
    }

    private func readable(_ view: NSView) throws -> String {
        // twice the size on every display, so small text is read on a CI Mac too
        let rep = try XCTUnwrap(NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: Int(view.bounds.width) * 2, pixelsHigh: Int(view.bounds.height) * 2,
            bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
            colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
        rep.size = view.bounds.size
        view.cacheDisplay(in: view.bounds, to: rep)
        let request = VNRecognizeTextRequest()
        request.recognitionLanguages = ["de-DE"]
        request.usesLanguageCorrection = false
        try VNImageRequestHandler(cgImage: XCTUnwrap(rep.cgImage)).perform([request])
        return (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: "\n")
    }

    /// The drawn text once it contains `expected` (views load off the main thread), else what is there at the end.
    private func text(of view: NSView, until expected: String) async throws -> String {
        var text = ""
        for _ in 0..<20 {
            try await Task.sleep(for: .milliseconds(250))
            text = try readable(view)
            if text.contains(expected) { break }
        }
        return text
    }

    private func assertDrawn(_ view: NSView, _ currency: String, not other: String,
                             file: StaticString = #filePath, line: UInt = #line) async throws {
        let text = try await text(of: view, until: currency)
        XCTAssertTrue(text.contains(currency), text, file: file, line: line)
        XCTAssertFalse(text.contains(other), text, file: file, line: line)
    }

    func testCollapsedCashflowFollowsTheSelection() async throws {
        defaults.set(true, forKey: ViewLayout.cashflowCollapsedKey)
        model.sidebarSelection = .account(usd)
        let card = show(CashflowCard(), height: 80)
        try await assertDrawn(card, "$", not: "€")
        // several accounts, also with the dollar one among them: EUR only
        model.sidebarSelection = .accounts([usd, try XCTUnwrap(model.allAccounts.first { $0.currency == "EUR" }).id].sorted())
        try await assertDrawn(card, "€", not: "$")
    }

    /// A test process gets no hover events, so the card is drawn directly.
    func testCashflowHoverCardShowsItsCurrency() throws {
        let row = PeriodCashflow(key: "2026-12", incomeCents: 500_00, expenseCents: 123_45)
        let drawn = try DrawnContent(CashflowCard.hoverCard(row, title: "Dez. 26", income: "Einnahmen", expense: "Ausgaben",
                                                            currency: "USD", onBand: false))
        XCTAssertEqual(drawn.occurrences(of: "$"), 3, drawn.text) // income, expenses, balance
        XCTAssertFalse(drawn.contains("€"), drawn.text)
    }

    func testSpokenCategoryValuesNameTheCurrency() throws {
        let bars = CategorySumChart.bars([CategoryPeriodSum(period: "2026-12", cents: -123_45)])
        let chart = CategorySumChart.Descriptor(bars: bars, unit: .month, flip: true, currency: "USD").makeChartDescriptor()
        let spoken = try XCTUnwrap(chart.yAxis).valueDescriptionProvider(123.45)
        XCTAssertEqual(spoken, Money.format(123_45, currency: "USD"))
    }

    func testCategoryChartFollowsItsOwnAccountFilter() async throws {
        model.sidebarSelection = .category(category)
        model.categoryAccountFilter = [usd]
        model.reloadCategoryHistory()
        let chart = show(StreamHeaderCard(part: .diagram), height: 260)
        try await assertDrawn(chart, "$", not: "€")
        // all accounts: the sums are EUR only (the dollars stand below as „Zusätzlich“)
        try book(-80_00, "Reisebüro", on: try XCTUnwrap(model.offlineAccounts.first { $0.name == "Bargeld" }).id)
        model.categoryAccountFilter = []
        model.reloadCategoryHistory()
        let drawn = try await text(of: chart, until: "€")
        XCTAssertTrue(drawn.contains("€"), drawn)
        XCTAssertEqual(model.categoryHistoryCurrency, "EUR")
    }

    /// The way of a click in the sidebar and of a sync, which load in the background.
    func testCategorySumsLoadedInTheBackgroundKeepTheirCurrency() async throws {
        model.sidebarSelection = .category(category)
        model.categoryAccountFilter = [usd]
        model.interactiveSidebarSelection = .uncategorized
        try await waitUntil { !self.model.categoryHistory.contains { $0.cents == -123_45 } }
        model.categoryHistoryCurrency = "?"
        model.interactiveSidebarSelection = .category(category)
        try await waitUntil { self.model.categoryHistory.contains { $0.cents == -123_45 } }
        XCTAssertEqual(model.categoryHistoryCurrency, "USD")
    }

    private func waitUntil(_ condition: () -> Bool) async throws {
        for _ in 0..<500 where !condition() { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(condition(), "timed out")
    }

    func testCategoryPieFollowsTheAccountFilter() async throws {
        defaults.set(BalanceChartStyle.pie.rawValue, forKey: BalanceChartStyle.defaultsKey)
        defaults.set(PieValueMode.amount.rawValue, forKey: PieValueMode.headerPieKey)
        model.sidebarSelection = .category(category)
        model.categoryAccountFilter = [usd]
        model.reloadCategoryHistory()
        try await assertDrawn(show(StreamHeaderCard(part: .diagram), height: 260), "$", not: "€")
    }

    func testTagSumsShowTheAccountCurrency() async throws {
        let vault = try XCTUnwrap(model.vault)
        let tag = try vault.createTag(name: "Reise-Test", colorHex: "").id
        model.sidebarSelection = .account(usd)
        model.reloadBookings()
        try vault.setBookingTags(bookingId: try XCTUnwrap(model.bookings.first { $0.amountCents == -123_45 }).id, tagIds: [tag])
        try await assertDrawn(show(TagFilterPopover(), height: 700), "$", not: "€")
    }

    func testRecurringCardShowsTheBookingCurrency() async throws {
        model.sidebarSelection = .account(usd)
        model.reloadBookings()
        let booking = try XCTUnwrap(model.bookings.first { $0.amountCents == -123_45 })
        model.markRecurring(booking, .monthly)
        try await waitUntil { self.model.recurringSeries(for: booking) != nil }
        try await assertDrawn(show(RecurringCard(booking: booking), height: 200), "$", not: "€")
    }

    func testSplitSheetShowsTheBookingCurrency() async throws {
        model.sidebarSelection = .account(usd)
        model.reloadBookings()
        let booking = try XCTUnwrap(model.bookings.first { $0.amountCents == -123_45 })
        try await assertDrawn(show(SplitSheet(booking: booking), height: 320), "$", not: "€")
    }
}
#endif
