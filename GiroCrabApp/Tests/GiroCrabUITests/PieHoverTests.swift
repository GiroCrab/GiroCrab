import XCTest
import SwiftUI
@testable import GiroCrabUI

final class PieHoverTests: XCTestCase {
    private let size = CGSize(width: 200, height: 200)

    private func hit(_ x: Double, _ y: Double, hole: Double = 0.5, _ parts: [(String, Int64)] = [("a", 750), ("minus", -200), ("zero", 0), ("b", 250)]) -> String? {
        let arcs = PieRing.Arc.arcs(parts.map { .init(id: $0.0, cents: $0.1, color: .red) }, hole: hole)
        return PieRing.Arc.at(CGPoint(x: x, y: y), in: size, arcs)?.id
    }

    func testSlicesFollowTheAngleClockwiseFromTwelveOClock() {
        XCTAssertEqual(hit(150, 20), "a")    // top right: 0–90°
        XCTAssertEqual(hit(180, 100), "a")   // three o'clock: 90°
        XCTAssertEqual(hit(100, 190), "a")   // six o'clock: 180°, still within the first 75 %
        XCTAssertEqual(hit(20, 100), "b")    // nine o'clock: 270°
        XCTAssertEqual(hit(60, 20), "b")     // top left: 315°
    }

    func testHoleAndOutsideAreNoSlice() {
        XCTAssertNil(hit(100, 100))          // centre
        XCTAssertNil(hit(100, 70))           // inside the hole (30 < 50)
        XCTAssertNil(hit(5, 5))              // corner, outside the ring
        XCTAssertNotNil(hit(100, 80, hole: 0))
        XCTAssertNil(hit(150, 20, []), "nothing to share")
        XCTAssertNil(PieRing.Arc.at(CGPoint(x: 1, y: 1), in: .zero, []))
    }

    /// Everywhere on the ring lies a slice, also a hair before twelve o'clock, where the angle rounds to a full turn.
    func testTheRingHasNoHoles() {
        let parts = (0..<7).map { ("\($0)", Int64(1 + $0 * 13)) }
        for step in 0..<3600 {
            let angle = Double(step) / 3600 * 2 * .pi
            XCTAssertNotNil(hit(100 + 80 * sin(angle), 100 - 80 * cos(angle), parts), "\(step)")
        }
        XCTAssertEqual(hit(100.0.nextDown, 20, parts), "6")
    }

    /// iPhone and iPad: a slice opens what its legend entry opens; the others show their card, a second tap puts it away.
    @MainActor func testATapOpensTheSliceOrShowsItsCard() {
        var opened: [String] = [], hovered: String?, spot: HoverCardSpot?
        let pie = HeaderPieChart(slices: [], emptyText: "") { opened.append($0) }
        let ring = { (tap: ((String) -> Bool)?) in
            PieRing(slices: [], hovered: Binding { hovered } set: { hovered = $0 }, spot: Binding { spot } set: { spot = $0 }, tap: tap, cardOnTap: true)
        }
        ring(pie.open).tapped("7", at: .zero)
        XCTAssertEqual(opened, ["7"])
        XCTAssertNil(spot)
        for id in ["rest", "own"] {
            ring(pie.open).tapped(id, at: CGPoint(x: 3, y: 4))
            XCTAssertEqual(hovered, id)
            XCTAssertEqual(spot, HoverCardSpot(id: id, point: CGPoint(x: 3, y: 4)))
            ring(pie.open).tapped(id, at: .zero)
            XCTAssertNil(spot)
        }
        ring(nil).tapped("income", at: .zero)
        XCTAssertEqual(hovered, "income")
        ring(nil).tapped("income", at: .zero, underPointer: true)
        XCTAssertEqual(hovered, "income", "a trackpad on the iPad opens the card before the click")
        ring(nil).tapped(nil, at: .zero)
        XCTAssertNil(hovered, "the hole")
        XCTAssertEqual(opened, ["7"])
    }

    /// The gaps are cut out of the ring; a single slice has none.
    @MainActor func testTheRingIsDrawnWithoutAGapInASingleSlice() throws {
        let ring = { (parts: [Int64]) in
            PieRing(slices: parts.enumerated().map { .init(id: "\($0)", cents: $1, color: .red) }, hovered: .constant(nil), spot: .constant(nil))
                .frame(width: 101, height: 101) // odd: the gap lies in whole pixels
        }
        XCTAssertTrue(try drawsColor(ring([1, 1])))
        XCTAssertFalse(try drawsColor(ring([])))
        // the strip at twelve o'clock, where the first slice begins
        let top = { (parts: [Int64]) in ring(parts).frame(width: 1, height: 10, alignment: .top).clipped() }
        XCTAssertTrue(try drawsColor(top([1])))
        XCTAssertFalse(try drawsColor(top([1, 1])))
    }

