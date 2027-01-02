#if os(macOS)
import XCTest
import AppKit
import SwiftUI
@testable import GiroCrabUI

/// Parts of the sidebar that can be switched off.
@MainActor
final class SidebarPartsTests: XCTestCase {
    private func makeModel() -> AppModel {
        AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    }

    override func tearDown() async throws {
        AppDefaults.store.removeObject(forKey: SidebarPart.hiddenKey)
    }

    func testEverythingShowsByDefault() {
        AppDefaults.store.removeObject(forKey: SidebarPart.hiddenKey)
        let model = makeModel()
        for part in SidebarPart.offered { XCTAssertTrue(model.showsInSidebar(part)) }
    }

    func testEachPartSwitchesAloneAndIsStored() {
        for part in SidebarPart.offered {
            let model = makeModel()
            model.setShownInSidebar(part, false)
            for other in SidebarPart.offered { XCTAssertEqual(model.showsInSidebar(other), other != part) }

            let next = makeModel()
            XCTAssertFalse(next.showsInSidebar(part))
            next.setShownInSidebar(part, true)
            XCTAssertEqual(makeModel().hiddenSidebarParts, [])
        }
    }

    func testUnknownStoredPartIsIgnored() {
        AppDefaults.store.set(["payments", "later"], forKey: SidebarPart.hiddenKey)
        XCTAssertEqual(SidebarPart.loadHidden(), [.payments])
    }

    /// Without its field a search would keep accounts out of the list with nothing to show for it.
    func testHidingTheSearchFieldClearsTheSearch() {
        let model = makeModel()
        model.sidebarAccountSearch = "Depot"
        model.setShownInSidebar(.categories, false)
        XCTAssertEqual(model.sidebarAccountSearch, "Depot")
        model.setShownInSidebar(.accountTools, false)
        XCTAssertEqual(model.sidebarAccountSearch, "")
        XCTAssertTrue(model.allAccounts.filter { !$0.isArchived }.allSatisfy(model.isSidebarAccountListed))
    }

    /// The palette has an entry for every tag, also while the sidebar hides its section; it selects the tag.
    func testPaletteOpensATag() throws {
        let model = makeModel()
        model.setShownInSidebar(.tags, false)
        let items = CommandPaletteView.tagItems(model)
        XCTAssertFalse(items.isEmpty)
        XCTAssertEqual(items.map(\.title), model.tags.map(\.name))
        XCTAssertTrue(items.allSatisfy { $0.hides == .tagNames })
        try XCTUnwrap(items.last).action()
        XCTAssertEqual(model.sidebarSelection, try .tag(XCTUnwrap(model.tags.last).id))
    }

    /// „Ohne Kategorie“ stays reachable while the categories are hidden, under the user's own name for it.
    func testPaletteOpensTheBookingsWithoutCategory() {
        let model = makeModel()
        model.setShownInSidebar(.categories, false)
        model.setUncategorizedName("Noch offen")
        let item = CommandPaletteView.uncategorizedItem(model)
        XCTAssertEqual(item.title, "Noch offen")
        XCTAssertEqual(item.hides, .labels)
        model.selectScope(.investments)
        item.action()
        XCTAssertEqual(model.sidebarSelection, .uncategorized)
        XCTAssertEqual(model.scope, .all, "savings plans alone would leave out most uncategorized bookings")
    }

    /// A full sidebar has no free area: pages without a menu of their own open the sidebar's, the others keep theirs.
    func testRightClickOnRowsOpensTheSidebarMenu() throws {
        let model = makeModel()
        let host = NSHostingView(rootView: SidebarView().environment(model))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 240, height: 2400),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        defer { window.close() }
        host.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        let table = try XCTUnwrap(host.firstTable)
        let selection = model.sidebarSelection

