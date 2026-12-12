import SwiftUI
import GiroCrabCore

/// Public ETF profile pages, opened in the browser only on a click. The page learns the ISIN (in its
/// address) and what every visit tells it; the app itself requests nothing.
enum ETFSite: String, CaseIterable, Identifiable {
    case justETF, extraETF, finanzfluss
    var id: String { rawValue }
    var name: String {
        switch self {
        case .justETF: "justETF"
        case .extraETF: "extraETF"
        case .finanzfluss: "Finanzfluss"
        }
    }

    /// nil unless `isin` has the form of an ISIN: nothing else ever goes into the address.
    func url(isin: String) -> URL? {
        guard isin.wholeMatch(of: #/[A-Z]{2}[A-Z0-9]{9}[0-9]/#) != nil else { return nil }
        let address: String = switch self {
        case .justETF: "https://www.justetf.com/de/etf-profile.html?isin=\(isin)#uebersicht"
        case .extraETF: "https://extraetf.com/de/etf-profile/\(isin)"
        case .finanzfluss: "https://www.finanzfluss.de/informer/etf/\(isin.lowercased())/"
        }
        return URL(string: address)
    }

    /// The ISIN to look a position up with: only positions classified as ETF that have one.
    static func isin(for p: DepotPosition) -> String? {
        p.asset.classification.instrument == .etf && justETF.url(isin: p.holding.isin) != nil ? p.holding.isin : nil
    }
}

/// The menu "ETF-Informationen öffnen": one entry per site, with what opening it tells the site.
struct ETFLinkItems: View {
    @Environment(\.openURL) private var openURL
    let isin: String

    var body: some View {
        Section("Öffnet den Browser; die Website erfährt die ISIN.") {
            ForEach(ETFSite.allCases) { site in
                Button {
                    if let url = site.url(isin: isin) { openURL(url) }
                } label: {
                    Label("\(site.name) ↗", systemImage: "arrow.up.right.square")
                }
            }
        }
    }
}

/// Like every way a position leaves the app, off while privacy mode hides it (`exportAllowed`).
struct ETFLinkMenu<MenuLabel: View>: View {
    @Environment(AppModel.self) private var model
    let isin: String
    @ViewBuilder let label: () -> MenuLabel

    var body: some View {
        Menu { ETFLinkItems(isin: isin) } label: { label() }
            .disabled(!model.exportAllowed)
    }
}
