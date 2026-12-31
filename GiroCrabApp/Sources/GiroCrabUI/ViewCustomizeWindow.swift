#if os(macOS)
import SwiftUI

/// „Ansicht anpassen“: the one place for what the active view shows, with a tab per area and a reset.
/// It floats over the main window, so every change shows at once. Rules: docs/ANSICHTEN_UI.md.
struct ViewCustomizeWindow: View {
    static let id = "view-customize"

    @Environment(AppModel.self) private var model
    @Environment(\.dismissWindow) private var dismissWindow
    @Environment(\.textScale) private var textScale
    @State private var confirmsReset = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                Picker("Ansicht", selection: Binding(get: { model.viewMode }, set: { model.chooseView($0) })) {
                    ForEach(ViewMode.allCases) { Text($0.title).tag($0) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()
                Text("Gilt nur für die Ansicht „\(model.viewMode.title)“.")
                    .appFont(.caption)
                    .foregroundStyle(Theme.secondary)
            }
            .padding(16)
            tabs
            Divider()
            if let note = model.note(for: model.viewTab) {
                Label(note, systemImage: "info.circle")
                    .appFont(.caption)
                    .foregroundStyle(Theme.secondary)
                    .padding([.horizontal, .top], 16)
            }
            page
                .appFont(.body)
                .toggleStyle(.checkbox)
                .frame(maxHeight: .infinity)
            Divider()
            HStack {
                Button("Auf Standard zurücksetzen …") { confirmsReset = true }
                    .modifier(ViewResetConfirmation(isPresented: $confirmsReset, model: model))
                Spacer()
                Button("Fertig") { dismissWindow(id: Self.id) }
                    .keyboardShortcut(.defaultAction)
            }
            .padding(16)
        }
        .frame(width: 510 * textScale, height: min(680, 560 * textScale))
        .background(FloatsWhileActive())
        .onChange(of: model.isUnlocked, initial: true) {
            if !model.isUnlocked { dismissWindow(id: Self.id) }
        }
    }

    /// Buttons rather than a segmented control, which cannot draw single tabs pale.
    private var tabs: some View {
        HStack(spacing: 4) {
            ForEach(ViewTab.allCases) { tab in
                let selected = tab == model.viewTab
                Button { model.viewTab = tab } label: {
                    Text(tab.title)
                        .appFont(.callout, weight: selected ? .semibold : .regular)
                        .foregroundStyle(model.affects(tab) ? Theme.text : Theme.secondary.opacity(0.7))
                        .lineLimit(1)
                        .fixedSize()
                        .padding(.vertical, 5)
                        .frame(maxWidth: .infinity)
                        .background(selected ? Theme.selection : .clear, in: .rect(cornerRadius: 6))
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
                .accessibilityHint(model.note(for: tab) ?? "")
            }
        }
        .padding(.horizontal, 12)
        .padding(.bottom, 10)
    }

    @ViewBuilder private var page: some View {
        switch model.viewTab {
        case .sidebar: SidebarCustomizeTab()
        case .toolbar: ToolbarCustomizeTab()
        case .header: BookingHeaderCustomizeTab()
        case .list: BookingListCustomizeTab()
        case .inspector: InspectorCustomizeTab()
        }
    }
}

/// Opens „Ansicht anpassen“ at `tab`, for menus; nil: at the tab for the open page.
struct CustomizeViewButton: View {
    let model: AppModel
    var tab: ViewTab?
    var title: LocalizedStringKey = "Ansicht anpassen …"
    var systemImage: String?
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button {
            model.viewTab = tab ?? model.tabForOpenPage
            openWindow(id: ViewCustomizeWindow.id)
        } label: {
            if let systemImage { Label(title, systemImage: systemImage) } else { Text(title) }
        }
        .disabled(!model.isUnlocked)
    }
}

/// A checkbox of the directory. `title` where the section already says what it is about.
struct ViewOptionToggle: View {
    let title: LocalizedStringKey
    private let isInverted: Bool
    @AppStorage private var stored: Bool

    init(_ title: LocalizedStringKey, _ key: String) {
        let option = ViewOption[key]
        self.title = title
        isInverted = option.isInverted
        _stored = AppStorage(wrappedValue: option.standard as? Bool ?? false, key)
    }

    var body: some View {
        Toggle(title, isOn: Binding(get: { stored != isInverted }, set: { stored = $0 != isInverted }))
    }
}

private struct SidebarCustomizeTab: View {
    @Environment(AppModel.self) private var model
    @AppStorage(SidebarDensity.defaultsKey) private var density: SidebarDensity = .defaultValue

    var body: some View {
        List {
            Section("In der Seitenleiste anzeigen") {
                SidebarPartToggles(model: model)
            }
            Section("Darstellung") {
                Picker(selection: Binding(get: { model.accountView }, set: { model.accountView = $0 })) {
                    ForEach(AccountSidebarMode.allCases) { Text($0.title).tag($0) }
                } label: {
                    Text("Konten anzeigen").fixedSize()
                }
                .fixedSize()
                Picker(selection: $density) {
                    ForEach(SidebarDensity.allCases) { Text($0.title).tag($0) }
                } label: {
                    Text("Dichte").fixedSize()
                }
                .fixedSize()
                .help("Kompakt zeigt Konten meist einzeilig. Großzügig ergänzt Bank und bei mehreren Kontoinhabern deren Initialen. Der Saldo bleibt in beiden Ansichten sichtbar.")
            }
            if model.hasArchivedAccounts {
                // not part of the reset: it changes what „Alle Konten“ lists
                Section("Gilt für beide Ansichten") {
                    Toggle("Archivierte Konten anzeigen",
                           isOn: Binding(get: { model.showArchivedAccounts }, set: { model.showArchivedAccounts = $0 }))
                }
            }
        }
        .listStyle(.inset)
    }
}