        var menus: [[String]] = []
        for row in 0..<table.numberOfRows {
            let r = table.convert(table.rect(ofRow: row), to: nil)
            // beside the text and at both edges
            let hits = [r.minX + 3, r.midX, r.maxX - 3].map { host.menuTitles(at: NSPoint(x: $0, y: r.midY), in: window) }
            XCTAssertEqual(Set(hits).count, 1, "row \(row) opens the same menu across its width")
            menus.append(hits[1])
        }
        let sidebarMenu = host.menuTitles(at: NSPoint(x: 90, y: 6), in: window) // footer, below the text
        XCTAssertEqual(sidebarMenu, ["Ansicht anpassen …"])
        XCTAssertFalse(menus.contains([]), "a row without any menu")
        XCTAssertTrue(menus.contains(sidebarMenu))
        // „Neue Umsätze“ is the first row; the other two titles belong to one kind of row only
        XCTAssertEqual(menus.first, ["Alle Buchungen als gelesen markieren"])
        XCTAssertTrue(menus.contains(["Alle als gelesen markieren"]), "Belege & Postbox")
        XCTAssertTrue(menus.contains { $0.contains("Neue Unterkategorie …") }, "a category")
        XCTAssertEqual(model.sidebarSelection, selection)
    }

    /// Without „Neue Umsätze“ and „Vermögen“ the „Konten“ heading is the first row and keeps no gap above it.
    func testNoGapAboveTheAccountsWithoutTheTopRows() throws {
        let model = makeModel()
        let host = NSHostingView(rootView: SidebarView().environment(model))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 1600),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        defer { window.close() }
        host.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.3))
        let table = try XCTUnwrap(host.firstTable)
        let rows = table.numberOfRows, top = table.rect(ofRow: 0).minY, heading = table.rect(ofRow: 2).height
        model.setShownInSidebar(.newBookings, false)
        model.setShownInSidebar(.wealth, false)
        host.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        XCTAssertEqual(table.numberOfRows, rows - 2)
        XCTAssertEqual(table.rect(ofRow: 0).minY, top)
        XCTAssertLessThan(table.rect(ofRow: 0).height, heading)
    }

    /// A page opened by the launch option or ⌘K shows although its row is hidden.
    func testHiddenPageOpensAtLaunch() {
        AppDefaults.store.set(["newBookings", "wealth"], forKey: SidebarPart.hiddenKey)
        for (view, item) in [("neu", SidebarItem.newBookings), ("vermoegen", .wealth)] {
            let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed", "--view", view], environment: [:]))
            XCTAssertEqual(model.sidebarSelection, item)
            XCTAssertEqual(model.shownSelection, item)
        }
        XCTAssertEqual(makeModel().sidebarSelection, .allAccounts)
    }

    /// The real list: a page stays open, and stays selected, while its row is hidden.
    func testSelectionAndFiltersSurviveHidingTheirRow() throws {
        let model = makeModel()
        let host = NSHostingView(rootView: SidebarView().environment(model))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 1600),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        defer { window.close() }
        func settle() {
            host.layoutSubtreeIfNeeded()
            RunLoop.main.run(until: Date().addingTimeInterval(0.3))
        }
        settle()
        let category = try XCTUnwrap(model.categoryTree.first).id
        let rows: [(SidebarPart, SidebarItem)] = [(.newBookings, .newBookings), (.wealth, .wealth),
                                                   (.payments, .planned), (.documents, .documents), (.categories, .category(category))]
        for (part, item) in rows {
            model.interactiveSidebarSelection = item
            model.searchText = "Miete"
            settle()
            let table = try XCTUnwrap(host.firstTable)
            let before = table.numberOfRows
            model.setShownInSidebar(part, false)
            settle()
            XCTAssertLessThan(table.numberOfRows, before)
            XCTAssertEqual(model.sidebarSelection, item)
            XCTAssertEqual(model.searchText, "Miete")
            model.setShownInSidebar(part, true)
            settle()
            XCTAssertEqual(table.numberOfRows, before)
            XCTAssertEqual(model.sidebarSelection, item)
        }
    }
}

extension NSView {
    fileprivate var firstTable: NSTableView? {
        (self as? NSTableView) ?? subviews.lazy.compactMap(\.firstTable).first
    }

    /// The menu a right-click at `point` (window coordinates) opens.
    func contextMenu(at point: NSPoint, in window: NSWindow) -> NSMenu? {
        guard let event = NSEvent.mouseEvent(with: .rightMouseDown, location: point, modifierFlags: [], timestamp: 0,
                                             windowNumber: window.windowNumber, context: nil, eventNumber: 0,
                                             clickCount: 1, pressure: 1) else { return nil }
        var view = hitTest(superview?.convert(point, from: nil) ?? point)
        while let v = view {
            if let menu = v.menu(for: event) {
                menu.update()
                return menu
            }
            view = v.superview
        }
        return nil
    }

    fileprivate func menuTitles(at point: NSPoint, in window: NSWindow) -> [String] {
        contextMenu(at: point, in: window)?.items.map(\.title) ?? []
    }
}
#endif
