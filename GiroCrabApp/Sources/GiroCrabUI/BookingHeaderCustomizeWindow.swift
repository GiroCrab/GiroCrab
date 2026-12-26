#if os(macOS)
import SwiftUI

/// Ansicht › Kopfleiste anpassen …, see docs/SYMBOLLEISTE_UI.md.
struct BookingHeaderCustomizeWindow: View {
    static let id = "booking-header-customize"

    @Environment(AppModel.self) private var model
    @Environment(\.dismissWindow) private var dismissWindow
    @Environment(\.textScale) private var textScale
    @AppStorage(ViewLayout.lastFetchKey) private var showLastFetch = false
    @AppStorage(ViewLayout.headerBankNameKey) private var showBankName = true
    @AppStorage(ViewLayout.headerAccountIdentifierKey) private var showAccountIdentifier = true
    @AppStorage(ViewLayout.headerAccountHolderKey) private var showAccountHolder = true
    @AppStorage(ViewLayout.headerAccountNoteKey) private var showAccountNote = true
    @AppStorage(ViewLayout.headerCardAvailabilityKey) private var showCardAvailability = true
    @AppStorage(ViewLayout.headerCardAvailabilityPlacementKey) private var cardPlacement = CardAvailabilityPlacement.trailing
    @Bindable private var store = BookingHeaderLayoutStore.shared

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            List {
                Section("Kontoinformationen") {
                    Toggle("Bankname", isOn: $showBankName)
                    Toggle("IBAN / Kontonummer", isOn: $showAccountIdentifier)
                    Toggle("Kontoinhaber", isOn: $showAccountHolder)
                        .help("Zeigt den in den Kontoeinstellungen hinterlegten Namen.")
                    Toggle("Abrufzeit", isOn: $showLastFetch)
                    Toggle("Kontonotiz", isOn: $showAccountNote)
                    Toggle("Verfügbarer Kartenbetrag", isOn: $showCardAvailability)
                    Picker("Position des Kartenbetrags", selection: $cardPlacement) {
                        ForEach(CardAvailabilityPlacement.allCases, id: \.self) { position in
                            Text(position.title).tag(position)
                        }
                    }
                    .disabled(!showCardAvailability)
                }
                Section("Schaltflächen") {
                    Button {
                        store.layout.addSeparator()
                    } label: {
                        Label("Trennbalken hinzufügen", systemImage: "plus")
                    }
                    .buttonStyle(.borderless)
                    ForEach(store.layout.rows, id: \.self) { row in
                        HStack {
                            switch row {
                            case .item(let item):
                                Toggle(isOn: visibility(item)) { Text(item.title) }
                            case .separator:
                                Label("Trennbalken", systemImage: "line.vertical")
                                    .foregroundStyle(Theme.secondary)
                                Button {
                                    store.layout.removeSeparator(row)
                                } label: {
                                    Label("Trennbalken entfernen", systemImage: "trash")
                                }
                                .labelStyle(.iconOnly)
                                .buttonStyle(.borderless)
                                .help("Trennbalken entfernen")
                            }
                            Spacer()
                            moveButton(row, step: -1, title: "Nach oben", icon: "chevron.up")
                            moveButton(row, step: 1, title: "Nach unten", icon: "chevron.down")
                        }
                    }
                }
            }
            .appFont(.body)
            .listStyle(.inset)
            .toggleStyle(.checkbox)
            Text("Das erste eingeblendete Element steht ganz links.")
                .appFont(.caption)
                .foregroundStyle(Theme.secondary)
                .padding(16)
            Divider()
            HStack {
                Button("Standard wiederherstellen", action: store.restoreDefaults)
                .disabled(store.layout == BookingHeaderLayout() && !showLastFetch
                    && showBankName && showAccountIdentifier && showAccountHolder && showAccountNote
                    && showCardAvailability && cardPlacement == .trailing)
                Spacer()
                Button("Fertig") { dismissWindow(id: Self.id) }
                    .keyboardShortcut(.defaultAction)
            }
            .padding(16)
        }
        .frame(width: 400 * textScale, height: min(680, 535 * textScale + 55))
        .onChange(of: model.isUnlocked, initial: true) {
            if !model.isUnlocked { dismissWindow(id: Self.id) }
        }
    }

    private func visibility(_ item: BookingHeaderLayout.Item) -> Binding<Bool> {
        Binding(get: { store.layout.isShown(item) }, set: { store.layout.setShown($0, for: item) })
    }

    private func moveButton(_ row: BookingHeaderLayout.Row, step: Int, title: LocalizedStringKey, icon: String) -> some View {
        Button { store.layout.move(row, by: step) } label: { Label(title, systemImage: icon) }
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
            .disabled(!store.layout.canMove(row, by: step))
            .help(Text(title))
    }
}

private extension BookingHeaderLayout.Item {
    var title: LocalizedStringKey {
        switch self {
        case .categorySums: "Kategoriesummen"
        case .period: "Zeitraum"
        case .direction: "Eingänge / Ausgänge"
        case .filters: "Filter"
        case .tags: "Tags"
        case .accounts: "Konten"
        case .amount: "Betrag"
        case .uncategorized: "Ohne Kategorie"
        case .unchecked: "Ungeprüft"
        case .refreshAccount: "Aktualisieren"
        case .documents: "Dokumente"
        case .analytics: "Analyse"
        }
    }

}
#endif
