import SwiftUI
import GiroCrabCore

/// Several selected bookings assigned to one refund (or one original) together (#3399).
/// Layout and privacy: `docs/ERSTATTUNGEN_UI.md`.
struct RefundGroupSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.textScale) private var textScale
    let ids: [Booking.ID]
    @State private var query = ""
    @State private var loaded: (key: LoadKey, rows: [RefundCandidate])?
    @State private var loadError: String?
    @State private var result: RefundGroupLink?
    @State private var bookings: [Booking] = []

    private struct LoadKey: Hashable {
        let vaultRevision: Int
        let revision: Int
        let query: String
    }

    private var key: LoadKey { LoadKey(vaultRevision: model.vaultRevision, revision: model.refundRevision, query: query) }
    /// The bookings are refunds paying back an expense (the core checks that all share one sign).
    private var paysBack: Bool { bookings.first.map { $0.amountCents > 0 } ?? false }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text(paysBack ? String(localized: "Ursprüngliche Buchung zuordnen") : String(localized: "Erstattung zuordnen")).appFont(.headline)
                Spacer()
                Button("Fertig") { dismiss() }.keyboardShortcut(.defaultAction)
            }
            .padding(16)
            Divider()
            VStack(alignment: .leading, spacing: 10) {
                ForEach(bookings.prefix(4), id: \.id) { row($0) }
                if bookings.count > 4 {
                    Text("und \(bookings.count - 4) weitere").appFont(.caption).foregroundStyle(Theme.secondary)
                }
                // one currency only: amounts in different currencies are never added up (#569)
                if let currency = bookings.first?.currency, bookings.allSatisfy({ $0.currency == currency }) {
                    Text("Summe \(Money.format(bookings.reduce(0) { $0 + $1.amountCents }, currency: currency))")
                        .appFont(.caption, weight: .semibold).sensitive(.amounts)
                }
                Text("Zugeordnet wird nach Datum, die älteste Buchung zuerst. Reicht der offene Betrag nicht für alle, bleiben die übrigen offen.")
                    .appFont(.callout).foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true)
                Text(model.netRefundsInStats
                     ? String(localized: "Die Erstattung wird in Auswertungen mit der Buchung verrechnet, wenn beide in den betrachteten Konten liegen. Buchungen und Kontostände bleiben unverändert.")
                     : String(localized: "Die Verknüpfung dient nur der Dokumentation. Buchungen, Kontostände und Auswertungen bleiben unverändert."))
                    .appFont(.caption).foregroundStyle(Theme.secondary)
                TextField("Name oder Verwendungszweck suchen", text: $query)
                    .textFieldStyle(.roundedBorder).sensitive()
                if let result {
                    Text("Verknüpft: \(result.linked.count)").appFont(.caption, weight: .semibold)
                    if !result.skipped.isEmpty {
                        Text("Nicht verknüpft, weil kein Betrag mehr offen war: \(result.skipped.count)")
                            .appFont(.caption).foregroundStyle(Theme.warning)
                    }
                }
            }
            .padding(16)
            list
        }
        .frame(idealHeight: 620 * textScale)
        .macFrame(minWidth: 540, idealWidth: 580, minHeight: 520)
        .task(id: key) { await reload(key) }
        #if os(macOS)
        .onExitCommand { dismiss() }
        #endif
    }

    private func row(_ booking: Booking) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                Text(booking.merchantName.isEmpty ? booking.counterparty : booking.merchantName)
                    .appFont(.body, weight: .semibold).lineLimit(1).sensitive()
                Text("\(DateText.medium(booking.bookingDate)) · \(model.account(for: booking.accountId)?.name ?? booking.accountName)")
                    .appFont(.caption).foregroundStyle(Theme.secondary).lineLimit(1).sensitive()
            }
            Spacer(minLength: 0)
            AmountLabel(cents: booking.amountCents, currency: booking.currency).fixedSize().sensitive(.amounts)
        }
    }

    private var list: some View {
        List {
            Section {
                if let loadError {
                    Text(loadError).appFont(.caption).foregroundStyle(Theme.warning)
                } else if let loaded, loaded.key == key {
                    ForEach(loaded.rows, id: \.self) { candidate($0) }
                    if loaded.rows.isEmpty {
                        Text("Keine passenden Buchungen").appFont(.callout).foregroundStyle(Theme.secondary)
                    }
                } else {
                    ProgressView()
                }
            } header: {
                Text(!query.isEmpty ? String(localized: "Suchergebnisse")
                     : paysBack ? String(localized: "Ursprüngliche Buchungen") : String(localized: "Erstattungen"))
            }
        }
        .disabled(model.refundBusy)
    }

    private func candidate(_ row: RefundCandidate) -> some View {
        Button {
            Task { if let linked = await model.linkRefundGroup(ids, to: row) { result = linked } }
        } label: {
            HStack(spacing: 10) {
                Image(systemName: "circle").appFont(.title3).foregroundStyle(Theme.tertiary)
                RefundBookingLine(candidate: row, account: model.account(for: row.accountId)?.name ?? "")
            }
            .padding(.vertical, 4).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(row.openCents == 0)
        .opacity(row.openCents == 0 ? 0.45 : 1)
    }

    private func reload(_ requested: LoadKey) async {
        loadError = nil
        do {
            // typing: wait for a pause, as in the picker for one booking
            if !requested.query.isEmpty { try await Task.sleep(for: .milliseconds(250)) }
            // by id, not from the list: the sheet shows exactly what a click assigns
            if let read = try await model.refundGroupBookings(ids), !Task.isCancelled, key == requested { bookings = read }
            guard let rows = try await model.refundGroupCandidates(ids, query: requested.query),
                  !Task.isCancelled, key == requested else { return }
            loaded = (requested, rows)
        } catch {
            guard !Task.isCancelled, key == requested else { return }
            loadError = describe(error)
        }
    }
}
