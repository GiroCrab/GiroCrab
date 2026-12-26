import SwiftUI
import GiroCrabCore

/// 36×36 squircle signet for a merchant (corner 22 % of the side: 7 pt at 32 pt, Golden Gate):
///  Tier 2 – cached favicon (only if the user enabled online logos),
///  Tier 1 – monogram in a subtle brand colour,
///  Tier 3 – category SF Symbol for unknown merchants.
struct MerchantSignet: View {
    @Environment(AppModel.self) private var model
    let merchant: MerchantInfo
    var categorySymbol: String = ""
    @Environment(\.textScale) private var textScale
    @Environment(\.onSelectedBookingRow) private var onSelection
    @Environment(\.onPendingRow) private var onPendingRow
    @Environment(\.listSelectionPalette) private var palette
    var size: CGFloat = 36
    var showNewDot = false

    /// Only for logos that arrive after the first frame; a logo already in the
    /// model's cache is drawn right away (a row built while scrolling would
    /// otherwise show its monogram for one frame and lay out twice).
    /// Keyed by `logoKey`: in the booking stream a row is reused for another booking (positional
    /// identity), so a logo loaded for the previous merchant must not show for the next one.
    @State private var loadedLogo: (key: String, image: Image, pixels: Int)?

    private var logoKey: String {
        merchant.domainCandidates.joined(separator: "|") + merchant.domain + model.logoProvider + "\(model.logoVersion)"
    }

    /// A logo names the counterparty if it belongs to a person, or if it was set by hand for a
    /// merchant that is not a known brand (own merchants have `known = false`, #2127).
    static func logoIsPersonal(isPerson: Bool, known: Bool, domainSource: String) -> Bool {
        isPerson || (!known && domainSource == "override")
    }

    /// Only drawn glyphs and initials need a new contrast pair. Bitmap logos have their own opaque tile.
    private var brandInk: Color {
        onSelection ? palette.readable(hex: merchant.colorHex) : Color.readable(hex: merchant.colorHex)
    }

    private func tile(_ share: Double) -> RowTint {
        RowTint(onSelection ? palette.tagFill : Color(hex: merchant.colorHex).opacity(share), pending: PendingRow.tile)
    }

