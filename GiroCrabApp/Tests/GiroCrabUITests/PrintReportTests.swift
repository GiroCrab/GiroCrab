// test: serial-defaults
import GiroCrabCore
import JavaScriptCore
import SwiftUI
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

    func testPrintSelectionWithoutMultipleMarksChecksAllRows() {
        let report = PrintReport(title: "Giro", periodLabel: "", rows: rows)
        XCTAssertEqual(report.initialSelection(markedIDs: []), [1, 2, 3])
        XCTAssertEqual(report.initialSelection(markedIDs: [2]), [1, 2, 3])
        XCTAssertEqual(report.initialSelection(markedIDs: [2, 99]), [2])
        XCTAssertEqual(report.initialSelection(markedIDs: [98, 99]), [])
    }

    func testPrintMultiSelectionKeepsOtherRowsAvailableAndTotalsOnlyCheckedRows() {
        let bookings = [Int64(5_000), -2_000, -1_000].enumerated().map { index, amount in
            PrintRow(id: Int64(index + 1), accountId: 10, accountName: "Giro", date: "2025-03-01",
                     amountCents: amount, counterparty: "Demo", purpose: "",
                     incomeCents: max(amount, 0), expenseCents: min(amount, 0))
        }
        let report = PrintReport(title: "Giro", periodLabel: "", rows: bookings)
        var checked = report.initialSelection(markedIDs: [1, 3])
        let visible = PrintReportBuilder.rows(report.rows, options: PrintOptions())
        XCTAssertEqual(visible.count, 3)
        let selected = visible.filter { checked.contains($0.id) }
        XCTAssertEqual(selected.map(\.id), [3, 1])
        let totals = PrintReportBuilder.totals(selected, currency: "EUR")
        XCTAssertEqual(totals.incomeCents, 5_000)
        XCTAssertEqual(totals.expenseCents, -1_000)
        XCTAssertEqual(totals.netCents, 4_000)

        checked.remove(3)
        checked.insert(2)
        XCTAssertEqual(visible.filter { checked.contains($0.id) }.map(\.id), [2, 1])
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

    /// #3098: the dialog's totals are in the printout's currency, whatever row comes first.
    func testTotalsCurrencyIsEurWhateverTheOrder() {
        func row(_ id: Int64, _ date: String, _ currency: String) -> PrintRow {
            PrintRow(id: id, accountId: 30, accountName: "Karte", date: date, amountCents: -900, currency: currency,
                     counterparty: "Shop", purpose: "", expenseCents: -900)
        }
        let newestInUsd = rows + [row(4, "2025-03-09", "USD")]
        for newestFirst in [true, false] {
            var o = PrintOptions()
            o.newestFirst = newestFirst
            XCTAssertEqual(PrintReportBuilder.totalsCurrency(PrintReportBuilder.rows(newestInUsd, options: o)), "EUR")
        }
        // no EUR: the first code alphabetically; an empty code is EUR
        XCTAssertEqual(PrintReportBuilder.totalsCurrency([row(4, "2025-03-09", "USD"), row(5, "2025-03-01", "CHF")]), "CHF")
        XCTAssertEqual(PrintReportBuilder.totalsCurrency([row(4, "2025-03-09", "USD"), row(5, "2025-03-01", "")]), "EUR")
        XCTAssertEqual(PrintReportBuilder.totalsCurrency([]), "EUR")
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

    /// #1662: when a category or scope filter narrows a split booking (`shownCents`), the
    /// dialog's totals and direction filter follow the share.
    func testFilteredSplitBookingSumsShare() {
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

        // Direction filter follows the displayed share, not the full booking amount.
        let positiveShare = PrintRow(
            id: 44, accountId: 10, accountName: "Giro", date: "2025-03-07", amountCents: -5_000,
            counterparty: "Shop", purpose: "Teilerstattung", shownCents: 2_000
        )
        var incomeOnly = PrintOptions()
        incomeOnly.direction = .income
        XCTAssertEqual(PrintReportBuilder.rows([filtered, positiveShare], options: incomeOnly).map(\.id), [44])
    }

    /// #1662: extraCurrencies counts the shown share (`shownCents`) of a filtered booking.
    func testExtraCurrenciesCountTheShownShare() {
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
    }

    /// #1662: `loadPrintSource` narrows KPI shares by the active category filter so a
    /// filtered split booking's row, net, income, and expense values all match its part share,
    /// while unfiltered rows keep the whole-booking shares.
    func testLoadPrintSourceFilteredSplitMatchesRowNetIncomeAndExpense() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.period = .all
        let vault = try XCTUnwrap(model.vault)
        let catA = try vault.createCategory(name: "PrintSplitA", parentId: nil, sfSymbol: "tag", colorHex: "#336699")
        let catB = try vault.createCategory(name: "PrintSplitB", parentId: nil, sfSymbol: "tag", colorHex: "#669933")
        model.reloadCategories()
        let booking = try XCTUnwrap(model.bookings.first {
            $0.amountCents <= -1_000 && !$0.isPending && $0.splitCount == 0 && $0.currency == "EUR"
        })
        let partA = booking.amountCents / 3
        let partB = booking.amountCents - partA
        XCTAssertNil(model.saveSplits([
            TransactionSplitInput(uuid: nil, categoryId: catA, amountCents: partA, note: "a"),
            TransactionSplitInput(uuid: nil, categoryId: catB, amountCents: partB, note: "b"),
        ], for: booking))

        model.sidebarSelection = .category(catA)
        let filteredSource = await model.loadPrintSource()
        let filtered = try XCTUnwrap(filteredSource)
        XCTAssertEqual(filtered.rows.count, 1)
        let filteredRow = try XCTUnwrap(filtered.rows.first)
        XCTAssertEqual(filteredRow.id, booking.id)
        XCTAssertEqual(filteredRow.shownCents, partA)
        XCTAssertEqual(filteredRow.displayAmountCents, partA)
        XCTAssertEqual(filteredRow.incomeCents, 0)
        XCTAssertEqual(filteredRow.expenseCents, partA)
        let filteredTotals = PrintReportBuilder.totals(filtered.rows, currency: "EUR")
        XCTAssertEqual(filteredTotals.incomeCents, 0)
        XCTAssertEqual(filteredTotals.expenseCents, partA)
        XCTAssertEqual(filteredTotals.netCents, partA)

        model.sidebarSelection = .allAccounts
        let wholeSource = await model.loadPrintSource()
        let whole = try XCTUnwrap(wholeSource)
        let wholeRow = try XCTUnwrap(whole.rows.first { $0.id == booking.id })
        XCTAssertNil(wholeRow.shownCents)
        XCTAssertEqual(wholeRow.displayAmountCents, booking.amountCents)
        XCTAssertEqual(wholeRow.incomeCents, 0)
        XCTAssertEqual(wholeRow.expenseCents, booking.amountCents)

        // Loan view (#2345): linking part A to a manual loan narrows the loan account's
        // printout row, net, and KPI share to part A only (without leaking part B's expense).
        let loanId = try vault.createManualLoan(setup: LoanSetup(
            name: "PrintSplitLoan", originalCents: 10_000_00, anchorDate: "2024-01-31",
            anchorBalanceCents: 5_000_00, interestRatePpm: nil, matchExpr: ""
        ))
        model.reloadAccounts()
        let loadedSplits = await model.splits(for: booking)
        let storedSplits = try XCTUnwrap(loadedSplits)
        try vault.setSplitPartLoan(transactionId: booking.id, partUuid: storedSplits[0].uuid, loanAccountId: loanId)
        model.sidebarSelection = .account(loanId)
        let loanSource = await model.loadPrintSource()
        let loanReport = try XCTUnwrap(loanSource)
        let loanRow = try XCTUnwrap(loanReport.rows.first { $0.id == booking.id })
        XCTAssertEqual(loanRow.shownCents, partA)
        XCTAssertEqual(loanRow.displayAmountCents, partA)
        XCTAssertEqual(loanRow.incomeCents, 0)
        XCTAssertEqual(loanRow.expenseCents, partA)
        let loanTotals = PrintReportBuilder.totals(loanReport.rows, currency: "EUR")
        XCTAssertEqual(loanTotals.incomeCents, 0)
        XCTAssertEqual(loanTotals.expenseCents, partA)
        XCTAssertEqual(loanTotals.netCents, partA)
    }

    /// #1662: the paginator script keeps a split booking and its part rows together when
    /// they fit (either on the current page or moved to the next page), and falls back to
    /// row-by-row placement for an oversized split group taller than a single page.
    func testPaginatorKeepsSplitGroupTogetherAndSplitsOversizedGroup() throws {
        // The script as the core puts it into the report (its variable line, then the body).
        let script = "(function(){\nvar W=210.0, H=297.0, FOOTER=\"\", FOOTERMID=\"\", BODYCLASS=\"paged\", "
            + "PAGEOF=\"\";\n" + printReportAssets().paginator

        func paginate(_ specs: [[String: Any]], pageHeight: Int) throws -> [[String]] {
            let ctx = try XCTUnwrap(JSContext())
            var jsError: String?
            ctx.exceptionHandler = { _, exc in jsError = exc?.toString() }
            let specsData = try JSONSerialization.data(withJSONObject: specs)
            let specsJSON = String(decoding: specsData, as: UTF8.self)
            let harness = """
            (function(rowSpecs, pageHeight) {
              function El(tag, cls) {
                this.tagName = tag.toUpperCase();
                this.className = cls || "";
                this.childNodes = [];
                this.parentNode = null;
                this.textContent = "";
                this.rowHeight = 10;
              }
              Object.defineProperty(El.prototype, "children", { get: function() { return this.childNodes; } });
              Object.defineProperty(El.prototype, "lastChild", { get: function() { return this.childNodes[this.childNodes.length - 1] || null; } });
              Object.defineProperty(El.prototype, "rows", { get: function() { return this.childNodes; } });
              Object.defineProperty(El.prototype, "tHead", { get: function() { return this.childNodes.find(function(c) { return c.tagName === "THEAD"; }) || null; } });
              Object.defineProperty(El.prototype, "tBodies", { get: function() { return this.childNodes.filter(function(c) { return c.tagName === "TBODY"; }); } });
              Object.defineProperty(El.prototype, "clientHeight", { get: function() { return pageHeight; } });
              Object.defineProperty(El.prototype, "scrollHeight", {
                get: function() {
                  var sum = 0;
                  for (var i = 0; i < this.childNodes.length; i++) {
                    var c = this.childNodes[i];
                    if (c.tagName === "TABLE") {
                      var tb = c.tBodies[0];
                      sum += (c.tHead ? 10 : 0) + (tb ? tb.childNodes.reduce(function(a, r) { return a + r.rowHeight; }, 0) : 0);
                    } else {
                      sum += c.rowHeight;
                    }
                  }
                  return sum;
                }
              });
              El.prototype.appendChild = function(c) {
                if (c.parentNode) c.parentNode.removeChild(c);
                c.parentNode = this;
                this.childNodes.push(c);
                return c;
              };
              El.prototype.removeChild = function(c) {
                var i = this.childNodes.indexOf(c);
                if (i !== -1) this.childNodes.splice(i, 1);
                c.parentNode = null;
                return c;
              };
              El.prototype.cloneNode = function(deep) {
                var n = new El(this.tagName, this.className);
                n.rowHeight = this.rowHeight;
                n.textContent = this.textContent;
                if (deep) this.childNodes.forEach(function(c) { n.appendChild(c.cloneNode(true)); });
                return n;
              };
              El.prototype.querySelector = function(sel) {
                for (var i = 0; i < this.childNodes.length; i++) {
                  var c = this.childNodes[i];
                  if ((sel === "table.bookings" && c.tagName === "TABLE" && c.className === "bookings") ||
                      (sel === "h2" && c.tagName === "H2") ||
                      (sel === ".period-balances" && c.className === "period-balances") ||
                      (sel === "img.watermark" && c.tagName === "IMG" && c.className === "watermark")) return c;
                }
                return null;
              };
              var head = new El("head"), body = new El("body"), flow = new El("div");
              var section = new El("section"), table = new El("table", "bookings"), thead = new El("thead"), tbody = new El("tbody");
              table.appendChild(thead); table.appendChild(tbody);
              rowSpecs.forEach(function(spec) {
                var tr = new El("tr", spec.cls || "");
                tr.textContent = spec.id;
                tr.rowHeight = spec.h || 10;
                tbody.appendChild(tr);
              });
              section.appendChild(table);
              flow.appendChild(section);
              body.appendChild(flow);
              globalThis.document = {
                head: head, body: body,
                getElementById: function(id) { return id === "flow" ? flow : null; },
                createElement: function(tag) { return new El(tag); }
              };
              \(script)
              return body.childNodes.filter(function(c) { return c.className === "page"; }).map(function(p) {
                var pb = p.childNodes[0], out = [];
                pb.childNodes.forEach(function(c) {
                  if (c.tagName === "TABLE" && c.tBodies[0]) {
                    c.tBodies[0].childNodes.forEach(function(r) { out.push(r.textContent); });
                  }
                });
                return out;
              });
            })(\(specsJSON), \(pageHeight));
            """
            let value = ctx.evaluateScript(harness)
            XCTAssertNil(jsError, "paginator JS error: \(jsError ?? "")")
            return try XCTUnwrap(value?.toArray() as? [[String]])
        }

        // 1. Fits together on page 1 (thead 10 + 3*10 = 40 <= 50).
        XCTAssertEqual(
            try paginate([
                ["id": "b1", "cls": "split-booking"],
                ["id": "p1", "cls": "split-part"],
                ["id": "p2", "cls": "split-part split-part-last"],
            ], pageHeight: 50),
            [["b1", "p1", "p2"]]
        )

        // 2. Does not fit after b0 on page 1 (thead 10 + 20 + 30 = 60 > 50): moves entire group to page 2.
        XCTAssertEqual(
            try paginate([
                ["id": "b0", "h": 20],
                ["id": "b1", "cls": "split-booking"],
                ["id": "p1", "cls": "split-part"],
                ["id": "p2", "cls": "split-part split-part-last"],
            ], pageHeight: 50),
            [["b0"], ["b1", "p1", "p2"]]
        )

        // 3. Oversized group taller than a single page (thead 10 + 4*10 = 50 > 35): splits row-by-row.
        XCTAssertEqual(
            try paginate([
                ["id": "b1", "cls": "split-booking"],
                ["id": "p1", "cls": "split-part"],
                ["id": "p2", "cls": "split-part"],
                ["id": "p3", "cls": "split-part split-part-last"],
            ], pageHeight: 35),
            [["b1", "p1"], ["p2", "p3"]]
        )
    }

    /// #1662: both the filtered share and the full `"von <whole>"` amount in `PrintSheet`'s
    /// selection row are hidden under `.amounts` redaction; removing `.sensitive(.amounts)` from
    /// either text fails this test.
    func testPrintSheetRowAmountHidesBothAmountsUnderAmountsRedaction() throws {
        func picture(shown: Int64, whole: Int64, redaction: ReportRedaction) throws -> Data {
            let row = PrintRow(
                id: 60, accountId: 10, accountName: "Giro", date: "2025-03-05", amountCents: whole,
                counterparty: "Supermarkt", purpose: "Einkauf", shownCents: shown
            )
            let renderer = ImageRenderer(
                content: PrintSheetRowAmount(row: row).environment(\.reportRedaction, redaction)
            )
            renderer.scale = 1
            let image = try XCTUnwrap(renderer.cgImage)
            return try XCTUnwrap(image.dataProvider?.data as Data?)
        }

        // Unredacted controls: changing either the filtered share or the whole amount changes pixels.
        XCTAssertNotEqual(
            try picture(shown: -12_345, whole: -111_111, redaction: []),
            try picture(shown: -98_765, whole: -111_111, redaction: []),
            "visible: filtered share is drawn"
        )
        XCTAssertNotEqual(
            try picture(shown: -12_345, whole: -111_111, redaction: []),
            try picture(shown: -12_345, whole: -888_888, redaction: []),
            "visible: full 'von' amount is drawn"
        )
        // Redacted: changing both amounts of equal length yields identical pixels.
        XCTAssertEqual(
            try picture(shown: -12_345, whole: -111_111, redaction: .amounts),
            try picture(shown: -98_765, whole: -888_888, redaction: .amounts),
            "hidden: neither filtered share nor full 'von' amount is drawn"
        )
    }

    // MARK: - Report through the core (#3066)

    /// The request the print dialog sends: the ticked bookings of the filter the rows were
    /// loaded with, the header texts of the report, the paper, the day and time, the logo
    /// unless it is switched off.
    func testRequestCarriesSelectionFilterLabelsAndLogo() throws {
        var filter = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:])).currentFilter
        filter.search = "Miete"
        var report = PrintReport(title: "Girokonto", periodLabel: "Letzter Monat", rows: rows,
                                 filterNotes: [PrintDirection.expenses.title])
        XCTAssertNil(report.request(bookingIDs: [1], options: PrintOptions(), paper: .a4, logoURL: nil,
                                    generatedAt: Date()), "no request without the filter the rows came from")
        report.filter = filter
        let at = try XCTUnwrap(Calendar.current.date(from: DateComponents(year: 2026, month: 11, day: 11,
                                                                          hour: 21, minute: 45)))
        var o = PrintOptions()
        o.groupByAccount = true
        let paper = PrintReportBuilder.Paper(widthMM: 216, heightMM: 279)
        let request = try XCTUnwrap(report.request(bookingIDs: [3, 1], options: o, paper: paper,
                                                   logoURL: "data:image/png;base64,AAAA", generatedAt: at,
                                                   format: PrintReportBuilder.format(locale: Locale(identifier: "de_DE"))))
        XCTAssertEqual(request.filter, filter)
        XCTAssertEqual(request.bookingIds, [3, 1])
        XCTAssertEqual(request.title, "Girokonto")
        XCTAssertEqual(request.periodLabel, "Letzter Monat")
        XCTAssertEqual(request.filterNotes, [PrintDirection.expenses.title])
        XCTAssertEqual(request.generatedDate, "2026-11-11")
        XCTAssertEqual(request.generatedTime, at.formatted(date: .omitted, time: .shortened))
        XCTAssertEqual(request.paper, PrintReportPaper(widthMm: 216, heightMm: 279))
        XCTAssertTrue(request.options.groupByAccount)
        XCTAssertEqual(request.logoUrl, "data:image/png;base64,AAAA")
        o.logo = .off
        XCTAssertNil(report.request(bookingIDs: [1], options: o, paper: .a4, logoURL: "data:image/png;base64,AAAA",
                                    generatedAt: at)?.logoUrl)
    }

    /// Every dialog choice reaches the core; the defaults are the core's defaults.
    func testOptionsMapOntoTheCore() {
        let d = PrintOptions().core
        XCTAssertEqual(d, PrintReportOptions(showCategory: true, showNote: true, showTotals: true, groupByAccount: false,
                                             showCurrentBalance: true, showDailyBalance: false, firstLineOnly: false,
                                             direction: .all, newestFirst: true, logo: .header, statementStyle: false,
                                             hidePeriodBalances: false))
        var o = PrintOptions()
        o.showCategory = false; o.showNote = false; o.showTotals = false; o.groupByAccount = true
        o.showCurrentBalance = false; o.showDailyBalance = true; o.firstLineOnly = true
        o.direction = .income; o.newestFirst = false; o.logo = .watermark; o.statementStyle = true
        o.hidePeriodBalances = true
        XCTAssertEqual(o.core, PrintReportOptions(showCategory: false, showNote: false, showTotals: false,
                                                  groupByAccount: true, showCurrentBalance: false, showDailyBalance: true,
                                                  firstLineOnly: true, direction: .income, newestFirst: false,
                                                  logo: .watermark, statementStyle: true, hidePeriodBalances: true))
        o.direction = .expenses; o.logo = .off
        XCTAssertEqual(o.core.direction, .expenses)
        XCTAssertEqual(o.core.logo, .off)
    }

    /// The user's region as the core's format description: German gives the core's German format.
    func testFormatDescribesTheLocale() {
        let de = PrintReportBuilder.format(locale: Locale(identifier: "de_DE"))
        XCTAssertEqual(de, PrintReportFormat(decimalSeparator: ",", groupingSeparator: ".", symbolBefore: false,
                                             symbolSeparator: "\u{a0}", datePattern: "dd.MM.yyyy", language: "de"))
        let en = PrintReportBuilder.format(locale: Locale(identifier: "en_US"))
        XCTAssertEqual(en, PrintReportFormat(decimalSeparator: ".", groupingSeparator: ",", symbolBefore: true,
                                             symbolSeparator: "", datePattern: "MM/dd/yyyy", language: "en"))
    }

    /// CodeRabbit #3099: the core reads only `dd`, `MM`, `yyyy` and plain text. Regions with
    /// another calendar get their Gregorian pattern (no literal "y" or era), quoted text loses
    /// its quotes.
    func testFormatGivesTheCoreOnlyItsTokens() {
        let cases = ["th_TH": "dd/MM/yyyy", "fa_IR": "yyyy/MM/dd", "en_SA": "dd/MM/yyyy",
                     "bg_BG": "dd.MM.yyyy\u{202F}г.", "de_CH": "dd.MM.yyyy"]
        for (id, pattern) in cases {
            XCTAssertEqual(PrintReportBuilder.format(locale: Locale(identifier: id)).datePattern, pattern, id)
        }
        XCTAssertEqual(PrintReportBuilder.corePattern("dd/MM/y"), "dd/MM/yyyy")
        XCTAssertEqual(PrintReportBuilder.corePattern("'o''clock' dd.MM.yyyy"), "o'clock dd.MM.yyyy")
        XCTAssertNil(PrintReportBuilder.corePattern("G y-MM-dd"))
        XCTAssertNil(PrintReportBuilder.corePattern("dd MMM y"))
        XCTAssertNil(PrintReportBuilder.corePattern("dd.MM.yy"))
    }

    /// CodeRabbit #3099: the print and export dialogs hold the previous vault's filter and ticked
    /// bookings. A vault swap closes them; the same vault again keeps them open.
    func testVaultSwapClosesThePrintAndExportDialogs() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.showPrintSheet = true
        model.showExportSheet = true
        model.useVault(try XCTUnwrap(model.vault), demo: true)
        XCTAssertTrue(model.showPrintSheet)
        XCTAssertTrue(model.showExportSheet)

        let other = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.useVault(try XCTUnwrap(other.vault), demo: true)
        XCTAssertFalse(model.showPrintSheet)
        XCTAssertFalse(model.showExportSheet)
    }

    /// The demo vault printed through the core: the ticked bookings only, the list's title, a
    /// split booking with its part rows.
    func testDemoVaultPrintsThroughTheCore() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.period = .all
        let booking = try XCTUnwrap(model.bookings.first {
            $0.amountCents <= -1_000 && !$0.isPending && $0.splitCount == 0 && $0.currency == "EUR"
        })
        let vault = try XCTUnwrap(model.vault)
        let cat = try vault.createCategory(name: "PrintCoreSplit", parentId: nil, sfSymbol: "tag", colorHex: "#336699")
        model.reloadCategories()
        let part = booking.amountCents / 4
        XCTAssertNil(model.saveSplits([
            TransactionSplitInput(uuid: nil, categoryId: cat, amountCents: part, note: "Teil eins"),
            TransactionSplitInput(uuid: nil, categoryId: nil, amountCents: booking.amountCents - part, note: "Teil zwei"),
        ], for: booking))
        let loaded = await model.loadPrintSource()
        let source = try XCTUnwrap(loaded)
        let other = try XCTUnwrap(source.rows.first { $0.id != booking.id && $0.date != booking.bookingDate })
        let checked = source.initialSelection(markedIDs: [booking.id, other.id])
        let ids = PrintReportBuilder.rows(source.rows, options: PrintOptions()).filter { checked.contains($0.id) }.map(\.id)
        let request = try XCTUnwrap(source.request(bookingIDs: ids, options: PrintOptions(),
                                                   paper: .a4, logoURL: nil, generatedAt: Date()))
        let printed = try await model.loadPrintReport(request)
        let report = try XCTUnwrap(printed)
        XCTAssertEqual(report.bookingCount, 2)
        XCTAssertEqual(report.title, source.title)
        XCTAssertTrue(report.html.contains("<h1>\(source.title)</h1>"), report.html)
        XCTAssertTrue(report.html.contains("<tr class=\"split-booking\">"))
        XCTAssertTrue(report.html.contains("Teil eins"))
        XCTAssertTrue(report.html.contains("<tr class=\"split-part split-part-last\">"))
        XCTAssertTrue(report.html.contains("PrintCoreSplit"))
        XCTAssertEqual(Set(report.accountIds), Set([booking.accountId, other.accountId]))
        XCTAssertEqual(report.firstDay, min(booking.bookingDate, other.date))
        XCTAssertEqual(report.lastDay, max(booking.bookingDate, other.date))
    }
}
