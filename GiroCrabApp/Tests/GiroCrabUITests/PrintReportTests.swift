// test: serial-defaults
import XCTest
@testable import GiroCrabUI

/// Print dialog report builder (GitHub #53, part 2).
@MainActor
final class PrintReportTests: XCTestCase {
    private let rows = [
        PrintRow(id: 1, accountId: 10, accountName: "Giro", date: "2025-03-01", amountCents: 250_000,
                 counterparty: "Arbeitgeber", purpose: "Gehalt März\nPersonalnummer 42", category: "Einkommen",
                 incomeCents: 250_000),
        PrintRow(id: 2, accountId: 10, accountName: "Giro", date: "2025-03-02", amountCents: -4_599,
                 counterparty: "Supermarkt <Nord>", purpose: "Einkauf", category: "Lebensmittel", note: "Wocheneinkauf",
                 expenseCents: -4_599),
        PrintRow(id: 3, accountId: 20, accountName: "Kreditkarte", date: "2025-03-02", amountCents: -1_200,
                 counterparty: "Café", purpose: "Kartenzahlung", expenseCents: -1_200),
    ]

    private func report(_ rows: [PrintRow]? = nil) -> PrintReport {
        PrintReport(title: "Übersicht", periodLabel: "März 2025", rows: rows ?? self.rows,
                    accounts: [PrintAccount(id: 10, name: "Giro", iban: "DE02120300000000202051", balanceCents: 1_000_000,
                                            balanceDate: "2025-03-31", currency: "EUR"),
                               PrintAccount(id: 20, name: "Kreditkarte", iban: "", balanceCents: -1_200,
                                            balanceDate: "2025-03-31", currency: "EUR")])
    }

    func testDirectionFilterAndSortOrder() {
        var o = PrintOptions()
        XCTAssertEqual(PrintReportBuilder.rows(rows, options: o).map(\.id), [3, 2, 1])
        o.newestFirst = false
        XCTAssertEqual(PrintReportBuilder.rows(rows, options: o).map(\.id), [1, 2, 3])
        o.direction = .income
        XCTAssertEqual(PrintReportBuilder.rows(rows, options: o).map(\.id), [1])
        o.direction = .expenses
        XCTAssertEqual(PrintReportBuilder.rows(rows, options: o).map(\.id), [2, 3])
    }

    func testTotals() {
        let t = PrintReportBuilder.totals(rows, currency: "EUR")
        XCTAssertEqual(t.incomeCents, 250_000)
        XCTAssertEqual(t.expenseCents, -5_799)
        XCTAssertEqual(t.netCents, 244_201)
    }

    /// ADR 0003: the totals take the KPI share the core gives (role of the category), never
    /// the sign of the amount; and never add currencies (#569).
    func testTotalsFollowTheRoleNotTheSign() {
        let refund = PrintRow(id: 9, accountId: 10, accountName: "Giro", date: "2025-03-03", amountCents: 300,
                              counterparty: "Shop", purpose: "Gutschrift", category: "Lebensmittel",
                              expenseCents: 300)
        let t = PrintReportBuilder.totals([refund] + rows, currency: "EUR")
        XCTAssertEqual(t.incomeCents, 250_000)
        XCTAssertEqual(t.expenseCents, -5_499)
        XCTAssertEqual(t.netCents, 244_501)
        let all = [refund] + rows
        // a row in another currency is never part of the EUR totals
        XCTAssertEqual(PrintReportBuilder.totals(all, currency: "USD").netCents, 0)
        let usd = PrintRow(id: 4, accountId: 30, accountName: "Karte", date: "2025-03-04", amountCents: -900,
                           currency: "USD", counterparty: "Shop", purpose: "", expenseCents: -900)
        let u = PrintReportBuilder.totals(all + [usd], currency: "USD")
        XCTAssertEqual(u.incomeCents, 0)
        XCTAssertEqual(u.expenseCents, -900)
        XCTAssertEqual(u.netCents, -900)
        let e = PrintReportBuilder.totals(all + [usd], currency: "EUR")
        XCTAssertEqual(e.incomeCents, 250_000)
        XCTAssertEqual(e.expenseCents, -5_499)
        XCTAssertEqual(e.netCents, 244_501)
        // an empty currency is EUR
        XCTAssertEqual(PrintReportBuilder.totals([PrintRow(id: 5, accountId: 10, accountName: "G", date: "2025-03-05",
                                                          amountCents: 7, currency: "", counterparty: "X", purpose: "",
                                                          incomeCents: 7)],
                                                currency: "EUR").incomeCents, 7)
    }

