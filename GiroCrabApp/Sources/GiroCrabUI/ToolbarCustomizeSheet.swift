#if os(macOS)
import SwiftUI

/// Ansicht › Symbolleiste anpassen …, see docs/SYMBOLLEISTE_UI.md.
struct ToolbarCustomizeSheet: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.textScale) private var textScale
    @Bindable private var store = ToolbarLayoutStore.shared
    /// The header shows „Eingänge / Ausgänge“, so the toolbar leaves it out.
    private var directionInHeader: Bool { BookingHeaderLayoutStore.shared.layout.isShown(.direction) }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Symbolleiste anpassen")
                .appFont(.headline)
                .padding(16)
            List {
                ForEach($store.layout.entries) { $entry in
                    HStack {
                        if let item = entry.item {
                            Toggle(isOn: $entry.shown) {
                                ToolbarItemLabel(item: item)
                                    .foregroundStyle(entry.shown ? Theme.text : Theme.secondary)
                            }
                            .disabled(item == .direction && directionInHeader)
                            if item == .direction && directionInHeader {
                                Text("In der Kopfleiste").appFont(.caption).foregroundStyle(Theme.secondary)
                            }
                        } else if let space = entry.space {
                            Label {
                                if space == .fixed { Text("Fester Zwischenraum") }
                                else { Text("Flexibler Zwischenraum") }
                            } icon: {
                                Image(systemName: space == .fixed ? "line.vertical" : "arrow.left.and.right")
                            }
                            .foregroundStyle(Theme.secondary)
                            Button {
                                let id = entry.id
                                store.layout.entries.removeAll { $0.id == id }
                            } label: {
                                Label("Zwischenraum entfernen", systemImage: "trash")
                            }
                            .labelStyle(.iconOnly)
                            .toolbarHelp(String(localized: "Zwischenraum entfernen"))
                        }
                        Spacer()
                        moveButton(entry.id, step: -1, title: "Nach oben", image: "chevron.up")
                        moveButton(entry.id, step: 1, title: "Nach unten", image: "chevron.down")
                    }
                    .buttonStyle(.borderless)
                }
                .onMove { from, to in store.layout.entries.move(fromOffsets: from, toOffset: to) }
            }
            .appFont(.body)
            .listStyle(.inset)
            .toggleStyle(.checkbox)
            HStack {
                Menu {
                    Button("Fester Zwischenraum") { add(.fixed) }
                    Button("Flexibler Zwischenraum") { add(.flexible) }
                } label: {
                    Label("Zwischenraum hinzufügen", systemImage: "plus")
                }
                .fixedSize()
                Spacer()
            }
            .padding(16)
            Divider()
            HStack {
                Button("Standard wiederherstellen") { store.arrange(.standard) }
                    .disabled(store.layout.hasStandardArrangement)
                Spacer()
                Button("Fertig") { dismiss() }
                    .keyboardShortcut(.defaultAction)
            }
            .padding(16)
        }
        .frame(width: 440 * textScale, height: min(680, 555 * textScale))
    }

    private func add(_ space: ToolbarLayout.Space) {
        let index = store.layout.entries.lastIndex(where: \.shown).map { $0 + 1 } ?? 0
        store.layout.entries.insert(.init(space), at: index)
    }

    private func moveButton(_ id: String, step: Int, title: LocalizedStringResource, image: String) -> some View {
        let entries = store.layout.entries
        let index = entries.firstIndex { $0.id == id }
        return Button {
            guard let index = store.layout.entries.firstIndex(where: { $0.id == id }),
                  store.layout.entries.indices.contains(index + step) else { return }
            store.layout.entries.swapAt(index, index + step)
        } label: {
            Label { Text(title) } icon: { Image(systemName: image) }
        }
        .labelStyle(.iconOnly)
        .disabled(index.map { !entries.indices.contains($0 + step) } ?? true)
        .toolbarHelp(String(localized: title))
    }
}

/// Icon and name of a toolbar button, as in the toolbar itself (`MainToolbarButtons`).
private struct ToolbarItemLabel: View {
    let item: ToolbarLayout.Item

    var body: some View {
        switch item {
        case .navigation: ToolbarRowLabel(title: "Navigation", systemImage: "arrow.left.and.right")
        case .header: ToolbarRowLabel(title: "Diagramm", systemImage: "chart.xyaxis.line")
        case .scope: ToolbarRowLabel(title: "Ansichtsfilter (Buchungen)", systemImage: "line.3.horizontal.decrease")
        case .viewTabs: ToolbarRowLabel(title: "Umschalter in Depot, Vermögen, Belege", systemImage: "rectangle.split.3x1")
        case .direction: ToolbarRowLabel(title: "Buchungsart-Filter", systemImage: "arrow.up.arrow.down")
        case .search: ToolbarRowLabel(title: "Suche", systemImage: "magnifyingglass")
        case .transfer: ToolbarRowLabel(title: "Überweisen", systemImage: "paperplane")
        case .newBooking: ToolbarRowLabel(title: "Neue Buchung", systemImage: "plus")
        case .sync: ToolbarRowLabel(title: "Abrufen", systemImage: "arrow.triangle.2.circlepath")
        case .inspector: ToolbarRowLabel(title: "Informationen", systemImage: "sidebar.trailing")
        case .privacy: ToolbarRowLabel(title: "Privatmodus", systemImage: "eye")
        case .palette: ToolbarRowLabel(title: "Befehle", systemImage: "command")
        case .export: ToolbarRowLabel(title: "Umsätze exportieren", systemImage: "square.and.arrow.up")
        case .print: ToolbarRowLabel(title: "Drucken", systemImage: "printer")
        case .rules: ToolbarRowLabel(title: "Regeln", systemImage: "wand.and.stars")
        case .lock: ToolbarRowLabel(title: "Tresor sperren", systemImage: "lock")
        case .settings: ToolbarRowLabel(title: "Einstellungen", systemImage: "gearshape")
        }
    }
}

private struct ToolbarRowLabel: View {
    let title: LocalizedStringKey
    let systemImage: String
    @Environment(\.textScale) private var textScale

    var body: some View {
        Label { Text(title) } icon: { Image(systemName: systemImage).frame(width: 22 * textScale) }
            .appFont(.body)
    }
}

/// Ansicht › Symbolleiste: replaces the system's `ToolbarCommands`, whose „Symbolleiste anpassen …“ is the
/// customization SwiftUI gets wrong (#2049).
struct MainToolbarCommands: Commands {
    let model: AppModel
    let openWindow: OpenWindowAction

    var body: some Commands {
        CommandGroup(replacing: .toolbar) {
            let store = ToolbarLayoutStore.shared
            // Stored independently of the order of the toolbar entries.
            Button(store.layout.toolbarShown ? "Symbolleiste ausblenden" : "Symbolleiste einblenden") {
                store.layout.toolbarShown.toggle()
            }
            .keyboardShortcut("t", modifiers: [.command, .option])
            Button("Symbolleiste anpassen …") { store.isCustomizing = true }
                .disabled(!model.isUnlocked)
            Button("Kopfleiste anpassen …") { openWindow(id: BookingHeaderCustomizeWindow.id) }
                .disabled(!model.isUnlocked)
            Menu("Seitenleiste anpassen") { SidebarOptionsMenu(model: model) }
                .disabled(!model.isUnlocked)
        }
    }
}
#endif