    var body: some View {
        let size = self.size * textScale   // grows with the text size (#343)
        // A logo loaded before "Aus" was picked must vanish at once, not after the task reran (#422).
        let key = logoKey
        let loaded = loadedLogo.flatMap { $0.key == key ? (image: $0.image, pixels: $0.pixels) : nil }
        let logo = model.cachedLogo(for: merchant) ?? (model.onlineLogos ? loaded : nil)
        let shape = RoundedRectangle(cornerRadius: size * 0.22, style: .continuous)
        let brand = Color(hex: merchant.colorHex)
        // A domain set by hand beats the bundled glyph, small favicon or not: a copy of a bundled
        // merchant keeps its glyph, which would otherwise hide the logo the user asked for.
        let sharpLogo = logo.flatMap { $0.pixels >= 48 || merchant.domainSource == "override" ? $0.image : nil }
        ZStack {
            // a person shows initials, unless a logo domain was set by hand (the person
            // guess also catches small firms with a contract)
            if merchant.isPerson && (merchant.domainSource != "override" || sharpLogo == nil) {
                // private person: calm circular initials
                Circle().fill(RowTint(Theme.personFill, pending: PendingRow.tile))
                Text(merchant.monogram)
                    .font(.system(size: size * 0.36, weight: .semibold, design: .rounded))
                    .foregroundStyle(RowTint(Theme.personText))
                    .sensitive() // a person's initials
            } else if let img = sharpLogo {
                // downloaded favicon (Google s2, 128 px) – real brand logo
                shape.fill(Color.white)
                img.resizable().interpolation(.high).scaledToFit().padding(size * 0.14).grayscale(onPendingRow ? 1 : 0)
                    // a logo set by hand for a person or an own merchant can name them
                    .sensitive(Self.logoIsPersonal(isPerson: merchant.isPerson, known: merchant.known,
                                                   domainSource: merchant.domainSource) ? .personal : [])
            } else if !merchant.svgPath.isEmpty {
                // simple-icons vector glyph in the brand colour
                shape.fill(tile(0.09))
                SVGPathShape(d: merchant.svgPath)
                    .fill(RowTint(brandInk), style: FillStyle(eoFill: false))
                    .padding(size * 0.2)
            } else if let small = logo?.image, merchant.domainSource == "dictionary" || merchant.domainSource == "override" {
                // small favicons only for known brands – a guessed domain must deliver a sharp logo
                shape.fill(Color.white)
                small.resizable().interpolation(.high).scaledToFit().padding(size * 0.2).grayscale(onPendingRow ? 1 : 0)
            } else if !merchant.known && merchant.sfSymbol == "chart.line.uptrend.xyaxis" {
                shape.fill(tile(0.09))
                Image(systemName: merchant.sfSymbol)
                    .font(.system(size: size * 0.42, weight: .medium))
                    .foregroundStyle(RowTint(brandInk))
            } else if !merchant.known && !categorySymbol.isEmpty {
                shape.fill(RowTint(Theme.neutralTile, pending: PendingRow.tile))
                Image(systemName: categorySymbol)
                    .font(.system(size: size * 0.42, weight: .medium))
                    .foregroundStyle(RowTint(Theme.secondary))
            } else {
                shape.fill(tile(0.10))
                Text(merchant.monogram)
                    .font(.system(size: size * (merchant.monogram.count > 2 ? 0.30 : 0.40), weight: .bold, design: .rounded))
                    .foregroundStyle(RowTint(brandInk))
                    .minimumScaleFactor(0.6)
                    .sensitive(merchant.known ? [] : .personal) // initials of an unknown counterparty
            }
            // a person's circle has no frame; a logo set by hand for one gets the tile's
            if !merchant.isPerson || (merchant.domainSource == "override" && sharpLogo != nil) {
                shape.strokeBorder(RowTint(sharpLogo == nil ? brand.opacity(0.16) : Theme.border, pending: Theme.border), lineWidth: 1)
            }
        }
        .frame(width: size, height: size)
        .overlay(alignment: .topTrailing) {
            if showNewDot {
                Circle().fill(RowTint(Theme.accent)).frame(width: 8, height: 8)
                    .overlay(Circle().stroke(Theme.card, lineWidth: 1.5))
                    .offset(x: 2, y: -2)
            }
        }
        .task(id: key) {
            // cached: drawn above already – no second render
            guard model.cachedLogo(for: merchant) == nil else { return }
            let logo = await model.logo(for: merchant)
            // a task of an older id (provider switched meanwhile) must not overwrite the newer one
            guard !Task.isCancelled else { return }
            loadedLogo = logo.map { (key, $0.image, $0.pixels) }
        }
        // The blue dot is the only "new" signal on screen: say it, too.
        .accessibilityLabel(showNewDot ? Text("\(merchant.name), neu") : Text(merchant.name))
    }
}

/// Small signet for accounts (no bank logos: monogram + subtle tint).
struct AccountSignet: View {
    let account: Account
    @Environment(\.textScale) private var textScale
    var size: CGFloat = 22
    /// The account's colour (its marker in the booking list); nil = bank tint.
    var color: Color? = nil
    /// On the accent-coloured sidebar selection: system colour (white there).
    var onSelection = false

    var body: some View {
        let size = self.size * textScale
        let tint = onSelection ? Color.primary
            : color ?? (account.kind == .loan ? Theme.loan : (account.connector?.tint ?? Theme.secondary))
        RoundedRectangle(cornerRadius: size * 0.22, style: .continuous)
            .fill(tint.opacity(0.12))
            .overlay(
                Image(systemName: account.sfSymbol)
                    .font(.system(size: size * 0.48, weight: .semibold))
                    .foregroundStyle(tint)
            )
            .frame(width: size, height: size)
    }
}

/// Rounded square with an SF Symbol – used instead of bank logos.
struct SymbolTile: View {
    let symbol: String
    let tint: Color
    @Environment(\.textScale) private var textScale
    var size: CGFloat = 22

    var body: some View {
        let size = self.size * textScale
        Image(systemName: symbol)
            .font(.system(size: size * 0.5, weight: .semibold))
            .foregroundStyle(tint)
            .frame(width: size, height: size)
            .background(RoundedRectangle(cornerRadius: size * 0.22, style: .continuous).fill(tint.opacity(0.12)))
    }
}
