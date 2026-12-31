#if os(macOS)
import AppKit
import SwiftUI
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The look of a not yet booked row (`PendingRow`), measured in the drawn pixels.
@MainActor
final class PendingRowTests: XCTestCase {
    private struct Pixels {
        let width: Int
        /// 0xRRGGBB, row by row from the top.
        let all: [Int]
        var counts: [Int: Int] { Dictionary(all.map { ($0, 1) }, uniquingKeysWith: +) }
        /// The most frequent colour: what the text stands on.
        var ground: Int { counts.max { $0.value < $1.value }!.key }
        /// The strongest contrast that several pixels reach: the inside of the letters.
        var contrast: Double {
            let ground = hex(ground)
            return counts.filter { $0.value >= 4 }.map { ReadableColor.contrast(hex($0.key), ground) }.max() ?? 1
        }
        func hex(_ value: Int) -> String { String(format: "#%06X", value) }
        func count(where matches: (Int) -> Bool) -> Int { counts.filter { matches($0.key) }.values.reduce(0, +) }
        /// Pixels with a clear colour, amber ones left out.
        var coloured: Int {
            count { value in
                let (r, g, b) = (value >> 16 & 255, value >> 8 & 255, value & 255)
                return max(r, g, b) - min(r, g, b) > 60 && !(r > g && g > b)
            }
        }
        func count(near shade: ThemeShade, _ scheme: ColorScheme) -> Int {
            let target = Int((scheme == .dark ? shade.dark : shade.light).dropFirst(), radix: 16)!
            return count { value in [16, 8, 0].allSatisfy { abs((value >> $0 & 255) - (target >> $0 & 255)) <= 3 } }
        }
    }

