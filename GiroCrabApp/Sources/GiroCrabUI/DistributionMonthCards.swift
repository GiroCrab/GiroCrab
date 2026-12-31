import SwiftUI
import GiroCrabCore

/// „Jahreskalender“: January to December of one year as cards of one height. A security is one line per month, however
/// often and into however many depots it paid; the single payments show at the pointer and, for every device, in the
/// list a click or tap on the card opens. What a card has no room for opens with „… weitere“ (a popover, on the iPhone a
/// sheet): scrolling inside a card would catch that of the page. Design: `docs/AUSSCHUETTUNGEN_UI.md`.
struct DistributionMonthCards<All: View>: View {
    @Environment(\.textScale) private var textScale
    @Environment(\.dynamicTypeSize) private var typeSize
    let year: Int
    /// The payments shown, by month (1…12).
    let payments: [Int: [SecurityTransaction]]
    /// Net of the same month a year before, for the comparison; nil: none.
    let before: ((Int) -> Int64?)?
    /// The page's currency; the others carry "+".
    let currency: String
    /// Names by depot where the page shows several.
    let depotNames: [Int64: String]
    let classes: [String: AssetClassification]
    /// Two months side by side with the bare names, fewer lines.
    let phone: Bool
    let picked: String?
    /// The month whose payments are all shown.
    @Binding var open: Int?
    let pick: (String) -> Void
    /// Every payment of a month (`YYYY-MM`).
    @ViewBuilder let all: (String) -> All
    @State private var pointer = DistributionPointer()

    /// Lines of a card, the last one for "… weitere" where there are more.
    static func most(phone: Bool) -> Int { phone ? 3 : 5 }

    var body: some View {
        let lines = payments.mapValues(DistributionMonthLine.make)
        // the accessibility sizes of iOS would cut every name short in two columns
        MonthCardGrid(least: (phone ? 150 : 218) * textScale, most: typeSize.isAccessibilitySize ? 1 : 6) {
            ForEach(1...12, id: \.self) { m in card(m, lines[m] ?? []) }
        }
        .distributionHints(pointer) { id in
            let parts = id.split(separator: "/", maxSplits: 1).map(String.init)
            return parts.first.flatMap { Int($0) }.flatMap { m in lines[m]?.first { $0.id == parts.last } }.map(hint)
        }
    }

    private func card(_ month: Int, _ lines: [DistributionMonthLine]) -> some View {
        let key = DistributionData.monthKey(year, month)
        let paid = !lines.isEmpty
        let isPicked: Bool = paid && key == picked
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        let (shown, more) = DistributionMonthLine.capped(lines, most: Self.most(phone: phone))
        return Button { pick(key) } label: {
            VStack(alignment: .leading, spacing: 6) {
                head(month, lines)
                if let before {
                    Text("\(String(year - 1)): \(before(month).map { Money.format($0, currency: currency) } ?? "–")").sensitive(.amounts)
                        .appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.secondary)
                }
                ForEach(shown) { line($0, month) }
                if more > 0 {
                    // room for the button below, which cannot be part of this one
                    Spacer(minLength: 0)
                    moreLabel(more).hidden()
                }
            }
            .padding(10)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            // filled months on a tinted card, empty ones only faintly outlined
            .background(isPicked ? Theme.accent.opacity(0.1) : paid ? Theme.neutralTile : Color.clear, in: shape)
            .overlay(shape.strokeBorder(isPicked ? Theme.accent : Theme.border.opacity(paid ? 1 : 0.75), lineWidth: isPicked ? 2 : 1))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .disabled(!paid)
        .accessibilityAddTraits(isPicked ? .isSelected : [])
        .overlay(alignment: .bottomLeading) {
            if more > 0 {
                Button { open = month } label: {
                    moreLabel(more).padding(10).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("Alle Zahlungen des Monats zeigen")
                .accessibilityHint("Alle Zahlungen des Monats zeigen")
                .capturablePopover(isPresented: Binding(get: { open == month }, set: { if !$0, open == month { open = nil } }), arrowEdge: .trailing) {
                    all(key)
                }
            }
        }
    }

    /// How many lines are missing. Not an amount and no name, but how much a month paid: covered like the amounts.
    private func moreLabel(_ count: Int) -> some View {
        Text("\(count) weitere …").sensitive(.amounts)
            .appFont(.caption, weight: .medium).foregroundStyle(Theme.accent).lineLimit(1)
    }

    /// The month with its number of payments, its sums (each currency apart) as badges.
    private func head(_ month: Int, _ lines: [DistributionMonthLine]) -> some View {
        let count = lines.reduce(0) { $0 + $1.payments.count }
        let name = HStack(alignment: .firstTextBaseline, spacing: 5) {
            Text(DistributionsView.monthSymbols[month - 1])
                .appFont(.subheadline, weight: .semibold).foregroundStyle(lines.isEmpty ? Theme.tertiary : Theme.text)
            if count > 0 {
                Text(verbatim: "\(count)").appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.secondary)
                    .accessibilityLabel(Text(DistributionsView.payments(count)))
            }
        }
        let sums = ForEach(DistributionsView.netByCurrency(lines.flatMap(\.payments)), id: \.currency) { c in
            Text((c.currency == currency ? "" : "+ ") + Money.format(c.cents, currency: c.currency)).sensitive(.amounts)
                .appFont(.caption, weight: .semibold, monospacedDigit: true).fixedSize()
                .foregroundStyle(c.currency == currency ? Theme.text : Theme.secondary)
                .padding(.horizontal, 7).padding(.vertical, 2)
                .background(Theme.inflow.opacity(c.currency == currency ? 0.16 : 0.07), in: Capsule())
        }
        return ViewThatFits(in: .horizontal) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                name.fixedSize()
                Spacer(minLength: 4)
                sums
                if lines.isEmpty { Text(verbatim: "–").appFont(.subheadline).foregroundStyle(Theme.tertiary) }
            }
            VStack(alignment: .leading, spacing: 4) { name; sums }
        }
    }

    private func line(_ line: DistributionMonthLine, _ month: Int) -> some View {
        let first = line.payments[0]
        // the day of a single payment, else how many are added up
        let when = line.payments.count > 1 ? "\(line.payments.count)×" : "\(Int(first.bookingDate.suffix(2)) ?? 0)."
        let id = "\(month)/\(line.id)"
        return HStack(spacing: 6) {
            if !phone {
                Text(verbatim: when).monospacedDigit().frame(minWidth: 20 * textScale, alignment: .trailing)
                    .accessibilityLabel(line.payments.count > 1 ? Text(DistributionsView.payments(line.payments.count)) : Text(DateText.medium(first.bookingDate)))
                PaymentLogoIcon(isin: first.isin, wkn: first.wkn, name: first.name, classification: classes[line.key])
            }
            Text(line.name).sensitive(.securityNames).lineLimit(1)
            Spacer(minLength: 4)
            Text(Money.format(line.cents, currency: line.currency)).sensitive(.amounts).monospacedDigit().fixedSize()
        }
        .appFont(.caption).foregroundStyle(Theme.secondary)
        .contentShape(Rectangle())
        .onContinuousHover(coordinateSpace: .named(HoverCardSpace.name)) { phase in
            switch phase {
            case .active(let point): pointer.spot = HoverCardSpot(id: id, point: point)
            case .ended: if pointer.spot?.id == id { pointer.spot = nil }
            }
        }
    }

    /// Every payment behind a line, with its depot where several are shown.
    private func hint(_ line: DistributionMonthLine) -> DistributionHint {
        var lines = line.payments.map { t in DistributionHint.payment(t, depot: depotNames[t.accountId]) }
        if line.payments.count > 1 {
            lines.append(.init(label: String(localized: "Summe netto"), value: Money.format(line.cents, currency: line.currency), strong: true))
        } else if let shares = DistributionPayment.sharesLine(line.payments[0]) {
            lines.append(.init(label: shares, kind: .amounts))
        }
        return DistributionHint(title: line.name, titleKind: .securityNames, lines: lines)
    }
}