    /// A long name wraps and the card grows with it; it used to cut off the share below.
    @MainActor func testTheCardOfALongNameShowsEverything() throws {
        let card = { (name: String) in try DrawnContent(PieDetailCard(label: name, cents: 1_459_500, total: 2_287_500).fixedSize()) }
        let short = try card("World"), long = try card("Emerging Markets World UCITS ETF USD (Acc)")
        XCTAssertLessThan(long.size.width, 210)
        XCTAssertGreaterThan(long.size.height, short.size.height + 10)
        for text in ["(Acc)", Money.format(1_459_500), PieValueMode.shareText(1_459_500, of: 2_287_500)] {
            XCTAssertTrue(long.contains(text), "\(text): \(long.text)")
        }
    }

    /// The size of a slice gives its share away. The legend keeps its colours, so only the ring's place is looked at.
    @MainActor func testTheHeaderPieHidesItsRingWithTheAmounts() throws {
        let slices = [WealthSlice(id: "1", label: "Rent", cents: 900, color: .red), WealthSlice(id: "2", label: "Energy", cents: 100, color: .blue)]
        let ring = HeaderPieChart(slices: slices, emptyText: "").frame(width: 400, height: 100)
            .frame(width: 100, alignment: .leading).clipped()
        XCTAssertTrue(try drawsColor(ring))
        XCTAssertFalse(try drawsColor(ring.environment(\.reportRedaction, .amounts)))
    }

    func testShareTextNeedsAPositiveTotal() {
        XCTAssertEqual(PieValueMode.shareText(1, of: 0), "–")
        XCTAssertEqual(PieValueMode.shareText(250, of: 1000), DepotFormat.percent(25, digits: 1))
    }

    func testBothModesHaveATitle() {
        XCTAssertEqual(PieValueMode.allCases.count, 2)
        XCTAssertTrue(PieValueMode.allCases.allSatisfy { !$0.title.isEmpty })
        XCTAssertEqual(PieValueMode(rawValue: "share"), .share)
    }

    func testHeaderPieFoldPreservesPersonalFlagOnlyOnNamedAccountSlices() {
        let parts = [
            HeaderPieSlices.Part(id: "1", label: "Girokonto Max", cents: 600, personal: true),
            HeaderPieSlices.Part(id: "2", label: "Tagesgeld", cents: 300, personal: true),
            HeaderPieSlices.Part(id: "3", label: "Sparkonto", cents: 100, personal: true),
        ]
        let folded = HeaderPieSlices.fold(parts, limit: 2)
        XCTAssertEqual(folded.map(\.id), ["1", "rest"])
        XCTAssertTrue(folded[0].personal)
        XCTAssertFalse(folded[1].personal, "aggregated Sonstige label is not personal")
        XCTAssertFalse(HeaderPieSlices.Part(id: "cat", label: "Miete", cents: 500).personal)
    }

    func testCompositionLegendMarkerOpacityPreservesRealSelectionDuringHover() {
        XCTAssertEqual(CompositionLegend.textOpacity(id: "c", selected: "a", hovered: nil), 1, "a selection leaves every text readable")
        XCTAssertEqual(CompositionLegend.textOpacity(id: "c", selected: "a", hovered: "b"), 0.5)
        XCTAssertEqual(CompositionLegend.textOpacity(id: "a", selected: "a", hovered: "b"), 1)
        XCTAssertEqual(CompositionLegend.textOpacity(id: "b", selected: nil, hovered: "b"), 1)
        XCTAssertEqual(CompositionLegend.markerOpacity(id: "a", selected: "a", hovered: "b"), 1.0)
        XCTAssertEqual(CompositionLegend.markerOpacity(id: "b", selected: "a", hovered: "b"), 0.75)
        XCTAssertEqual(CompositionLegend.markerOpacity(id: "c", selected: "a", hovered: "b"), 0.35)
        XCTAssertEqual(CompositionLegend.markerOpacity(id: "b", selected: nil, hovered: "b"), 1.0)
        XCTAssertEqual(CompositionLegend.markerOpacity(id: "a", selected: nil, hovered: "b"), 0.5)
    }
}
