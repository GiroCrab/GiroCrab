#if os(macOS)
import SwiftUI

/// The tabs of „Ansicht anpassen“, by the area they change.
enum ViewTab: String, CaseIterable, Identifiable {
    case sidebar, toolbar, header, list, inspector

    var id: String { rawValue }

    var title: String {
        switch self {
        case .sidebar: String(localized: "Seitenleiste")
        case .toolbar: String(localized: "Symbolleiste")
        case .header: String(localized: "Kopfleiste")
        case .list: String(localized: "Buchungsliste")
        case .inspector: String(localized: "Infospalte")
        }
    }
}

/// The directory of what „Ansicht anpassen“ changes: one entry per stored value. The two views (`ViewSets`), the window
/// with its pale tabs and its reset, and ⌘K all read it. The screens go on reading their value where they need it; `ViewOptionTests` compares their
/// defaults with the ones here. Colours, text size and logos do not belong here. Rules: docs/ANSICHTEN_UI.md.
struct ViewOption: Identifiable {
    /// The pages an option changes something on.
    enum Pages { case all, bookings, depotHeader, diagram, inspector, none }

    let key: String
    let tab: ViewTab
    let pages: Pages
    /// nil: folded at its own heading, neither a row in the window nor an entry in ⌘K.
    let name: String?
    /// What the reset stores; nil: no value, the screen decides.
    let standard: Any?
    /// The same for „Einfach“, where it differs.
    let simple: Any?
    /// The stored switch means the opposite of its name.
    let isInverted: Bool

    var id: String { key }

    private init(_ key: String, _ tab: ViewTab, _ pages: Pages, _ name: String?, _ standard: Any?,
                 simple: Any? = nil, inverted: Bool = false) {
        self.key = key
        self.tab = tab
        self.pages = pages
        self.name = name
        self.standard = standard
        self.simple = simple ?? standard
        isInverted = inverted
    }

    /// A section „Einfach“ starts with folded; each view remembers it.
    private static func section(_ key: String, _ tab: ViewTab, standard: Any? = nil, simple: Bool) -> ViewOption {
        .init(key, tab, .none, nil, standard, simple: simple)
    }

    static subscript(key: String) -> ViewOption {
        guard let option = all.first(where: { $0.key == key }) else { preconditionFailure("not in the directory: \(key)") }
        return option
    }

    static let all: [ViewOption] = [
        .init(SidebarPart.hiddenKey, .sidebar, .all, String(localized: "In der Seitenleiste anzeigen"), [String](),
              simple: [SidebarPart.accountTools, .payments, .documents].map(\.rawValue).sorted()),
        section(SidebarPart.categoriesCollapsedKey, .sidebar, standard: false, simple: true),
        section(SidebarPart.tagsCollapsedKey, .sidebar, standard: true, simple: true),
        .init(AccountSidebarMode.defaultsKey, .sidebar, .all, String(localized: "Konten anzeigen"), nil),
        .init(SidebarDensity.defaultsKey, .sidebar, .all, String(localized: "Dichte der Seitenleiste"),
              SidebarDensity.defaultValue.rawValue),

        .init(ToolbarLayout.defaultsKey, .toolbar, .all, String(localized: "Symbolleiste anpassen"),
              try? JSONEncoder().encode(ToolbarLayout.standard), simple: try? JSONEncoder().encode(ToolbarLayout.simple)),

        .init(BookingHeaderLayoutStore.defaultsKey, .header, .bookings, String(localized: "Kopfleiste anpassen"),
              try? JSONEncoder().encode(BookingHeaderLayout()), simple: try? JSONEncoder().encode(BookingHeaderLayout.simple)),
        .init(ViewLayout.headerBankNameKey, .header, .depotHeader, String(localized: "Bankname"), true),
        .init(ViewLayout.headerAccountIdentifierKey, .header, .depotHeader, String(localized: "IBAN / Kontonummer"), true),
        .init(ViewLayout.headerAccountHolderKey, .header, .depotHeader, String(localized: "Kontoinhaber"), true, simple: false),
        .init(ViewLayout.lastFetchKey, .header, .depotHeader, String(localized: "Abrufzeit anzeigen"), true),
        .init(ViewLayout.headerAccountNoteKey, .header, .bookings, String(localized: "Kontonotiz"), true),
        .init(ViewLayout.headerCardAvailabilityKey, .header, .bookings, String(localized: "Verfügbarer Kartenbetrag"), true),
        .init(ViewLayout.headerCardAvailabilityPlacementKey, .header, .bookings, String(localized: "Position des Kartenbetrags"),
              CardAvailabilityPlacement.trailing.rawValue),

        .init(ViewLayout.compactHeaderKey, .list, .diagram, String(localized: "Diagramm anzeigen"), false, inverted: true),
        .init(ViewLayout.statisticsKey, .list, .bookings, String(localized: "Auswertungen anzeigen"), true, simple: false),
        .init(ViewLayout.budgetsKey, .list, .bookings, String(localized: "Budgets anzeigen"), true),
        .init(BookingDensity.defaultsKey, .list, .bookings, String(localized: "Buchungsdichte"), BookingDensity.standard.rawValue,
              simple: BookingDensity.compact.rawValue),
        .init(ViewLayout.roomyRowsKey, .list, .bookings, String(localized: "Mehr Abstand zwischen den Zeilen"), false, simple: true),
        .init(ViewLayout.categoryChipsKey, .list, .bookings, String(localized: "Kategorie in Buchungen anzeigen"), true),
        .init(ViewLayout.detailOnSelectionKey, .list, .bookings, String(localized: "Detailansicht bei Buchungsauswahl"), false),
        .init(ViewLayout.runningBalanceKey, .list, .bookings, String(localized: "Saldo anzeigen"), false),
        // these store „expanded“; without a value „Zusammensetzung“ is open
        section(ViewLayout.depotCompositionKey, .list, simple: false),
        section(ViewLayout.tangibleCompositionKey, .list, simple: false),
        section(ViewLayout.wealthSecuritiesCompositionKey, .list, simple: false),
        section(ViewLayout.wealthTangiblesCompositionKey, .list, simple: false),
        section(ViewLayout.wealthCompositionKey(.all), .list, simple: false),
        section(ViewLayout.wealthCompositionKey(.cash), .list, simple: false),

        .init(ViewLayout.inspectorKey, .inspector, .inspector, String(localized: "Infospalte anzeigen"), true),
        .init(InspectorDetail.defaultsKey, .inspector, .bookings, String(localized: "Ausführliche Infospalte"),
              InspectorDetail.advanced.rawValue, simple: InspectorDetail.simple.rawValue),
        .init(InspectorLayout.defaultsKey, .inspector, .bookings, String(localized: "Abschnitte der Infospalte ordnen"), ""),
    ]