/// Twelve cards in as many columns as fit (a divisor of twelve, so every row is full), all as high as the highest.
private struct MonthCardGrid: Layout {
    /// The least width of a card: name and amount need it.
    let least: CGFloat
    let most: Int
    private let spacing: CGFloat = 8

    private func measure(_ width: CGFloat, _ subviews: Subviews) -> (columns: Int, card: CGSize) {
        let fits = Int((width + spacing) / (least + spacing))
        let columns = [6, 4, 3, 2].first { $0 <= min(fits, most) } ?? 1
        let own = max(0, (width - CGFloat(columns - 1) * spacing) / CGFloat(columns))
        let height = subviews.map { $0.sizeThatFits(ProposedViewSize(width: own, height: nil)).height }.max() ?? 0
        return (columns, CGSize(width: own, height: height))
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width.flatMap { $0.isFinite ? $0 : nil } ?? least
        let (columns, card) = measure(width, subviews)
        let rows = CGFloat((subviews.count + columns - 1) / columns)
        return CGSize(width: width, height: rows * card.height + max(0, rows - 1) * spacing)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let (columns, card) = measure(bounds.width, subviews)
        for (i, view) in subviews.enumerated() {
            view.place(at: CGPoint(x: bounds.minX + CGFloat(i % columns) * (card.width + spacing),
                                   y: bounds.minY + CGFloat(i / columns) * (card.height + spacing)), proposal: ProposedViewSize(card))
        }
    }
}

extension DistributionHint {
    /// "18.06.2026 · Depot" and the net amount.
    static func payment(_ t: SecurityTransaction, depot: String?) -> Line {
        Line(label: [DateText.medium(t.bookingDate), depot].compactMap { $0 }.joined(separator: " · "),
             value: Money.format(t.netCents, currency: t.currency), kind: depot == nil ? [] : .personal)
    }
}

extension DistributionPayment {
    /// "12 Stück × 1,40 € brutto" (or "netto" where the bank named only that); nil without a quantity.
    static func sharesLine(_ t: SecurityTransaction) -> String? {
        guard t.quantity > 0, let share = perShare(t) else { return nil }
        let quantity = t.quantity.formatted(.number.precision(.fractionLength(0...4))), each = Money.format(share, currency: t.currency)
        return t.netOnly ? String(localized: "\(quantity) Stück × \(each) netto") : String(localized: "\(quantity) Stück × \(each) brutto")
    }
}
