import XCTest
#if os(macOS)
import AppKit
import SwiftUI
#endif
@testable import GiroCrabUI

final class ToolbarLayoutTests: XCTestCase {
    private let defaults = InMemoryDefaults()

    #if os(macOS)
    @MainActor
    func testTitlebarAccessoryStaysOutsideTheNativeToolbarAndDetaches() throws {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 900, height: 600),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable],
                              backing: .buffered, defer: true)
        window.toolbar = NSToolbar(identifier: "toolbar-test")
        let host = MacTitlebarAccessory<EmptyView>.Host(frame: .zero)
        window.contentView?.addSubview(host)

        let accessory = try XCTUnwrap(window.titlebarAccessoryViewControllers.first)
        XCTAssertEqual(accessory.layoutAttribute, .leading)
        XCTAssertGreaterThan(accessory.view.frame.width, 600)
        XCTAssertTrue(window.toolbar?.items.isEmpty == true)
        XCTAssertFalse(window.isVisible)

        let originalWidth = accessory.view.frame.width
        window.setContentSize(NSSize(width: 720, height: 600))
        XCTAssertEqual(accessory.view.frame.width, originalWidth - 180, accuracy: 1)

        host.update(content: AnyView(EmptyView()), showsToolbar: false, controlsWidth: 320, height: 38, geometry: MacToolbarGeometry())
        XCTAssertEqual(accessory.view.frame.width, 320, "room for the switch of the view")
        host.removeFromSuperview()
        XCTAssertTrue(window.titlebarAccessoryViewControllers.isEmpty)
    }
    #endif

    func testStandardHasTwoFlexibleSpacesAroundTheFilters() {
        let layout = ToolbarLayout.load(from: defaults)
        XCTAssertEqual(layout.entries.filter(\.shown).map(\.kind), [
            "navigation", "header", "flexible", "scope", "viewTabs", "direction", "flexible",
            "transfer", "newBooking", "sync", "inspector", "privacy", "search",
        ])
    }

    func testFormerStandardAdoptsTheCenteredDefault() throws {
        let json = #"{"showsScope":true,"leading":["transfer","newBooking","sync","inspector","privacy"],"trailing":[]}"#
        XCTAssertEqual(try JSONDecoder().decode(ToolbarLayout.self, from: Data(json.utf8)), .standard)
    }

    func testOlderLayoutKeepsVisibleActionsTheirOrderAndGroupBreak() throws {
        let json = #"{"showsScope":true,"showsDirection":false,"leading":["sync","teleport","sync"],"trailing":["export","sync"],"toolbarShown":false}"#
        let layout = try JSONDecoder().decode(ToolbarLayout.self, from: Data(json.utf8))
        XCTAssertEqual(layout.entries.filter(\.shown).map(\.kind),
                       ["navigation", "header", "scope", "viewTabs", "sync", "flexible", "export", "search"])
        XCTAssertFalse(layout.toolbarShown)
    }

    func testAppKitTakeoverConvertsAndDeletesOldConfiguration() {
        defaults.set([
            "TB Is Shown": false,
            "TB Item Identifiers": ["sync", "NSToolbarFlexibleSpaceItem", "settings"],
        ], forKey: ToolbarLayout.legacyDefaultsKey)
        ToolbarLayout.migrateLegacy(in: defaults)
        let layout = ToolbarLayout.load(from: defaults)
        XCTAssertEqual(layout.entries.filter(\.shown).map(\.kind),
                       ["navigation", "header", "direction", "sync", "flexible", "settings", "search"])
        XCTAssertFalse(layout.toolbarShown)
        XCTAssertNil(defaults.object(forKey: ToolbarLayout.legacyDefaultsKey))
    }

    func testAppKitTakeoverKeepsNewerConfiguration() {
        ToolbarLayout.standard.save(to: defaults)
        defaults.set(["TB Is Shown": false], forKey: ToolbarLayout.legacyDefaultsKey)
        ToolbarLayout.migrateLegacy(in: defaults)
        XCTAssertEqual(ToolbarLayout.load(from: defaults), .standard)
    }

    func testAppKitVisibilityWithoutItemsKeepsDefaultOrder() {
        defaults.set(["TB Is Shown": false], forKey: ToolbarLayout.legacyDefaultsKey)
        ToolbarLayout.migrateLegacy(in: defaults)
        let layout = ToolbarLayout.load(from: defaults)
        XCTAssertEqual(layout.entries, ToolbarLayout.standard.entries)
        XCTAssertFalse(layout.toolbarShown)
    }

    func testPersistenceKeepsHiddenPositionsReorderedControlsAndIndividualSpacers() {
        let first = ToolbarLayout.Entry(.fixed)
        let second = ToolbarLayout.Entry(.fixed)
        let flexible = ToolbarLayout.Entry(.flexible)
        var layout = ToolbarLayout.standard
        layout.entries.removeAll { [.search, .scope, .viewTabs].contains($0.item) }
        layout.entries.insert(contentsOf: [.init(.search), first, .init(.scope, shown: false), .init(.viewTabs), second, flexible], at: 0)
        layout.save(to: defaults)

        var loaded = ToolbarLayout.load(from: defaults)
        XCTAssertEqual(loaded, layout)
        XCTAssertNotEqual(first.id, second.id)
        loaded.entries.removeAll { $0.id == first.id }
        XCTAssertEqual(loaded.entries.prefix(4).map(\.kind), ["search", "scope", "viewTabs", "fixed"])
        XCTAssertEqual(loaded.entries[3].id, second.id)
    }

    /// Saved before the split: the switches of depots, „Vermögen“ and „Belege“ stay where and as they were.
    func testSplitScopeEntryKeepsPlaceAndVisibility() throws {
        for shown in [true, false] {
            let json = """
            {"entries":[{"kind":"sync","id":"sync","shown":true},{"kind":"scope","id":"scope","shown":\(shown)},
            {"kind":"search","id":"search","shown":true}],"toolbarShown":true}
            """
            let layout = try JSONDecoder().decode(ToolbarLayout.self, from: Data(json.utf8))
            XCTAssertEqual(layout.entries.prefix(4).map(\.kind), ["sync", "scope", "viewTabs", "search"])
            XCTAssertEqual(layout.entries[2].shown, shown)
        }
    }

    func testUnreadableLayoutFallsBackToDefault() {
        defaults.set(Data("nope".utf8), forKey: ToolbarLayout.defaultsKey)
        XCTAssertEqual(ToolbarLayout.load(from: defaults), .standard)
    }

    #if os(macOS)
    @MainActor
    func testResetPersistsAndShowsTheToolbar() {
        let store = ToolbarLayoutStore(defaults: defaults)
        store.layout.toolbarShown = false
        store.layout.entries.swapAt(0, 1)
        XCTAssertNotEqual(ToolbarLayoutStore(defaults: defaults).layout.entries, ToolbarLayout.standard.entries)

        ViewOption.restore(.toolbar, to: .advanced, in: defaults)
        store.reload()
        let reopened = ToolbarLayoutStore(defaults: defaults).layout
        XCTAssertEqual(reopened.entries, ToolbarLayout.standard.entries)
        XCTAssertTrue(reopened.toolbarShown)
    }
    #endif

    func testFiltersStayCenteredAsBothSpacesGrow() {
        let widths: [CGFloat] = [100, 0, 260, 0, 300]
        XCTAssertEqual(ToolbarSpacing.widths(extra: 240, flexible: [1, 3], widths: widths, centeredFilters: true), [220, 20])
        XCTAssertEqual(ToolbarSpacing.widths(extra: 440, flexible: [1, 3], widths: widths, centeredFilters: true), [320, 120])
        XCTAssertEqual(ToolbarSpacing.widths(extra: 20, flexible: [1, 3], widths: widths, centeredFilters: true), [20, 0])
    }

    func testSeveralFlexibleSpacesShareAvailableWidth() {
        let widths: [CGFloat] = [100, 0, 12, 0, 200, 0]
        XCTAssertEqual(ToolbarSpacing.widths(extra: 90, flexible: [1, 3, 5], widths: widths, centeredFilters: false), [30, 30, 30])
        XCTAssertEqual(ToolbarSpacing.widths(extra: 0, flexible: [1, 3, 5], widths: widths, centeredFilters: false), [0, 0, 0])
    }
}
