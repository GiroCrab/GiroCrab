import Foundation
import GiroCrabCore

// MARK: - Print report (GitHub #53, part 2)
//
// Model of the print dialog. The sheet collects the options and the selected
// bookings; the core writes the report HTML (`Vault.printBookingReport`, #3066),
// printed through WebKit (macOS) / UIKit print formatters (iOS).

/// Which bookings to print by direction of the amount.
enum PrintDirection: String, CaseIterable, Identifiable, Codable {
    case all, income, expenses
    var id: String { rawValue }

    var title: String {
        switch self {
        case .all: return String(localized: "Einnahmen und Ausgaben")
        case .income: return String(localized: "Nur Einnahmen")
        case .expenses: return String(localized: "Nur Ausgaben")
        }
    }

    func includes(_ amountCents: Int64) -> Bool {
        switch self {
        case .all: return true
        case .income: return amountCents > 0
        case .expenses: return amountCents < 0
        }
    }
}

/// Where the GiroCrab logo appears on the printout.
enum PrintLogo: String, CaseIterable, Identifiable, Codable {
    case off, header, watermark
    var id: String { rawValue }

    var title: String {
        switch self {
        case .off: return String(localized: "Kein Logo")
        case .header: return String(localized: "In der Kopfzeile")
        case .watermark: return String(localized: "Als Wasserzeichen")
        }
    }
}

/// User choices of the print dialog; remembered across launches.
struct PrintOptions: Codable, Equatable {
    var showCategory = true
    var showNote = true
    var showTotals = true
    var groupByAccount = false
    var showCurrentBalance = true
    var showDailyBalance = false
    var firstLineOnly = false
    var direction: PrintDirection = .all
    var newestFirst = true
    var logo: PrintLogo = .header
    /// Kontoauszug-Export: German dates/amounts, IBAN in the header (not persisted for print).
    var statementStyle = false
    /// Statement-only option, not persisted in print preferences.
    var hidePeriodBalances = false

    private static let key = "print.options"

    init() {}

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let d = PrintOptions.defaults
        showCategory = try c.decodeIfPresent(Bool.self, forKey: .showCategory) ?? d.showCategory
        showNote = try c.decodeIfPresent(Bool.self, forKey: .showNote) ?? d.showNote
        showTotals = try c.decodeIfPresent(Bool.self, forKey: .showTotals) ?? d.showTotals
        groupByAccount = try c.decodeIfPresent(Bool.self, forKey: .groupByAccount) ?? d.groupByAccount
        showCurrentBalance = try c.decodeIfPresent(Bool.self, forKey: .showCurrentBalance) ?? d.showCurrentBalance
        showDailyBalance = try c.decodeIfPresent(Bool.self, forKey: .showDailyBalance) ?? d.showDailyBalance
        firstLineOnly = try c.decodeIfPresent(Bool.self, forKey: .firstLineOnly) ?? d.firstLineOnly
        direction = try c.decodeIfPresent(PrintDirection.self, forKey: .direction) ?? d.direction
        newestFirst = try c.decodeIfPresent(Bool.self, forKey: .newestFirst) ?? d.newestFirst
        logo = try c.decodeIfPresent(PrintLogo.self, forKey: .logo) ?? d.logo
        // statementStyle is export-only; never restore from print prefs
        statementStyle = false
    }

    private enum CodingKeys: String, CodingKey {
        case showCategory, showNote, showTotals, groupByAccount, showCurrentBalance
        case showDailyBalance, firstLineOnly, direction, newestFirst, logo
    }

    private static let defaults = PrintOptions()

    static func load(_ defaults: UserDefaults = AppDefaults.store) -> PrintOptions {
        guard let data = defaults.data(forKey: key),
              let o = try? JSONDecoder().decode(PrintOptions.self, from: data) else { return PrintOptions() }
        return o
    }

    func save(_ defaults: UserDefaults = AppDefaults.store) {
        if let data = try? JSONEncoder().encode(self) { defaults.set(data, forKey: Self.key) }
    }
}

/// One part of a split booking as the printout lists it (#1662).
struct PrintSplitPart: Equatable {
    let category: String
    let amountCents: Int64
    let note: String

    init(category: String = "", amountCents: Int64, note: String = "") {
        self.category = category
        self.amountCents = amountCents
        self.note = note
    }

