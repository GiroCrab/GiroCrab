#if os(macOS)
import AppKit
import GiroCrabCore
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// Abos, Geplant, Lastschriften and Belege on the Mac: row tints instead of lines, lines only with „Kontrast erhöhen“.
/// The whole views are drawn and read along columns free of content: at both edges, left of the rows' content, and in
/// the gap before the amount or date, which a line that starts at the text crosses too.
@MainActor
final class ListRowGroundTests: XCTestCase {
    private enum Ground { case canvas, row, alternate, other }

    private let looks: [(NSAppearance.Name, AppSurfaceStyle)] = [(.aqua, .tinted), (.darkAqua, .tinted), (.darkAqua, .neutral)]

    private var restoreScrollBars: (() -> Void)?

    /// Scroll bars that take up width would need room beside the rows.
    override func setUp() async throws { restoreScrollBars = try useScrollBars(.overlay) }
    override func tearDown() async throws { restoreScrollBars?() }

    private func demo() -> AppModel { AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:])) }

    private func draw(_ view: some View, _ model: AppModel, _ look: (NSAppearance.Name, AppSurfaceStyle),
                      _ contrast: ColorSchemeContrast = .standard, width: CGFloat = 900, height: CGFloat? = nil) throws -> NSBitmapImageRep {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: testDefaultsSuite("ListRowGround")))
        let host = NSHostingView(rootView: view.environment(model).environment(\.surfaceStyle, look.1)
            .environment(\._colorSchemeContrast, contrast).defaultAppStorage(defaults).frame(width: width))
        host.frame = NSRect(x: 0, y: 0, width: width, height: height ?? host.fittingSize.height)
        // a `List` draws its rows only in a window; it is never shown
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.colorSpace = .sRGB
        window.appearance = NSAppearance(named: look.0)
        window.contentView = host
        for _ in 0..<5 {
            host.layoutSubtreeIfNeeded()
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
        }
        let rep = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        window.contentView = nil
        return rep
    }

    /// As stored: the window draws in sRGB, converting would shift the values.
    private func pixel(_ rep: NSBitmapImageRep, _ x: CGFloat, _ y: CGFloat) throws -> NSColor {
        let scale = CGFloat(rep.pixelsWide) / rep.size.width
        return try XCTUnwrap(rep.colorAt(x: Int(x * scale), y: Int((y * scale).rounded())))
    }

    private func near(_ a: NSColor, _ b: NSColor) -> Bool {
        abs(a.redComponent - b.redComponent) < 0.008 && abs(a.greenComponent - b.greenComponent) < 0.008
            && abs(a.blueComponent - b.blueComponent) < 0.008
    }

    private func color(_ shade: ThemeShade, _ look: (NSAppearance.Name, AppSurfaceStyle)) throws -> NSColor {
        try XCTUnwrap(NSColor(Color(hex: look.0 == .aqua ? shade.light : shade.dark)).usingColorSpace(.sRGB))
    }

    /// The rows of each group from top to bottom, and how many lines lie between rows.
    private func read(_ rep: NSBitmapImageRep, x: CGFloat, _ look: (NSAppearance.Name, AppSurfaceStyle)) throws -> (groups: [[Ground]], lines: Int) {
        let runs = try runs(rep, x: x, look)
        let lines = runs.indices.dropFirst().dropLast().filter { i in
            runs[i].ground == .other && runs[i].height <= 2 && runs[i - 1].ground != .canvas && runs[i + 1].ground != .canvas
        }.count
        let rows = runs.filter { $0.height > 20 || $0.ground == .canvas }.map(\.ground)
        return (rows.split(separator: .canvas).map(Array.init).filter { $0.first == .row }, lines)
    }

    /// The colours from top to bottom.
    private func runs(_ rep: NSBitmapImageRep, x: CGFloat, _ look: (NSAppearance.Name, AppSurfaceStyle)) throws -> [(ground: Ground, height: CGFloat)] {
        let surfaces = Theme.surfaces(look.1)
        let known: [(Ground, NSColor)] = try [(.canvas, color(Theme.canvasSpec, look)), (.row, color(surfaces.row, look)),
                                              (.alternate, color(surfaces.rowAlternate, look))]
        let scale = CGFloat(rep.pixelsWide) / rep.size.width
        var runs: [(ground: Ground, height: CGFloat)] = []
        for y in 0..<rep.pixelsHigh {
            let seen = try pixel(rep, x, CGFloat(y) / scale)
            let ground = known.first { near($0.1, seen) }?.0 ?? .other
            if runs.last?.ground == ground { runs[runs.count - 1].height += 1 / scale } else { runs.append((ground, 1 / scale)) }
        }
        return runs
    }

    private func striped(_ count: Int) -> [Ground] { (0..<count).map { $0 % 2 == 1 ? .alternate : .row } }

    private func check(_ view: some View, _ model: AppModel, x: CGFloat, groups: [Int], file: StaticString = #filePath, line: UInt = #line) throws {
        for look in looks {
            let standard = try draw(view, model, look, height: 4000)
            let increased = try draw(view, model, look, .increased, height: 4000)
            for x in [1, x, 600, 899] {
                let (plain, lined) = try (read(standard, x: x, look), read(increased, x: x, look))
                XCTAssertEqual(plain.groups, groups.map(striped), "\(look) \(x)", file: file, line: line)
                XCTAssertEqual(plain.lines, 0, "\(look) \(x)", file: file, line: line)
                XCTAssertEqual(lined.groups, plain.groups, "\(look) \(x)", file: file, line: line)
                XCTAssertEqual(lined.lines, groups.reduce(0) { $0 + $1 - 1 }, "\(look) \(x)", file: file, line: line)
            }
        }
    }

    func testPlannedPaymentsAlternateWithinEachMonth() async throws {
        let model = demo()
        await model.reloadPlanned()
        model.selectedPlannedID = nil
        XCTAssertGreaterThan(model.plannedMonths.count, 1)
        try check(PlannedPaymentsView(), model, x: 6, groups: model.plannedMonths.map(\.items.count))
    }

    func testMandatesAlternate() async throws {
        let model = demo()
        _ = await model.reloadMandates()
        model.selectedMandateID = nil
        try check(DirectDebitsView(), model, x: 6, groups: [model.mandates.count])
    }

    func testSubscriptionsAlternateWithinEachGroup() throws {
        let model = demo()
        model.seedDemoSubscriptions()
        // no status colours over the tints
        for item in model.subscriptionItems where item.attention != .none { model.setSubscriptionDetails(item, SubscriptionDetails()) }
        model.selectedSubscriptionID = nil
        let groups = [false, true].flatMap { income in
            SubscriptionGroup.allCases.map { group in model.subscriptionItems.filter { $0.isIncome == income && $0.group == group }.count }
        }.filter { $0 > 0 }
        XCTAssertGreaterThan(groups.count, 1)
        try check(SubscriptionsView(), model, x: 15, groups: groups)
    }

    /// The selected row has the shape of its row: as high at both edges of the list as in the middle.
    func testSelectionReachesTheEdgesOfTheList() async throws {
        let model = demo()
        model.seedDemoSubscriptions()
        await model.reloadPlanned()
        _ = await model.reloadMandates()
        model.selectedPlannedID = model.plannedPayments[1].id
        model.selectedMandateID = model.mandates[1].id
        model.selectedSubscriptionID = try XCTUnwrap(model.subscriptionItems.first { $0.attention == .none }).id
        for look in looks {
            let palette = ListSelectionPalette.resolve(AppColorLook(surface: look.1, emphasis: .accent),
                                                       scheme: look.0 == .aqua ? .light : .dark, contrast: .standard)
            let (fill, marker) = try (XCTUnwrap(NSColor(palette.fill).usingColorSpace(.sRGB)),
                                      XCTUnwrap(NSColor(palette.marker).usingColorSpace(.sRGB)))
            for (name, view) in [("Geplant", AnyView(PlannedPaymentsView())), ("Lastschriften", AnyView(DirectDebitsView())),
                                 ("Abos", AnyView(SubscriptionsView()))] {
                let rep = try draw(view.environment(\.headerStyle, .accent), model, look, height: 4000)
                // below the head of the page, whose band can have the colour of the selection
                func height(_ x: CGFloat, _ wanted: NSColor) throws -> Int {
                    try (100..<4000).filter { near(try pixel(rep, x, CGFloat($0)), wanted) }.count
                }
                let middle = try height(600, fill)
                XCTAssertGreaterThan(middle, 40, "\(name) \(look), control: a row is selected")
                XCTAssertEqual(try height(899, fill), middle, "\(name) \(look)")
                XCTAssertEqual(try height(1, marker), middle, "\(name) \(look)")
            }
        }
    }

    /// „Neue Umsätze“: tints and the line below an account's name reach both edges, the content starts at 16 pt.
    func testNewBookingsReachTheEdgesOfTheList() throws {
        let model = newBookings()
        let sections = model.newBookingSections
        XCTAssertGreaterThan(sections.count, 1)
        for look in looks {
            let rep = try draw(LazyVStack(spacing: 0) { NewBookingsCards() }.background(Theme.row)
                .environment(\.bookingDensity, .standard), model, look, height: 6000)
            for x in [1, 12, 899] as [CGFloat] {
                let seen = try runs(rep, x: x, look)
                XCTAssertEqual(seen.filter { $0.ground == .alternate }.count, sections.reduce(0) { $0 + $1.bookings.count / 2 }, "\(look) \(x)")
                XCTAssertEqual(seen.filter { $0.ground == .other }.count, sections.count, "\(look) \(x)")
            }
            let signets = try runs(rep, x: 30, look).filter { $0.ground == .other && $0.height > 20 }
            XCTAssertGreaterThanOrEqual(signets.count, sections.filter { $0.account != nil }.count, "\(look)")
        }
    }

    /// In a narrow column the rows use all of it: the category moves below the name only where it does in Buchungen.
    func testNewBookingsPlanWithTheWholeWidth() throws {
        let width: CGFloat = 490
        XCTAssertFalse(BookingLedgerColumns(width: width, scale: 1).stacksCategory)
        XCTAssertTrue(BookingLedgerColumns(width: width - 2 * ViewLayout.streamRowInset, scale: 1).stacksCategory, "control: 32 pt decide")
        let rep = try draw(BookingStreamView().environment(\.bookingDensity, .standard), newBookings(), looks[0], width: width, height: 6000)
        var y: CGFloat = 0
        var purposes = 0
        for run in try runs(rep, x: 1, looks[0]) {
            // the purpose stands in the lower half of a row, right of the category's column
            if run.ground == .alternate, try stride(from: y + run.height / 2, to: y + run.height - 4, by: 1).contains(where: { y in
                try stride(from: 246, to: 290, by: 1).contains { try pixel(rep, $0, y).brightnessComponent < 0.7 }
            }) { purposes += 1 }
            y += run.height
        }
        XCTAssertGreaterThan(purposes, 3)
    }

    private func newBookings() -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed", "--view", "neu"], environment: [:]))
        model.selectedBookingID = nil
        return model
    }

    /// Two contracts with the same status one below the other: each keeps its own strip, and the page shows between them.
    func testNeighbouringStatusRowsStayApart() throws {
        let model = demo()
        model.seedDemoSubscriptions()
        model.selectedSubscriptionID = nil
        let warned = try XCTUnwrap(model.subscriptionItems.first { $0.attention != .none && $0.attention != .ended })
        for look in looks {
            let rep = try draw(VStack(spacing: 0) {
                ForEach(0..<2, id: \.self) { SubscriptionRow(item: warned, basis: .original, index: $0) }
            }, model, look)
            let height = Int(CGFloat(rep.pixelsHigh) * 900 / CGFloat(rep.pixelsWide))
            func blocks(_ x: CGFloat) throws -> Int {
                let ground = try pixel(rep, x, 2), same = try (0..<height).map { near(try pixel(rep, x, CGFloat($0)), ground) }
                return zip(same, same.dropFirst()).filter { $0 != $1 }.count
            }
            XCTAssertEqual(try blocks(3.5), 7, "\(look): each row has a strip and the page below it")
        }
    }

    func testDocumentsAlternate() throws {
        let model = demo()
        let count = model.allDocuments().count
        XCTAssertGreaterThan(count, 3)
        // the list ends in the row colour
        let rows = count % 2 == 0 ? count + 1 : count
        for look in looks {
            let standard = try withSystemContrast(false) { try draw(DocumentsView(), model, look, height: 1500) }
            let increased = try withSystemContrast(true) { try draw(DocumentsView(), model, look, height: 1500) }
            for x in [19, 345] as [CGFloat] {
                let (plain, lined) = try (read(standard, x: x, look), read(increased, x: x, look))
                XCTAssertEqual(plain.groups, [striped(rows)], "\(look) \(x)")
                XCTAssertEqual(plain.lines, 0, "\(look) \(x)")
                XCTAssertEqual(lined.groups, plain.groups, "\(look) \(x)")
                XCTAssertEqual(lined.lines, count - 1, "\(look) \(x)")
            }
        }
    }

    /// The rows of a `List` read „Kontrast erhöhen“ from the system, not from the environment around the list.
    private func withSystemContrast<T>(_ increased: Bool, _ body: () throws -> T) throws -> T {
        let getter = try XCTUnwrap(class_getInstanceMethod(NSWorkspace.self, #selector(getter: NSWorkspace.accessibilityDisplayShouldIncreaseContrast)))
        let answer: @convention(block) (AnyObject) -> Bool = { _ in increased }
        func tell() { NSWorkspace.shared.notificationCenter.post(name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: NSWorkspace.shared) }
        let original = method_setImplementation(getter, imp_implementationWithBlock(answer))
        defer { method_setImplementation(getter, original); tell() }
        tell()
        return try body()
    }

    /// Status colours lie on the plain row in every row, and „Manuell“ keeps a visible plate on both tints.
    func testSubscriptionStatusAndTagStandOutOnBothTints() throws {
        let model = demo()
        model.seedDemoSubscriptions()
        model.selectedSubscriptionID = nil
        let warned = try XCTUnwrap(model.subscriptionItems.first { $0.attention != .none && $0.attention != .ended })
        let manual = try XCTUnwrap(model.subscriptionItems.first(where: \.isManual))
        func row(_ item: SubscriptionItem, _ index: Int) -> some View {
            SubscriptionRow(item: item, basis: .original, index: index)
        }
        let tag = try DrawnContent(row(manual, 0).environment(model).frame(width: 900)).frame(of: "Manuell")
        for look in looks {
            let status = try [0, 1].map { try pixel(draw(row(warned, $0), model, look), 15, 20) }
            XCTAssertTrue(near(status[0], status[1]), "\(look)")
            for index in [0, 1] {
                let rep = try draw(row(manual, index), model, look)
                let y = CGFloat(rep.pixelsHigh) * 900 / CGFloat(rep.pixelsWide) - tag.midY
                let (plate, ground) = try (pixel(rep, tag.minX - 3, y), pixel(rep, 15, y))
                XCTAssertFalse(near(plate, ground), "\(look) \(index)")
            }
        }
    }
}
#endif
