// test: serial-defaults
// (the main window's `@AppStorage` values; and the timing needs a machine that is not busy)
#if os(macOS)
import AppKit
import GiroCrabCore
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// ↑/↓ in the booking list scroll the selected booking into view, in a real window.
@MainActor
final class BookingListScrollTests: XCTestCase {
    private var model: AppModel!
    private var window: NSWindow!
    private var visibleIDs: Set<Booking.ID> = []

    override func setUp() async throws {
        // Use the constrained viewport of the macOS CI runner on larger displays too.
        // Without diagram and figures there is room for more than a single row (#2269).
        UserDefaults.standard.set(true, forKey: ViewLayout.compactHeaderKey)
        UserDefaults.standard.set(false, forKey: ViewLayout.statisticsKey)
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1024, height: 622),
                          styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0 // nothing flashes up on the developer's screen
    }

    private func openStream(arguments: [String] = [], density: BookingDensity = .spacious, roomy: Bool = false,
                            textSize: AppTextSize = .standard, layoutHeight: CGFloat? = nil) async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"] + arguments, environment: [:]))
        window.contentView = NSHostingView(rootView: MainSplitView()
            .frame(height: layoutHeight)
            .appTextSize(textSize)
            .environment(model)
            .modifier(ChartHeightFromWindow()) // as in RootView: a low window keeps the filters on one line
            .environment(\.bookingDensity, density)
            .environment(\.roomyBookingRows, roomy)
            .environment(\.bookingVisibilityObserver, BookingVisibilityObserver { [weak self] id, visible in
                if visible { self?.visibleIDs.insert(id) }
                else { self?.visibleIDs.remove(id) }
            }))
        window.orderFront(nil)
        try await wait(for: "list") { self.findList() != nil }
    }

    override func tearDown() async throws {
        window.orderOut(nil)
        window.contentView = nil
        window = nil
        model = nil
        UserDefaults.standard.removeObject(forKey: ViewLayout.compactHeaderKey)
        UserDefaults.standard.removeObject(forKey: ViewLayout.statisticsKey)
    }

    private func wait(for what: String, file: StaticString = #filePath, line: UInt = #line,
                      until condition: () -> Bool) async throws {
        for _ in 0..<1000 {
            if condition() { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        let scroll = findList()
        let bookings = model.visibleBookings
        let visibleRows = bookings.enumerated().compactMap { index, booking in
            visibleIDs.contains(booking.id) ? index : nil
        }
        let viewport = String(describing: scroll?.contentView.bounds)
        let document = String(describing: scroll?.documentView?.frame)
        XCTFail("timeout: \(what), viewport: \(viewport), document: \(document), "
                + "visible rows: \(visibleRows) of \(bookings.count)", file: file, line: line)
    }

    /// The selection's data is in and its list taller than the window.
    private func show(_ item: SidebarItem, file: StaticString = #filePath, line: UInt = #line) async throws {
        model.sidebarSelection = item
        try await wait(for: "list of \(item)", file: file, line: line) {
            guard self.model.selectionSettled, let list = self.findList(), let document = list.documentView else { return false }
            return self.model.shownSelection == item && document.frame.height > list.contentView.bounds.height
        }
        try await scrollSettles()
    }

    /// Waits until the list has stood still for 300 ms and returns where it was on the way. By the clock: a sleep of
    /// 10 ms takes several times that on the CI runner. At least ten looks, so a busy main thread is no standstill.
    @discardableResult
    private func scrollSettles(file: StaticString = #filePath, line: UInt = #line) async throws -> [CGFloat] {
        let clock = ContinuousClock(), deadline = clock.now + .seconds(20)
        var path = [try offset()], unchanged = 0, since = clock.now
        while unchanged < 10 || clock.now - since < .milliseconds(300) {
            guard clock.now < deadline else {
                XCTFail("the list does not stand still", file: file, line: line)
                break
            }
            try await Task.sleep(for: .milliseconds(10))
            let now = try offset()
            unchanged += 1
            if now != path.last { (unchanged, since) = (0, clock.now); path.append(now) }
        }
        return path
    }

    /// Where the list is until all tries of `SelectionScroller` after a key are over. Sleeps in the same steps, so it
    /// takes longer where they do; the last step is for the time until the first try is set up.
    private func pathDuringAllTries() async throws -> [CGFloat] {
        var over = false
        let tries = Task { @MainActor in
            for delay in [150, 100, 100, 100, 100, 150] { try? await Task.sleep(for: .milliseconds(delay)) }
            over = true
        }
        defer { tries.cancel() }
        var path = [try offset()]
        while !over {
            try await Task.sleep(for: .milliseconds(10))
            let now = try offset()
            if now != path.last { path.append(now) }
        }
        return path
    }

    /// The main column's list is the leftmost one that scrolls vertically, whatever the window and
    /// text size: the inspector is to its right, and the filter row of the header only scrolls
    /// sideways. Not a minimum height: a tall header once left the list below it (#2269).
    private func findList() -> NSScrollView? {
        guard let content = window.contentView else { return nil }
        func scrollViews(_ view: NSView) -> [NSScrollView] {
            (view as? NSScrollView).map { [$0] } ?? view.subviews.flatMap(scrollViews)
        }
        func left(_ view: NSView) -> CGFloat { view.convert(view.bounds, to: nil).minX }
        let candidates = scrollViews(content)
            .filter { view in
                guard let document = view.documentView, !(document is NSTableView) else { return false }
                return document.frame.height > view.contentView.bounds.height
            }
        return candidates.min { left($0) < left($1) }
    }

    // Polling uses findList() because XCTUnwrap records a failure even inside try?.
    private func list() throws -> NSScrollView { try XCTUnwrap(findList()) }

    private func offset() throws -> CGFloat { try list().contentView.bounds.minY }

    func testCompactArrowKeysLeaveVisibleNeighboursInPlace() async throws {
        window.setContentSize(NSSize(width: 1440, height: 850))
        try await openStream(density: .compact)
        try await show(.newBookings)
        let ids = model.visibleBookings.prefix(3).map(\.id)
        guard ids.count == 3 else { return XCTFail("Need three demo bookings") }
        model.moveSelection(-.max)
        try await scrollSettles()
        let start = try offset()
        for (delta, index) in [(1, 1), (1, 2), (-1, 1)] {
            model.moveSelection(delta)
            try await scrollSettles()
            XCTAssertEqual(model.selectedBookingID, ids[index])
            XCTAssertTrue(visibleIDs.contains(ids[index]))
            XCTAssertEqual(try offset(), start, accuracy: 1)
        }
        model.moveSelectionToEnd()
        try await wait(for: "compact selection past the viewport") {
            (self.findList()?.contentView.bounds.minY ?? 0) > start
        }
        try await scrollSettles()
        XCTAssertTrue(visibleIDs.contains(try XCTUnwrap(model.selectedBookingID)))
    }

    /// With „Mehr Abstand zwischen den Zeilen“, past the last re-aim of `SelectionScroller`. The layout is as tall as
    /// four rows need, whatever the screen allows the window (CI: too low).
    func testCompactArrowKeysLeaveTheListInPlaceWithRoomyRows() async throws {
        window.setContentSize(NSSize(width: 1440, height: 850))
        for size in [AppTextSize.standard, .larger] {
            window.contentView = nil
            visibleIDs = []
            try await openStream(density: .compact, roomy: true, textSize: size, layoutHeight: 1100)
            try await show(.allAccounts)
            let ids = model.visibleBookings.map(\.id)
            model.moveSelection(-.max)
            try await scrollSettles()
            let start = try offset()
            for index in [1, 2, 3, 2] {
                model.moveSelection(index - (ids.firstIndex(of: try XCTUnwrap(model.selectedBookingID)) ?? 0))
                try await Task.sleep(for: .milliseconds(700))
                XCTAssertEqual(model.selectedBookingID, ids[index])
                XCTAssertEqual(try offset(), start, accuracy: 1, "\(size), row \(index)")
            }
            model.moveSelectionToEnd()
            try await wait(for: "last row") { // the rest of the list loads first
                guard !self.model.hasMoreBookings, let last = self.model.visibleBookings.last?.id else { return false }
                return self.model.selectedBookingID == last && self.visibleIDs.contains(last)
            }
            model.moveSelection(-.max)
            try await wait(for: "first row") { self.visibleIDs.contains(ids[0]) }
        }
    }

    /// In a window opened again the expanded row was taken for hidden, and every key press swung the list.
    func testCompactArrowKeysDoNotSwingAListOpenedAgain() async throws {
        for (height, roomy) in [(520, true), (674, true), (674, false)] as [(CGFloat, Bool)] {
            window.setContentSize(NSSize(width: 1024, height: height))
            window.contentView = nil
            visibleIDs = []
            try await openStream(density: .compact, roomy: roomy, layoutHeight: 850) // four rows fit
            try await show(.allAccounts)
            model.moveSelection(-.max)
            for step in [0, 1, 1, 1, -1] {
                if step != 0 { model.moveSelection(step) }
                let path = try await pathDuringAllTries()
                XCTAssertEqual(path, [0], "height \(height), roomy \(roomy), step \(step)")
            }
        }
    }

    /// „Einfach“: the inspector shows the details, so the selected row stays on one line.
    func testSimpleViewArrowKeysLeaveTheListInPlace() async throws {
        defer { (ViewOption.all.map(\.key) + [ViewSets.activeKey, ViewSets.setsKey]).forEach(AppDefaults.store.removeObject) }
        window.setContentSize(NSSize(width: 1440, height: 850))
        try await openStream(density: .compact, roomy: true, layoutHeight: 850)
        model.switchView(to: .simple)
        try await show(.allAccounts)
        model.moveSelection(-.max)
        try await scrollSettles()
        for step in [1, 1, 1, -1] {
            let start = try offset()
            model.moveSelection(step)
            let path = try await pathDuringAllTries()
            XCTAssertEqual(path, [start], "step \(step)")
        }
        model.moveSelectionToEnd()
        try await wait(for: "last row") { // the rest of the list loads first
            guard !self.model.hasMoreBookings, let last = self.model.visibleBookings.last?.id else { return false }
            return self.model.selectedBookingID == last && self.visibleIDs.contains(last)
        }
    }

    func testCompactSelectionReturnsToExpandedBookingAfterResize() async throws {
        // as tall as on a common Mac, whatever the screen allows the window (CI: 674 pt)
        try await checkCompactSelectionAfterResize(layoutHeight: 800)
    }

    /// In a low list all tries once aimed at the same wrong place (#4026).
    func testCompactSelectionReturnsAfterResizeInALowWindow() async throws {
        for height in [674, 760] as [CGFloat] {
            visibleIDs = [] // both demo vaults use the same booking ids
            try await checkCompactSelectionAfterResize(layoutHeight: height)
        }
    }

    /// Aiming again must not swing a list whose selected row is already in view (#4026).
    func testCompactFarJumpsDoNotSwingTheList() async throws {
        window.setContentSize(NSSize(width: 1240, height: 850))
        try await openStream(density: .compact, layoutHeight: 674)
        try await show(.newBookings)
        for (name, move) in [("End", { self.model.moveSelectionToEnd() }), ("Home", { self.model.moveSelection(-.max) }),
                             ("Page Down", { self.model.moveSelection(10) })] as [(String, () -> Void)] {
            move()
            let path = try await pathDuringAllTries()
            XCTAssertEqual(path.count, Set(path).count, "\(name) returns to an earlier position: \(path)")
            XCTAssertTrue(visibleIDs.contains(try XCTUnwrap(model.selectedBookingID)), name)
        }
    }

    func testCompactSelectionReturnsAfterResizeInWindowHeight() async throws {
        try await checkCompactSelectionAfterResize(layoutHeight: nil)
    }

    /// The rows still in view after the resize kept their old place, and the list stopped at other ones (#4517).
    /// One width and three heights at which it did.
    func testCompactSelectionReturnsAfterResizeWithScrollBarsThatTakeUpWidth() async throws {
        let restoreStyle = try alwaysShowScrollBars()
        defer { restoreStyle() }
        for height in [580, 600, 610] as [CGFloat] {
            visibleIDs = []
            try await checkCompactSelectionAfterResize(layoutHeight: nil, windowHeight: height, newWidth: 1340)
        }
    }

    /// What the user does right after an arrow key counts: the tries for that key do not take the list back.
    func testCompactTriesAfterAKeyLeaveTheListToTheUser() async throws {
        window.setContentSize(NSSize(width: 1240, height: 640))
        for (name, act) in [("click closes the row", { try self.clickSelectedRow() }), ("⌘A", { self.model.selectAllShownBookings() }),
                            ("period", { self.model.period = .days(90) }), ("top", { self.model.streamTopRequest.all += 1 }),
                            ("scope", { self.model.scope = .everyday })] as [(String, () throws -> Void)] {
            window.contentView = nil
            visibleIDs = []
            try await openStream(density: .compact)
            try await show(.allAccounts)
            model.moveSelection(-.max)
            for _ in 0..<7 {
                _ = try await pathDuringAllTries()
                model.moveSelection(1)
            }
            _ = try await pathDuringAllTries()
            model.moveSelection(1)
            try await Task.sleep(for: .milliseconds(250))
            let start = try offset()
            XCTAssertGreaterThan(start, 0, "control: the list has scrolled")
            try act()
            let path = try await pathDuringAllTries()
            XCTAssertEqual(path.count, Set(path).count, "\(name): the list returns to an earlier position: \(path)")
            XCTAssertEqual(path.last, ["click closes the row", "⌘A"].contains(name) ? start : 0, name)
        }
    }

    /// A row the user has closed is in view too: ↑ on the first row moves nothing.
    func testCompactKeyOnAClosedRowLeavesTheListInPlace() async throws {
        window.setContentSize(NSSize(width: 1240, height: 640))
        try await openStream(density: .compact)
        try await show(.allAccounts)
        model.moveSelection(-.max)
        _ = try await pathDuringAllTries()
        try clickSelectedRow()
        try await scrollSettles()
        let start = try offset()
        model.moveSelection(-1)
        let path = try await pathDuringAllTries()
        XCTAssertEqual(path, [start])
    }

    /// The tries go on once the row is in view: a later layout can take it away again.
    func testCompactSelectionReturnsWhenALaterLayoutTakesItAway() async throws {
        window.setContentSize(NSSize(width: 1240, height: 640))
        try await openStream(density: .compact)
        try await show(.allAccounts)
        model.moveSelection(-.max)
        _ = try await pathDuringAllTries()
        let first = try XCTUnwrap(model.selectedBookingID)
        model.moveSelection(0)
        try await Task.sleep(for: .milliseconds(200)) // the first try, after 150 ms, has found the row
        XCTAssertTrue(visibleIDs.contains(first), "control: in view")
        try list().contentView.scroll(to: NSPoint(x: 0, y: 1500)) // as if the stack had laid out once more
        _ = try await pathDuringAllTries()
        XCTAssertTrue(visibleIDs.contains(first))
    }

    /// The stack keeps views of rows it has taken away, hidden: they are not in view.
    func testHiddenRowDoesNotCountAsInView() {
        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 100, height: 100))
        let row = NSView(frame: scroll.bounds), marker = ExpandedBookingMarker.Marker(frame: scroll.bounds)
        marker.id = 1
        row.addSubview(marker)
        scroll.documentView = row
        let stream = StreamScrollView()
        stream.view = scroll
        XCTAssertTrue(stream.showsExpanded(1))
        XCTAssertFalse(stream.showsExpanded(2))
        row.isHidden = true
        XCTAssertFalse(stream.showsExpanded(1))
    }

    /// In the empty strip at the left end of the selected row.
    private func clickSelectedRow() throws {
        func marker(_ view: NSView) -> NSView? {
            if view is ExpandedBookingMarker.Marker { return view.isHiddenOrHasHiddenAncestor ? nil : view }
            return view.subviews.lazy.compactMap(marker).first
        }
        let row = try XCTUnwrap(marker(list().contentView))
        let frame = row.convert(row.bounds, to: nil)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            window.sendEvent(try XCTUnwrap(NSEvent.mouseEvent(
                with: type, location: NSPoint(x: frame.minX + 4, y: frame.maxY - 6), modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                eventNumber: 0, clickCount: 1, pressure: 1)))
        }
    }

    private func checkCompactSelectionAfterResize(layoutHeight: CGFloat?, windowHeight: CGFloat = 850,
                                                  newWidth: CGFloat = 1440) async throws {
        window.setContentSize(NSSize(width: 1240, height: windowHeight))
        try await openStream(arguments: ["--view", "neu", "--pick", "REWE"], density: .compact, textSize: .larger,
                             layoutHeight: layoutHeight)
        let picked = try XCTUnwrap(model.selectedBookingID)
        model.moveSelection(0)
        try await wait(for: "expanded booking") { self.visibleIDs.contains(picked) }
        try await scrollSettles()
        model.moveSelection(1)
        try await scrollSettles()
        let next = try XCTUnwrap(model.selectedBookingID)
        XCTAssertNotEqual(next, picked)
        XCTAssertTrue(visibleIDs.contains(next))
        window.setContentSize(NSSize(width: newWidth, height: windowHeight))
        try await scrollSettles()
        model.moveSelection(-1)
        _ = try await pathDuringAllTries() // on a busy runner the list can stand still for 300 ms between two tries
        try await scrollSettles()
        XCTAssertEqual(model.selectedBookingID, picked)
        XCTAssertTrue(visibleIDs.contains(picked), "layout height \(layoutHeight ?? 0), content \(window.contentView?.frame.height ?? 0)")
    }

    func testCompactAccountDirectLaunchShowsRowsWithInspectorSelection() async throws {
        window.setContentSize(NSSize(width: 1440, height: 850))
        try await openStream(arguments: ["--select", "girokonto", "--pick", "REWE"], density: .compact)
        guard case .account(let id) = model.shownSelection else { return XCTFail("Expected a single account") }
        let first = try XCTUnwrap(model.visibleBookings.first?.id)
        let picked = try XCTUnwrap(model.selectedBooking)
        XCTAssertEqual(picked.accountId, id)
        XCTAssertTrue(AppModel.pickMatches(picked, "rewe"))
        try await wait(for: "first compact account row on direct launch") { self.visibleIDs.contains(first) }
        try await scrollSettles()
        XCTAssertTrue(visibleIDs.contains(first))
        XCTAssertEqual(model.selectedBookingIDs, [picked.id])
    }

    // Mount the stream with the same initial selection as the demo screenshot (#3271).
    // Switching the sidebar after the window opens does not exercise the first lazy layout.
    func testNewBookingsDirectLaunchShowsRowsAndInspectorSelection() async throws {
        window.setContentSize(NSSize(width: 1440, height: 850))
        try await openStream(arguments: ["--view", "neu", "--pick", "REWE"])
        XCTAssertTrue(model.showsNewBookings)
        let first = try XCTUnwrap(model.visibleBookings.first?.id)
        let picked = try XCTUnwrap(model.selectedBooking)
        XCTAssertTrue(AppModel.pickMatches(picked, "rewe"))
        try await wait(for: "first booking on direct launch") { self.visibleIDs.contains(first) }
        try await scrollSettles()
        XCTAssertEqual(try offset(), 0, accuracy: 1)
        XCTAssertTrue(visibleIDs.contains(first))
        XCTAssertEqual(model.selectedBookingIDs, [picked.id])

        // The runner may fit only three rows. Reveal the existing selection without
        // changing it, after checking the initial viewport independently.
        model.moveSelection(0)
        try await wait(for: "selected booking in viewport") { self.visibleIDs.contains(picked.id) }
        try await scrollSettles()
        XCTAssertEqual(model.selectedBooking?.id, picked.id)
        XCTAssertTrue(visibleIDs.contains(picked.id))
    }

    func testNewBookingsStartsAtTopAfterLeavingScrolledDayList() async throws {
        try await openStream()
        try await show(.allAccounts)
        model.moveSelectionToEnd()
        try await wait(for: "scrolled day list") { (self.findList()?.contentView.bounds.minY ?? 0) > 0 }
        try await scrollSettles()

        try await show(.newBookings)
        let first = try XCTUnwrap(model.visibleBookings.first?.id)
        try await wait(for: "first booking after sidebar change") { self.visibleIDs.contains(first) }
        XCTAssertEqual(try offset(), 0, accuracy: 1)
    }

    func testNativeScrollbarLeavesRoomAtBothEnds() async throws {
        try await openStream()
        try await show(.allAccounts)
        let scroll = try list()
        let originalStyle = scroll.scrollerStyle
        defer { scroll.scrollerStyle = originalStyle }
        for style in [NSScroller.Style.legacy, .overlay] {
            scroll.scrollerStyle = style
            scroll.tile()
            let scroller = try XCTUnwrap(scroll.verticalScroller)
            XCTAssertGreaterThanOrEqual(scroller.frame.minY - scroll.bounds.minY, 4)
            XCTAssertGreaterThanOrEqual(scroll.bounds.maxY - scroller.frame.maxY, 4)
        }
    }

    /// SwiftUI takes the room away with every update of the list, also when the height of the rows stays the same.
    func testNativeScrollbarKeepsItsRoomWhenABookingIsSelected() async throws {
        try await openStream()
        try await show(.allAccounts)
        model.moveSelection(1)
        _ = try await pathDuringAllTries()
        try await wait(for: "room above and below the scroll bar") {
            guard let insets = self.findList()?.scrollerInsets else { return false }
            return insets.top == 4 && insets.bottom == 4
        }
    }

    func test_new_bookings_scroll_with_selection() async throws {
        try await openStream()
        try await show(.newBookings)
        XCTAssertGreaterThan(model.visibleBookings.count, 10)
        let first = try XCTUnwrap(model.visibleBookings.first?.id)
        let last = try XCTUnwrap(model.visibleBookings.last?.id)
        try await wait(for: "first booking initially visible") { self.visibleIDs.contains(first) }
        XCTAssertFalse(visibleIDs.contains(last), "last booking starts outside the viewport")
        XCTAssertEqual(try offset(), 0)

        model.moveSelectionToEnd()
        XCTAssertEqual(model.selectedBookingID, last)
        try await wait(for: "last booking visible after End") { self.visibleIDs.contains(last) }
        try await scrollSettles()
        XCTAssertTrue(visibleIDs.contains(last))
        XCTAssertGreaterThan(try offset(), 0)

        // Select the first row without scrolling. A subsequent Home must still scroll to it.
        model.jumpSelectedBookingID = first
        model.selectedBookingID = first
        try await scrollSettles()
        XCTAssertFalse(visibleIDs.contains(first))

        model.moveSelection(-.max)
        XCTAssertEqual(model.selectedBookingID, first)
        try await wait(for: "first booking visible after Home") { self.visibleIDs.contains(first) }
    }

    /// Key repeat: the list is where the selection is, not only once the key is released.
    func test_list_keeps_up_with_held_arrow_key() async throws {
        try await openStream()
        try await show(.allAccounts)
        for _ in 0..<25 {
            model.moveSelection(1)
            try await Task.sleep(for: .milliseconds(35))
        }
        let held = try offset()
        try await scrollSettles()
        XCTAssertGreaterThan(try offset(), 0)
        XCTAssertEqual(held, try offset(), accuracy: 120) // about two rows
    }

    /// A click on a day in the balance chart: the list goes there at once instead of building every
    /// row on the way, the day ends at the top edge, and the pointer over the chart moves nothing.
    func testChartJumpPutsTheDayAtTheTopAndHoverLeavesItThere() async throws {
        for (density, roomy) in BookingDensity.allCases.map({ ($0, false) }) + [(.compact, true)] {
            window.contentView = nil
            visibleIDs = []
            try await openStream(density: density, roomy: roomy)
            try await show(.allAccounts)
            let groups = model.dayGroups
            let target = groups[groups.count / 2]
            model.jumpToDay(try XCTUnwrap(DateText.date(target.date)))
            let positions = Set(try await scrollSettles().dropFirst()) // without the one before the jump
            XCTAssertLessThanOrEqual(positions.count, 5, "\(density): the list scrolls through the rows")
            let first = try XCTUnwrap(target.bookings.first?.id)
            XCTAssertEqual(model.selectedBookingID, first)
            XCTAssertEqual(model.visibleBookings.first { visibleIDs.contains($0.id) }?.id, first, "\(density)")
            let resting = try offset()
            for day in [groups[groups.count / 2 - 1], target, groups[1], groups[groups.count - 1]] {
                model.chartHoverDay = day.date
                try await scrollSettles()
                XCTAssertEqual(try offset(), resting, "\(density): hover over \(day.date) moves the list")
            }
            model.chartHoverDay = nil
        }
    }

    /// The list aims at the clicked day a second time; a scroll in between is not pulled back. Moved
    /// and announced as AppKit does it: `scrollPhase` notices a real wheel here only now and then.
    /// Several tries, because the first aim can still be settling.
    func testScrollingRightAfterAChartJumpIsNotPulledBack() async throws {
        try await openStream(density: .standard)
        try await show(.allAccounts)
        let day = try XCTUnwrap(DateText.date(model.dayGroups[model.dayGroups.count / 2].date))
        model.jumpToDay(day) // builds the rows there: the jumps below land at once
        try await wait(for: "first jump") { (self.findList()?.contentView.bounds.minY ?? 0) > 0 }
        try await scrollSettles()
        let list = try list(), top = try offset()
        var kept = 0
        for _ in 1...5 {
            list.contentView.scroll(to: NSPoint(x: 0, y: top - 300))
            try await scrollSettles()
            model.jumpToDay(day)
            try await Task.sleep(for: .milliseconds(50))
            list.contentView.scroll(to: NSPoint(x: 0, y: top + 300))
            NotificationCenter.default.post(name: NSScrollView.didLiveScrollNotification, object: list)
            try await scrollSettles()
            if try offset() > top + 200 { kept += 1 }
        }
        XCTAssertGreaterThanOrEqual(kept, 2)
    }

    /// The user scrolls while the clicked day still loads: the list stays where they are. Without
    /// scrolling the same click jumps, also in a scrolled list that loads again meanwhile.
    func testScrollingCancelsAPendingChartJump() async throws {
        try await openStream(density: .standard)
        for (scrolls, reloads) in [(false, false), (false, true), (true, false)] {
            model.sidebarSelection = .wealth
            try await Task.sleep(for: .milliseconds(300))
            try await show(.allAccounts)
            model.appendPageSize = 7
            model.listLimit = 60
            model.reloadBookings()
            try list().contentView.scroll(to: NSPoint(x: 0, y: 300))
            try await scrollSettles()
            var filter = model.currentFilter
            filter.limit = 0
            let all = try XCTUnwrap(model.vault).listTransactions(filter: filter).transactions
            model.scrollToDay = nil
            model.jumpToDay(try XCTUnwrap(DateText.date(all[all.count * 2 / 3].bookingDate)))
            XCTAssertTrue(model.isLoadingMoreBookings, "the day is not loaded yet")
            if scrolls {
                let event = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: -3, wheel2: 0, wheel3: 0))
                try list().scrollWheel(with: try XCTUnwrap(NSEvent(cgEvent: event)))
            }
            if reloads { model.startSelectionLoad(keepingShown: true) }
            try await wait(for: "bookings") { !self.model.isReloadingList && !self.model.isLoadingMoreBookings }
            try await scrollSettles()
            if scrolls {
                XCTAssertNil(model.scrollToDay)
                XCTAssertLessThan(try offset(), 800)
            } else {
                XCTAssertNotNil(model.scrollToDay)
                XCTAssertGreaterThan(try offset(), 2000)
            }
        }
    }

    /// The repeated aims after a key end when the user scrolls: the list stays where the user takes it.
    /// Several tries, because on a busy machine an aim can land between the events of one scroll.
    func test_scrolling_right_after_a_key_is_not_pulled_back() async throws {
        try await openStream()
        try await show(.allAccounts)
        var kept = 0
        for _ in 1...4 {
            let start = try offset()
            for _ in 0..<12 { model.moveSelection(1) }
            try await wait(for: "scroll by the key") { (self.findList()?.contentView.bounds.minY ?? 0) > start }
            let revealed = try offset()
            for phase in [NSEvent.Phase.began, .changed, .changed, .ended] {
                try list().scrollWheel(with: wheel(by: phase == .ended ? 0 : -150, phase: phase))
                try await Task.sleep(for: .milliseconds(15))
            }
            let scrolled = try offset()
            try await Task.sleep(for: .milliseconds(700))
            if scrolled > revealed + 300, abs(try offset() - scrolled) <= 1 { kept += 1 }
        }
        XCTAssertGreaterThanOrEqual(kept, 2)
    }

    /// Only scrolling the list itself ends them: a scroll in the sidebar meanwhile leaves the selected row aimed at.
    func test_scrolling_the_sidebar_leaves_the_repeated_aims_running() async throws {
        try await openStream()
        try await show(.allAccounts)
        let sidebar = try XCTUnwrap(sidebarList())
        for _ in 0..<12 { model.moveSelection(1) }
        try await wait(for: "scroll by the key") { (self.findList()?.contentView.bounds.minY ?? 0) > 500 }
        try await Task.sleep(for: .milliseconds(80)) // the first aim has landed, the next follows 150 ms after the key
        let revealed = try offset()
        // what AppKit posts while the user scrolls the sidebar
        NotificationCenter.default.post(name: NSScrollView.didLiveScrollNotification, object: sidebar)
        try list().contentView.scroll(to: .zero) // as if the first aim had stopped short
        try await Task.sleep(for: .milliseconds(700))
        // back down; the first aim may have been read before it came to rest, the last one goes on from there
        XCTAssertGreaterThan(try offset(), revealed - 120) // about two rows
    }

    private func sidebarList() -> NSScrollView? {
        func find(_ view: NSView) -> NSScrollView? {
            if let scroll = view as? NSScrollView { return scroll.documentView is NSTableView ? scroll : nil }
            return view.subviews.lazy.compactMap(find).first
        }
        return window.contentView.flatMap(find)
    }

    private func wheel(by pixels: Int32, phase: NSEvent.Phase) throws -> NSEvent {
        let event = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1,
                                          wheel1: pixels, wheel2: 0, wheel3: 0))
        event.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
        event.setIntegerValueField(.scrollWheelEventScrollPhase, value: Int64(phase == .began ? 1 : phase == .changed ? 2 : 4))
        return try XCTUnwrap(NSEvent(cgEvent: event))
    }
}
#endif