    init(_ p: BookingPart) {
        self.category = p.categoryPath.isEmpty ? p.categoryName : p.categoryPath
        self.amountCents = p.amountCents
        self.note = p.note
    }
}

/// One booking as the printout needs it (decoupled from the UniFFI record).
struct PrintRow: Identifiable, Equatable {
    let id: Int64
    let accountId: Int64
    let accountName: String
    let date: String
    let amountCents: Int64
    let currency: String
    let counterparty: String
    let purpose: String
    let category: String
    let note: String
    /// CSV only: counterparty IBAN and tag names.
    let counterpartyIban: String
    let tagNames: [String]
    /// What the booking adds to the income / expense tiles, by the core's classification
    /// (ADR 0003: the role of the category decides, never the sign of `amountCents`);
    /// `expenseCents` is negative for spending and positive for a refund.
    let incomeCents: Int64
    let expenseCents: Int64
    /// Filtered share of a split booking when a category or scope filter narrows it (#1662);
    /// `nil` for whole bookings and unfiltered splits.
    let shownCents: Int64?
    /// Split parts in their stored order (#1662); empty for ordinary bookings.
    let parts: [PrintSplitPart]

    /// Amount counted and printed for this row: the filtered share when narrowed,
    /// otherwise the booking's full amount.
    var displayAmountCents: Int64 { shownCents ?? amountCents }

    init(id: Int64, accountId: Int64, accountName: String, date: String, amountCents: Int64,
         currency: String = "EUR", counterparty: String, purpose: String, category: String = "", note: String = "",
         counterpartyIban: String = "", tagNames: [String] = [],
         incomeCents: Int64 = 0, expenseCents: Int64 = 0,
         shownCents: Int64? = nil, parts: [PrintSplitPart] = []) {
        self.id = id; self.accountId = accountId; self.accountName = accountName; self.date = date
        self.amountCents = amountCents; self.currency = currency; self.counterparty = counterparty
        self.purpose = purpose; self.category = category; self.note = note
        self.counterpartyIban = counterpartyIban; self.tagNames = tagNames
        self.incomeCents = incomeCents; self.expenseCents = expenseCents
        self.shownCents = shownCents; self.parts = parts
    }

    /// `kpi`: the booking's `BookingKpiShare` from the core (`Vault.bookingKpiShares`).
    init(_ b: Booking, kpi: BookingKpiShare?) {
        self.init(b, incomeCents: kpi?.incomeCents ?? 0, expenseCents: kpi?.expenseCents ?? 0)
    }

    private init(_ b: Booking, incomeCents: Int64, expenseCents: Int64) {
        let name = b.merchant.name.isEmpty ? b.counterparty : b.merchant.name
        self.init(id: b.id, accountId: b.accountId, accountName: b.accountName, date: b.bookingDate,
                  amountCents: b.amountCents, currency: b.currency, counterparty: name,
                  purpose: b.cleanPurpose.isEmpty ? b.purpose : b.cleanPurpose,
                  category: b.categoryPath, note: b.note, counterpartyIban: b.counterpartyIban,
                  tagNames: b.tags.map(\.name), incomeCents: incomeCents, expenseCents: expenseCents,
                  shownCents: b.shownCents, parts: b.parts.map(PrintSplitPart.init))
    }
}

/// Account header data (name, owner, IBAN, current balance).
/// The bookings of the print dialog with what the printout's header says about them.
struct PrintReport {
    /// Sidebar selection, e.g. "Girokonto" or "Übersicht".
    var title: String
    /// Period label, e.g. "Letzter Monat" or "15.03.2025 – 30.06.2025".
    var periodLabel: String
    /// Selected bookings (any order; `PrintReportBuilder.rows` filters and sorts).
    var rows: [PrintRow]
    /// Active list filters to name in the header (e.g. "Nur Ausgaben").
    var filterNotes: [String] = []
    /// The filter the rows were loaded with; the core reads the printed bookings with it.
    var filter: BookingFilter?

    /// A single focused booking is not a multi-selection. Decide before intersecting
    /// so missing bookings never broaden a multi-selection to the whole list (#3146).
    func initialSelection(markedIDs: Set<Int64>) -> Set<Int64> {
        let ids = rows.lazy.map(\.id)
        return markedIDs.count > 1 ? markedIDs.intersection(ids) : Set(ids)
    }

