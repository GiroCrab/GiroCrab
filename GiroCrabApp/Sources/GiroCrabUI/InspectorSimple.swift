import SwiftUI
import GiroCrabCore

/// Detailgrad „Einfach“ of the booking inspector (docs/INSPEKTOR_UI.md): head, the split and rule
/// actions, then one-line label/value rows that open their section in place, and the note.
struct SimpleInspector: View {
    @Environment(AppModel.self) private var model
    let booking: Booking
    /// Scrolls the note into view when it is asked to take the focus.
    var scrollToNote: (() -> Void)?

    private var stats: MerchantStats? {
        guard let stats = model.merchantStats, stats.key == booking.merchant.key else { return nil }
        return stats
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 10) {
                head
                ReceiptActionButtons(booking: booking)
            }
            .inspectorGroup()
            VStack(alignment: .leading, spacing: 0) {
                checkedRow
                row(Text("Kategorie"), value: booking.categoryName.isEmpty ? String(localized: "Ohne Kategorie") : booking.categoryName, kind: .labels) {
                    CategoryGridCard(booking: booking)
                }
                row(Text("Tags"), value: booking.tags.map(\.name).joined(separator: ", "), kind: .tagNames, openRequest: model.pendingTagFocus == booking.id) {
                    TagsCard(booking: booking)
                }
                row(Text("Wiederkehrend"), value: model.recurringSeries(for: booking) == nil ? String(localized: "Nein") : String(localized: "Ja")) {
                    RecurringCard(booking: booking)
                }
                documentsRow
                row(Text("Bei \(booking.merchant.name) bisher").sensitive(), value: stats.map { "\($0.count)× · \(Money.format($0.totalCents))" } ?? "–", kind: [.personal, .amounts]) {
                    MerchantHistoryCard(booking: booking)
                }
                if booking.splitCount > 0 {
                    row(Text("Aufgeteilt in \(booking.splitCount) Teile"), value: "") { SplitPartList(booking: booking) }
                }
                if AmazonOrderRef.parse(purpose: booking.purpose, merchantDomain: booking.merchantDomain, bookingText: booking.bookingText, itemRefs: booking.itemRefs)?.itemList.isEmpty == false {
                    row(Text("Artikel"), value: "") { ReceiptCard(booking: booking, includesControls: false).purposeText }
                }
                row(Text("Bankdaten"), value: "") { RawDataCard(booking: booking) }
            }
            .inspectorGroup()
            NoteCard(booking: booking, scrollToNote: scrollToNote)
                .id(InspectorSection.note.id)
        }
        .id(booking.id)
    }

    private var head: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                MerchantSignet(merchant: booking.merchant, categorySymbol: booking.categorySymbol, size: 40)
                VStack(alignment: .leading, spacing: 1) {
                    HStack(spacing: 4) {
                        Text(booking.merchant.name).sensitive()
                            .appFont(.headline, weight: .semibold).foregroundStyle(Theme.text)
                            .textSelection(.enabled)
                        BookingTextEditButton(booking: booking)
                    }
                    Text(booking.paymentMethod).sensitive()
                        .appFont(.caption).foregroundStyle(Theme.secondary)
                }
                .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
            }
            Text(Money.signed(booking.amountCents, currency: booking.currency))
                .sensitive(.amounts)
                .appFont(.largeTitle, weight: .semibold, design: .rounded, monospacedDigit: true)
                .foregroundStyle(Money.ink(booking.amountCents))
            Text("\(DateText.long(booking.bookingDate)) · \(booking.accountName)")
                .sensitive()
                .appFont(.caption).foregroundStyle(Theme.secondary)
            if !booking.cleanPurpose.isEmpty {
                Text(booking.cleanPurpose).sensitive()
                    .appFont(.callout).foregroundStyle(Theme.text)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    /// Receipts as links: one opens the file in QuickLook (Mac) or the system viewer (iOS);
    /// adding and deleting stay in Erweitert. At most three show, the rest is counted.
    private var documentsRow: some View {
        let docs = model.documents(for: booking)
        return VStack(alignment: .leading, spacing: 0) {
            InspectorRowDivider()
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text("Belege").foregroundStyle(Theme.secondary).layoutPriority(1)
                Spacer(minLength: 0)
                if docs.isEmpty {
                    Text("–").foregroundStyle(Theme.text)
                } else {
                    VStack(alignment: .trailing, spacing: 2) {
                        ForEach(docs.prefix(3), id: \.id) { doc in
                            Button { model.quickLook(doc) } label: {
                                Text(doc.title).sensitive().lineLimit(1).truncationMode(.middle)
                            }
                            .buttonStyle(.plain)
                            .foregroundStyle(Theme.accent)
                            .help("Beleg öffnen")
                        }
                        if docs.count > 3 {
                            Text("+ \(docs.count - 3) weitere").foregroundStyle(Theme.secondary)
                        }
                    }
                }
            }
            .appFont(.callout)
            .padding(.vertical, 6)
        }
    }

    private var checkedRow: some View {
        HStack {
            Text("Geprüft").foregroundStyle(Theme.secondary)
            Spacer(minLength: 0)
            Toggle("Geprüft", isOn: Binding(get: { booking.checked }, set: { model.setChecked($0, for: booking) }))
                .toggleStyle(.switch)
                .labelsHidden()
                #if os(macOS)
                .controlSize(.small)
                #endif
        }
        .appFont(.callout)
        .padding(.vertical, 3)
    }

    private func row<Content: View>(_ label: some View, value: String, kind: ReportRedaction = .personal,
                                    openRequest: Bool = false, @ViewBuilder content: @escaping () -> Content) -> some View {
        SimpleInspectorRow(label: label, value: value, kind: kind, openRequest: openRequest, content: content)
    }
}

/// One line of `SimpleInspector`: label left, value right with a chevron; a click opens the
/// section below the line.
private struct SimpleInspectorRow<Label: View, Content: View>: View {
    let label: Label
    let value: String
    let kind: ReportRedaction
    /// Opens the row from outside (a pending tag-focus request).
    var openRequest = false
    @ViewBuilder let content: () -> Content
    @State private var open = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            InspectorRowDivider()
            Button {
                withAnimation(Motion.animation(.snappy(duration: 0.2))) { open.toggle() }
            } label: {
                HStack(spacing: 8) {
                    label.foregroundStyle(Theme.secondary).layoutPriority(1)
                    Spacer(minLength: 0)
                    Text(value).sensitive(kind).foregroundStyle(Theme.text).lineLimit(1).truncationMode(.tail)
                    Image(systemName: "chevron.right")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(Theme.tertiary)
                        .rotationEffect(.degrees(open ? 90 : 0))
                }
                .appFont(.callout)
                .padding(.vertical, 6)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(open ? Text("Aufgeklappt") : Text("Zugeklappt"))
            .onChange(of: openRequest, initial: true) { _, requested in if requested { open = true } }
            if open {
                content().environment(\.inspectorGrouped, false).padding(.bottom, 6)
            }
        }
    }
}
