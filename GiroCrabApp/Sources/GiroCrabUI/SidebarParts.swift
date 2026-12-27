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
    /// The tree below „Kategorien“ folded away; the heading stays.
    static let categoriesCollapsedKey = "sidebar.categoriesCollapsed"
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
        if part == .accountTools, !shown { sidebarAccountSearch = "" }
    }

    /// A running search keeps its field also in a view that hides it: no account stays out of the list unseen.
    func showsAccountSearch(open: Bool) -> Bool {
        isSidebarAccountSearching || (showsInSidebar(.accountTools) && open)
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
/// Footer button beside „+“: a full sidebar has no free area to right-click. Not a gear, that stands for the app's
/// settings and those of an account.
struct SidebarOptionsButton: View {
    let model: AppModel

    var body: some View {
        CustomizeViewButton(model: model, tab: .sidebar, title: "Seitenleiste anpassen", systemImage: "switch.2")
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
            .font(.system(size: 13)) // size and colour of the menu „+“ beside it
            .foregroundStyle(Color.primary)
            .frame(width: 23, height: 14)
            .contentShape(Rectangle())
            .help("Seitenleiste anpassen")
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
    /// Mac: „Ansicht anpassen …“ on a heading, the footer or a row without its own menu, also beside the text.
    @ViewBuilder
    func sidebarOptionsMenu(_ model: AppModel) -> some View {
        #if os(macOS)
        contentShape(Rectangle()).contextMenu { CustomizeViewButton(model: model, tab: .sidebar) }
        #else
        self
        #endif
    }
}
