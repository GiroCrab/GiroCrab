import SwiftUI

#if os(macOS)
/// „Ansicht anpassen“ › Kopfleiste, see docs/SYMBOLLEISTE_UI.md.
struct BookingHeaderCustomizeTab: View {
    @AppStorage(ViewLayout.headerCardAvailabilityKey) private var showCardAvailability = true
    @AppStorage(ViewLayout.headerCardAvailabilityPlacementKey) private var cardPlacement = CardAvailabilityPlacement.trailing
    @Bindable private var store = BookingHeaderLayoutStore.shared

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            List {
                Section("Kontoinformationen") {
                    ViewOptionToggle("Bankname", ViewLayout.headerBankNameKey)
                    ViewOptionToggle("IBAN / Kontonummer", ViewLayout.headerAccountIdentifierKey)
                        .help("Bei Depots die Depotnummer.")
                    ViewOptionToggle("Kontoinhaber", ViewLayout.headerAccountHolderKey)
                        .help("Zeigt den in den Kontoeinstellungen hinterlegten Namen.")
                    ViewOptionToggle("Abrufzeit", ViewLayout.lastFetchKey)
                        .help("Zeigt, wann Konten, Depots und Gruppen zuletzt abgerufen wurden.")
                    ViewOptionToggle("Kontonotiz", ViewLayout.headerAccountNoteKey)
                    ViewOptionToggle("Verfügbarer Kartenbetrag", ViewLayout.headerCardAvailabilityKey)
                    Picker(selection: $cardPlacement) {
                        ForEach(CardAvailabilityPlacement.allCases, id: \.self) { position in
                            Text(position.title).tag(position)
                        }
                    } label: {
                        // next to short values the picker would break its label and cut it off
                        Text("Position des Kartenbetrags").fixedSize()
                    }
                    .fixedSize()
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
            .listStyle(.inset)
            Text("Das erste eingeblendete Element steht ganz links.")
                .appFont(.caption)
                .foregroundStyle(Theme.secondary)
                .padding(16)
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
#endif

extension BookingHeaderLayout.Item {
    var title: LocalizedStringKey {
        switch self {
        case .categorySums: "Kategoriesummen"
        case .period: "Zeitraum"
        #if os(macOS)
        case .direction: "Eingänge / Ausgänge"
        case .refreshAccount: "Aktualisieren"
        #else
        case .search: "Suche"
        case .reset: "Filter zurücksetzen"
        #endif
        case .filters: "Filter"
        case .tags: "Tags"
        case .accounts: "Konten"
        case .amount: "Betrag"
        case .uncategorized: "Ohne Kategorie"
        case .unchecked: "Ungeprüft"
        case .documents: "Dokumente"
        case .analytics: "Analyse"
        }
    }
}
