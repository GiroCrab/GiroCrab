import SwiftUI
import GiroCrabCore

/// Details use only the already loaded booking. Selecting a row never fetches
/// bank data or acquires the vault mutex to expand its presentation.
struct BookingInlineDetails: View {
    let booking: Booking
    var showsCategoryDropdown = false
    var categoryInSummary = false
    var typeInSummary = false
    var onTextSingleClick: (() -> Void)?
    @Environment(\.onSelectedBookingRow) private var onSelection
    @Environment(\.textScale) private var textScale

    struct Field: Identifiable {
        let id: String
        let title: String
        let value: String
        let redaction: ReportRedaction
    }

    // A compact row keeps the full narrative below the title. Do not repeat its
    // opening payment method or the fallback title as a separate detail.
    static func compactShowsType(for booking: Booking, purpose: String) -> Bool {
        let type = booking.paymentMethod.isEmpty ? booking.bookingText : booking.paymentMethod
        let title = booking.merchant.name.isEmpty ? booking.bookingText : booking.merchant.name
        return type.caseInsensitiveCompare(title) == .orderedSame || typePrefix(type, in: purpose) != nil
    }

    private static func typePrefix(_ type: String, in purpose: String) -> Range<String.Index>? {
        guard !type.isEmpty, let prefix = purpose.range(of: type, options: [.anchored, .caseInsensitive]),
              prefix.upperBound == purpose.endIndex || purpose[prefix.upperBound].isWhitespace else { return nil }
        return prefix
    }

    // Keep a short payment qualifier in the type column. Longer narratives retain
    // their full-width, selectable purpose line and need no repeated type.
    static func ledgerDetails(type: String, purpose: String) -> (type: String, purpose: String) {
        guard let prefix = typePrefix(type, in: purpose) else { return (type, purpose) }
        let rest = purpose[prefix.upperBound...]
        guard let first = rest.first else { return (type, "") }
        if first == " ", !rest.dropFirst().contains(where: { $0.isWhitespace }), purpose.count < 25 {
            return (purpose, "")
        }
        return ("", purpose)
    }

    static func fields(for booking: Booking, includesUncategorized: Bool = false, categoryInSummary: Bool = false,
                       typeInSummary: Bool = false) -> [Field] {
        var result: [Field] = []
        func add(_ id: String, _ title: String, _ raw: String, hides: ReportRedaction = .personal) {
            let value = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !value.isEmpty else { return }
            result.append(Field(id: id, title: title, value: value, redaction: hides))
        }
        let title = booking.merchant.name.isEmpty ? booking.bookingText : booking.merchant.name
        if booking.counterparty != title {
            add("counterparty", String(localized: "Gegenpartei"), booking.counterparty)
        }
        if !categoryInSummary {
            let category = booking.categoryPath.isEmpty ? booking.categoryName : booking.categoryPath
            add("category", String(localized: "Kategorie"),
                category.isEmpty && includesUncategorized ? String(localized: "Ohne Kategorie") : category, hides: .labels)
        }
        // tag names often name people: hidden like personal data (#228)
        add("tags", String(localized: "Tags"), booking.tags.map(\.name).joined(separator: ", "))
        add("note", String(localized: "Notiz"), booking.note)
        let transactionType = booking.paymentMethod.isEmpty ? booking.bookingText : booking.paymentMethod
        if !typeInSummary { add("type", String(localized: "Umsatzart"), transactionType) }
        if booking.bookingText != title,
           booking.bookingText.caseInsensitiveCompare(transactionType) != .orderedSame,
           booking.bookingText != booking.cleanPurpose {
            add("bookingText", String(localized: "Buchungstext"), booking.bookingText)
        }
        let references = sepaFields(in: booking.purpose)
        add("reference", String(localized: "Referenz"), references["EREF"] ?? "")
        add("customerReference", String(localized: "Kundenreferenz"), references["KREF"] ?? "")
        add("mandate", String(localized: "Mandatsreferenz"), references["MREF"] ?? "")
        add("creditor", String(localized: "Gläubiger-ID"), references["CRED"] ?? "")
        if let ref = AmazonOrderRef.parse(purpose: booking.purpose, merchantDomain: booking.merchantDomain,
                                         bookingText: booking.bookingText) {
            add("order", String(localized: "Bestellnummer"), ref.code)
        }
        if !booking.valueDate.isEmpty {
            add("valueDate", String(localized: "Wertstellung"), DateText.medium(booking.valueDate), hides: [])
        }
        add("account", String(localized: "Konto"), booking.accountName)
        add("iban", String(localized: "IBAN Gegenkonto"), formatIBAN(booking.counterpartyIban))
        return result
    }

