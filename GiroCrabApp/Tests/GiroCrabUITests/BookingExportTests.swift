// test: serial-defaults
import XCTest
import PDFKit
@testable import GiroCrabUI
import GiroCrabCore

@MainActor
final class BookingExportTests: XCTestCase {
    private let rows = [
        PrintRow(id: 1, accountId: 10, accountName: "Giro", date: "2025-03-01", amountCents: 250_000,
                 counterparty: "Arbeitgeber", purpose: "Gehalt März\nPersonalnummer 42", category: "Einkommen"),
        PrintRow(id: 2, accountId: 10, accountName: "Giro", date: "2025-03-02", amountCents: -4_599,
                 counterparty: "Supermarkt <Nord>", purpose: "Einkauf", category: "Lebensmittel", note: "Wocheneinkauf"),
    ]

    private func report() -> PrintReport {
        var r = PrintReport(title: "Giro", periodLabel: "März 2025", rows: rows,
                            accounts: [PrintAccount(id: 10, name: "Giro", iban: "DE02120300000000202051",
                                                    balanceCents: 1_000_000, balanceDate: "2025-03-31", currency: "EUR",
                                                    owner: "Max Mustermann")])
        r.dailyBalances = [0: ["2025-03-01": 1_004_599, "2025-03-02": 1_000_000],
                           10: ["2025-03-01": 1_004_599, "2025-03-02": 1_000_000]]
        return r
    }

    func testCSVRequestUsesCoreForSelectionAndColumns() async throws {
        let model = demoModel()
        let bookings = try await demoBookings(model)
        let booking = try XCTUnwrap(bookings.first)
        var options = ExportOptions()
        options.format = .csv
        options.showIban = true
        options.showNote = true
        let request = BookingExportBuilder.csvRequest(filter: BookingFilter(accountIds: [booking.accountId],
                                                                            categoryId: nil, includeSubcategories: false,
                                                                            uncategorizedOnly: false, search: nil,
                                                                            dateFrom: nil, dateTo: nil, limit: 0, offset: 0,
                                                                            scope: .all, merchantKey: nil, direction: .all,
                                                                            checked: nil, wholeDays: false),
                                                       bookingIDs: [booking.id], options: options)
        let result = try await model.vaultOffMain { try $0.exportBookingCsv(request: request) }
        let file = try XCTUnwrap(result)
        XCTAssertEqual(file.bookingCount, 1)
        XCTAssertTrue(file.text.hasPrefix("\u{FEFF}Datum;Konto;Name;IBAN;Verwendungszweck;Kategorie;Notiz;"))
        XCTAssertTrue(file.filename.hasSuffix(".csv"))
    }

    /// The balance after each exported booking walks back by its amount (#577).
    func testExportPageCarriesRunningBalances() async throws {
        let model = demoModel()
        let account = try camtAccount(model)
        model.sidebarSelection = .account(account.id)
        let page = try await model.loadExportPage(
            accountIDs: [account.id], period: .all, bookingIDs: nil, options: nil, withBalances: true)
        let loaded = try XCTUnwrap(page)
        let booked = loaded.bookings.filter { !$0.isPending }
        XCTAssertGreaterThan(booked.count, 2)
        for (newer, older) in zip(booked, booked.dropFirst()) {
            let a = try XCTUnwrap(loaded.balances[newer.id]), b = try XCTUnwrap(loaded.balances[older.id])
            XCTAssertEqual(a - b, newer.amountCents)
        }
        let plainPage = try await model.loadExportPage(
            accountIDs: [account.id], period: .all, bookingIDs: nil, options: nil)
        let plain = try XCTUnwrap(plainPage)
        XCTAssertTrue(plain.balances.isEmpty)
    }