    /// #569: the totals block names every other currency in its own „Zusätzlich“ line, with
    /// what it adds to the income less the expenses.
    func testTotalsBlockNamesOtherCurrencies() {
        // The newest booking sets the primary currency. Keep the EUR rows ahead of this one.
        let usd = PrintRow(id: 4, accountId: 30, accountName: "Karte", date: "2025-03-01", amountCents: -900,
                           currency: "USD", counterparty: "Shop", purpose: "", expenseCents: -900)
        var o = PrintOptions()
        o.groupByAccount = true
        let html = PrintReportBuilder.html(report(rows + [usd]), options: o)
        // in the block for all (each account's block holds one currency only)
        XCTAssertEqual(html.components(separatedBy: "Zusätzlich: USD").count, 2)
        // the line is part of the totals block, before its "Summe" row
        let line = "Zusätzlich: USD</td><td class=\"amount\">\(Money.format(-900, currency: "USD"))</td></tr>"
        XCTAssertTrue(html.contains(line))
        // a currency that adds nothing is not named
        let back = PrintRow(id: 5, accountId: 30, accountName: "Karte", date: "2025-03-05", amountCents: 900,
                            currency: "USD", counterparty: "Shop", purpose: "", incomeCents: 900)
        XCTAssertFalse(PrintReportBuilder.html(report([usd, back]), options: o).contains("Zusätzlich"))
    }

    func testHTMLEscapesAndHonoursOptions() {
        var o = PrintOptions()
        o.showCategory = false
        o.showNote = false
        o.firstLineOnly = true
        let html = PrintReportBuilder.html(report(), options: o)
        XCTAssertTrue(html.contains("Supermarkt &lt;Nord&gt;"))
        XCTAssertFalse(html.contains("<Nord>"))
        XCTAssertTrue(html.contains("Gehalt März"))
        XCTAssertFalse(html.contains("Personalnummer"))
        XCTAssertFalse(html.contains("Wocheneinkauf"))
        XCTAssertFalse(html.contains("Lebensmittel"))
    }

    func testGroupByAccountAddsSectionsPerAccount() {
        var o = PrintOptions()
        o.groupByAccount = true
        let html = PrintReportBuilder.html(report(), options: o)
        XCTAssertEqual(html.components(separatedBy: "<h2>").count - 1, 2)
        XCTAssertTrue(html.contains("DE02120300000000202051"))
        o.groupByAccount = false
        XCTAssertEqual(PrintReportBuilder.html(report(), options: o).components(separatedBy: "<h2>").count - 1, 0)
    }

    func testDailyBalanceOncePerDay() {
        var o = PrintOptions()
        o.showDailyBalance = true
        var r = report()
        r.dailyBalances = [0: ["2025-03-01": 777_701, "2025-03-02": 777_702]]
        let html = PrintReportBuilder.html(r, options: o)
        // two bookings on 2025-03-02, but its end-of-day balance is printed once
        XCTAssertEqual(html.components(separatedBy: Money.format(777_702)).count - 1, 1)
        XCTAssertEqual(html.components(separatedBy: Money.format(777_701)).count - 1, 1)
    }

    func testPurposeThatRepeatsThePayeeIsDropped() {
        let r = PrintRow(id: 9, accountId: 10, accountName: "Giro", date: "2025-03-03", amountCents: -30_000,
                         counterparty: "Tagesgeld Übertrag", purpose: "tagesgeld übertrag")
        XCTAssertEqual(PrintReportBuilder.displayPurpose(r, firstLineOnly: false), "")
        XCTAssertEqual(PrintReportBuilder.displayPurpose(rows[1], firstLineOnly: false), "Einkauf")
    }

    func testCreatedLineHasDateAndTime() {
        let date = Calendar.current.date(from: DateComponents(year: 2026, month: 11, day: 11, hour: 21, minute: 45))!
        let line = PrintReportBuilder.createdLine(date)
        XCTAssertTrue(line.contains(DateText.medium("2026-11-11")), line)
        XCTAssertTrue(line.contains(date.formatted(date: .omitted, time: .shortened)), line)
    }

