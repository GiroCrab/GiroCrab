import Foundation
import SwiftUI
import UniformTypeIdentifiers
import GiroCrabCore
#if os(macOS)
import AppKit
#endif

extension AppModel {
    // MARK: - Printing (GitHub #53) & Umsatz-Export (#53 PDF / #372 CAMT)

    /// Writes export bytes through the system save panel (iOS: share/file exporter).
    func presentExportFile(data: Data, format: BookingExportFormat, filename: String) {
        #if os(macOS)
        let panel = NSSavePanel()
        panel.canCreateDirectories = true
        panel.isExtensionHidden = false
        panel.nameFieldStringValue = filename
        panel.allowedContentTypes = [format.contentType]
        panel.directoryURL = ExportDirectory.preferred
        panel.title = String(localized: "Umsätze sichern")
        panel.prompt = String(localized: "Sichern")
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            try data.write(to: url, options: .atomic)
            ExportDirectory.remember(fileURL: url)
        } catch {
            showError(String(localized: "Export fehlgeschlagen"), error.localizedDescription)
        }
        #else
        exportFile = ExportFileDocument(data: data)
        exportContentType = format.contentType
        exportFilename = filename
        showExportExporter = true
        #endif
    }

    /// Saves one file per account into a folder the user picks (never replacing existing files).
    func presentExportFiles(_ files: [(data: Data, filename: String)], format: BookingExportFormat) {
        guard !files.isEmpty else { return }
        #if os(macOS)
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.allowsMultipleSelection = false
        panel.directoryURL = ExportDirectory.preferred
        panel.title = String(localized: "Ordner für \(files.count) Dateien wählen")
        panel.prompt = String(localized: "Sichern")
        guard panel.runModal() == .OK, let directory = panel.url else { return }
        var saved = 0
        var lastURL: URL?
        var firstName = files[0].filename
        for file in files {
            let url = ExportDirectory.freeURL(in: directory, filename: file.filename)
            do {
                try file.data.write(to: url, options: .withoutOverwriting)
                if saved == 0 { firstName = url.lastPathComponent }
                lastURL = url
                saved += 1
            } catch {
                showError(String(localized: "Export fehlgeschlagen"), error.localizedDescription)
                return
            }
        }
        if let lastURL { ExportDirectory.remember(fileURL: lastURL) }
        toast = saved == 1
            ? String(localized: "Gespeichert: \(firstName)")
            : String(localized: "\(saved) Dateien gespeichert")
        #else
        // iOS: fall back to the first file via the share sheet.
        if let first = files.first {
            presentExportFile(data: first.data, format: format, filename: first.filename)
        }
        #endif
    }

    /// Accounts of the sidebar selection (empty = all) – which accounts the export sheet ticks.
    /// Of an opened account group only that account.
    var exportScopeAccountIDs: [Int64] { currentFilter.openedAccount.map { [$0] } ?? selectionAccountIDs }

    /// Everything the list shows (account, period, search, scope, status) without the list
    /// limit, off the main thread (the list pass enriches every row); rows and their KPI shares
    /// come from one vault. The report keeps the filter, so printing reads the same bookings.
    /// `nil` when the vault was locked or swapped meanwhile or on an error, which is shown.
    func loadPrintSource() async -> PrintReport? {
        // Title and notes name the shown selection, `currentFilter` reads the chosen one: the same once its load is
        // through. A load that is still set after its end is not waited for again.
        var awaited: Task<Void, Never>?
        while let load = selectionLoadTask, load != awaited {
            await load.value
            awaited = load
        }
        guard !Task.isCancelled else { return nil } // the sheet was closed meanwhile
        do {
            let filter = currentFilter
            var report = exportReport(bookings: [], accountIDs: nil, period: .current, bookingIDs: nil, options: nil)
            guard let loaded = try await vaultOffMain({ try Self.printRows($0, filter: filter) }) else {
                return nil
            }
            let (rows, kpi) = loaded
            report.rows = rows.map { PrintRow($0, kpi: kpi[$0.id]) }
            report.filter = filter
            return report
        } catch is CancellationError {
            return nil
        } catch {
            showError(String(localized: "Drucken nicht möglich"), error.localizedDescription)
            return nil
        }
    }

    /// The printout or PDF report the core writes for `request`, off the main thread
    /// (`list_transactions` enriches every row); `nil` when the vault was locked or swapped.
    func loadPrintReport(_ request: BookingPrintRequest) async throws -> BookingPrintReport? {
        try await vaultOffMain { try $0.printBookingReport(request: request) }
    }

    /// The core request for an Umsatzliste PDF (#3066): the export's filter, the marked bookings,
    /// the statement options on A4 and no logo.
    func exportPDFRequest(accountIDs: [Int64], period: ExportPeriodPreset, bookingIDs: Set<Int64>?,
                          options: ExportOptions, generatedAt: Date = Date()) -> BookingPrintRequest {
        let filter = exportFilter(accountIDs: accountIDs, period: period, options: options)
        return PrintReportBuilder.request(
            filter: filter, bookingIDs: bookingIDs.map { Array($0).sorted() }, options: options.asPrintOptions,
            paper: .a4, format: PrintReportBuilder.format(), title: exportedAccountName(accountIDs) ?? title,
            periodLabel: exportPeriodLabel(period, bookingIDs: bookingIDs, options: options),
            filterNotes: listFilterNotes(account: false, accountIDs: accountIDs), logoURL: nil, generatedAt: generatedAt)
    }

    /// The list's bookings without the limit, with their KPI shares, from `vault`.
    nonisolated private static func printRows(_ vault: Vault, filter: BookingFilter) throws
    -> ([Booking], [Int64: BookingKpiShare]) {
        var filter = filter
        filter.limit = 0
        let rows = try vault.listTransactions(filter: filter).transactions
        return (rows, try kpiShares(vault, rows.map(\.id), filter: filter))
    }

    /// What each booking adds to the income / expense tiles (`booking_kpi_shares`, ADR 0003:
    /// the role of its category decides, not the sign of the amount), by id. When `filter` is
    /// given, split parts are narrowed by the same category/scope filter as the printed rows.
    nonisolated private static func kpiShares(
        _ vault: Vault, _ ids: [Int64], filter: BookingFilter? = nil
    ) throws -> [Int64: BookingKpiShare] {
        let shares = if let filter {
            try vault.bookingKpiSharesForFilter(ids: ids, filter: filter)
        } else {
            try vault.bookingKpiShares(ids: ids)
        }
        return Dictionary(shares.map { ($0.bookingId, $0) },
                          uniquingKeysWith: { _, last in last })
    }

    /// The same off the main thread; `nil` when the vault was locked or swapped meanwhile.
    func loadKpiShares(_ ids: [Int64]) async throws -> [Int64: BookingKpiShare]? {
        try await vaultOffMain { try Self.kpiShares($0, ids) }
    }

    /// Vault filter for an export: the list's filter with the sheet's accounts and period.
    /// `ignoreListFilters` (CAMT.053) drops search, category, direction, tags, merchant,
    /// amount and review status, so the closing balance matches the bank's.
    func exportFilter(accountIDs: [Int64]?, period: ExportPeriodPreset, options: ExportOptions?,
                      ignoreListFilters: Bool = false) -> BookingFilter {
        var filter = currentFilter
        filter.limit = 0
        filter.offset = 0
        // An opened account group alone is what the list shows; other accounts chosen in the sheet replace it.
        if let accountIDs, !accountIDs.isEmpty, ignoreListFilters || accountIDs != filter.openedAccount.map({ [$0] }) {
            filter.accountIds = accountIDs
            filter.openedAccount = nil
            // Directly chosen accounts are included. Keep hidden owners out of indirect loan matches (#3485).
            if sidebarSelection == .allAccounts { filter.excludeArchivedAccounts = !showArchivedAccounts }
        }
        if ignoreListFilters {
            filter.categoryId = nil
            filter.categoryIds = []
            filter.openedIn = nil
            filter.includeSubcategories = true
            filter.uncategorizedOnly = false
            filter.search = nil
            filter.scope = .all
            filter.merchantKey = nil
            filter.direction = .all
            filter.checked = nil
            filter.tagIds = []
            filter.untaggedOnly = false
            filter.side = nil // of an opened group
            filter.openedAccount = nil
            filter.amountMinCents = nil
            filter.amountMaxCents = nil
        }
        let salary = salaryCycle?.lastDate
        if let range = period.range(customFrom: options?.customFrom ?? "", customTo: options?.customTo ?? "",
                                    salaryFrom: salary) {
            // `.all` → open range; `.current` returns nil and keeps the list's dates.
            filter.dateFrom = range.0
            filter.dateTo = range.1
        }
        return filter
    }

    /// Bookings for an export, read off the main thread (`list_transactions` enriches every
    /// row), with their KPI shares from the same vault. `nil` when the vault was locked or
    /// swapped meanwhile.
    /// `withBalances`: also the balance after each booking (#577, CSV „Saldo“ column),
    /// only for a selection of accounts, as in the list.
    /// `withKpi`: the shares (a second core pass); a mere count needs none.
    func loadExportPage(accountIDs: [Int64]?, period: ExportPeriodPreset, bookingIDs: Set<Int64>?,
                        options: ExportOptions?, ignoreListFilters: Bool = false, withBalances: Bool = false,
                        withKpi: Bool = true) async throws
    -> (bookings: [Booking], balances: [Int64: Int64], kpi: [Int64: BookingKpiShare])? {
        var filter = exportFilter(accountIDs: accountIDs, period: period, options: options,
                                  ignoreListFilters: ignoreListFilters)
        filter.withBalances = withBalances && selectionHasBalances
        guard let loaded = try await vaultOffMain({ vault -> ([Booking], [Int64: Int64], [Int64: BookingKpiShare]) in
            let page = try vault.listTransactions(filter: filter)
            var rows = page.transactions
            if let bookingIDs { rows = rows.filter { bookingIDs.contains($0.id) } }
            var kpi: [Int64: BookingKpiShare] = [:]
            if withKpi { kpi = try Self.kpiShares(vault, rows.map(\.id), filter: filter) }
            let balances = Dictionary(uniqueKeysWithValues: page.runningBalances.map { ($0.bookingId, $0.balanceCents) })
            return (rows, balances, kpi)
        }) else {
            return nil
        }
        return loaded
    }

    /// Report for already loaded bookings (cheap: no vault access).
    /// `kpi`: the KPI share of each booking; without it the totals are zero.
    func exportReport(bookings: [Booking], accountIDs: [Int64]?, period: ExportPeriodPreset,
                      bookingIDs: Set<Int64>?, options: ExportOptions?, kpi: [Int64: BookingKpiShare] = [:]) -> PrintReport {
        PrintReport(title: exportedAccountName(accountIDs) ?? title,
                    periodLabel: exportPeriodLabel(period, bookingIDs: bookingIDs, options: options),
                    rows: bookings.map { PrintRow($0, kpi: kpi[$0.id]) }, filterNotes: listFilterNotes(account: accountIDs == nil, accountIDs: accountIDs))
    }

    /// The one exported account's name: the report's title in place of the sidebar selection's.
    private func exportedAccountName(_ accountIDs: [Int64]?) -> String? {
        guard let accountIDs, accountIDs.count == 1 else { return nil }
        return allAccounts.first { $0.id == accountIDs[0] }?.name
    }

    /// The list's own income/expense filter, the opened groups and the tag filter (#228), named in the report header.
    /// `account`: also an opened account; without it the title names the account, or the sheet chose others.
    private func listFilterNotes(account: Bool, accountIDs: [Int64]?) -> [String] {
        var notes: [String] = []
        switch directionFilter {
        case .all: break
        case .income: notes = [PrintDirection.income.title]
        case .expense: notes = [PrintDirection.expenses.title]
        }
        if listsOpenedGroup { // before the names, as the core prints it
            let side = (grouping.place.side == .income ? PrintDirection.income : .expenses).title
            if !notes.contains(side) { notes.append(side) }
        }
        // the title may name only how many
        if let names = pickedCategoryNames, let count = shownSelection?.categoryIDs.count {
            notes.append(String(localized: "\(count) Kategorien: \(names)"))
        }
        if listsOpenedGroup {
            notes += grouping.path.filter { account || $0.dimension != .account }.map(title)
        }
        // a single account in the title took the place of the tag
        if case .tag = shownSelection, exportedAccountName(accountIDs) != nil { notes.append(String(localized: "Tags: \(title)")) }
        if let note = tagFilterNote { notes.append(note) }
        return notes
    }

    private func exportPeriodLabel(_ period: ExportPeriodPreset, bookingIDs: Set<Int64>?,
                                   options: ExportOptions?) -> String {
        if bookingIDs != nil { return String(localized: "Auswahl") }
        // „Neue Umsätze“ ignores the period
        if period == .current { return sidebarSelection == .newBookings ? Period.all.title : periodTitle }
        if period == .custom, let o = options, !o.customFrom.isEmpty {
            return "\(PrintReportBuilder.statementDate(o.customFrom)) – \(PrintReportBuilder.statementDate(o.customTo))"
        }
        if period == .sinceSalary, let c = salaryCycle {
            return String(localized: "Seit Gehalt am \(PrintReportBuilder.statementDate(c.lastDate))")
        }
        return period.title
    }
}