    /// A mere count asks for no KPI shares (a second core pass); an export gets one per row.
    func testExportPageSharesOnlyWhenWanted() async throws {
        let model = demoModel()
        let account = try camtAccount(model)
        model.sidebarSelection = .account(account.id)
        let countPage = try await model.loadExportPage(
            accountIDs: [account.id], period: .all, bookingIDs: nil, options: nil, withKpi: false)
        let counted = try XCTUnwrap(countPage)
        XCTAssertFalse(counted.bookings.isEmpty)
        XCTAssertTrue(counted.kpi.isEmpty)
        let exportPage = try await model.loadExportPage(
            accountIDs: [account.id], period: .all, bookingIDs: nil, options: nil)
        let exported = try XCTUnwrap(exportPage)
        XCTAssertEqual(Set(exported.kpi.keys), Set(exported.bookings.map(\.id)))
    }

    // MARK: - CAMT.053

    private func demoModel() -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        return model
    }

    private func demoBookings(_ model: AppModel, account: Int64? = nil) async throws -> [Booking] {
        let rows = try await model.loadExportPage(
            accountIDs: account.map { [$0] }, period: .all, bookingIDs: nil, options: nil)
        return try XCTUnwrap(rows?.bookings)
    }

    /// A demo account a CAMT.053 statement may cover.
    private func camtAccount(_ model: AppModel) throws -> Account {
        try XCTUnwrap(model.allAccounts.first {
            !$0.iban.isEmpty && $0.kind != .loan && $0.kind != .brokerage
        })
    }

    /// The core writes the statement; the app only hands over the request.
    private func camtXML(_ model: AppModel, account: Int64, format: BookingExportFormat,
                         from: String? = nil, to: String? = nil,
                         bookingIDs: Set<Int64>? = nil) async throws -> String {
        let request = BookingExportBuilder.camtRequest(
            accountID: account, format: format, from: from, to: to, bookingIDs: bookingIDs)
        let xml = try await model.vaultOffMain { try $0.camt053Export(request: request) }
        return try XCTUnwrap(xml)
    }

    private func validate(_ xml: String, schema: String) throws {
        let xmllint = "/usr/bin/xmllint"
        guard FileManager.default.isExecutableFile(atPath: xmllint) else { throw XCTSkip("xmllint fehlt") }
        // Repo root ← GiroCrabApp/Tests/GiroCrabUITests/<file>
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
        let xsd = root.appendingPathComponent("girocrab-core/tests/fixtures/iso20022/\(schema).xsd")
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("camt-\(UUID().uuidString).xml")
        try Data(xml.utf8).write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }
        let process = Process()
        process.executableURL = URL(fileURLWithPath: xmllint)
        process.arguments = ["--noout", "--schema", xsd.path, file.path]
        let pipe = Pipe()
        process.standardError = pipe
        process.standardOutput = pipe
        try process.run()
        process.waitUntilExit()
        let output = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        XCTAssertEqual(process.terminationStatus, 0, "\(schema): \(output)\n\(xml.prefix(3000))")
    }

    func testCamt053ValidatesAgainstISO20022Schemas() async throws {
        let model = demoModel()
        let account = try camtAccount(model)
        for (format, schema) in [(BookingExportFormat.camt053v02, "camt.053.001.02"),
                                 (.camt053v08, "camt.053.001.08")] {
            let xml = try await camtXML(model, account: account.id, format: format)
            XCTAssertTrue(xml.contains("<MsgPgntn><PgNb>1</PgNb><LastPgInd>true</LastPgInd></MsgPgntn>"), xml)
            XCTAssertTrue(xml.contains("<Ntry>"), xml)
            try validate(xml, schema: schema)
        }
    }

    func testCamtEndDateCapsFuturePeriodsAtToday() {
        XCTAssertEqual(BookingExportBuilder.camtEndDate("2026-11-30", today: "2026-11-15"), "2026-11-15")
        XCTAssertEqual(BookingExportBuilder.camtEndDate("2026-10-31", today: "2026-11-15"), "2026-10-31")
        XCTAssertEqual(BookingExportBuilder.camtEndDate("2026-11-15", today: "2026-11-15"), "2026-11-15")
        XCTAssertNil(BookingExportBuilder.camtEndDate(nil, today: "2026-11-15"))
    }

    func testCamtRequestCarriesFormatPeriodAndSelection() {
        let created = Date(timeIntervalSince1970: 0)
        let request = BookingExportBuilder.camtRequest(
            accountID: 7, format: .camt053v02, from: "2026-01-01", to: "2026-01-31",
            bookingIDs: [9, 3], created: created)
        XCTAssertEqual(request.accountId, 7)
        XCTAssertEqual(request.dateFrom, "2026-01-01")
        XCTAssertEqual(request.dateTo, "2026-01-31")
        XCTAssertEqual(request.bookingIds, [3, 9])
        XCTAssertEqual(request.version, .v02)
        XCTAssertTrue(request.createdAt.hasPrefix("1970-01-01T"), request.createdAt)

        let all = BookingExportBuilder.camtRequest(
            accountID: 7, format: .camt053v08, from: nil, to: nil, bookingIDs: nil)
        XCTAssertNil(all.dateFrom)
        XCTAssertNil(all.dateTo)
        XCTAssertNil(all.bookingIds)
        XCTAssertEqual(all.version, .v08)
    }

    /// Marked bookings are a statement too (#483): only they are listed, their
    /// own period sets the edges.
    func testCamt053MarkedBookingsUseTheirOwnPeriod() async throws {
        let model = demoModel()
        let account = try camtAccount(model)
        // The demo data is relative to today, so a day can hold several bookings. A statement of
        // marked bookings must have no booked booking left out between its first and last day:
        // mark every booked booking of the two newest booking days, not "the first two".
        let booked = try await demoBookings(model, account: account.id).filter { !$0.isPending }
        let days = Set(booked.map(\.bookingDate)).sorted(by: >).prefix(2)
        let bookings = booked.filter { days.contains($0.bookingDate) }
        XCTAssertEqual(days.count, 2)
        let xml = try await camtXML(model, account: account.id, format: .camt053v08,
                                    bookingIDs: Set(bookings.map(\.id)))
        XCTAssertEqual(xml.components(separatedBy: "<Ntry>").count - 1, bookings.count, xml)
        for day in days { XCTAssertTrue(xml.contains("<Dt>\(day)</Dt>"), xml) }
    }

    func testCamtFilterIgnoresListFilters() {
        let model = demoModel()
        let filter = model.exportFilter(accountIDs: [1], period: .all, options: nil, ignoreListFilters: true)
        XCTAssertNil(filter.search)
        XCTAssertNil(filter.categoryId)
        XCTAssertNil(filter.merchantKey)
        XCTAssertNil(filter.checked)
        XCTAssertEqual(filter.direction, .all)
        XCTAssertEqual(filter.scope, .all)
        XCTAssertEqual(filter.accountIds, [1])
        XCTAssertEqual(filter.limit, 0)
    }

    // MARK: - CSV / XML edge cases, files


    func testEscapeDropsXMLForbiddenControlCharacters() {
        XCTAssertEqual(PrintReportBuilder.esc("a\u{0}b\u{1F}c\u{FFFE}"), "abc")
        XCTAssertEqual(PrintReportBuilder.esc("a\tb\nc\r\nd"), "a\tb\nc\r\nd")
        XCTAssertEqual(PrintReportBuilder.esc("<&>\"'"), "&lt;&amp;&gt;&quot;&#39;")
    }

    func testFreeURLNeverOverwrites() {
        let dir = URL(fileURLWithPath: "/tmp/export")
        var taken: Set<String> = ["Umsaetze.pdf", "Umsaetze-2.pdf"]
        let exists = { (url: URL) in taken.contains(url.lastPathComponent) }
        XCTAssertEqual(ExportDirectory.freeURL(in: dir, filename: "Neu.pdf", exists: exists).lastPathComponent, "Neu.pdf")
        XCTAssertEqual(ExportDirectory.freeURL(in: dir, filename: "Umsaetze.pdf", exists: exists).lastPathComponent,
                       "Umsaetze-3.pdf")
        taken = ["Liste"]
        XCTAssertEqual(ExportDirectory.freeURL(in: dir, filename: "Liste", exists: exists).lastPathComponent, "Liste-2")
    }

    func testPrintMappingIsAlwaysWhiteLabel() {
        var o = ExportOptions()
        o.showDailyBalance = false
        o.showCurrentBalance = false
        let p = o.asPrintOptions
        XCTAssertEqual(p.logo, .off)
        XCTAssertFalse(p.showDailyBalance)
        XCTAssertFalse(p.showCurrentBalance)
    }

    func testDefaultFilenameUsesAccountAndDateRange() {
        let name = BookingExportBuilder.defaultFilename(
            accounts: report().accounts, rows: rows, format: .pdf)
        XCTAssertTrue(name.hasPrefix("Umsaetze-Giro-"), name)
        XCTAssertTrue(name.contains("2025-03-01_2025-03-02"), name)
        XCTAssertTrue(name.hasSuffix(".pdf"), name)

        let camt = BookingExportBuilder.defaultFilename(
            accounts: report().accounts, rows: rows, format: .camt053v08)
        XCTAssertTrue(camt.contains("CAMT053-001-08"), camt)

        // A statement's name uses its statement period, not the booking days.
        let stated = BookingExportBuilder.defaultFilename(
            accounts: report().accounts, rows: rows, format: .camt053v08,
            rangeFrom: "2025-02-28", rangeTo: "2025-03-31")
        XCTAssertTrue(stated.contains("CAMT053-001-08-2025-02-28_2025-03-31"), stated)

        let prepared = BookingExportBuilder.prepareStatement(report())
        XCTAssertEqual(prepared.title, "Giro")
        XCTAssertEqual(prepared.periodLabel, "01.03.2025 – 02.03.2025")
    }

    func testStatementStyleUsesGermanDatesIBANAndPeriodBalances() {
        var o = ExportOptions()
        o.format = .pdf
        var prepared = BookingExportBuilder.prepareStatement(report())
        prepared.dailyBalances = [10: ["2025-03-01": 1_004_599, "2025-03-02": 1_000_000],
                                  0: ["2025-03-01": 1_004_599, "2025-03-02": 1_000_000]]
        let html = PrintReportBuilder.html(prepared, options: o.asPrintOptions, paper: .a4)
        XCTAssertTrue(o.asPrintOptions.statementStyle)
        XCTAssertFalse(html.contains("Kontoauszug"), html)
        XCTAssertTrue(html.contains("Giro"), html)
        XCTAssertTrue(html.contains("01.03.2025") || html.contains("02.03.2025"), html)
        XCTAssertTrue(html.contains("DE02 1203 0000 0000 2020 51") || html.contains("DE021203"), html)
        XCTAssertTrue(html.contains("Max Mustermann"), html)
        XCTAssertTrue(html.contains("Anfangssaldo"), html)
        XCTAssertTrue(html.contains("Endsaldo"), html)
        XCTAssertTrue(html.contains("period-balances"), html)
        XCTAssertTrue(html.contains("Erstellt am"), html) // in page footer script
        XCTAssertFalse(html.contains("Einnahmen"), html)
        XCTAssertFalse(html.contains("Ausgaben"), html)
        // Opening 01.03 = 10045,99 − 2500,00 = 7545,99
        XCTAssertTrue(html.contains("7.545,99") || html.contains("7545,99"), html)
        XCTAssertTrue(html.contains("10.000,00") || html.contains("10000,00"), html)
    }

    func testOpeningAndClosingBalanceFromDaily() {
        let open = PrintReportBuilder.openingBalance(
            rows: rows, endOfDay: ["2025-03-01": 1_004_599, "2025-03-02": 1_000_000])
        XCTAssertEqual(open?.date, "2025-03-01")
        XCTAssertEqual(open?.cents, 1_004_599 - 250_000)
        let close = PrintReportBuilder.closingBalance(
            rows: rows, endOfDay: ["2025-03-01": 1_004_599, "2025-03-02": 1_000_000])
        XCTAssertEqual(close?.date, "2025-03-02")
        XCTAssertEqual(close?.cents, 1_000_000)
    }



    func testExportOptionsRoundTripAndXmlMigration() throws {
        var o = ExportOptions()
        o.format = .camt053v02
        o.scope = .selection
        o.periodPreset = .thisYear
        o.selectedAccountIDs = [42]
        o.accountOutput = .perAccount
        o.showCategory = false
        o.showNote = true
        o.showDailyBalance = false
        let suite = testDefaultsSuite("BookingExportTests")
        let defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)
        defer { defaults.removePersistentDomain(forName: suite) }
        o.save(defaults)
        let loaded = ExportOptions.load(defaults)
        XCTAssertEqual(loaded.format, .camt053v02)
        XCTAssertEqual(loaded.scope, .selection)
        XCTAssertEqual(loaded.periodPreset, .thisYear)
        XCTAssertEqual(loaded.selectedAccountIDs, [42])
        XCTAssertEqual(loaded.accountOutput, .perAccount)
        XCTAssertFalse(loaded.showCategory)
        XCTAssertTrue(loaded.showNote)
        XCTAssertTrue(loaded.hasNonDefaultContent)

        // Legacy accountID / bulkPerAccount
        let legacyIDs = Data(#"{"format":"pdf","accountID":7,"bulkPerAccount":true}"#.utf8)
        let migratedIDs = try JSONDecoder().decode(ExportOptions.self, from: legacyIDs)
        XCTAssertEqual(migratedIDs.selectedAccountIDs, [7])
        XCTAssertEqual(migratedIDs.accountOutput, .perAccount)

        // Legacy "xml" → camt053v08
        let legacy = Data(#"{"format":"xml","scope":"filtered"}"#.utf8)
        let migrated = try JSONDecoder().decode(ExportOptions.self, from: legacy)
        XCTAssertEqual(migrated.format, .camt053v08)
        XCTAssertEqual(migrated.periodPreset, .current)
    }

    func testExportBookingsRespectAccountAndPeriod() async throws {
        let model = demoModel()
        let account = try XCTUnwrap(model.allAccounts.first { !$0.iban.isEmpty })
        let all = try await demoBookings(model)
        let loaded = try await model.loadExportPage(
            accountIDs: [account.id], period: .lastMonth, bookingIDs: nil, options: nil)
        let one = try XCTUnwrap(loaded?.bookings)
        XCTAssertTrue(one.allSatisfy { $0.accountId == account.id })
        let (from, to) = Period.previousMonth().range
        XCTAssertTrue(one.allSatisfy { $0.bookingDate >= from! && $0.bookingDate <= to! })
        XCTAssertLessThanOrEqual(one.count, all.count)
        let report = model.exportReport(bookings: one, accountIDs: [account.id], period: .lastMonth,
                                        bookingIDs: nil, options: nil)
        XCTAssertEqual(report.periodLabel, Period.previousMonth().title)
        XCTAssertEqual(report.title, account.name)
    }

    func testOpenBookingExportPrefersSelection() async throws {
        let model = demoModel()
        let ids = Array(try await demoBookings(model).prefix(2).map(\.id))
        XCTAssertEqual(ids.count, 2)
        model.selectedBookingIDs = Set(ids)
        model.selectedBookingID = ids[0]
        model.openBookingExport(selection: true)
        XCTAssertTrue(model.showExportSheet)
        XCTAssertTrue(model.exportPreferSelection)
        XCTAssertEqual(model.exportBookingIDs, Set(ids))
    }

    /// Copying holdings (depot positions, Sachwerte) follows `exportAllowed`: nothing reaches the
    /// clipboard in privacy mode or with a locked vault.
    func testHoldingsAreNotCopiedInPrivacyModeOrWithALockedVault() {
        let model = demoModel()
        defer { AppDefaults.store.removeObject(forKey: PrivacyMode.enabledKey) }
        var copied: [String] = []
        var built = 0
        func line() -> String { built += 1; return "World ETF · IE00B4L5Y983 · 800,00 €" }

        AppDefaults.store.set(true, forKey: PrivacyMode.enabledKey)
        XCTAssertFalse(model.copyHoldings(line(), to: { copied.append($0) }))
        XCTAssertTrue(copied.isEmpty, "privacy mode: nothing may reach the clipboard")
        XCTAssertEqual(built, 0, "the text is not even built")

        AppDefaults.store.set(false, forKey: PrivacyMode.enabledKey)
        XCTAssertTrue(model.copyHoldings(line(), to: { copied.append($0) }))
        XCTAssertEqual(copied, ["World ETF · IE00B4L5Y983 · 800,00 €"])

        // (the demo vault is not locked by `lock()`: drop it the way a lock does)
        model.releaseVaultState()
        XCTAssertFalse(model.isUnlocked)
        XCTAssertFalse(model.exportAllowed)
        XCTAssertFalse(model.copyHoldings(line(), to: { copied.append($0) }))
        XCTAssertEqual(copied.count, 1, "locked vault: nothing more is copied")
    }

    /// Privacy mode: no export dialog, and `exportAllowed` (checked again before the file is handed over) is false.
    func testNoExportInPrivacyMode() {
        let model = demoModel()
        defer { AppDefaults.store.removeObject(forKey: PrivacyMode.enabledKey) }
        AppDefaults.store.set(true, forKey: PrivacyMode.enabledKey)
        XCTAssertFalse(model.exportAllowed)
        model.openBookingExport()
        XCTAssertFalse(model.showExportSheet)
        model.openBookingExport(selection: true)
        XCTAssertFalse(model.showExportSheet)

        AppDefaults.store.set(false, forKey: PrivacyMode.enabledKey)
        XCTAssertTrue(model.exportAllowed)
        model.openBookingExport()
        XCTAssertTrue(model.showExportSheet)
    }

    func testPDFA4PageMediaBox() async throws {
        var report = report()
        report.generatedAt = Date()
        var o = ExportOptions()
        o.format = .pdf
        o.showDailyBalance = false
        o.showCurrentBalance = false
        let html = PrintReportBuilder.html(report, options: o.asPrintOptions, paper: .a4)
        let data = try await HTMLPDFRenderer.shared.pdf(html: html, paper: .a4)
        let doc = try XCTUnwrap(PDFDocument(data: data))
        XCTAssertGreaterThanOrEqual(doc.pageCount, 1)
        let page = try XCTUnwrap(doc.page(at: 0))
        let box = page.bounds(for: .mediaBox)
        XCTAssertEqual(box.width, 210 * 72 / 25.4, accuracy: 4)
        XCTAssertEqual(box.height, 297 * 72 / 25.4, accuracy: 4)
        XCTAssertGreaterThan(box.height, box.width)
        let text = page.string ?? ""
        XCTAssertTrue(text.contains("Giro") || text.contains("Übersicht") || text.contains("Arbeitgeber"), text)
        // Upright: title before payee. Upside-down exports reverse that order.
        if let titleAt = (text.range(of: "Giro") ?? text.range(of: "Übersicht"))?.lowerBound,
           let rowAt = text.range(of: "Arbeitgeber")?.lowerBound {
            XCTAssertLessThan(titleAt, rowAt, "PDF appears upside-down: \(text.prefix(400))")
        }
    }

    // MARK: - CSV columns Wertstellung & Bank, sidebar export (#2400)

    /// `showValueDate` / `showBank` persist like the other content toggles, stay off for
    /// options saved before #2400 and survive the best-effort restore of schema drift.
    func testExportOptionsValueDateAndBankRoundTripAndLegacyDecode() throws {
        var o = ExportOptions()
        XCTAssertFalse(o.showValueDate)
        XCTAssertFalse(o.showBank)
        o.showValueDate = true
        o.showBank = true
        let suite = testDefaultsSuite("BookingExportTests")
        let defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)
        defer { defaults.removePersistentDomain(forName: suite) }
        o.save(defaults)
        let loaded = ExportOptions.load(defaults)
        XCTAssertTrue(loaded.showValueDate)
        XCTAssertTrue(loaded.showBank)

        // options saved before #2400 decode with both columns off
        let legacy = try JSONDecoder().decode(ExportOptions.self, from: Data(#"{"format":"csv","showTags":true}"#.utf8))
        XCTAssertFalse(legacy.showValueDate)
        XCTAssertFalse(legacy.showBank)
        XCTAssertTrue(legacy.showTags)

        // schema drift (a value the Codable decode refuses) keeps them through the partial restore
        defaults.set(Data(#"{"format":5,"showValueDate":true,"showBank":true}"#.utf8), forKey: "export.options")
        let partial = ExportOptions.load(defaults)
        XCTAssertTrue(partial.showValueDate)
        XCTAssertTrue(partial.showBank)
    }

    /// `csvRequest` hands „Wertstellung“ and „Bank“ to the core's column set (#2400).
    func testCSVRequestForwardsValueDateAndBank() {
        let filter = BookingFilter(accountIds: [], categoryId: nil, includeSubcategories: false,
                                  uncategorizedOnly: false, search: nil, dateFrom: nil, dateTo: nil,
                                  limit: 0, offset: 0, scope: .all, merchantKey: nil, direction: .all,
                                  checked: nil, wholeDays: false)
        var on = ExportOptions()
        on.showValueDate = true
        on.showBank = true
        let columns = BookingExportBuilder.csvRequest(filter: filter, bookingIDs: nil, options: on).columns
        XCTAssertTrue(columns.valueDate)
        XCTAssertTrue(columns.bank)
        let off = BookingExportBuilder.csvRequest(filter: filter, bookingIDs: nil, options: ExportOptions()).columns
        XCTAssertFalse(off.valueDate)
        XCTAssertFalse(off.bank)
    }

    /// The notes checkbox sits outside „Optionen“, so only it no longer expands them;
    /// the new CSV columns do.
    func testHasNonDefaultContentIgnoresNotesDetectsCSVColumns() {
        var notes = ExportOptions()
        notes.showNote = true
        XCTAssertFalse(notes.hasNonDefaultContent)
        var valueDate = ExportOptions()
        valueDate.showValueDate = true
        XCTAssertTrue(valueDate.hasNonDefaultContent)
        var bank = ExportOptions()
        bank.showBank = true
        XCTAssertTrue(bank.hasNonDefaultContent)
        XCTAssertFalse(ExportOptions().hasNonDefaultContent)
    }

    /// `accountIDs(for:)` resolves every sidebar item the export menu offers (#2400):
    /// an account, kind and bank groups (also „Ohne Bank“), a user group with its
    /// subgroups, and „Alle Konten“ including archived accounts.
    func testAccountIDsResolveEverySidebarItem() async throws {
        let model = demoModel()

        // „Alle Konten“ covers every account, archived ones too.
        let victim = try XCTUnwrap(model.allAccounts.first { !$0.isArchived })
        model.setAccountArchived(victim, true)
        let all = Set(model.allAccounts.map(\.id))
        XCTAssertGreaterThan(all.count, 1)
        XCTAssertEqual(Set(model.accountIDs(for: .allAccounts)), all)
        XCTAssertTrue(model.accountIDs(for: .allAccounts).contains(victim.id), "an archived account is included")

        // a single (here: archived) account
        XCTAssertEqual(model.accountIDs(for: .account(victim.id)), [victim.id])

        // „Nach Kontoart“: a kind group's accounts
        let group = try XCTUnwrap(model.groups.first { !$0.accounts.isEmpty })
        XCTAssertEqual(model.accountIDs(for: .group(group.id)), group.accounts.map(\.id))

        // „Nach Bank“: a bank's accounts, also „Ohne Bank“ (empty key)
        let bank = try XCTUnwrap(model.bankGroups.first { !$0.accounts.isEmpty })
        XCTAssertEqual(model.accountIDs(for: .bank(bank.id)), bank.accounts.map(\.id))
        let created = try await model.vaultOffMain {
            try $0.createOfflineAccount(name: "Bargeld (2400)", kind: .cash, currency: "EUR", openingCents: 12_345)
        }
        let unbankedID = try XCTUnwrap(created)
        model.reloadAll()
        let unbanked = try XCTUnwrap(model.allAccounts.first { $0.id == unbankedID })
        XCTAssertTrue(model.bankGroupKey(for: unbanked).isEmpty)
        XCTAssertTrue(model.accountIDs(for: .bank("")).contains(unbankedID))

        // „Nach Gruppe“: a user group's accounts including its subgroups'
        let a = try XCTUnwrap(model.allAccounts.first { !$0.isArchived && $0.id != unbankedID })
        let b = try XCTUnwrap(model.allAccounts.first { !$0.isArchived && $0.id != a.id && $0.id != unbankedID })
        let parent = try XCTUnwrap(model.createUserGroup(name: "Export (2400)", moving: a.id))
        let sub = try XCTUnwrap(model.createUserGroup(name: "Unter (2400)", moving: b.id, parent: parent))
        XCTAssertEqual(Set(model.accountIDs(for: .userGroup(parent))), [a.id, b.id], "a subgroup's accounts belong to the parent")
        XCTAssertEqual(Set(model.accountIDs(for: .userGroup(sub))), [b.id])

        // items without accounts resolve to nothing
        XCTAssertEqual(model.accountIDs(for: .category(1)), [])
    }

    /// The sidebar's export menu follows `exportAllowed` like the list's: privacy mode
    /// and a locked vault open nothing, and a regular open clears the explicit scope.
    func testOpenBookingExportForSidebarItemRespectsPrivacyModeAndLockedVault() throws {
        let model = demoModel()
        let account = try XCTUnwrap(model.allAccounts.first { !$0.isArchived })
        defer { AppDefaults.store.removeObject(forKey: PrivacyMode.enabledKey) }

        AppDefaults.store.set(true, forKey: PrivacyMode.enabledKey)
        XCTAssertFalse(model.exportAllowed)
        model.openBookingExport(for: .account(account.id))
        XCTAssertFalse(model.showExportSheet)
        XCTAssertNil(model.exportAccountScope)

        AppDefaults.store.set(false, forKey: PrivacyMode.enabledKey)
        model.openBookingExport(for: .account(account.id))
        XCTAssertTrue(model.showExportSheet)
        XCTAssertEqual(model.exportAccountScope, [account.id])
        XCTAssertNil(model.exportBookingIDs)
        XCTAssertFalse(model.exportPreferSelection)

        // a regular open (menu, toolbar) clears the explicit scope again
        model.showExportSheet = false
        model.openBookingExport()
        XCTAssertTrue(model.showExportSheet)
        XCTAssertNil(model.exportAccountScope)

        // an item without accounts opens nothing
        model.showExportSheet = false
        model.openBookingExport(for: .category(1))
        XCTAssertFalse(model.showExportSheet)
        XCTAssertNil(model.exportAccountScope)

        // locked vault: like the booking list's export, nothing opens
        model.releaseVaultState()
        XCTAssertFalse(model.isUnlocked)
        XCTAssertFalse(model.exportAllowed)
        model.openBookingExport(for: .allAccounts)
        XCTAssertFalse(model.showExportSheet)
        XCTAssertNil(model.exportAccountScope)
    }

}
