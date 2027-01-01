#if os(macOS)
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// „Einfach“ and „Erweitert“: two saved sets of the same settings.
@MainActor
final class ViewModeTests: XCTestCase {
    private let defaults = InMemoryDefaults()
    private var sets: ViewSets { ViewSets(defaults: defaults) }

    override func tearDown() async throws {
        for key in ViewOption.all.map(\.key) + [ViewSets.activeKey, ViewSets.setsKey, ViewSets.pendingKey] {
            AppDefaults.store.removeObject(forKey: key)
        }
        ToolbarLayoutStore.shared.reload()
        BookingHeaderLayoutStore.shared.reload()
    }

    private func makeModel() -> AppModel {
        AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    }
    private func values(_ defaults: UserDefaults) -> NSDictionary {
        Dictionary(uniqueKeysWithValues: ViewOption.all.compactMap { option in
            defaults.object(forKey: option.key).map { (option.key, $0) }
        }) as NSDictionary
    }

    /// What a view nobody adapted shows.
    private func preset(_ mode: ViewMode) -> NSDictionary {
        let fresh = InMemoryDefaults()
        ViewOption.restore(to: mode.template, in: fresh)
        return values(fresh)
    }


    func testEachViewKeepsItsOwnAdjustments() {
        defaults.set("spacious", forKey: BookingDensity.defaultsKey)
        defaults.set(false, forKey: ViewLayout.budgetsKey)
        let advanced = values(defaults)
        XCTAssertEqual(sets.active, .advanced, "a stored layout is the advanced view")

        sets.switchTo(.simple)
        XCTAssertEqual(sets.active, .simple)
        XCTAssertEqual(values(defaults), preset(.simple))
        defaults.set(true, forKey: ViewLayout.runningBalanceKey)
        let simple = values(defaults)

        for _ in 0..<3 {
            sets.switchTo(.advanced)
            XCTAssertEqual(values(defaults), advanced, "also the keys that never had a value")
            sets.switchTo(.simple)
            XCTAssertEqual(values(defaults), simple)
        }
    }

    func testSettingsThatChangeListsOrSumsAreShared() {
        for key in ["sidebar.showArchived", "wealth.grouping", ViewLayout.usedCreditAccountsKey, NegativeAmountStyle.defaultsKey,
                    ViewLayout.hiddenCategoryChipAccountsKey, AppModel.categorySumsFollowAccountFilterKey, PrivacyMode.enabledKey] {
            XCTAssertFalse(ViewOption.all.contains { $0.key == key }, key)
        }
    }

    /// On by default in both views; each keeps what was chosen there, the reset switches it on again.
    func testEachViewKeepsItsOwnFetchTimeSwitch() {
        let key = ViewLayout.lastFetchKey
        defaults.set(false, forKey: key)
        sets.switchTo(.simple)
        XCTAssertEqual(defaults.object(forKey: key) as? Bool, true, "on by default")
        sets.switchTo(.advanced)
        XCTAssertEqual(defaults.object(forKey: key) as? Bool, false, "the user's choice")
        sets.switchTo(.simple)
        defaults.set(false, forKey: key)
        ViewOption.restore(to: .simple, in: defaults)
        XCTAssertEqual(defaults.object(forKey: key) as? Bool, true)
        sets.switchTo(.advanced)
        XCTAssertEqual(defaults.object(forKey: key) as? Bool, false, "the reset leaves the other view alone")
    }

    /// A switch never touched has no stored value, also after a detour to the other view: it follows the default.
    func testUntouchedFetchTimeSwitchStaysWithoutAValue() {
        sets.switchTo(.simple)
        sets.switchTo(.advanced)
        XCTAssertNil(defaults.object(forKey: ViewLayout.lastFetchKey))
    }

    func testSimpleStartsWithLess() {
        XCTAssertEqual(ToolbarLayout.simple.entries.filter(\.shown).compactMap(\.item),
                       [.navigation, .viewTabs, .transfer, .sync, .inspector, .search])
        XCTAssertEqual(BookingHeaderLayout.simple.visibleRows, [.item(.period), .item(.direction), .item(.filters)])
        sets.switchTo(.simple)
        XCTAssertEqual(SidebarPart.loadHidden(defaults), [.accountTools, .payments, .documents])
        XCTAssertEqual(defaults.string(forKey: BookingDensity.defaultsKey), BookingDensity.compact.rawValue)
        XCTAssertTrue(defaults.bool(forKey: ViewLayout.roomyRowsKey))
        for key in [ViewLayout.statisticsKey, ViewLayout.headerAccountHolderKey] {
            XCTAssertEqual(defaults.object(forKey: key) as? Bool, false, key)
        }
    }

