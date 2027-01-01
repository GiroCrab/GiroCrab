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

    /// The drawn text without spaces, once it contains `expected` (views load off the main thread), else what is
    /// there at the end.
    private func text(of view: NSView, until expected: String) async throws -> String {
        var text = ""
        for _ in 0..<20 {
            try await Task.sleep(for: .milliseconds(250))
            text = try readable(view).replacingOccurrences(of: "[^\\S\n]", with: "", options: .regularExpression)
            if text.contains(expected) { break }
        }
        return text
    }

    /// An amount with its currency as the views write it, without spaces: an old amount under a new sign fails.
    private func money(_ cents: Int64, _ currency: String) -> String {
        Money.format(cents, currency: currency).replacingOccurrences(of: "\\s", with: "", options: .regularExpression)
    }

    private func assertDrawn(_ view: NSView, _ expected: String, not other: String,
                             file: StaticString = #filePath, line: UInt = #line) async throws {
        let text = try await text(of: view, until: expected)
        XCTAssertTrue(text.contains(expected), text, file: file, line: line)
        XCTAssertFalse(text.contains(other), text, file: file, line: line)
    }

    func testCollapsedCashflowFollowsTheSelection() async throws {
        defaults.set(true, forKey: ViewLayout.cashflowCollapsedKey)
        model.sidebarSelection = .account(usd)
        let card = show(CashflowCard(), height: 80)
        try await assertDrawn(card, money(376_55, "USD"), not: "€")
        // several accounts, also with the dollar one among them: EUR only
        let eur = try XCTUnwrap(model.vault).createOfflineAccount(name: "Reisekasse Euro", kind: .cash, currency: "EUR", openingCents: 0)
        model.offlineStore.accountIDs.insert(eur)
        model.reloadAccounts()
        try book(-10_01, "Bäcker", on: eur)
        model.sidebarSelection = .accounts([usd, eur].sorted())
        try await assertDrawn(card, money(10_01, "EUR"), not: "$")
        model.sidebarSelection = .account(usd)
        try await assertDrawn(card, money(376_55, "USD"), not: "€")
    }

    /// The left column is the income, the right one the expenses, and a click opens what the column says.
    func testTheCashflowColumnsAreIncomeAndExpenses() {
        let pieces = CashflowCard.pieces(PeriodCashflow(key: "2026-12", incomeCents: 500_00, expenseCents: 123_45), palette: .girocrab)
        XCTAssertEqual(pieces.map(\.lane), [0, 1])
        XCTAssertEqual(pieces.map(\.cents), [500_00, 123_45])
        XCTAssertEqual(pieces.map(CashflowCard.isIncome), [true, false])
        XCTAssertEqual(pieces.map(\.color), [ChartColorPalette.girocrab.income, ChartColorPalette.girocrab.expense])
    }

    @Observable final class Hiding { var redaction: ReportRedaction = [] }

    private struct HidingCard: View {
        let hiding: Hiding
        var body: some View { CashflowCard().environment(\.reportRedaction, hiding.redaction) }
    }

    /// The running month says so, and hidden amounts hide the columns: their height gives the amounts away.
    func testHiddenAmountsHideTheCashflowColumns() async throws {
        defaults.set(false, forKey: ViewLayout.cashflowCollapsedKey)
        model.sidebarSelection = .account(usd)
        let hiding = Hiding(), card = show(HidingCard(hiding: hiding), height: 300)
        let shown = try await text(of: card, until: "laufend")
        XCTAssertTrue(shown.contains("laufend"), shown)
        // the columns only, not the dots of the legend
        let columns = NSRect(x: 40, y: 100, width: 640, height: 50)
        XCTAssertTrue(try drawsColor(in: picture(card, columns), .vivid))
        hiding.redaction = .amounts
        for _ in 0..<100 where try drawsColor(in: picture(card, columns), .vivid) { try await Task.sleep(for: .milliseconds(20)) }
        XCTAssertFalse(try drawsColor(in: picture(card, columns), .vivid))
    }

    private func picture(_ view: NSView, _ part: NSRect) throws -> CGImage {
        let rep = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: part))
        view.cacheDisplay(in: part, to: rep)
        return try XCTUnwrap(rep.cgImage)
    }

    func testTheRunningPeriodFollowsTheDate() {
        for (day, keys) in [("2026-12-30", ["2026-12", "2026-Q4", "2026"]), ("2027-01-01", ["2027-01", "2027-Q1", "2027"]),
                            ("2026-03-31", ["2026-03", "2026-Q1", "2026"]), ("2026-04-01", ["2026-04", "2026-Q2", "2026"])] {
            XCTAssertEqual([PeriodGranularity.month, .quarter, .year].map { CashflowCard.key(of: day, $0) }, keys)
        }
    }

    /// A test process gets no hover events, so the card is drawn directly.
    func testCashflowHoverCardShowsItsCurrency() throws {
        let row = PeriodCashflow(key: "2026-12", incomeCents: 500_00, expenseCents: 123_45)
        let drawn = try DrawnContent(DistributionHintCard(hint: CashflowCard.hint(row, title: "Dez. 26", currency: "USD", palette: .girocrab)))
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

    /// An edit in the list loads the sums again: their currency comes with them.
    func testCategorySumsAfterAnEditKeepTheirCurrency() async throws {
        try book(-20_02, "Airline", on: usd)
        model.sidebarSelection = .category(category)
        model.categoryAccountFilter = [usd]
        model.reloadBookings()
        let booking = try XCTUnwrap(model.bookings.first { $0.amountCents == -20_02 })
        model.categoryHistoryCurrency = "?"
        model.setCategory(try XCTUnwrap(model.categories.first { $0.depth > 0 }).id, for: booking)
        await model.categoryRefreshTask?.value
        XCTAssertEqual(model.categoryHistory.map(\.cents).filter { $0 != 0 }, [-123_45])
        XCTAssertEqual(model.categoryHistoryCurrency, "USD")
    }

    private func waitUntil(_ condition: () throws -> Bool) async throws {
        for _ in 0..<500 {
            if try condition() { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("timed out")
    }

    func testCategoryPieFollowsTheAccountFilter() async throws {
        model.sidebarSelection = .category(category)
        model.categoryAccountFilter = [usd]
        try await waitUntil { self.pieAmount == "-12345 USD" }
    }

    /// A pinned subcategory keeps its own account filter (#1469): its row in the sidebar counts euros, the slice under
    /// its main category counts what the main category's filter shows.
    func testCategoryPieCountsAPinnedSubcategoryByTheShownFilter() async throws {
        let pinKeys = [AppModel.pinnedCategoryKeysKey, AppModel.categorySetsKey]
        defer { pinKeys.forEach(AppDefaults.store.removeObject) }
        defaults.set(BalanceChartStyle.pie.rawValue, forKey: BalanceChartStyle.defaultsKey)
        defaults.set(PieValueMode.amount.rawValue, forKey: PieValueMode.headerPieKey)
        let vault = try XCTUnwrap(model.vault)
        let main = category
        category = try vault.createCategory(name: "Flug", parentId: main, sfSymbol: "airplane", colorHex: "#336699")
        let cash = try XCTUnwrap(model.offlineAccounts.first { $0.name == "Bargeld" }).id
        try book(-20_02, "Airline", on: usd)
        try book(-80_08, "Reisebüro", on: cash)
        model.reloadCategories()
        model.sidebarSelection = .category(category)
        model.categoryAccountFilter = [cash]
        model.toggleCategoryPin()
        model.sidebarSelection = .category(main)
        model.categoryAccountFilter = [usd]
        XCTAssertEqual(model.categories.first { $0.id == category }?.totalCents, -80_08, "the sidebar row keeps its own filter")
        XCTAssertEqual(model.categories.first { $0.id == main }?.totalCents, -143_47)
        let pie = show(StreamHeaderCard(part: .diagram), height: 260)
        try await assertDrawn(pie, money(20_02, "USD"), not: Money.plain(80_08))
        try await assertDrawn(pie, money(123_45, "USD"), not: "€")
    }

    /// What the pie draws of the shown category, nil while it has nothing to draw. Read from the model: text
    /// recognition misses the single legend line on a CI Mac.
    private var pieAmount: String? {
        model.categoryShares.map { shares in
            "\(shares.rows.first { $0.id == category }?.totalCents ?? 0) \(shares.currency)"
        }
    }

    /// While a slow load runs and after a failed one, the slices of the view before must not stand under the new title.
    /// Neither after a search, which loads the list alone.
    func testCategoryPieShowsNoOldSlicesWhileItsFiguresAreMissing() async throws {
        let pinKeys = [AppModel.pinnedCategoryKeysKey, AppModel.categorySetsKey]
        defer { pinKeys.forEach(AppDefaults.store.removeObject) }
        let cash = try XCTUnwrap(model.offlineAccounts.first { $0.name == "Bargeld" }).id
        try book(-80_08, "Reisebüro", on: cash)
        model.sidebarSelection = .category(category)
        model.toggleCategoryPin()
        model.categoryAccountFilter = [cash]
        for failing in [false, true] {
            model.selectionPlaceholderDelay = .seconds(30)
            model.sidebarSelection = .category(category)
            try await waitUntil { self.pieAmount == "-8008 EUR" } // control
            model.sidebarSelection = .allAccounts // the shares count all accounts now
            model.selectionPlaceholderDelay = failing ? .seconds(30) : .zero
            model.interactiveSidebarSelection = .category(category)
            if failing {
                model.selectionLoadTask?.cancel()
                model.failSelectionLoad(CocoaError(.fileReadUnknown))
            }
            XCTAssertEqual(model.shownSelection, .category(category))
            XCTAssertTrue(model.selectionFiguresMissing)
            XCTAssertNil(pieAmount, "failing: \(failing)")
            guard failing else { continue }
            model.searchText = "Reise"
            try await waitUntil { !self.model.selectionFiguresMissing }
            model.searchText = "" // no diagram while searching
            try await waitUntil { self.model.hasDiagram && !self.model.selectionFiguresMissing }
            XCTAssertNil(pieAmount, "search after a failed load")
        }
    }

    func testTagSumsShowTheAccountCurrency() async throws {
        let vault = try XCTUnwrap(model.vault)
        model.reloadTags()
        let tag = try XCTUnwrap(model.tags.first).id // the first row: the list scrolls
        model.sidebarSelection = .account(usd)
        model.reloadBookings()
        try vault.setBookingTags(bookingId: try XCTUnwrap(model.bookings.first { $0.amountCents == -123_45 }).id, tagIds: [tag])
        let popover = show(TagFilterPopover(), height: 700)
        try await assertDrawn(popover, money(123_45, "USD"), not: "€") // the tagged row
        try await assertDrawn(popover, money(500_00, "USD"), not: "€") // „Ohne Tag“
    }

    /// A loan counts the rates that name its number in other accounts: euros here, though the loan is in dollars.
    func testEuroRatesOfADollarLoanStayEuros() async throws {
        defaults.set(true, forKey: ViewLayout.cashflowCollapsedKey)
        let vault = try XCTUnwrap(model.vault), iban = "DE02120300000000202051"
        let loan = try vault.createOfflineLoan(name: "Darlehen USA", currency: "USD", originalCents: 100_000_00, remainingCents: 90_000_00)
        try vault.setAccountIban(accountId: loan, iban: iban)
        model.offlineStore.accountIDs.insert(loan)
        let cash = try XCTUnwrap(model.offlineAccounts.first { $0.name == "Bargeld" }).id
        let rate = try model.saveManualBooking(accountId: cash, bookingId: nil, setup: ManualBookingSetup(
            bookingDate: DateText.iso(Date()), amountCents: -700_07, counterparty: "Bank", purpose: "Rate \(iban)",
            categoryId: nil, note: ""))
        model.reloadTags()
        try vault.setBookingTags(bookingId: rate, tagIds: [try XCTUnwrap(model.tags.first).id])
        model.reloadAccounts()
        model.sidebarSelection = .account(loan)
        try await assertDrawn(show(CashflowCard(), height: 80), money(700_07, "EUR"), not: "$")
        try await assertDrawn(show(TagFilterPopover(), height: 700), money(700_07, "EUR"), not: "$")
    }

    /// The bookings of an opened group add up in the loan's own currency, so the tag choice names that one.
    func testTagSumsOfAnOpenedGroupOfADollarLoanAreDollars() throws {
        let vault = try XCTUnwrap(model.vault), iban = "DE02120300000000202051"
        let loan = try vault.createOfflineLoan(name: "Darlehen USA", currency: "USD", originalCents: 100_000_00, remainingCents: 90_000_00)
        try vault.setAccountIban(accountId: loan, iban: iban)
        model.offlineStore.accountIDs.insert(loan)
        let rate = try model.saveManualBooking(accountId: usd, bookingId: nil, setup: ManualBookingSetup(
            bookingDate: DateText.iso(Date()), amountCents: -700_07, counterparty: "Bank", purpose: "Rate \(iban)",
            categoryId: nil, note: ""))
        model.reloadTags()
        let tag = try XCTUnwrap(model.tags.first).id
        try vault.setBookingTags(bookingId: rate, tagIds: [tag])
        model.reloadAccounts()
        model.sidebarSelection = .account(loan)
        var filter = model.currentFilter
        XCTAssertEqual(model.tagSumCurrency(filter), "EUR", "the whole list")
        filter.side = .expenses
        XCTAssertEqual(try vault.tagTotals(filter: filter).first { $0.tagId == tag }?.sumCents, -700_07)
        XCTAssertEqual(model.tagSumCurrency(filter), "USD")
    }

    func testRecurringCardShowsTheBookingCurrency() async throws {
        model.sidebarSelection = .account(usd)
        model.reloadBookings()
        let booking = try XCTUnwrap(model.bookings.first { $0.amountCents == -123_45 })
        model.markRecurring(booking, .monthly)
        try await waitUntil { self.model.recurringSeries(for: booking) != nil }
        try await assertDrawn(show(RecurringCard(booking: booking), height: 200), money(123_45, "USD"), not: "€")
    }

    /// Rows and footer; hidden series stay in the sheet, too.
    func testRecurringSheetShowsTheCurrencyOfEachSeries() async throws {
        model.sidebarSelection = .account(usd)
        model.reloadBookings()
        let booking = try XCTUnwrap(model.bookings.first { $0.amountCents == -123_45 })
        model.markRecurring(booking, .monthly)
        XCTAssertEqual(model.recurring.map(\.currency), ["USD"])
        XCTAssertEqual(model.recurringMonth?.currency, "USD")
        try await assertDrawn(show(RecurringSheet(), height: 520), money(123_45, "USD"), not: "€")
        model.ignoreRecurring(try XCTUnwrap(model.recurring.first))
        XCTAssertEqual(model.recurringHidden.map(\.currency), ["USD"])
        try await assertDrawn(show(RecurringSheet(), height: 520), money(123_45, "USD"), not: "€")
        model.resetRecurring(key: try XCTUnwrap(model.recurringHidden.first).seriesKey)
        // all accounts: the dollar series keeps its sign, the sums are euros
        model.markRecurring(booking, .monthly)
        model.interactiveSidebarSelection = .allAccounts
        try await waitUntil { self.model.recurring.contains { $0.currency == "EUR" } }
        XCTAssertEqual(model.recurring.first { $0.accountId == self.usd }?.currency, "USD")
        XCTAssertEqual(model.recurringMonth?.currency, "EUR")
    }

    /// A loan lists the rates paid from other accounts: their currency, not that of the loan or always euros.
    func testFixedCostsOfADollarLoanFollowItsRates() async throws {
        let vault = try XCTUnwrap(model.vault), iban = "DE02120300000000202051"
        let loan = try vault.createOfflineLoan(name: "Darlehen USA", currency: "USD", originalCents: 100_000_00, remainingCents: 90_000_00)
        try vault.setAccountIban(accountId: loan, iban: iban)
        model.offlineStore.accountIDs.insert(loan)
        model.reloadAccounts()
        let cash = try XCTUnwrap(model.offlineAccounts.first { $0.name == "Bargeld" }).id
        for (account, currency) in [(cash, "EUR"), (usd, "USD")] {
            let rate = try model.saveManualBooking(accountId: account, bookingId: nil, setup: ManualBookingSetup(
                bookingDate: DateText.iso(Date()), amountCents: -700_07, counterparty: "Bank", purpose: "Rate \(iban)",
                categoryId: nil, note: ""))
            model.sidebarSelection = .account(loan)
            model.reloadBookings()
            model.markRecurring(try XCTUnwrap(model.bookings.first { $0.id == rate }), .monthly)
            XCTAssertEqual(model.recurringMonth?.bookedExpenseCents, 700_07)
            XCTAssertEqual(model.recurringMonth?.currency, currency)
            try await assertDrawn(show(RecurringSheet(), height: 520), money(700_07, currency), not: currency == "EUR" ? "$" : "€")
            try vault.deleteBookings(bookingIds: [rate])
        }
    }

    /// The core counts euros over all accounts and the own currency per account.
    func testMerchantHistoryShowsTheAccountCurrency() async throws {
        model.sidebarSelection = .account(usd)
        model.reloadBookings()
        let booking = try XCTUnwrap(model.bookings.first { $0.amountCents == -123_45 })
        model.selectedBookingID = booking.id
        try await waitUntil { self.model.merchantFigures(for: booking) != nil }
        XCTAssertNil(model.merchantFigures(for: booking)?.all, "no euros at this merchant")
        try await assertDrawn(show(MerchantHistoryCard(booking: booking), height: 260), money(123_45, "USD"), not: "€")
        let simple = show(SimpleInspector(booking: booking), height: 700)
        try await assertDrawn(simple, money(123_45, "USD"), not: "€")
        // twice: the booking and the history at its merchant
        try await waitUntil { try self.readable(simple).replacingOccurrences(of: "\\s", with: "", options: .regularExpression)
            .components(separatedBy: self.money(123_45, "USD")).count == 3 }
        // the same merchant in a euro account: both, each with its sign
        try book(-80_08, "Hotel", on: try XCTUnwrap(model.offlineAccounts.first { $0.name == "Bargeld" }).id)
        try await waitUntil { self.model.merchantFigures(for: booking)?.all?.count == 1 }
        let card = show(MerchantHistoryCard(booking: booking), height: 400)
        let drawn = try await text(of: card, until: money(80_08, "EUR"))
        XCTAssertTrue(drawn.contains(money(80_08, "EUR")), drawn)
        XCTAssertTrue(drawn.contains(money(123_45, "USD")), drawn)
    }

    func testSplitSheetShowsTheBookingCurrency() async throws {
        model.sidebarSelection = .account(usd)
        model.reloadBookings()
        let booking = try XCTUnwrap(model.bookings.first { $0.amountCents == -123_45 })
        try await assertDrawn(show(SplitSheet(booking: booking), height: 320), money(123_45, "USD"), not: "€")
    }
}
#endif
