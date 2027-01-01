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
    case tags

    static let hiddenKey = "sidebar.hiddenParts"
    /// The tree below „Kategorien“ folded away; the heading stays.
    static let categoriesCollapsedKey = "sidebar.categoriesCollapsed"
    static let tagsCollapsedKey = "sidebar.tagsCollapsed"
    var id: String { rawValue }

    static func loadHidden(_ defaults: UserDefaults = AppDefaults.store) -> Set<SidebarPart> {
        Set((defaults.stringArray(forKey: hiddenKey) ?? []).compactMap(SidebarPart.init))
    }

    static func saveHidden(_ parts: Set<SidebarPart>, _ defaults: UserDefaults = AppDefaults.store) {
        defaults.set(parts.map(\.rawValue).sorted(), forKey: hiddenKey)
    }

    /// The parts of this platform's sidebar. Tags are on the Mac only: „Tags verwalten“ is there, too.
    static var offered: [SidebarPart] {
        #if os(macOS)
        allCases
        #else
        allCases.filter { $0 != .tags }
        #endif
    }

    var title: LocalizedStringKey {
        switch self {
        case .newBookings: "Neue Umsätze"
        case .wealth: "Vermögen"
        case .accountTools: "Knöpfe und Suche bei „Konten“"
        case .payments: "Zahlungen"
        case .documents: "Dokumente"
        case .categories: "Kategorien"
        case .tags: "Tags"
        }
    }
}

extension AppModel {
    func showsInSidebar(_ part: SidebarPart) -> Bool { SidebarPart.offered.contains(part) && !hiddenSidebarParts.contains(part) }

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

/// The check marks, on iPhone and iPad all but the tags.
struct SidebarPartToggles: View {
    let model: AppModel

    var body: some View {
        ForEach(SidebarPart.offered) { part in
            Toggle(part.title, isOn: model.sidebarPartBinding(part))
        }
    }
}

#if os(iOS)
extension SidebarPart {
    /// The pages behind the part's rows; the other parts hold no page of their own.
    var pages: [SidebarItem] {
        switch self {
        case .newBookings: [.newBookings]
        case .wealth: [.wealth]
        case .payments: [.planned, .directDebits, .subscriptions]
        case .documents: [.documents]
        case .accountTools, .categories, .tags: []
        }
    }
}

/// Footer button: „Ansicht anpassen“ › „Seitenleiste“.
struct SidebarOptionsButton: View {
    let model: AppModel

    var body: some View {
        Button { model.openViewCustomize(.sidebar) } label: {
            Image(systemName: "switch.2").appFont(.body).frame(width: 44, height: 44).contentShape(Rectangle())
        }
        .buttonStyle(.borderless)
        .padding(.vertical, -8) // the tap area fills the footer's own padding
        .accessibilityLabel("Seitenleiste anpassen")
        .accessibilityIdentifier("sidebar.options")
    }
}

/// In the sidebar's ⋯ menu while a page has no row: no ⌘K here, and in portrait no tab for „Neue Umsätze“.
struct HiddenPagesMenu: View {
    @Environment(AppModel.self) private var model
    @Environment(\.sidebarPicked) private var sidebarPicked

    var body: some View {
        let pages = SidebarPart.offered.filter { !model.showsInSidebar($0) }.flatMap(\.pages)
        if !pages.isEmpty {
            Menu {
                ForEach(pages, id: \.self) { page in
                    Button(Self.title(page)) {
                        model.interactiveSidebarSelection = page
                        sidebarPicked?()
                    }
                }
            } label: { Label("Ausgeblendete Seite öffnen", systemImage: "eye") }
        }
    }

    private static func title(_ page: SidebarItem) -> LocalizedStringKey {
        switch page {
        case .newBookings: "Neue Umsätze"
        case .wealth: "Vermögen"
        case .planned: "Geplant"
        case .directDebits: "Lastschrifteinzug"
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
