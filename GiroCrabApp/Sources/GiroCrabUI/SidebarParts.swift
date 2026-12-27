import SwiftUI

/// Parts of the sidebar the user can hide, per device. The accounts always stay.
enum SidebarPart: String, CaseIterable, Identifiable {
    // in the order of the sidebar
    case newBookings
    case wealth
    /// The buttons beside the „Konten“ heading and the search field below it.
    case accountTools
    case payments
    case documents
    case categories

    static let hiddenKey = "sidebar.hiddenParts"
    var id: String { rawValue }

    static func loadHidden(_ defaults: UserDefaults = AppDefaults.store) -> Set<SidebarPart> {
        Set((defaults.stringArray(forKey: hiddenKey) ?? []).compactMap(SidebarPart.init))
    }

    static func saveHidden(_ parts: Set<SidebarPart>, _ defaults: UserDefaults = AppDefaults.store) {
        defaults.set(parts.map(\.rawValue).sorted(), forKey: hiddenKey)
    }

    var title: LocalizedStringKey {
        switch self {
        case .newBookings: "Neue Umsätze"
        case .wealth: "Vermögen"
        case .accountTools: "Knöpfe und Suche bei „Konten“"
        case .payments: "Zahlungen"
        case .documents: "Dokumente"
        case .categories: "Kategorien"
        }
    }
}

extension AppModel {
    func showsInSidebar(_ part: SidebarPart) -> Bool { !hiddenSidebarParts.contains(part) }

    /// Changes only the sidebar: the selection and the filters stay, also when their row is hidden.
    func setShownInSidebar(_ part: SidebarPart, _ shown: Bool) {
        if shown { hiddenSidebarParts.remove(part) } else { hiddenSidebarParts.insert(part) }
    }

    func sidebarPartBinding(_ part: SidebarPart) -> Binding<Bool> {
        Binding(get: { self.showsInSidebar(part) }, set: { self.setShownInSidebar(part, $0) })
    }
}

/// The check marks, the same on Mac, iPhone and iPad.
struct SidebarPartToggles: View {
    let model: AppModel

    var body: some View {
        ForEach(SidebarPart.allCases) { part in
            Toggle(part.title, isOn: model.sidebarPartBinding(part))
        }
    }
}

#if os(macOS)
/// Menu of the sidebar itself: button in the footer, Darstellung › Seitenleiste anpassen, right-click on free area, headings,
/// footer and on rows without a menu of their own.
struct SidebarOptionsMenu: View {
    let model: AppModel
    /// The setting of Einstellungen › Darstellung.
    @AppStorage(SidebarDensity.defaultsKey) private var density: SidebarDensity = .defaultValue

    var body: some View {
        // not a `Section`: that adds a separator of its own, also as the first entry of the menu
        Text("In der Seitenleiste anzeigen")
        SidebarPartToggles(model: model)
        Divider()
        Picker("Konten anzeigen", selection: Binding(get: { model.accountView }, set: { model.accountView = $0 })) {
            ForEach(AccountSidebarMode.allCases) { Text($0.title).tag($0) }
        }
        Picker("Dichte", selection: $density) {
            ForEach(SidebarDensity.allCases) { Text($0.title).tag($0) }
        }
        // also beside „Konten“, while those buttons show
        Toggle("Archivierte Konten anzeigen",
               isOn: Binding(get: { model.showArchivedAccounts }, set: { model.showArchivedAccounts = $0 }))
            .disabled(!model.hasArchivedAccounts)
    }
}

/// Footer button beside „+“: a full sidebar has no free area to right-click. Not a gear, that stands for the app's
/// settings and those of an account.
struct SidebarOptionsButton: View {
    static let symbol = "switch.2"
    let model: AppModel

    var body: some View {
        Menu {
            SidebarOptionsMenu(model: model)
        } label: {
            Image(systemName: Self.symbol).frame(width: 24, height: 18).contentShape(Rectangle())
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .fixedSize()
        .help("Seitenleiste anpassen")
        .accessibilityLabel("Seitenleiste anpassen")
    }
}
#else
extension SidebarPart {
    /// The pages behind the part's rows; the other parts hold no page of their own.
    var pages: [SidebarItem] {
        switch self {
        case .newBookings: [.newBookings]
        case .wealth: [.wealth]
        case .payments: [.planned, .directDebits, .subscriptions]
        case .documents: [.documents]
        case .accountTools, .categories: []
        }
    }
}

/// Footer button as on the Mac. A menu of its own: a submenu of ⋯ closes after every check mark.
struct SidebarOptionsButton: View {
    @Environment(\.sidebarPicked) private var sidebarPicked
    @Bindable var model: AppModel

    var body: some View {
        Menu {
            Section("In der Seitenleiste anzeigen") {
                SidebarPartToggles(model: model)
                    .menuActionDismissBehavior(.disabled) // several check marks in one go
            }
            Section {
                Picker("Konten anzeigen", selection: $model.accountView) {
                    ForEach(AccountSidebarMode.allCases) { Text($0.title).tag($0) }
                }
                .pickerStyle(.menu) // a submenu, not three more rows
                if model.hasArchivedAccounts {
                    Toggle("Archivierte Konten anzeigen", isOn: $model.showArchivedAccounts)
                        .menuActionDismissBehavior(.disabled)
                }
            }
            // no ⌘K here, and in portrait no tab for „Neue Umsätze“
            let pages = SidebarPart.allCases.filter { !model.showsInSidebar($0) }.flatMap(\.pages)
            if !pages.isEmpty {
                Menu("Ausgeblendete Seite öffnen") { // a submenu: the names already stand above
                    ForEach(pages, id: \.self) { page in
                        Button(Self.title(page)) {
                            model.interactiveSidebarSelection = page
                            sidebarPicked?()
                        }
                    }
                }
            }
        } label: {
            Image(systemName: "switch.2").appFont(.body).frame(width: 44, height: 44).contentShape(Rectangle())
        }
        .menuOrder(.fixed)
        .padding(.vertical, -8) // the tap area fills the footer's own padding
        .accessibilityLabel("Seitenleiste anpassen")
        .accessibilityIdentifier("sidebar.options")
    }

    private static func title(_ page: SidebarItem) -> LocalizedStringKey {
        switch page {
        case .newBookings: "Neue Umsätze"
        case .wealth: "Vermögen"
        case .planned: "Geplant"
        case .directDebits: "Lastschriften"
        case .subscriptions: "Abos & Verträge"
        default: "Belege & Postbox"
        }
    }
}
#endif

extension View {
    /// Mac: the sidebar's own menu on a heading, the footer or a row without its own menu, also beside the text.
    @ViewBuilder
    func sidebarOptionsMenu(_ model: AppModel) -> some View {
        #if os(macOS)
        contentShape(Rectangle()).contextMenu { SidebarOptionsMenu(model: model) }
        #else
        self
        #endif
    }
}