    private let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))

    /// Drawn straight into the bitmap: after several hundred `cgImage`s in one process the CI Macs return empty ones or nil.
    private func draw(_ view: some View, _ scheme: ColorScheme, _ surface: AppSurfaceStyle = .neutral) throws -> Pixels {
        let scale: CGFloat = 2
        var drawn: Pixels?
        ImageRenderer(content: view.environment(model).environment(\.surfaceStyle, surface)
            .environment(\.headerStyle, .subdued).environment(\.colorScheme, scheme)).render(rasterizationScale: scale) { size, render in
            let width = Int((size.width * scale).rounded(.up)), height = Int((size.height * scale).rounded(.up))
            guard let space = CGColorSpace(name: CGColorSpace.sRGB),
                  let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                          space: space, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue),
                  let data = context.data?.assumingMemoryBound(to: UInt8.self) else { return }
            context.scaleBy(x: scale, y: scale)
            render(context)
            drawn = withExtendedLifetime(context) { // `data` belongs to it
                Pixels(width: width, all: stride(from: 0, to: width * height * 4, by: 4).map {
                    Int(data[$0]) << 16 | Int(data[$0 + 1]) << 8 | Int(data[$0 + 2])
                })
            }
        }
        return try XCTUnwrap(drawn)
    }

    private func pendingBooking() throws -> Booking {
        var booking = try XCTUnwrap(model.bookings.first(where: \.isPending))
        booking.categoryName = "Kategorie"
        booking.categoryColorHex = "#C026D3"
        booking.amountCents = 12_345
        booking.documentCount = 1
        booking.tags = [BookingTag(id: 1, name: "Haushalt", colorHex: "#C2410C")]
        model.selectedBookingID = nil
        return booking
    }

    /// Every text of the row below the veil, on both row colours of both styles. The account chip in all colours an
    /// account can have. The same view in a booked row is the control: light colours fail there.
    func testEveryTextOfAPendingRowReachesAA() throws {
        let pending = try pendingBooking()
        var booked = pending
        booked.isPending = false
        var merchant = pending.merchant
        (merchant.isPerson, merchant.known, merchant.svgPath, merchant.sfSymbol, merchant.monogram) = (false, false, "", "", "MM")
        (merchant.domain, merchant.domainCandidates, merchant.domainSource, merchant.colorHex) = ("", [], "", "#F28C28")
        var person = merchant
        person.isPerson = true
        // without its symbol: the strongest contrast is then the label's own
        let badges = accountColorPalette().map { hex in
            ("chip \(hex)", 4.5, AnyView(AccountChip(label: "MMMM", color: .readable(hex: hex), symbol: "")))
        }
        let texts: [(String, Double, AnyView)] = badges + [
            ("name", 4.5, AnyView(BookingRowText("MMMM", prominent: true, onSingleClick: nil))),
            ("purpose", 4.5, AnyView(BookingRowText("MMMM", onSingleClick: nil))),
            ("small text", 4.5, AnyView(Text(verbatim: "MMMM").appFont(.caption).foregroundStyle(RowText.tertiary))),
            ("amount", 4.5, AnyView(AmountLabel(cents: -12_345, badge: false))),
            ("credit", 4.5, AnyView(AmountLabel(cents: 12_345, badge: false))),
            ("credit capsule", 4.5, AnyView(AmountLabel(cents: 12_345).fixedSize())),
            ("category", 4.5, AnyView(BookingCategoryLabel(booking: pending).fixedSize())),
            ("category tag", 4.5, AnyView(BookingCategoryLabel(booking: pending, asTag: true).fixedSize())),
            ("initials", 4.5, AnyView(MerchantSignet(merchant: merchant, size: 60))),
            ("initials of a person", 4.5, AnyView(MerchantSignet(merchant: person, size: 60))),
            ("category symbol", 3, AnyView(MerchantSignet(merchant: merchant, categorySymbol: "percent", size: 60))),
        ]
        var failsWhenBooked = Set<String>()
        for surface in AppSurfaceStyle.allCases {
            for scheme in [ColorScheme.light, .dark] {
                for shade in [Theme.surfaces(surface).row, Theme.surfaces(surface).bookingAlternate] {
                    for (name, minimum, view) in texts {
                        func contrast(_ booking: Booking) throws -> Double {
                            try draw(view.background(shade.color).modifier(PendingRow(booking: booking, ground: shade.color)),
                                     scheme, surface).contrast
                        }
                        let ratio = try contrast(pending)
                        XCTAssertGreaterThanOrEqual(ratio, minimum, "\(name) \(surface) \(scheme) on \(shade)")
                        if try contrast(booked) < minimum { failsWhenBooked.insert(name) }
                    }
                }
            }
        }
        XCTAssertGreaterThan(failsWhenBooked.filter { $0.hasPrefix("chip") }.count, 5, "control: \(failsWhenBooked)")
    }

    /// The veil's rule for all four appearances, "Kontrast erhöhen" included: the ink on a tile, and the uncovered "Vorgemerkt".
    func testVeilLeavesInkAndWordReadableInEveryAppearance() {
        for (index, ink) in Theme.textSpec.variants.enumerated() {
            let dark = index % 2 == 1, increased = index > 1
            let veil = PendingRow.veil(dark: dark, highContrast: increased)
            XCTAssertGreaterThan(veil, 0.25, "the row is clearly dimmed, \(ink.name)")
            for shade in PendingRow.grounds {
                let ground = shade.variants[index].hex
                func seen(_ hex: String) -> String { ReadableColor.mix(hex, ground, veil) }
                let tile = seen(ReadableColor.mix(ground, Theme.neutralTintHex, Theme.neutralTintShare))
                XCTAssertGreaterThanOrEqual(ReadableColor.contrast(seen(ink.hex), tile), increased ? 7 : 4.5, "\(ink.name) \(ground)")
                XCTAssertGreaterThanOrEqual(ReadableColor.contrast(Theme.warningSpec.variants[index].hex, ground), 4.5,
                                            "Vorgemerkt \(ink.name) \(ground)")
            }
        }
    }

    /// The whole row in every density: one plain colour behind it, no colour in it but the amber of "Vorgemerkt",
    /// which keeps its full strength. Booked and selected rows are the controls.
    func testPendingRowHasNoStripesAndNoColourButTheWord() throws {
        let pending = try pendingBooking()
        var refund = pending
        (refund.bookingText, refund.purpose) = ("Amazon-Erstattung", "USB-Kabel – Bestellung 302-1234567-8901234")
        var tag = pending.tags[0]
        tag.colorHex = "#7C3AED"
        var booked = pending
        booked.isPending = false
        for density in BookingDensity.allCases {
            for scheme in [ColorScheme.light, .dark] {
                for surface in AppSurfaceStyle.allCases {
                    for striped in [false, true] {
                        func row(_ booking: Booking) throws -> Pixels {
                            try draw(BookingRow(booking: booking, striped: striped).environment(\.bookingDensity, density)
                                .environment(\.compactBookingWidth, 900).frame(width: 900), scheme, surface)
                        }
                        let context = "\(density) \(scheme) \(surface) striped \(striped)"
                        let drawn = try row(pending)
                        XCTAssertEqual(Set(drawn.all[(2 * drawn.width)..<(3 * drawn.width)]).count, 1, "one colour behind the row, \(context)")
                        XCTAssertEqual(drawn.coloured, 0, context)
                        XCTAssertGreaterThan(drawn.count(near: Theme.warningSpec, scheme), 30, "Vorgemerkt at full strength, \(context)")
                        XCTAssertGreaterThan(try row(booked).coloured, 100, "control: booked, \(context)")
                        if !striped, surface == .neutral {
                            XCTAssertEqual(try row(refund).coloured, 0, "order account, \(context)")
                            let dot = BookingTagMarkers(tags: [tag]).padding().modifier(PendingRow(booking: pending, ground: .clear))
                            XCTAssertEqual(try draw(dot, scheme).coloured, 0, "tag markers of the iPhone, \(context)")
                        }
                        model.selectedBookingID = pending.id
                        let name = try XCTUnwrap(ListSelectionPalette.resolve(AppColorLook(surface: surface, emphasis: .subdued), scheme: scheme,
                                                                              contrast: .standard).primary.hexRGB)
                        XCTAssertGreaterThan(try row(pending).count(near: ThemeShade(light: name, dark: name), scheme), 100,
                                             "a selected row has no veil, \(context)")
                        model.selectedBookingID = nil
                    }
                }
            }
        }
    }

    /// Bitmap logos, sharp and small ones.
    func testLogoOfAPendingRowIsGrey() throws {
        let pending = try pendingBooking()
        var booked = pending
        booked.isPending = false
        var merchant = pending.merchant
        (merchant.isPerson, merchant.svgPath, merchant.domain, merchant.domainCandidates, merchant.domainSource)
            = (false, "", "logo.example", [], "dictionary")
        model.logoProvider = "duckduckgo" // in memory only; the logo comes from the cache
        for pixels in [128, 32] {
            let logo = Image(size: CGSize(width: 32, height: 32)) { $0.fill(Path(CGRect(x: 0, y: 0, width: 32, height: 32)), with: .color(.purple)) }
            model.logoCache["logo.example"] = (logo, pixels)
            func coloured(_ booking: Booking) throws -> Int {
                try draw(MerchantSignet(merchant: merchant).modifier(PendingRow(booking: booking, ground: .white)), .light).coloured
            }
            XCTAssertEqual(try coloured(pending), 0, "\(pixels) px")
            XCTAssertGreaterThan(try coloured(booked), 100, "control: booked, \(pixels) px")
        }
    }

    /// Privacy mode: the veil sits over the smudges and brings no hidden text back; "Vorgemerkt" stays.
    func testVeilShowsNothingOfHiddenTexts() throws {
        var booking = try pendingBooking()
        (booking.merchant.name, booking.purpose, booking.cleanPurpose) = ("Laden Nord", "Zweck Sieben", "Zweck Sieben")
        func row(_ redaction: ReportRedaction) -> some View {
            BookingRow(booking: booking).environment(\.reportRedaction, redaction)
                .environment(\.compactBookingWidth, 900).frame(width: 900)
        }
        func texts(_ redaction: ReportRedaction) throws -> DrawnContent {
            try DrawnContent(row(redaction).environment(model).environment(\.surfaceStyle, .neutral)
                .environment(\.headerStyle, .subdued).environment(\.colorScheme, .light))
        }
        let visible = try texts([]), hidden = try texts(.personal)
        for text in ["Laden Nord", "Zweck Sieben"] {
            XCTAssertTrue(visible.contains(text), "control: \(visible.text)")
            XCTAssertFalse(hidden.contains(text), hidden.text)
        }
        XCTAssertEqual(hidden.occurrences(of: "Vorgemerkt"), 1, hidden.text)
        XCTAssertGreaterThan(try draw(row(.personal), .light).count(near: Theme.warningSpec, .light), 30, "Vorgemerkt keeps its colour")
    }

    private func inWindow(_ view: some View, _ check: (NSView) throws -> Void) rethrows {
        let host = NSHostingView(rootView: view.environment(model))
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: host.fittingSize), styleMask: .borderless,
                              backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        defer { window.close() }
        host.layoutSubtreeIfNeeded()
        try check(host)
    }

    func testVeilLetsClicksThrough() throws {
        let field = TextField("", text: .constant("Name")).frame(width: 200, height: 40)
        inWindow(field.modifier(PendingRow(booking: try pendingBooking(), ground: .white))) { host in
            let hit = host.hitTest(NSPoint(x: 100, y: 20))
            XCTAssertTrue(hit is NSTextField, "\(String(describing: hit))")
        }
    }

    func testVorgemerktIsReadOnce() throws {
        // What assistive programs set in the running app; without it SwiftUI builds no tree. Not stored anywhere.
        func assistive(_ on: NSNumber) {
            NSApplication.shared.perform(NSSelectorFromString("accessibilitySetValue:forAttribute:"), with: on, with: "AXEnhancedUserInterface")
        }
        assistive(true)
        defer { assistive(false) }
        func words(_ element: NSObject) -> [String] {
            ["accessibilityLabel", "accessibilityValue"].compactMap { element.value(forKey: $0) as? String }
                + (element.value(forKey: "accessibilityChildren") as? [NSObject] ?? []).flatMap(words)
        }
        for density in BookingDensity.allCases {
            let row = BookingRow(booking: try pendingBooking()).environment(\.bookingDensity, density)
                .environment(\.compactBookingWidth, 900).frame(width: 900)
            inWindow(row) { host in
                let read = words(host)
                XCTAssertEqual(read.filter { $0 == "Vorgemerkt" }.count, 1, "\(density): \(read)")
            }
        }
    }

    func testPendingWordStaysWholeAndOnlyTheClockYields() {
        let host = NSHostingController(rootView: PendingLabel())
        let word = NSHostingController(rootView: Text("Vorgemerkt").appFont(.caption, weight: .medium).fixedSize())
            .sizeThatFits(in: CGSize(width: 1000, height: 100)).width
        XCTAssertGreaterThan(host.sizeThatFits(in: CGSize(width: 1000, height: 100)).width, word + 8)
        XCTAssertEqual(host.sizeThatFits(in: CGSize(width: 10, height: 100)).width, word, accuracy: 0.5)
    }
}
#endif