private struct BookingListCustomizeTab: View {
    @AppStorage(BookingDensity.defaultsKey) private var density: BookingDensity = .standard

    var body: some View {
        List {
            Section("Über der Liste") {
                ViewOptionToggle("Diagramm", ViewLayout.compactHeaderKey)
                ViewOptionToggle("Auswertungen", ViewLayout.statisticsKey)
                    .help("Zeigt Kennzahlen und die Cashflow-Karte über den Buchungen. Diagramm und Budgets haben eigene Schalter.")
                ViewOptionToggle("Budgets", ViewLayout.budgetsKey)
            }
            Section("In der Liste") {
                Picker(selection: $density) {
                    ForEach(BookingDensity.allCases) { Text($0.title).tag($0) }
                } label: {
                    Text("Buchungsdichte").fixedSize()
                }
                .fixedSize()
                .help("Kompakt zeigt Details nur für die gewählte Buchung. Standard kürzt den Verwendungszweck. Großzügig zeigt mehr Details pro Zeile.")
                ViewOptionToggle("Mehr Abstand zwischen den Zeilen", ViewLayout.roomyRowsKey)
                ViewOptionToggle("Kategorie in Buchungen", ViewLayout.categoryChipsKey)
                ViewOptionToggle("Detailansicht bei Buchungsauswahl", ViewLayout.detailOnSelectionKey)
                    .help("Ist die Infospalte ausgeblendet, zeigt bei der Buchungsdichte „Standard“ die ausgewählte Buchung ihre Details in der Liste.")
                ViewOptionToggle("Saldo", ViewLayout.runningBalanceKey)
                    .help("Zeigt den Saldo nach jeder Buchung und zum Tagesende. Bei mehreren Konten werden Euro-Konten ohne Depots und Darlehen summiert. Die Reihenfolge am selben Tag kann vom Kontoauszug abweichen.")
            }
            Text("Für ein einzelnes Konto steht „Kategorie in der Buchungszeile anzeigen“ im Kontextmenü des Kontos.")
                .appFont(.caption)
                .foregroundStyle(Theme.secondary)
        }
        .listStyle(.inset)
    }
}

private struct InspectorCustomizeTab: View {
    @Environment(AppModel.self) private var model
    @AppStorage(ViewLayout.inspectorKey) private var showInspector = true
    @AppStorage(InspectorDetail.defaultsKey) private var detail: InspectorDetail = .advanced

    var body: some View {
        List {
            ViewOptionToggle("Infospalte anzeigen", ViewLayout.inspectorKey)
            Toggle("Ausführliche Infospalte", isOn: InspectorDetail.isAdvanced($detail))
                .disabled(!showInspector)
                .help("Zeigt in der Infospalte alle Abschnitte einer Buchung, die sich mit „Anpassen“ ordnen lassen. Ausgeschaltet stehen dort Kopf, Aktionen und eine Zeile je Angabe.")
            Button("Abschnitte ordnen …") { model.inspectorLayoutRequest += 1 }
                .disabled(!showInspector || detail != .advanced || !model.canArrangeInspector)
            Text(model.shows(.bookings) && model.isMultiSelection
                ? "Mehrere Buchungen sind ausgewählt. Zum Ordnen der Abschnitte eine einzelne Buchung auswählen."
                : "Abschnitte ordnen und ausblenden geht direkt in der ausführlichen Infospalte einer Buchung.")
                .appFont(.caption)
                .foregroundStyle(Theme.secondary)
        }
        .listStyle(.inset)
    }
}

/// Asks what to reset: the open tab or the whole view. The other view stays either way.
private struct ViewResetConfirmation: ViewModifier {
    @Binding var isPresented: Bool
    let model: AppModel

    func body(content: Content) -> some View {
        content.confirmationDialog("Ansicht „\(model.viewMode.title)“ auf Standard zurücksetzen?", isPresented: $isPresented, titleVisibility: .visible) {
            Button("Nur „\(model.viewTab.title)“ zurücksetzen") { model.restoreViewStandard(model.viewTab) }
            Button("Alle Reiter zurücksetzen", role: .destructive) { model.restoreViewStandard() }
            Button("Abbrechen", role: .cancel) {}
        } message: {
            Text("Die andere Ansicht, Auswahl, Filter, archivierte Konten und Daten bleiben, wie sie sind.")
        }
    }
}

/// Above the main window while GiroCrab is in front, but never above other apps.
private struct FloatsWhileActive: NSViewRepresentable {
    final class Probe: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            let center = NotificationCenter.default
            center.removeObserver(self)
            guard window != nil else { return }
            for name in [NSApplication.didBecomeActiveNotification, NSApplication.didResignActiveNotification] {
                center.addObserver(self, selector: #selector(update), name: name, object: nil)
            }
            update()
        }

        @objc private func update() { window?.level = NSApp.isActive ? .floating : .normal }
    }

    func makeNSView(context: Context) -> Probe { Probe() }
    func updateNSView(_ view: Probe, context: Context) {}
}
#endif
