#if os(macOS)
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// Controls switched off in the toolbar or the booking header show while they have an effect.
@MainActor
final class ControlsInEffectTests: XCTestCase {
    private var model: AppModel!
    private var header = BookingHeaderLayout()
    private var toolbar = ToolbarLayout.standard

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        for item in BookingHeaderLayout.Item.allCases { header.setShown(false, for: item) }
        for i in toolbar.entries.indices { toolbar.entries[i].shown = false }
    }

    override func tearDown() async throws { model = nil }

    private var shown: Set<BookingHeaderLayout.Item> {
        model.headerItemsInEffect(header: header, toolbar: toolbar, analytics: false)
    }

    func testNothingShowsWithoutAnEffect() {
        XCTAssertEqual(shown, [])
        XCTAssertEqual(model.toolbarItemsInEffect(privacy: false), [])
    }

    func testEachFilterBringsItsControlAndTakesItAlong() throws {
        model.period = .months12
        XCTAssertEqual(shown, [.period])
        model.period = .all
        model.amountFilter = AmountFilter(minCents: 100, maxCents: nil)
        XCTAssertEqual(shown, [.amount])
        XCTAssertTrue(header.visibleRows(inEffect: shown).contains(.item(.amount)))
        model.amountFilter = AmountFilter()
        model.tagFilter = BookingTagFilter(tagIDs: [1])
        XCTAssertEqual(shown, [.tags])
        model.tagFilter = BookingTagFilter()
        model.toggleCategoryAccount(try XCTUnwrap(model.accountFilterCandidates.first).id)
        XCTAssertEqual(shown, [.accounts])
        model.categoryAccountFilter = []
        model.sidebarSelection = .uncategorized
        XCTAssertEqual(shown, [.uncategorized])
        model.sidebarSelection = .allAccounts
        XCTAssertEqual(shown, [])
    }

    func testDirectionShowsOnlyWhereNothingElseNamesIt() throws {
        model.directionFilter = .income
        XCTAssertEqual(shown, [.direction])
        let segments = try XCTUnwrap(toolbar.entries.firstIndex { $0.item == .direction })
        toolbar.entries[segments].shown = true
        XCTAssertEqual(shown, [])
        toolbar.toolbarShown = false
        XCTAssertEqual(shown, [.direction])
        header.setShown(true, for: .filters)
        XCTAssertEqual(shown, [])
        header.setShown(false, for: .filters)
        model.statusFilter = .new
        XCTAssertEqual(shown, [.filters], "the menu names both")
    }

    func testStatusIsNotShownTwiceBesideUnchecked() {
        model.statusFilter = .new
        XCTAssertEqual(shown, [.filters])
        header.setShown(true, for: .unchecked)
        XCTAssertEqual(shown, [])
    }

    /// „Neue Umsätze“ ignores period, status, scope and tags.
    func testIgnoredFiltersStayHiddenInNewBookings() {
        model.period = .months12
        model.statusFilter = .new
        model.scope = .everyday
        model.sidebarSelection = .newBookings
        XCTAssertEqual(shown, [])
        XCTAssertEqual(model.toolbarItemsInEffect(privacy: false), [])
    }

    /// The whole toolbar hidden: the search shows over the list until it is closed or the toolbar is back.
    func testActiveSearchShowsWithoutTheToolbar() throws {
        try XCTSkipIf(true, "#4517: the search row can loop the window layout and hang the suite; remove with the fix (#4524)")
        let store = ToolbarLayoutStore.shared
        let before = store.layout
        defer { store.layout = before }
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1360, height: 820), styleMask: [.titled],
                              backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: MainSplitView().environment(model))
        defer { window.close() }
        func searchFields() -> Int {
            RunLoop.main.run(until: Date().addingTimeInterval(0.4))
            func count(_ view: NSView) -> Int {
                ((view as? NSTextField)?.stringValue == "Miete" ? 1 : 0) + view.subviews.map(count).reduce(0, +)
            }
            return window.contentView.map(count) ?? 0
        }
        store.layout.toolbarShown = false
        XCTAssertEqual(searchFields(), 0)
        model.searchText = "Miete"
        XCTAssertEqual(searchFields(), 1)
        store.layout.toolbarShown = true
        XCTAssertEqual(searchFields(), 0, "the toolbar has it")
        store.layout.toolbarShown = false
        XCTAssertEqual(searchFields(), 1, "also when the toolbar goes during a search")
    }

    func testSimpleViewOffersOnlyEffectiveFiltersInNewBookings() {
        let all = BookingHeaderLayout.Item.allCases
        model.sidebarSelection = .newBookings
        XCTAssertTrue(all.allSatisfy(model.offersHeaderItem), "advanced view: as ever")
        model.viewMode = .simple
        for item in [BookingHeaderLayout.Item.period, .direction, .tags, .uncategorized, .unchecked] {
            XCTAssertFalse(model.offersHeaderItem(item), item.rawValue)
        }
        for item in [BookingHeaderLayout.Item.accounts, .amount, .filters] { XCTAssertTrue(model.offersHeaderItem(item), item.rawValue) }
        model.sidebarSelection = .allAccounts
        XCTAssertTrue(all.allSatisfy(model.offersHeaderItem))
    }

    /// Title, symbol and highlight of the filter menu name nothing that „Neue Umsätze“ ignores.
    func testSimpleViewNamesOnlyEffectiveFiltersInNewBookings() {
        func label(directionShown: Bool = false) -> [String] {
            let label = model.filterMenuLabel(directionShown: directionShown)
            return [label.title, label.symbol, "\(label.active)"]
        }
        let quiet = label()
        XCTAssertEqual(quiet.last, "false")
        model.statusFilter = .new
        model.directionFilter = .expense
        model.viewMode = .simple
        let named = label()
        XCTAssertEqual(named, [model.filterTitle, model.filterSymbol, "true"], "other pages name both")
        XCTAssertNotEqual(named[1], quiet[1])
        model.sidebarSelection = .newBookings
        XCTAssertEqual(label(), quiet)
        XCTAssertEqual(label(directionShown: true), quiet)
        model.viewMode = .advanced
        XCTAssertEqual(label(), named, "advanced view: as ever")
        model.statusFilter = .all
        XCTAssertEqual(label(directionShown: true), quiet, "the direction has a control of its own")
    }

    func testToolbarItems() {
        model.scope = .everyday
        XCTAssertEqual(model.toolbarItemsInEffect(privacy: true), [.scope, .privacy])
        model.scope = .all
        model.searchText = "Miete"
        XCTAssertEqual(model.toolbarItemsInEffect(privacy: false), [.search])
        model.searchText = ""
        model.sidebarSelection = .wealth
        XCTAssertEqual(model.toolbarItemsInEffect(privacy: false), [])
        model.wealthScope = .cash
        XCTAssertEqual(model.toolbarItemsInEffect(privacy: false), [.viewTabs])
    }
}
#endif
