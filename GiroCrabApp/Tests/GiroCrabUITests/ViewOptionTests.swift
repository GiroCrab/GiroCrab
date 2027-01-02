#if os(macOS)
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// The directory of „Ansicht anpassen“, against the places that read the values, and the window.
@MainActor
final class ViewOptionTests: XCTestCase {
    override func tearDown() async throws {
        for option in ViewOption.all { AppDefaults.store.removeObject(forKey: option.key) }
        ToolbarLayoutStore.shared.reload()
        BookingHeaderLayoutStore.shared.reload()
    }

    private func makeModel() -> AppModel {
        AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    }

    func testEveryStoredValueIsListedOnce() {
        XCTAssertEqual(Set(ViewOption.all.map(\.key)).count, ViewOption.all.count)
    }

    /// Without a stored value a screen shows its own default. It has to be the one the reset writes.
    func testDefaultsMatchTheScreensThatReadThem() throws {
        let keys: [String: String] = [
            "SidebarDensity.defaultsKey": SidebarDensity.defaultsKey, "BookingDensity.defaultsKey": BookingDensity.defaultsKey,
            "InspectorDetail.defaultsKey": InspectorDetail.defaultsKey, "InspectorLayout.defaultsKey": InspectorLayout.defaultsKey,
            "ViewLayout.headerBankNameKey": ViewLayout.headerBankNameKey,
            "ViewLayout.headerAccountIdentifierKey": ViewLayout.headerAccountIdentifierKey,
            "ViewLayout.headerAccountHolderKey": ViewLayout.headerAccountHolderKey,
            "ViewLayout.headerAccountNoteKey": ViewLayout.headerAccountNoteKey,
            "ViewLayout.headerCardAvailabilityKey": ViewLayout.headerCardAvailabilityKey,
            "ViewLayout.headerCardAvailabilityPlacementKey": ViewLayout.headerCardAvailabilityPlacementKey,
            "ViewLayout.lastFetchKey": ViewLayout.lastFetchKey, "ViewLayout.compactHeaderKey": ViewLayout.compactHeaderKey,
            "ViewLayout.statisticsKey": ViewLayout.statisticsKey, "ViewLayout.budgetsKey": ViewLayout.budgetsKey,
            "ViewLayout.roomyRowsKey": ViewLayout.roomyRowsKey,
            "ViewLayout.categoryChipsKey": ViewLayout.categoryChipsKey,
            "ViewLayout.detailOnSelectionKey": ViewLayout.detailOnSelectionKey,
            "ViewLayout.runningBalanceKey": ViewLayout.runningBalanceKey, "ViewLayout.inspectorKey": ViewLayout.inspectorKey,
        ]
        let sources = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().appendingPathComponent("Sources/GiroCrabUI")
        let pattern = #/@AppStorage\(([A-Za-z.]+)\)[^=\n]*= ([^\n/{]+)/#
        var read = Set<String>()
        for file in try FileManager.default.contentsOfDirectory(at: sources, includingPropertiesForKeys: nil)
        where file.pathExtension == "swift" {
            for match in try String(contentsOf: file, encoding: .utf8).matches(of: pattern) {
                guard let key = keys[String(match.1)] else { continue }
                read.insert(key)
                let standard = String(describing: try XCTUnwrap(ViewOption[key].standard))
                XCTAssertEqual(plain(String(match.2)), standard, "\(match.1) in \(file.lastPathComponent)")
            }
        }
        XCTAssertEqual(Set(keys.values).subtracting(read), [])
        // whatever is not compared here has a store of its own
        XCTAssertEqual(Set(ViewOption.all.map(\.key)).subtracting(keys.values),
                       Set([SidebarPart.hiddenKey, AccountSidebarMode.defaultsKey, ToolbarLayout.defaultsKey,
                            BookingHeaderLayoutStore.defaultsKey, SidebarPart.categoriesCollapsedKey, SidebarPart.tagsCollapsedKey]
                           + ViewModeTests.expandedKeys))
    }

    /// `InspectorDetail.advanced.rawValue`, `.standard`, `true` and `""` as stored.
    private func plain(_ source: String) -> String {
        let value = source.trimmingCharacters(in: .whitespaces)
        if value == ".defaultValue" { return SidebarDensity.defaultValue.rawValue }
        if value == "\"\"" { return "" }
        return value.replacingOccurrences(of: ".rawValue", with: "").components(separatedBy: ".").last ?? value
    }

