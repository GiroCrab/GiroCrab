import SwiftUI
import GiroCrabCore

/// A web search for one ISIN, opened in the browser only on a click. The search engine learns the ISIN
/// (in the address) and what every visit tells it; the app itself requests nothing.
enum IsinSearch {
    /// nil unless `isin` has the form of an ISIN: nothing else ever goes into the address.
    static func url(isin: String) -> URL? {
        guard isin.wholeMatch(of: #/[A-Z]{2}[A-Z0-9]{9}[0-9]/#) != nil else { return nil }
        return URL(string: "https://duckduckgo.com/?q=\(isin)")
    }
}

/// Like every way a position leaves the app, off while privacy mode hides it (`exportAllowed`).
/// The title names the search engine: it says who learns the ISIN. Nothing where there is none.
struct IsinSearchButton<ButtonLabel: View>: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openURL) private var openURL
    let isin: String
    @ViewBuilder let label: () -> ButtonLabel

    var body: some View {
        if let url = IsinSearch.url(isin: isin) {
            Button { openURL(url) } label: { label() }
                .disabled(!model.exportAllowed)
        }
    }
}