    /// The core request for printing the bookings `bookingIDs` of this report (#3066).
    /// `nil` without the filter the rows came from.
    func request(bookingIDs: [Int64], options: PrintOptions, paper: PrintReportBuilder.Paper,
                 logoURL: String?, generatedAt: Date,
                 format: PrintReportFormat = PrintReportBuilder.format()) -> BookingPrintRequest? {
        guard let filter else { return nil }
        return PrintReportBuilder.request(
            filter: filter, bookingIDs: bookingIDs, options: options, paper: paper, format: format,
            title: title, periodLabel: periodLabel, filterNotes: filterNotes,
            logoURL: options.logo == .off ? nil : logoURL, generatedAt: generatedAt)
    }
}

enum PrintReportBuilder {
    /// Rows after the direction filter, in print order.
    static func rows(_ rows: [PrintRow], options: PrintOptions) -> [PrintRow] {
        rows.filter { options.direction.includes($0.displayAmountCents) }
            .sorted { a, b in
                if a.date != b.date { return options.newestFirst ? a.date > b.date : a.date < b.date }
                return options.newestFirst ? a.id > b.id : a.id < b.id
            }
    }

    struct Totals: Equatable {
        var incomeCents: Int64 = 0
        var expenseCents: Int64 = 0
        /// The movement of the account: the sum of the amounts, whatever their classification.
        var netCents: Int64 = 0
    }

    /// ISO code of a row's currency; an empty one means EUR.
    static func code(_ r: PrintRow) -> String { r.currency.isEmpty ? "EUR" : r.currency }

    /// Currency of the totals, as in the printout (#3098): EUR when a row is in EUR, else the
    /// first code alphabetically; never the first row's, which changes with the sort order.
    static func totalsCurrency(_ rows: [PrintRow]) -> String {
        let codes = Set(rows.map(code))
        return codes.contains("EUR") ? "EUR" : codes.min() ?? "EUR"
    }

    /// Income and expenses in `currency` only (#569), from the KPI share the core gives each row.
    static func totals(_ rows: [PrintRow], currency: String) -> Totals {
        var t = Totals()
        for r in rows where Self.code(r) == currency {
            t.incomeCents += r.incomeCents
            t.expenseCents += r.expenseCents
            t.netCents += r.displayAmountCents
        }
        return t
    }

    /// The currencies of `rows` other than `primary` (#569), by code, with the sum of their
    /// amounts (like the „Summe“ line of the primary currency); a currency summing to zero is
    /// left out.
    static func extraCurrencies(_ rows: [PrintRow], primary: String) -> [(currency: String, netCents: Int64)] {
        var nets: [String: Int64] = [:]
        for r in rows where Self.code(r) != primary {
            nets[Self.code(r), default: 0] += r.displayAmountCents
        }
        return nets.filter { $0.value != 0 }
            .map { (currency: $0.key, netCents: $0.value) }
            .sorted { $0.currency < $1.currency }
    }

    /// Fixed German day for export PDFs (independent of system locale).
    static func statementDate(_ iso: String) -> String {
        guard let d = DateText.date(iso) else { return iso }
        let f = DateFormatter()
        f.locale = Locale(identifier: "de_DE")
        f.dateFormat = "dd.MM.yyyy"
        return f.string(from: d)
    }

    /// Paper size in millimetres (portrait); the paginator lays out pages of this size.
    struct Paper: Equatable {
        var widthMM: Double
        var heightMM: Double
        static let a4 = Paper(widthMM: 210, heightMM: 297)

        /// "A4 · Hochformat", or the size in mm for other papers.
        var label: String {
            let short = min(widthMM, heightMM), long = max(widthMM, heightMM)
            let known: [(String, Double, Double)] = [("A4", 210, 297), ("A5", 148, 210), ("A3", 297, 420),
                                                     ("US Letter", 215.9, 279.4), ("US Legal", 215.9, 355.6)]
            let name = known.first { abs($0.1 - short) < 1.5 && abs($0.2 - long) < 1.5 }?.0
                ?? "\(Int(short.rounded())) × \(Int(long.rounded())) mm"
            let orientation = widthMM > heightMM ? String(localized: "Querformat") : String(localized: "Hochformat")
            return "\(name) · \(orientation)"
        }

        var core: PrintReportPaper { PrintReportPaper(widthMm: widthMM, heightMm: heightMM) }
    }