    func testPaginatorAndLogoPlacement() {
        var r = report()
        r.logoDataURI = "data:image/png;base64,AAAA"
        var o = PrintOptions()
        o.logo = .header
        var html = PrintReportBuilder.html(r, options: o, paper: .init(widthMM: 216, heightMM: 279))
        XCTAssertTrue(html.contains("class=\"logo\""))
        XCTAssertFalse(html.contains("class=\"watermark\""))
        XCTAssertTrue(html.contains("var W=216.0, H=279.0"))
        o.logo = .watermark
        html = PrintReportBuilder.html(r, options: o)
        XCTAssertTrue(html.contains("class=\"watermark\""))
        XCTAssertFalse(html.contains("class=\"logo\""))
        o.logo = .off
        XCTAssertFalse(PrintReportBuilder.html(r, options: o).contains("data:image/png"))
    }

    func testScriptStringsCannotCloseTheScript() {
        XCTAssertFalse(PrintReportBuilder.jsString("Konto </script><b>").contains("</"))
    }

    func testOptionsSavedBeforeTheLogoOptionStillLoad() throws {
        let suite = testDefaultsSuite("PrintReportTestsLegacy")
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defaults.removePersistentDomain(forName: suite)
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set(Data(#"{"showNote":false,"direction":"income"}"#.utf8), forKey: "print.options")
        let o = PrintOptions.load(defaults)
        XCTAssertFalse(o.showNote)
        XCTAssertEqual(o.direction, .income)
        XCTAssertEqual(o.logo, .header)
    }

    func testDailyBalanceHeaderSaysAllAccountsWhenCombined() {
        var o = PrintOptions()
        o.showDailyBalance = true
        var r = report()
        r.dailyBalances = [0: [:], 10: [:], 20: [:]]
        XCTAssertTrue(PrintReportBuilder.html(r, options: o).contains("Tagessaldo (alle Konten)"))
        o.groupByAccount = true
        let grouped = PrintReportBuilder.html(r, options: o)
        XCTAssertFalse(grouped.contains("Tagessaldo (alle Konten)"))
        XCTAssertTrue(grouped.contains(">Tagessaldo<"))
    }

    func testHeaderNamesTheDirectionFilter() {
        var o = PrintOptions()
        XCTAssertEqual(PrintReportBuilder.metaLine(report(), options: o, count: 3), "März 2025 · \(String(localized: "\(3) Buchungen"))")
        o.direction = .expenses
        XCTAssertTrue(PrintReportBuilder.metaLine(report(), options: o, count: 2).contains(PrintDirection.expenses.title))
        var r = report()
        r.filterNotes = [PrintDirection.expenses.title]
        // named once, even when list filter and print option agree
        XCTAssertEqual(PrintReportBuilder.metaLine(r, options: o, count: 2).components(separatedBy: PrintDirection.expenses.title).count, 2)
    }

    func testEmptySelection() {
        let html = PrintReportBuilder.html(report([]), options: PrintOptions())
        XCTAssertTrue(html.contains("Keine Buchungen ausgewählt."))
    }

    func testLoadPrintSourceFollowsTheListFilter() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.period = .all
        let allReport = await model.loadPrintSource()
        let source = try XCTUnwrap(allReport)
        XCTAssertEqual(source.rows.count, Int(model.page?.totalCount ?? 0))
        model.period = Period.previousMonth()
        let (from, to) = model.periodRange
        let monthReport = await model.loadPrintSource()
        let month = try XCTUnwrap(monthReport)
        XCTAssertTrue(month.rows.allSatisfy { $0.date >= from! && $0.date <= to! })
    }

    /// ADR 0003: the printout's income and expenses are the KPI tiles' sums (the core's
    /// classification), not a sum split by the sign of the amounts. The shares come from
    /// `booking_kpi_shares`, which sums over all accounts; the list's tiles leave out the
    /// accounts switched off for the totals. So the tiles are read over the same accounts.
    func testLoadPrintSourceTotalsAreTheTiles() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.period = .all
        let report = await model.loadPrintSource()
        let source = try XCTUnwrap(report)
        var filter = model.currentFilter
        filter.respectInTotal = false
        let page = try XCTUnwrap(model.vault).listTransactions(filter: filter)
        let totals = PrintReportBuilder.totals(source.rows, currency: "EUR")
        XCTAssertEqual(totals.incomeCents, page.incomeCents)
        XCTAssertEqual(totals.expenseCents, page.expenseCents)
    }