    func testResettingOneTabKeepsTheOthers() {
        let model = makeModel()
        for tab in ViewTab.allCases {
            model.setShownInSidebar(.wealth, false)
            ToolbarLayoutStore.shared.layout.toolbarShown = false
            BookingHeaderLayoutStore.shared.layout.setShown(false, for: .period)
            AppDefaults.store.set(true, forKey: ViewLayout.runningBalanceKey)
            AppDefaults.store.set(false, forKey: ViewLayout.inspectorKey)

            model.restoreViewStandard(tab)
            XCTAssertEqual(model.showsInSidebar(.wealth), tab == .sidebar, "\(tab)")
            XCTAssertEqual(ToolbarLayoutStore.shared.layout.toolbarShown, tab == .toolbar, "\(tab)")
            XCTAssertEqual(BookingHeaderLayoutStore.shared.layout.isShown(.period), tab == .header, "\(tab)")
            XCTAssertEqual(AppDefaults.store.bool(forKey: ViewLayout.runningBalanceKey), tab != .list, "\(tab)")
            XCTAssertEqual(AppDefaults.store.bool(forKey: ViewLayout.inspectorKey), tab == .inspector, "\(tab)")
        }
    }

    /// The full inspector belongs to „Erweitert“, the short one to „Einfach“. A stored choice changes only with the reset.
    func testInspectorDetailStartsWithItsViewAndChangesOnlyWithTheReset() {
        let store = InMemoryDefaults(), sets = ViewSets(defaults: store)
        var detail: String? { store.string(forKey: InspectorDetail.defaultsKey) }
        sets.startSimple()
        XCTAssertEqual(detail, "simple", "new installation")
        sets.switchTo(.advanced)
        XCTAssertEqual(detail, "advanced", "the first switch")

        store.set("simple", forKey: InspectorDetail.defaultsKey)
        sets.switchTo(.simple)
        sets.switchTo(.advanced)
        XCTAssertEqual(detail, "simple", "the user's choice")
        InspectorDetail.migrate(store: store, hasData: true)
        ViewOption.restore(.list, to: .advanced, in: store)
        XCTAssertEqual(detail, "simple")
        ViewOption.restore(.inspector, to: .advanced, in: store)
        XCTAssertEqual(detail, "advanced")
        ViewOption.restore(.inspector, to: .simple, in: store)
        XCTAssertEqual(detail, "simple")
    }

    /// The inspector has no switch of its own: the full one starts with the bar for „Anpassen“, the short one at the top.
    func testInspectorHasNoSwitchAndNoEmptyBarAboveTheShortOne() throws {
        let model = makeModel()
        model.sidebarSelection = .allAccounts
        model.selectedBookingIDs = [try XCTUnwrap(model.visibleBookings.first).id]
        for detail in InspectorDetail.allCases {
            AppDefaults.store.set(detail.rawValue, forKey: InspectorDetail.defaultsKey)
            let window = show(InspectorView().environment(model), size: NSSize(width: 340, height: 700))
            defer { window.close() }
            let content = try XCTUnwrap(window.contentView)
            func all(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(all) }
            func top(_ view: NSView) -> CGFloat { content.bounds.maxY - content.convert(view.bounds, from: view).maxY }
            let list = try XCTUnwrap(all(content).first { $0 is NSScrollView && $0.bounds.height > 300 })
            let gap = content.isFlipped ? content.convert(list.bounds, from: list).minY : top(list)
            if detail == .simple { XCTAssertEqual(gap, 0, accuracy: 1) } else { XCTAssertGreaterThan(gap, 15) }
            XCTAssertFalse(all(content).contains { view in
                view is NSSwitch && view.enclosingScrollView == nil
            }, "\(detail)")
        }
    }

    func testSectionsCanBeArrangedForOneBookingOnly() throws {
        let model = makeModel()
        model.sidebarSelection = .allAccounts
        let ids = model.visibleBookings.prefix(2).map(\.id)
        model.selectedBookingIDs = [ids[0]]
        XCTAssertTrue(model.canArrangeInspector)
        model.selectedBookingIDs = Set(ids)
        XCTAssertNotNil(model.selectedBooking, "keeps its focus row")
        XCTAssertFalse(model.canArrangeInspector)
        model.selectedBookingIDs = [ids[1]]
        XCTAssertTrue(model.canArrangeInspector)
    }