    /// „Zusammensetzung“ stores that it is open.
    static let expandedKeys = [ViewLayout.depotCompositionKey, ViewLayout.tangibleCompositionKey,
                               ViewLayout.wealthSecuritiesCompositionKey, ViewLayout.wealthTangiblesCompositionKey,
                               ViewLayout.wealthCompositionKey(.all), ViewLayout.wealthCompositionKey(.cash)]

    /// The keys as they were before the views, so that nobody's choice gets lost.
    func testSectionsStartFoldedInTheSimpleViewAndEachViewRemembersThem() {
        XCTAssertEqual(Self.expandedKeys, ["depotAnalysisExpanded", "tangibleAnalysisExpanded", "wealthSecuritiesCompositionExpanded",
                                           "wealthTangiblesCompositionExpanded", "wealth.allCompositionExpanded",
                                           "wealth.cashCompositionExpanded"])
        for key in Self.expandedKeys {
            sets.switchTo(.simple)
            XCTAssertEqual(defaults.object(forKey: key) as? Bool, false, key)
            defaults.set(true, forKey: key)
            sets.switchTo(.advanced)
            XCTAssertNil(defaults.object(forKey: key), "open, as ever: \(key)")
            defaults.set(false, forKey: key)
            sets.switchTo(.simple)
            XCTAssertEqual(defaults.object(forKey: key) as? Bool, true, key)
            sets.switchTo(.advanced)
            XCTAssertEqual(defaults.object(forKey: key) as? Bool, false, key)
        }
    }

    /// Sets saved before each view remembered its sections: what was folded for both stays folded.
    func testSetsWithoutSectionsKeepTheSharedOnes() {
        let folded = [SidebarPart.categoriesCollapsedKey: true, ViewLayout.depotCompositionKey: false]
        for (key, value) in folded { defaults.set(value, forKey: key) }
        defaults.set([ViewMode.advanced.rawValue: [ViewLayout.budgetsKey: false],
                      ViewMode.simple.rawValue: [ViewLayout.budgetsKey: true]], forKey: ViewSets.setsKey)
        defaults.set(ViewMode.simple.rawValue, forKey: ViewSets.activeKey)

        sets.switchTo(.advanced)
        XCTAssertEqual(defaults.object(forKey: ViewLayout.budgetsKey) as? Bool, false)
        for (key, value) in folded { XCTAssertEqual(defaults.object(forKey: key) as? Bool, value, key) }

        defaults.removeObject(forKey: ViewLayout.depotCompositionKey)
        sets.switchTo(.simple)
        XCTAssertEqual(defaults.object(forKey: ViewLayout.depotCompositionKey) as? Bool, false, "now each view has its own")
        sets.switchTo(.advanced)
        XCTAssertNil(defaults.object(forKey: ViewLayout.depotCompositionKey))
    }

    func testCategoriesStartFoldedInTheSimpleViewAndEachViewRemembersIt() {
        let model = makeModel()
        XCTAssertFalse(model.categoriesCollapsed)
        model.switchView(to: .simple)
        XCTAssertTrue(model.categoriesCollapsed)
        XCTAssertTrue(model.showsInSidebar(.categories), "the heading stays")
        model.toggleCategoriesCollapsed()
        model.switchView(to: .advanced)
        model.toggleCategoriesCollapsed()
        model.switchView(to: .simple)
        XCTAssertFalse(model.categoriesCollapsed, "unfolded by the user")
        model.restoreViewStandard(.sidebar)
        XCTAssertTrue(model.categoriesCollapsed)
        model.switchView(to: .advanced)
        XCTAssertTrue(model.categoriesCollapsed, "folded by the user")
        model.restoreViewStandard(.sidebar)
        XCTAssertFalse(model.categoriesCollapsed)
    }