    func testOptionsRoundTrip() throws {
        let suite = testDefaultsSuite("PrintReportTests")
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defaults.removePersistentDomain(forName: suite)
        defer { defaults.removePersistentDomain(forName: suite) }
        var o = PrintOptions()
        o.direction = .expenses
        o.groupByAccount = true
        o.save(defaults)
        XCTAssertEqual(PrintOptions.load(defaults), o)
    }

    func testCombinedPrintDailyBalancesKeepArchivedAccountBalances() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let cash = model.allAccounts.filter { $0.currency == "EUR" && $0.kind == .checking && $0.balanceCents != 0 }
        guard cash.count >= 2 else { throw XCTSkip("Demo vault needs at least two non-zero EUR checking accounts") }
        let active = cash[0]
        let toArchive = cash[1]
        model.setAccountArchived(toArchive, true)
        let today = DateText.iso(Date())
        let balances = model.printDailyBalances(accountIds: [active.id, toArchive.id], from: today)
        let activeToday = try XCTUnwrap(balances[active.id]?[today])
        let archivedToday = try XCTUnwrap(balances[toArchive.id]?[today])
        let combinedToday = try XCTUnwrap(balances[0]?[today])
        XCTAssertEqual(archivedToday, toArchive.balanceCents)
        XCTAssertEqual(combinedToday, activeToday + archivedToday)
    }

    /// #1662: an unfiltered split booking keeps one row for the bank booking and lists its
    /// parts as indented sub-rows underneath, honouring `showCategory` and `showNote`.
    func testSplitBookingRendersPartSubRowsAndHonoursOptions() {
        let split = PrintRow(
            id: 42, accountId: 10, accountName: "Giro", date: "2025-03-05", amountCents: -15_000,
            counterparty: "Supermarkt", purpose: "Kartenzahlung", category: "Lebensmittel",
            expenseCents: -5_000,
            parts: [
                PrintSplitPart(category: "Alltag › Lebensmittel", amountCents: -5_000, note: "Obst <frisch>"),
                PrintSplitPart(category: "", amountCents: -10_000, note: "Bargeld"),
            ]
        )
        var o = PrintOptions()
        let html = PrintReportBuilder.html(report([split]), options: o)
        XCTAssertTrue(html.contains("<tr class=\"split-booking\">"))
        XCTAssertTrue(html.contains("<tr class=\"split-part\">"))
        XCTAssertTrue(html.contains("<tr class=\"split-part split-part-last\">"))
        XCTAssertTrue(html.contains("Alltag › Lebensmittel"))
        XCTAssertTrue(html.contains(String(localized: "Ohne Kategorie")))
        XCTAssertTrue(html.contains("Obst &lt;frisch&gt;"))
        XCTAssertFalse(html.contains("<frisch>"))
        XCTAssertTrue(html.contains("Bargeld"))
        XCTAssertTrue(html.contains(Money.format(-15_000)))
        XCTAssertTrue(html.contains(Money.format(-5_000)))
        XCTAssertTrue(html.contains(Money.format(-10_000)))
        // Booking count counts bank bookings, not split parts.
        XCTAssertTrue(html.contains(String(localized: "\(1) Buchungen")))
        // Paginator keeps split parts attached to their booking row.
        XCTAssertTrue(html.contains("rowGroups"))

        o.showCategory = false
        o.showNote = true
        let notesOnly = PrintReportBuilder.html(report([split]), options: o)
        XCTAssertFalse(notesOnly.contains("Alltag › Lebensmittel"))
        XCTAssertTrue(notesOnly.contains("Obst &lt;frisch&gt;"))
        XCTAssertTrue(notesOnly.contains("Bargeld"))
        XCTAssertTrue(notesOnly.contains("class=\"split-part\""))

        o.showNote = false
        let minimal = PrintReportBuilder.html(report([split]), options: o)
        XCTAssertFalse(minimal.contains("Alltag › Lebensmittel"))
        XCTAssertFalse(minimal.contains("Obst &lt;frisch&gt;"))
        XCTAssertFalse(minimal.contains("Bargeld"))
        XCTAssertFalse(minimal.contains("class=\"split-part\""))
    }

    /// #1662: when a category or scope filter narrows a split booking (`shownCents`), the
    /// printout shows `"<share> von <whole>"`, sums the share in `totals`, and omits the
    /// unfiltered full-booking part sub-rows.
    func testFilteredSplitBookingShowsShareAndSumsShare() {
        let filtered = PrintRow(
            id: 43, accountId: 10, accountName: "Giro", date: "2025-03-06", amountCents: -15_000,
            counterparty: "Supermarkt", purpose: "Kartenzahlung", category: "Lebensmittel",
            expenseCents: -5_000, shownCents: -5_000,
            parts: [
                PrintSplitPart(category: "Lebensmittel", amountCents: -5_000, note: ""),
                PrintSplitPart(category: "Bargeld", amountCents: -10_000, note: "Kasse"),
            ]
        )
        let totals = PrintReportBuilder.totals([filtered], currency: "EUR")
        XCTAssertEqual(totals.expenseCents, -5_000)
        XCTAssertEqual(totals.netCents, -5_000)

        let html = PrintReportBuilder.html(report([filtered]), options: PrintOptions())
        XCTAssertTrue(html.contains(Money.format(-5_000)))
        XCTAssertTrue(html.contains("class=\"split-of\""))
        XCTAssertTrue(html.contains(String(localized: "von \(Money.format(-15_000))")))
        XCTAssertFalse(html.contains("class=\"split-part\""))
        XCTAssertFalse(html.contains("Kasse"))

        // Direction filter follows the displayed share, not the full booking amount.
        let positiveShare = PrintRow(
            id: 44, accountId: 10, accountName: "Giro", date: "2025-03-07", amountCents: -5_000,
            counterparty: "Shop", purpose: "Teilerstattung", shownCents: 2_000
        )
        var incomeOnly = PrintOptions()
        incomeOnly.direction = .income
        XCTAssertEqual(PrintReportBuilder.rows([filtered, positiveShare], options: incomeOnly).map(\.id), [44])
    }

    /// #1662: statement-style formatting, extraCurrencies with `shownCents`, and column
    /// alignment across multi-account tables with daily balances.
    func testSplitBookingStatementStyleExtraCurrenciesAndColumns() {
        let split = PrintRow(
            id: 50, accountId: 10, accountName: "Giro", date: "2025-03-05", amountCents: -15_000,
            counterparty: "Supermarkt", purpose: "Kartenzahlung", category: "Lebensmittel",
            expenseCents: -5_000,
            parts: [
                PrintSplitPart(category: "Lebensmittel", amountCents: -5_000, note: "Obst"),
                PrintSplitPart(category: "Bargeld", amountCents: -10_000, note: ""),
            ]
        )
        let filteredUsd = PrintRow(
            id: 51, accountId: 20, accountName: "Kreditkarte", date: "2025-03-05", amountCents: -2_000,
            currency: "USD", counterparty: "Store", purpose: "Purchase", category: "Shopping",
            expenseCents: -700, shownCents: -700
        )
        XCTAssertEqual(
            PrintReportBuilder.extraCurrencies([split, filteredUsd], primary: "EUR").map(\.netCents),
            [-700]
        )

        var o = PrintOptions()
        o.statementStyle = true
        o.showDailyBalance = true
        var r = report([split, filteredUsd])
        r.dailyBalances = [0: ["2025-03-05": 500_000]]
        let html = PrintReportBuilder.html(r, options: o)
        XCTAssertTrue(html.contains(PrintReportBuilder.statementMoney(-5_000, currency: "EUR")))
        XCTAssertTrue(html.contains(PrintReportBuilder.statementMoney(-10_000, currency: "EUR")))
        XCTAssertTrue(html.contains(String(localized: "von \(PrintReportBuilder.statementMoney(-2_000, currency: "USD"))")))
        XCTAssertTrue(html.contains("tr.split-part td.split-detail"))
        // Multi-account + category + daily balance = 6 columns; each split-part row must match.
        let partStart = html.range(of: "<tr class=\"split-part\">")!
        let partEnd = html.range(of: "</tr>", range: partStart.upperBound..<html.endIndex)!
        let partRow = String(html[partStart.lowerBound..<partEnd.upperBound])
        XCTAssertEqual(partRow.components(separatedBy: "<td").count - 1, 6)
    }
}