    // SEPA tags are already present in the source text. Keep values with spaces
    // intact, and stop at the next tag (including SVWZ, which is narrative text).
    private static let tagPattern = try! NSRegularExpression(pattern: #"(?<![A-Za-z0-9])[A-Z]{3,4}\+"#)

    /// Preserve original narrative, line breaks and card/date information.
    /// Only move explicitly tagged references to the labelled fields below.
    static func fullPurpose(for booking: Booking) -> String {
        let raw = booking.purpose.isEmpty ? booking.cleanPurpose : booking.purpose
        let text = raw as NSString
        let matches = tagPattern.matches(in: raw, range: NSRange(location: 0, length: text.length))
        let narrative = NSMutableString(string: raw)
        for index in matches.indices.reversed() {
            let match = matches[index]
            let tag = String(text.substring(with: match.range).dropLast())
            if ["EREF", "KREF", "MREF", "CRED"].contains(tag) {
                let end = index + 1 < matches.count ? matches[index + 1].range.location : text.length
                narrative.deleteCharacters(in: NSRange(location: match.range.location, length: end - match.range.location))
            } else if tag == "SVWZ" {
                narrative.deleteCharacters(in: match.range)
            }
        }
        let value = (narrative as String).trimmingCharacters(in: .whitespacesAndNewlines)
        let title = booking.merchant.name.isEmpty ? booking.bookingText : booking.merchant.name
        return value == title ? "" : value
    }

    static func sepaFields(in purpose: String) -> [String: String] {
        let text = purpose as NSString
        let matches = tagPattern.matches(in: purpose, range: NSRange(location: 0, length: text.length))
        var fields: [String: String] = [:]
        for (index, match) in matches.enumerated() {
            let tag = String(text.substring(with: match.range).dropLast())
            guard ["EREF", "KREF", "MREF", "CRED"].contains(tag) else { continue }
            let start = NSMaxRange(match.range)
            let end = index + 1 < matches.count ? matches[index + 1].range.location : text.length
            let value = text.substring(with: NSRange(location: start, length: end - start))
                .trimmingCharacters(in: .whitespacesAndNewlines)
            if !value.isEmpty, !["NOTPROVIDED", "NONREF"].contains(value.uppercased()) {
                fields[tag] = value
            }
        }
        return fields
    }

    var body: some View {
        #if os(macOS)
        let layout = BookingDetailFlow(horizontalSpacing: 20 * textScale, verticalSpacing: 4 * textScale)
        #else
        let layout = BookingDetailGrid(minimumColumnWidth: 240 * textScale, horizontalSpacing: 20 * textScale, verticalSpacing: 4 * textScale)
        #endif
        layout {
            #if os(macOS)
            ForEach(Self.fields(for: booking, includesUncategorized: showsCategoryDropdown, categoryInSummary: categoryInSummary,
                                typeInSummary: typeInSummary)) { field in
                if field.id == "category", showsCategoryDropdown {
                    BookingCategoryLabel(booking: booking, showsPath: true, onSelection: onSelection)
                        .bookingNoteOccupied()
                } else if field.id == "counterparty" {
                    HStack(alignment: .firstTextBaseline, spacing: 4) {
                        Text("\(field.title):")
                            .appFont(.callout, weight: .bold)
                            .fixedSize(horizontal: true, vertical: false)
                            .foregroundStyle(RowText.secondary)
                        BookingRowText(field.value, wraps: true, onSingleClick: onTextSingleClick)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .bookingNoteOccupied()
                } else {
                    detail(field)
                }
            }
            #else
            ForEach(Self.fields(for: booking)) { field in detail(field) }
            #endif
        }
    }

    private func detail(_ field: Field) -> some View {
        Text("\(Text(verbatim: field.title).bold()): \(Text(verbatim: field.value))")
            .appFont(.callout)
            .foregroundStyle(RowText.secondary)
            .fixedSize(horizontal: false, vertical: true)
            .sensitive(field.redaction)
            .bookingNoteOccupied()
    }
}

#if os(macOS)
/// Keep each label and its value together. Only wrap a field internally when
/// it is wider than the whole row, so short fields leave room for longer ones.
struct BookingDetailFlow: Layout {
    let horizontalSpacing: CGFloat
    let verticalSpacing: CGFloat

    private func arrangement(width: CGFloat?, subviews: Subviews) -> (frames: [CGRect], size: CGSize) {
        let availableWidth = width.flatMap { $0.isFinite ? max(0, $0) : nil } ?? .infinity
        var frames: [CGRect] = []
        var lineEnd: CGFloat = 0
        var lineTop: CGFloat = 0
        var lineHeight: CGFloat = 0
        var usedWidth: CGFloat = 0
        for subview in subviews {
            let ideal = subview.sizeThatFits(.unspecified)
            let size = ideal.width > availableWidth
                ? subview.sizeThatFits(ProposedViewSize(width: availableWidth, height: nil)) : ideal
            var x = lineEnd == 0 ? 0 : lineEnd + horizontalSpacing
            if x > 0, x + size.width > availableWidth {
                x = 0
                lineTop += lineHeight + verticalSpacing
                lineHeight = 0
            }
            frames.append(CGRect(origin: CGPoint(x: x, y: lineTop), size: size))
            lineEnd = x + size.width
            lineHeight = max(lineHeight, size.height)
            usedWidth = max(usedWidth, lineEnd)
        }
        return (frames, CGSize(width: availableWidth.isFinite ? availableWidth : usedWidth, height: lineTop + lineHeight))
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        arrangement(width: proposal.width, subviews: subviews).size
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let result = arrangement(width: bounds.width, subviews: subviews)
        for (subview, frame) in zip(subviews, result.frames) {
            subview.place(at: CGPoint(x: bounds.minX + frame.minX, y: bounds.minY + frame.minY),
                          anchor: .topLeading, proposal: ProposedViewSize(frame.size))
        }
    }
}
#else
/// Equal-width columns keep labels aligned across rows. Fewer columns at
/// narrow widths allow every value to wrap without truncation.
private struct BookingDetailGrid: Layout {
    var minimumColumnWidth: CGFloat
    var horizontalSpacing: CGFloat
    var verticalSpacing: CGFloat

    private func arrangement(width: CGFloat, subviews: Subviews) -> (origins: [CGPoint], sizes: [CGSize], height: CGFloat) {
        var origins: [CGPoint] = []
        var sizes: [CGSize] = []
        let columns = max(1, Int((width + horizontalSpacing) / (minimumColumnWidth + horizontalSpacing)))
        let columnWidth = max(0, (width - CGFloat(columns - 1) * horizontalSpacing) / CGFloat(columns))
        var y: CGFloat = 0
        var lineHeight: CGFloat = 0
        for (index, subview) in subviews.enumerated() {
            let column = index % columns
            if column == 0, index > 0 {
                y += lineHeight + verticalSpacing
                lineHeight = 0
            }
            let size = subview.sizeThatFits(ProposedViewSize(width: columnWidth, height: nil))
            origins.append(CGPoint(x: CGFloat(column) * (columnWidth + horizontalSpacing), y: y))
            sizes.append(size)
            lineHeight = max(lineHeight, size.height)
        }
        return (origins, sizes, y + lineHeight)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = max(0, proposal.width ?? subviews.map { $0.sizeThatFits(.unspecified).width }.max() ?? 0)
        return CGSize(width: width, height: arrangement(width: width, subviews: subviews).height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let result = arrangement(width: bounds.width, subviews: subviews)
        for (index, subview) in subviews.enumerated() {
            let origin = result.origins[index]
            subview.place(at: CGPoint(x: bounds.minX + origin.x, y: bounds.minY + origin.y),
                          anchor: .topLeading, proposal: ProposedViewSize(result.sizes[index]))
        }
    }
}
#endif