    /// With the real sidebar: its list loses the row of the open page and must not end the selection.
    func testAnOpenCategoryStaysOpenOverTheSwitch() async throws {
        let model = makeModel()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1240, height: 800),
                              styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0
        window.contentView = NSHostingView(rootView: MainSplitView().environment(model))
        window.orderFront(nil)
        defer { window.orderOut(nil); window.contentView = nil }
        for item in [SidebarItem.category(try XCTUnwrap(model.categoryTree.first).category.id), .uncategorized] {
            model.switchView(to: .advanced)
            model.sidebarSelection = item
            try await Task.sleep(for: .milliseconds(500))
            model.switchView(to: .simple)
            try await Task.sleep(for: .milliseconds(500))
            XCTAssertTrue(model.categoriesCollapsed)
            XCTAssertEqual(model.sidebarSelection, item)
            XCTAssertEqual(model.shownSelection, item)
        }
    }

    func testSelectedCompactRowStaysOnOneLineOnlyBesideTheInspectorOfTheSimpleView() {
        let model = makeModel()
        XCTAssertFalse(model.inspectorReplacesRowDetails(shown: true), "compact in the advanced view unfolds")
        model.switchView(to: .simple)
        XCTAssertTrue(model.inspectorReplacesRowDetails(shown: true))
        XCTAssertFalse(model.inspectorReplacesRowDetails(shown: false))
        XCTAssertFalse(BookingDensity.compact.showsDetails(isActive: true, besideInspector: true))
        XCTAssertTrue(BookingDensity.spacious.showsDetails(isActive: true, besideInspector: true))
    }

    func testInterruptedSwitchIsFinishedAtTheNextLaunch() {
        defaults.set("spacious", forKey: BookingDensity.defaultsKey)
        let advanced = values(defaults)
        sets.switchTo(.simple)
        let simple = values(defaults)
        // cut off on the way back: some values are the other view's already
        defaults.set(ViewMode.advanced.rawValue, forKey: ViewSets.pendingKey)
        defaults.set("spacious", forKey: BookingDensity.defaultsKey)
        sets.finishInterruptedSwitch()
        XCTAssertEqual(sets.active, .advanced)
        XCTAssertEqual(values(defaults), advanced)
        XCTAssertNil(defaults.object(forKey: ViewSets.pendingKey))
        sets.switchTo(.simple)
        XCTAssertEqual(values(defaults), simple)
    }

    func testWithoutAStoredViewItIsAdvancedAndNothingIsWritten() {
        let model = makeModel()
        XCTAssertEqual(model.viewMode, .advanced)
        for key in ViewOption.all.map(\.key) + [ViewSets.activeKey, ViewSets.setsKey] where key != InspectorDetail.defaultsKey {
            XCTAssertNil(AppDefaults.store.object(forKey: key), key)
        }
    }

    func testResettingAViewRestoresAllOfItAndLeavesTheOtherAlone() {
        for mode in ViewMode.allCases {
            let other: ViewMode = mode == .simple ? .advanced : .simple
            let model = makeModel()
            for adapted in [other, mode] {
                model.switchView(to: adapted)
                model.setShownInSidebar(.wealth, false)
                ToolbarLayoutStore.shared.layout.entries.reverse()
                BookingHeaderLayoutStore.shared.layout.setShown(false, for: .period)
                for key in [ViewLayout.runningBalanceKey, ViewLayout.compactHeaderKey] { AppDefaults.store.set(true, forKey: key) }
                AppDefaults.store.set(false, forKey: ViewLayout.inspectorKey)
            }
            model.sidebarSelection = .uncategorized
            model.directionFilter = .income
            AppDefaults.store.set("graphite", forKey: "test.shared")

            model.restoreViewStandard()
            XCTAssertEqual(model.viewMode, mode)
            // the two layouts are compared below: their encoded order varies
            let layouts = [ToolbarLayout.defaultsKey, BookingHeaderLayoutStore.defaultsKey]
            for key in ViewOption.all.map(\.key) where !layouts.contains(key) {
                XCTAssertEqual(AppDefaults.store.object(forKey: key) as? NSObject, preset(mode)[key] as? NSObject, key)
            }
            XCTAssertTrue(model.showsInSidebar(.wealth), "also what is held in memory")
            XCTAssertEqual(ToolbarLayoutStore.shared.layout, mode == .simple ? .simple : .standard)
            XCTAssertEqual(BookingHeaderLayoutStore.shared.layout, mode == .simple ? .simple : BookingHeaderLayout())
            XCTAssertEqual(model.sidebarSelection, .uncategorized)
            XCTAssertEqual(model.directionFilter, .income)
            XCTAssertEqual(AppDefaults.store.string(forKey: "test.shared"), "graphite")

            model.switchView(to: other)
            XCTAssertFalse(model.showsInSidebar(.wealth), "\(other) keeps its adjustments")
            XCTAssertFalse(BookingHeaderLayoutStore.shared.layout.isShown(.period))
            XCTAssertNotEqual(ToolbarLayoutStore.shared.layout, other == .simple ? .simple : .standard)
            XCTAssertTrue(AppDefaults.store.bool(forKey: ViewLayout.runningBalanceKey))
        }
        AppDefaults.store.removeObject(forKey: "test.shared")
    }

    func testResettingATabLeavesTheOtherTabsAndTheOtherViewAlone() {
        let model = makeModel()
        model.setShownInSidebar(.wealth, false)
        model.switchView(to: .simple)
        model.setShownInSidebar(.documents, true)
        AppDefaults.store.set("spacious", forKey: BookingDensity.defaultsKey)

        model.restoreViewStandard(.sidebar)
        XCTAssertEqual(model.hiddenSidebarParts, [.accountTools, .payments, .documents])
        XCTAssertEqual(AppDefaults.store.string(forKey: BookingDensity.defaultsKey), "spacious")
        model.switchView(to: .advanced)
        XCTAssertEqual(model.hiddenSidebarParts, [.wealth])

        AppDefaults.store.set(false, forKey: ViewLayout.headerAccountHolderKey)
        model.restoreViewStandard(.header)
        XCTAssertTrue(AppDefaults.store.bool(forKey: ViewLayout.headerAccountHolderKey))
        model.switchView(to: .simple)
        model.restoreViewStandard(.header)
        XCTAssertFalse(AppDefaults.store.bool(forKey: ViewLayout.headerAccountHolderKey))
        XCTAssertEqual(BookingHeaderLayoutStore.shared.layout, .simple)
    }

    func testSwitchingKeepsSelectionFiltersAndListAndSurvivesARestart() throws {
        let model = makeModel()
        model.sidebarSelection = .account(try XCTUnwrap(model.allAccounts.first).id)
        model.directionFilter = .expense
        model.period = .months12
        let selection = model.sidebarSelection, bookings = model.bookings.map(\.id)
        XCTAssertFalse(bookings.isEmpty)

        model.switchView(to: .simple)
        model.accountView = .byBank
        ToolbarLayoutStore.shared.layout.toolbarShown = false
        XCTAssertEqual(model.sidebarSelection, selection)
        XCTAssertEqual(model.directionFilter, .expense)
        XCTAssertEqual(model.period, .months12)
        XCTAssertEqual(model.bookings.map(\.id), bookings)

        model.switchView(to: .advanced)
        XCTAssertNil(model.accountViewChoice)
        XCTAssertTrue(ToolbarLayoutStore.shared.layout.toolbarShown)
        XCTAssertEqual(ToolbarLayoutStore.shared.layout, .standard)
        model.switchView(to: .simple)

        let restarted = makeModel()
        XCTAssertEqual(restarted.viewMode, .simple)
        XCTAssertEqual(restarted.accountViewChoice, .byBank)
        XCTAssertFalse(ToolbarLayoutStore.shared.layout.toolbarShown)
    }

    func testARunningAccountSearchKeepsItsFieldOverTheSwitch() {
        let model = makeModel()
        model.sidebarAccountSearch = "Depot"
        model.switchView(to: .simple)
        XCTAssertFalse(model.showsInSidebar(.accountTools))
        XCTAssertEqual(model.sidebarAccountSearch, "Depot")
        XCTAssertTrue(model.showsAccountSearch(open: false))
        model.switchView(to: .advanced)
        XCTAssertEqual(model.sidebarAccountSearch, "Depot")
        model.switchView(to: .simple)
        model.sidebarAccountSearch = ""
        XCTAssertFalse(model.showsAccountSearch(open: true), "gone with the search")
    }

    func testOnlyAnAppThatNeverRanIsNew() {
        XCTAssertTrue(ViewSets.isNewInstallation(stored: nil, hasVault: false))
        XCTAssertTrue(ViewSets.isNewInstallation(stored: [:], hasVault: false))
        XCTAssertFalse(ViewSets.isNewInstallation(stored: [InspectorDetail.defaultsKey: "simple"], hasVault: false), "the demo ran before")
        XCTAssertFalse(ViewSets.isNewInstallation(stored: nil, hasVault: true), "a vault whose settings are gone")
    }

    func testANewInstallationStartsSimpleAndAStoredChoiceStays() {
        let new = LaunchOptions(arguments: ["--demo-seed", "--demo-new-user"], environment: [:])
        let model = AppModel(options: new)
        XCTAssertEqual(model.viewMode, .simple)
        XCTAssertFalse(model.showsInSidebar(.payments))
        XCTAssertTrue(model.categoriesCollapsed)
        XCTAssertEqual(ToolbarLayoutStore.shared.layout, .simple)
        XCTAssertEqual(AppDefaults.store.string(forKey: InspectorDetail.defaultsKey), InspectorDetail.simple.rawValue)

        model.switchView(to: .advanced)
        XCTAssertTrue(model.showsInSidebar(.payments))
        XCTAssertEqual(ToolbarLayoutStore.shared.layout, .standard)
        XCTAssertEqual(AppModel(options: new).viewMode, .advanced, "the user's choice")
    }

    /// The settings of a version without views, as they are after the update.
    func testAnUpdateKeepsEverySettingAndTheAdvancedView() throws {
        var layout = ToolbarLayout.standard
        layout.entries.reverse()
        let old: [String: Any] = [
            SidebarPart.hiddenKey: ["wealth"], SidebarPart.categoriesCollapsedKey: true,
            ToolbarLayout.defaultsKey: try JSONEncoder().encode(layout), BookingDensity.defaultsKey: "spacious",
            ViewLayout.statisticsKey: false, ViewLayout.depotCompositionKey: false, InspectorDetail.defaultsKey: "advanced",
        ]
        XCTAssertFalse(ViewSets.isNewInstallation(stored: old, hasVault: false))
        for (key, value) in old { AppDefaults.store.set(value, forKey: key) }
        ToolbarLayoutStore.shared.reload()
        let before = values(AppDefaults.store)

        let model = makeModel()
        XCTAssertEqual(model.viewMode, .advanced)
        XCTAssertEqual(values(AppDefaults.store), before)
        XCTAssertEqual(model.hiddenSidebarParts, [.wealth])
        XCTAssertTrue(model.categoriesCollapsed)
        XCTAssertEqual(ToolbarLayoutStore.shared.layout, layout)

        model.switchView(to: .simple)
        model.switchView(to: .advanced)
        // the encoded order of a layout varies
        for (key, value) in old where !(value is Data) {
            XCTAssertEqual(AppDefaults.store.object(forKey: key) as? NSObject, value as? NSObject, "\(key), after a look at the other view")
        }
        XCTAssertEqual(ToolbarLayoutStore.shared.layout, layout)
        XCTAssertEqual(BookingHeaderLayoutStore.shared.layout, BookingHeaderLayout())
    }

    func testResettingTheAppStartsSimple() async {
        let model = makeModel()
        model.setShownInSidebar(.documents, true)
        let keys = ViewOption.all.map(\.key) + [ViewSets.activeKey, ViewSets.setsKey]
        let vault = FileManager.default.temporaryDirectory.appendingPathComponent("view-mode-\(UUID().uuidString).girocrab")
        await model.resetApp(resources: VaultResources(
            vaultURL: vault, clearSettings: { keys.forEach { AppDefaults.store.removeObject(forKey: $0) } },
            clearKeychainItems: {}, clearKey: {}), authenticate: false)
        XCTAssertEqual(model.viewMode, .simple)
        XCTAssertFalse(model.showsInSidebar(.documents))
        XCTAssertEqual(ToolbarLayoutStore.shared.layout, .simple)
    }

    func testLaunchOptionStartsInAView() {
        XCTAssertEqual(LaunchOptions(arguments: ["--demo-view-mode", "simple"], environment: [:]).demoViewMode, .simple)
        XCTAssertNil(LaunchOptions(arguments: ["--demo-view-mode", "x"], environment: [:]).demoViewMode)
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed", "--demo-view-mode", "simple"], environment: [:]))
        XCTAssertEqual(model.viewMode, .simple)
        XCTAssertEqual(ToolbarLayoutStore.shared.layout, .simple)
    }

    func testSwitchingWithTheWindowOpen() {
        let model = makeModel()
        model.sidebarSelection = .allAccounts
        for tab in ViewTab.allCases {
            model.viewTab = tab
            let host = NSHostingView(rootView: ViewCustomizeWindow().environment(model))
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 480, height: 560), styleMask: [.titled],
                                  backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = host
            defer { window.close() }
            for mode in [ViewMode.simple, .advanced] {
                model.chooseView(mode)
                host.layoutSubtreeIfNeeded()
                RunLoop.main.run(until: Date().addingTimeInterval(0.1))
                XCTAssertEqual(model.viewMode, mode)
                XCTAssertEqual(model.viewTab, tab)
                XCTAssertEqual(model.sidebarSelection, .allAccounts)
            }
        }
        XCTAssertEqual(ToolbarLayoutStore.shared.layout, .standard, "showing a tab changes nothing")
        XCTAssertEqual(BookingHeaderLayoutStore.shared.layout, BookingHeaderLayout())
    }
}
#endif
