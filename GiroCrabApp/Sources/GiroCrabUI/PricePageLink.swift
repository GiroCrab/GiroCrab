import SwiftUI
import GiroCrabCore

/// Pages of the price portal, opened in the browser only on a click. The app itself requests nothing; the portal
/// learns the ticker symbol (in the address) and what every visit tells it, never an amount.
enum PricePageLink {
    /// The daily prices as text, to copy or save for „Kurse importieren“.
    static func dailyPrices(symbol: String, years: Int) -> URL? {
        path(symbol).flatMap { URL(string: "https://query1.finance.yahoo.com/v8/finance/chart/\($0)?range=\(years)y&interval=1d") }
    }

    /// The shortest range of the portal that covers a position known since `start` (`YYYY-MM-DD`); one year if that is
    /// unknown. At most 30 years: for the whole history (`range=max`) the portal answers with one price per month.
    static func years(since start: String?, today: Date = Date()) -> Int {
        guard let start, let day = DateText.parseISODay(start) else { return 1 }
        let calendar = Calendar(identifier: .gregorian), today = calendar.startOfDay(for: today)
        return [1, 2, 5, 10].first { calendar.date(byAdding: .year, value: -$0, to: today).map { $0 <= day } ?? false } ?? mostYears
    }

    static let mostYears = 30

    /// The portal's symbol of a coin in euros. Only for the tickers that stand for one coin there (the core's
    /// `crypto_ticker`): with others the page may be of another coin.
    static func symbol(coin key: String) -> String? {
        let ticker = key.dropFirst("crypto:".count)
        return ["BTC", "ETH", "SOL", "ADA", "XRP", "LTC", "DOGE"].contains(ticker) ? "\(ticker)-EUR" : nil
    }

    /// The page of the security itself.
    static func security(symbol: String) -> URL? {
        path(symbol).flatMap { URL(string: "https://finance.yahoo.com/quote/\($0)/") }
    }

    /// nil for a symbol of another form, so nothing else ever gets into an address.
    private static func path(_ symbol: String) -> String? {
        guard symbol.wholeMatch(of: #/[A-Z0-9^][A-Z0-9._\-^=]{0,19}/#) != nil else { return nil }
        return symbol.addingPercentEncoding(withAllowedCharacters: .alphanumerics.union(.init(charactersIn: ".-_")))
    }
}

/// How far back the price page goes: as far as the position is known, or the most the portal offers. Not stored.
struct PricePageRange {
    /// The first day a depot or trade knows the position (`YYYY-MM-DD`); nil: unknown.
    let start: String?
    let fitting: Int
    var most = false

    init(start: String?, today: Date = Date()) {
        self.start = start
        fitting = PricePageLink.years(since: start, today: today)
    }

    var years: Int { most ? PricePageLink.mostYears : fitting }
    var offersChoice: Bool { fitting < PricePageLink.mostYears }

    var fittingTitle: LocalizedStringKey {
        if start == nil { return "1 Jahr" }
        return fitting == 1 ? "Passend zur Haltedauer (1 Jahr)" : "Passend zur Haltedauer (\(fitting.formatted()) Jahre)"
    }
}

/// „Bei Yahoo Finance öffnen“ in the context menu of a position; nothing where no ticker symbol is stored.
/// Like every way a position leaves the app, off while privacy mode hides it (`exportAllowed`).
struct SecurityPageMenuItem: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openURL) private var openURL
    let position: DepotPosition

    var body: some View {
        if let url = Self.url(position, model: model) {
            Button("Bei Yahoo Finance öffnen", systemImage: "safari") { openURL(url) }
                .disabled(!model.exportAllowed)
                .help("Öffnet die Seite im Browser. Der Anbieter sieht das Tickersymbol, keine Beträge.")
        }
    }

    static func url(_ p: DepotPosition, model: AppModel) -> URL? {
        // the core gives a coin without an ISIN the key `crypto:BTC`
        let key = p.holding.isin.isEmpty ? p.asset.classification.securityKey ?? "" : p.holding.isin
        return model.ticker(for: key).flatMap(PricePageLink.security)
    }
}
