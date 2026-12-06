import SwiftUI
import GiroCrabCore

/// The tile in front of a securities position (`docs/LOGOS_UI.md`): the logo of its ETF issuer or
/// company when Einstellungen › Darstellung › Logos is on and the core knows the domain, else the
/// symbol of its class, so rows keep their grid while a logo is still loading. With logos off
/// (no provider, or „Logos in der Depotansicht“ off) there is no tile at all: a plain table.
struct PositionLogoIcon: View {
    @Environment(AppModel.self) private var model
    @Environment(\.textScale) private var textScale
    let position: DepotPosition
    var size: CGFloat = 30

    var body: some View {
        if model.positionLogos {
            let symbol = PositionLogoIcon.symbol(for: position.asset.classification)
            Group {
                if let domain = PositionLogoDomain.domain(for: position, enabled: true) {
                    InstitutionLogoIcon(domain: domain, size: size) { AssetSymbolTile(symbol: symbol, size: size * textScale) }
                } else {
                    AssetSymbolTile(symbol: symbol, size: size * textScale)
                }
            }
            // like the name next to it: hidden when labels are requested
            .sensitive(.labels)
            .accessibilityHidden(true)
        }
    }

    static func symbol(for classification: AssetClassification) -> String {
        if classification.isTangible { return "cube.fill" }
        switch (classification.instrument, classification.assetClass) {
        case (.etf, _), (.fund, _): return "chart.line.uptrend.xyaxis"
        case (_, .crypto): return "bitcoinsign.circle"
        case (_, .bond): return "percent"
        case (_, .equity): return "chart.bar.fill"
        default: return "chart.pie.fill"
        }
    }
}

/// Domain per position, asked of the core once: the lookup scans the merchant table and a
/// depot redraws its rows often. Nothing is asked while logos are off or for an item the user
/// named himself.
@MainActor
enum PositionLogoDomain {
    private static var known: [String: String?] = [:]

    static func domain(for position: DepotPosition, enabled: Bool) -> String? {
        guard enabled, !position.isOwnItem else { return nil }
        let h = position.holding
        let key = "\(h.isin)|\(h.wkn)|\(h.name)"
        if let hit = known[key] { return hit }
        let domain = securityLogoDomain(isin: h.isin, wkn: h.wkn, name: h.name)
        known[key] = .some(domain)
        return domain
    }
}