    /// How `locale` writes amounts and days, for the core's report (#3066): the separators and
    /// the place of the currency symbol of a EUR amount, the day pattern `Money.format` and
    /// `DateText.medium` use. The core writes Gregorian days with Latin digits, so the pattern
    /// is the region's in the Gregorian calendar (no era, no Buddhist or Persian year).
    static func format(locale: Locale = .autoupdatingCurrent) -> PrintReportFormat {
        let f = NumberFormatter()
        f.numberStyle = .currency
        f.locale = locale
        f.currencyCode = "EUR"
        let symbol = f.currencySymbol ?? "€"
        let prefix = f.positivePrefix ?? "", suffix = f.positiveSuffix ?? ""
        let symbolBefore = prefix.contains(symbol)
        let separator = symbolBefore
            ? prefix.replacingOccurrences(of: symbol, with: "")
            : suffix.replacingOccurrences(of: symbol, with: "")
        var gregorian = Locale.Components(locale: locale)
        gregorian.calendar = .gregorian
        let d = DateFormatter()
        d.locale = Locale(components: gregorian)
        d.setLocalizedDateFormatFromTemplate("ddMMyyyy")
        return PrintReportFormat(
            decimalSeparator: f.currencyDecimalSeparator ?? ",",
            groupingSeparator: f.currencyGroupingSeparator ?? ".",
            symbolBefore: symbolBefore, symbolSeparator: separator,
            datePattern: d.dateFormat.flatMap(corePattern) ?? "dd.MM.yyyy",
            language: locale.language.languageCode?.identifier ?? "de")
    }

    /// An ICU day pattern in what the core's day format reads: the tokens `dd`, `MM` and
    /// `yyyy` and plain text, quoted text unquoted ("dd.MM.yyyy 'г'." → "dd.MM.yyyy г.").
    /// nil when the pattern needs more (an era, a month name, a two-digit year).
    static func corePattern(_ icu: String) -> String? {
        var out = "", quoted = false
        var rest = Substring(icu)
        while let c = rest.first {
            if c == "'" {
                // '' is a quote mark, inside quoted text as outside
                if rest.dropFirst().first == "'" {
                    out.append("'")
                    rest = rest.dropFirst(2)
                } else {
                    quoted.toggle()
                    rest = rest.dropFirst()
                }
                continue
            }
            guard !quoted, c.isASCII, c.isLetter else {
                out.append(c)
                rest = rest.dropFirst()
                continue
            }
            let run = rest.prefix { $0 == c }
            switch (c, run.count) {
            case ("y", 1), ("y", 4): out += "yyyy"
            case ("M", 2): out += "MM"
            case ("d", 2): out += "dd"
            default: return nil
            }
            rest = rest.dropFirst(run.count)
        }
        return out
    }

    /// The core request for a printout or PDF report (#3066). `generatedAt` gives the day and,
    /// formatted for the user, the time of "Erstellt am … um … Uhr".
    static func request(filter: BookingFilter, bookingIDs: [Int64]?, options: PrintOptions, paper: Paper,
                        format: PrintReportFormat, title: String, periodLabel: String, filterNotes: [String],
                        logoURL: String?, generatedAt: Date) -> BookingPrintRequest {
        BookingPrintRequest(
            filter: filter, bookingIds: bookingIDs, options: options.core, paper: paper.core, format: format,
            title: title, periodLabel: periodLabel, filterNotes: filterNotes,
            generatedDate: DateText.iso(generatedAt),
            generatedTime: generatedAt.formatted(date: .omitted, time: .shortened),
            logoUrl: logoURL)
    }
}

extension PrintOptions {
    /// The core's options for these choices (#3066).
    var core: PrintReportOptions {
        let direction: PrintReportDirection = switch self.direction {
        case .all: .all
        case .income: .income
        case .expenses: .expenses
        }
        let logo: PrintReportLogo = switch self.logo {
        case .off: .off
        case .header: .header
        case .watermark: .watermark
        }
        return PrintReportOptions(
            showCategory: showCategory, showNote: showNote, showTotals: showTotals, groupByAccount: groupByAccount,
            showCurrentBalance: showCurrentBalance, showDailyBalance: showDailyBalance, firstLineOnly: firstLineOnly,
            direction: direction, newestFirst: newestFirst, logo: logo, statementStyle: statementStyle,
            hidePeriodBalances: hidePeriodBalances)
    }
}