    func testTabsWithoutEffectOnTheOpenPageAreNamed() throws {
        let model = makeModel()
        model.sidebarSelection = .allAccounts
        XCTAssertEqual(ViewTab.allCases.filter(model.affects), ViewTab.allCases)
        XCTAssertTrue(ViewTab.allCases.allSatisfy { model.note(for: $0) == nil })
        XCTAssertEqual(model.tabForOpenPage, .list)

        let depot = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage && $0.connectionId != nil })
        model.sidebarSelection = .account(depot.id)
        XCTAssertTrue(model.affects(.header), "its bank and fetch time")
        XCTAssertEqual(model.note(for: .header), String(localized: "Kontonotiz, Kartenbetrag und Schaltflächen wirken auf dieser Seite nicht."))

        model.sidebarSelection = .wealth
        XCTAssertEqual(ViewTab.allCases.filter(model.affects), [.sidebar, .toolbar, .list], "its diagram")
        XCTAssertNotNil(model.note(for: .list))
        XCTAssertEqual(model.tabForOpenPage, .sidebar)

        model.sidebarSelection = .documents
        XCTAssertEqual(ViewTab.allCases.filter(model.affects), [.sidebar, .toolbar])
        XCTAssertTrue([ViewTab.header, .list, .inspector].allSatisfy { model.note(for: $0) != nil })

        model.sidebarSelection = .planned
        XCTAssertEqual(ViewTab.allCases.filter(model.affects), [.sidebar, .toolbar, .inspector])
    }

    /// Every option of the directory has an entry, and it chooses its tab.
    func testPaletteFindsEveryOptionAndOpensItsTab() throws {
        let model = makeModel()
        var opened = 0
        let items = CommandPaletteView.customizeItems(model) { opened += 1 }
        for option in ViewOption.all {
            guard let name = option.name else { continue }
            let item = try XCTUnwrap(items.first { $0.title == name }, name)
            item.action()
            XCTAssertEqual(model.viewTab, option.tab, name)
        }
        XCTAssertGreaterThan(opened, 15)
    }

    /// What a user of the version before this window had set, as that version stored it.
    func testSettingsOfTheVersionBeforeStayAsTheyWere() throws {
        let toolbar = """
        {"entries":[{"id":"navigation","kind":"navigation","shown":true},{"id":"A","kind":"fixed","shown":true},
        {"id":"scope","kind":"scope","shown":false},{"id":"header","kind":"header","shown":true},
        {"id":"beforeFilters","kind":"flexible","shown":true},{"id":"direction","kind":"direction","shown":false},
        {"id":"afterFilters","kind":"flexible","shown":true},{"id":"transfer","kind":"transfer","shown":false},
        {"id":"newBooking","kind":"newBooking","shown":true},{"id":"sync","kind":"sync","shown":true},
        {"id":"inspector","kind":"inspector","shown":true},{"id":"privacy","kind":"privacy","shown":true},
        {"id":"search","kind":"search","shown":true},{"id":"palette","kind":"palette","shown":false},
        {"id":"export","kind":"export","shown":false},{"id":"print","kind":"print","shown":true},
        {"id":"rules","kind":"rules","shown":false},{"id":"lock","kind":"lock","shown":false},
        {"id":"settings","kind":"settings","shown":false}],"toolbarShown":true}
        """
        let header = """
        {"order":["separator:A","categorySums","separator:standard","accounts","filters","tags","period","amount","uncategorized",
        "unchecked","refreshAccount","documents","analytics"],"hidden":["categorySums","tags"],"hasSeparateDividers":true}
        """
        let saved: [String: Any] = [
            "sidebar.hiddenParts": ["categories", "payments"], "sidebar.accountView": "byKind", "sidebarDensity": "compact",
            "toolbar.main.layout": Data(toolbar.utf8), "booking.header.layout": Data(header.utf8),
            "booking.header.showBankName": false, "booking.header.showAccountHolder": false, "showLastFetch": true,
            "compactHeader": true, "showStatistics": false, "showBudgets": false, "bookingDensity": "compact",
            "showCategoryChips": false, "showRunningBalance": true, "showInspector": false, "inspectorDetail": "simple",
        ]
        XCTAssertEqual(Set(saved.keys).subtracting(ViewOption.all.map(\.key)), [], "the keys are still the ones in use")
        for (key, value) in saved { AppDefaults.store.set(value, forKey: key) }
        ToolbarLayoutStore.shared.reload()
        BookingHeaderLayoutStore.shared.reload()

        func checkBars() {
            XCTAssertEqual(ToolbarLayoutStore.shared.layout.entries.filter(\.shown).map(\.kind), [
                "navigation", "fixed", "header", "flexible", "flexible", "newBooking", "sync", "inspector", "privacy", "search", "print",
            ])
            XCTAssertEqual(BookingHeaderLayoutStore.shared.layout.visibleRows.map(\.id), [
                "separator:A", "separator:standard", "accounts", "filters", "period", "amount", "uncategorized", "unchecked",
                "refreshAccount", "documents", "analytics",
            ])
        }

        let model = makeModel()
        XCTAssertEqual(model.hiddenSidebarParts, [.categories, .payments])
        XCTAssertEqual(model.accountView, .byKind)
        checkBars()

        // neither the main window nor any tab writes over them
        let window = show(MainSplitView().environment(model), size: NSSize(width: 1360, height: 820))
        defer { window.close() }
        for tab in ViewTab.allCases {
            model.viewTab = tab
            show(ViewCustomizeWindow().environment(model), size: NSSize(width: 510, height: 560)).close()
        }
        for (key, value) in saved where !(value is Data) {
            XCTAssertEqual(AppDefaults.store.object(forKey: key) as? NSObject, value as? NSObject, key)
        }
        ToolbarLayoutStore.shared.reload()
        BookingHeaderLayoutStore.shared.reload()
        checkBars()
        XCTAssertNil(AppDefaults.store.object(forKey: ViewLayout.roomyRowsKey))
    }

    /// Every free spot of the window with the menu opens the tab of the area clicked on.
    func testRightClickOpensTheTabOfItsArea() throws {
        let model = makeModel()
        model.sidebarSelection = .allAccounts
        let main = show(MainSplitView().environment(model), size: NSSize(width: 1360, height: 820))
        let bar = show(MacWindowToolbar(columns: .constant(.all), geometry: MacToolbarGeometry()).environment(model),
                       size: NSSize(width: 1100, height: 40))
        defer { main.close(); bar.close() }
        XCTAssertEqual(try tabsOpened(in: main, model), [.sidebar, .header])
        XCTAssertEqual(try tabsOpened(in: bar, model), [.toolbar])
    }

    /// Menu „Darstellung“ and Einstellungen › Darstellung name no tab.
    func testEntryWithoutATabOpensTheOneForTheOpenPage() throws {
        let model = makeModel()
        let entry = show(Color.white.contextMenu { CustomizeViewButton(model: model) }, size: NSSize(width: 100, height: 40))
        defer { entry.close() }
        model.sidebarSelection = .allAccounts
        XCTAssertEqual(try tabsOpened(in: entry, model), [.list])
        model.sidebarSelection = .documents
        XCTAssertEqual(try tabsOpened(in: entry, model), [.sidebar])
    }

    private func tabsOpened(in window: NSWindow, _ model: AppModel) throws -> Set<ViewTab> {
        let view = try XCTUnwrap(window.contentView)
        var tabs = Set<ViewTab>()
        for x in stride(from: 5, to: view.bounds.width, by: 150) {
            for y in stride(from: 6, to: view.bounds.height, by: 14) {
                guard let menu = view.contextMenu(at: NSPoint(x: x, y: y), in: window),
                      menu.items.map(\.title) == ["Ansicht anpassen …"] else { continue }
                model.viewTab = .inspector // no right-click leads there
                menu.performActionForItem(at: 0)
                XCTAssertNotEqual(model.viewTab, .inspector, "\(x), \(y)")
                tabs.insert(model.viewTab)
            }
        }
        return tabs
    }

    @discardableResult
    private func show(_ view: some View, size: NSSize) -> NSWindow {
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: view.defaultAppStorage(AppDefaults.store))
        window.contentView?.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.4))
        return window
    }

    func testShowingTheTabsChangesNothing() {
        let model = makeModel()
        let before = stored
        for tab in ViewTab.allCases {
            model.viewTab = tab
            show(ViewCustomizeWindow().environment(model), size: NSSize(width: 510, height: 560)).close()
            XCTAssertEqual(stored, before, "\(tab)")
        }
    }

    func testResettingEverythingKeepsSelectionAndOtherSettings() {
        let model = makeModel()
        model.sidebarSelection = .uncategorized
        model.directionFilter = .income
        model.setShownInSidebar(.wealth, false)
        model.accountView = .byKind
        ToolbarLayoutStore.shared.layout.entries.reverse()
        BookingHeaderLayoutStore.shared.layout.setShown(true, for: .direction)
        for key in [ViewLayout.roomyRowsKey, ViewLayout.compactHeaderKey] { AppDefaults.store.set(true, forKey: key) }
        AppDefaults.store.set(NegativeAmountStyle.red.rawValue, forKey: NegativeAmountStyle.defaultsKey)
        defer { AppDefaults.store.removeObject(forKey: NegativeAmountStyle.defaultsKey) }

        model.restoreViewStandard()
        XCTAssertTrue(model.showsInSidebar(.wealth), "also what is held in memory")
        XCTAssertNil(model.accountViewChoice)
        XCTAssertEqual(ToolbarLayoutStore.shared.layout, .standard)
        XCTAssertEqual(BookingHeaderLayoutStore.shared.layout, BookingHeaderLayout())
        for key in [ViewLayout.roomyRowsKey, ViewLayout.compactHeaderKey] { XCTAssertFalse(AppDefaults.store.bool(forKey: key)) }
        XCTAssertEqual(model.sidebarSelection, .uncategorized)
        XCTAssertEqual(model.directionFilter, .income)
        XCTAssertEqual(AppDefaults.store.string(forKey: NegativeAmountStyle.defaultsKey), NegativeAmountStyle.red.rawValue)
    }

    private var stored: NSDictionary {
        Dictionary(uniqueKeysWithValues: ViewOption.all.compactMap { option in
            AppDefaults.store.object(forKey: option.key).map { (option.key, $0) }
        }) as NSDictionary
    }
}
#endif