    /// What a view of this kind starts with: one tab or (nil) all.
    static func restore(_ tab: ViewTab? = nil, to template: ViewTemplate, in defaults: UserDefaults = AppDefaults.store) {
        for option in all where tab == nil || option.tab == tab {
            option.store(template == .simple ? option.simple : option.standard, in: defaults)
        }
    }

    /// nil: no value. Only what differs, every write re-renders the views that read the key.
    func store(_ value: Any?, in defaults: UserDefaults) {
        if value as? NSObject == defaults.object(forKey: key) as? NSObject { return }
        if let value { defaults.set(value, forKey: key) } else { defaults.removeObject(forKey: key) }
    }
}

extension AppModel {
    /// Where „Ansicht anpassen“ opens without a tab named.
    var tabForOpenPage: ViewTab { shows(.bookings) ? .list : .sidebar }

    /// Whether the open page shows something of these options.
    func shows(_ pages: ViewOption.Pages) -> Bool {
        switch pages {
        case .all: true
        case .bookings: mainColumn == .bookings && presentation == .bookings
        case .depotHeader: shows(.bookings) || showsDepot
        case .diagram: hasDiagram
        case .inspector: showsBookingInspector
        case .none: false
        }
    }

    /// A depot's band shows the same details as an account's, although it is no booking list.
    private var showsDepot: Bool {
        if mainColumn == .bookings, case .securities = presentation { true } else { false }
    }

    /// The inspector shows one booking, not the summary of several: its sections can be arranged.
    var canArrangeInspector: Bool { shows(.bookings) && selectedBooking != nil && !isMultiSelection }

    /// A tab without any effect on the open page is pale.
    func affects(_ tab: ViewTab) -> Bool {
        ViewOption.all.contains { $0.tab == tab && shows($0.pages) }
    }

    /// What the tab says about the open page; nil where all of it works.
    func note(for tab: ViewTab) -> String? {
        if shows(.bookings) { return nil }
        switch tab {
        case .sidebar, .toolbar: return nil
        case .header:
            return shows(.depotHeader) ? String(localized: "Kontonotiz, Kartenbetrag und Schaltflächen wirken auf dieser Seite nicht.")
                : String(localized: "Wirkt bei Konten und Buchungslisten, nicht auf dieser Seite.")
        case .list:
            return shows(.diagram) ? String(localized: "Auf dieser Seite wirkt davon nur „Diagramm“.")
                : String(localized: "Wirkt in Buchungslisten, nicht auf dieser Seite.")
        case .inspector:
            return shows(.inspector) ? String(localized: "Auf dieser Seite wirkt davon nur „Infospalte anzeigen“.")
                : String(localized: "Die Infospalte gehört zu den Buchungslisten und fehlt auf dieser Seite.")
        }
    }
}
#endif
