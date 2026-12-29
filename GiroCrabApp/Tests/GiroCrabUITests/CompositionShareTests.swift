import XCTest
import SwiftUI
@testable import GiroCrabUI

@MainActor
final class CompositionShareTests: XCTestCase {
    private func slices(_ n: Int, color: Color = .blue) -> [DepotSlice] {
        (0..<n).map { i in
            DepotSlice(id: "k\(i)", label: "Position \(i)", cents: Int64(100_000 - i * 1_000), count: 1,
                       color: color, unclassified: false, memberKeys: ["k\(i)"])
        }
    }

    func testShowAllUnfoldsTheRestSlice() {
        let all = slices(32)
        let folded = CompositionDrawing.ringSlices(all, foldsRing: true, showAll: false)
        XCTAssertEqual(folded.count, DepotComposition.maxPositionSlices + 1)
        XCTAssertTrue(folded.last?.isRest == true)
        XCTAssertEqual(CompositionDrawing.ringSlices(all, foldsRing: true, showAll: true).count, 32)
        // classes never fold
        XCTAssertEqual(CompositionDrawing.ringSlices(all, foldsRing: false, showAll: false).count, 32)
        XCTAssertEqual(CompositionDrawing.tileSlices(all, showAll: true).count, 32)
    }

    func testOnlyAFoldingDisplayOffersShowAll() {
        XCTAssertTrue(CompositionDrawing.isFolded(.ring, all: slices(32), foldsRing: true))
        XCTAssertFalse(CompositionDrawing.isFolded(.ring, all: slices(32), foldsRing: false))
        XCTAssertFalse(CompositionDrawing.isFolded(.ring, all: slices(5), foldsRing: true))
        XCTAssertTrue(CompositionDrawing.isFolded(.bars, all: slices(32), foldsRing: true))
        XCTAssertFalse(CompositionDrawing.isFolded(.tiles, all: slices(8), foldsRing: true))
    }

    func testTheSharedPictureIsAPNG() throws {
        let all = slices(32)
        let total = all.reduce(Int64(0)) { $0 + $1.cents }
        for display in CompositionDisplay.allCases {
            let drawing = CompositionDrawing(display: display, all: all, total: total, currency: "EUR", showAll: true)
            let data = try XCTUnwrap(CompositionSnapshot.png(of: drawing, scheme: .light, textScale: 1, redaction: []),
                                     "\(display) was not drawn")
            XCTAssertEqual(Array(data.prefix(4)), [0x89, 0x50, 0x4E, 0x47], "\(display) is no PNG")
            XCTAssertGreaterThan(data.count, 1_000)
        }
    }

    /// The size of a segment, bar or tile tells the share as well as the figure beside it.
    func testHiddenAmountsHideTheDrawingsToo() throws {
        let all = slices(4, color: MarkerColor.red), total = all.reduce(Int64(0)) { $0 + $1.cents }
        for display in CompositionDisplay.allCases {
            let drawing = CompositionDrawing(display: display, all: all, total: total, currency: "EUR", showAll: true)
                .frame(width: 700, alignment: .leading)
            for (redaction, shown) in [(ReportRedaction(), true), (.amounts, false), (.personal, false)] {
                var image = try XCTUnwrap(ImageRenderer(content: drawing.environment(\.reportRedaction, redaction)).cgImage)
                // beside the ring stands the legend, whose dots keep their colour
                if display == .ring { image = try XCTUnwrap(image.cropping(to: CGRect(x: 0, y: 0, width: 168, height: image.height))) }
                XCTAssertEqual(try drawsColor(in: image, .markerRed), shown, "\(display) \(redaction)")
            }
        }
    }

    func testTheTooltipKeepsWhatIsHiddenToItself() throws {
        let named = try XCTUnwrap(slices(1).first)
        var account = named
        account.personal = true
        func tooltip(_ s: DepotSlice, _ redaction: ReportRedaction) -> String {
            detailText(s, total: 200_000, currency: "EUR", redaction: redaction)
        }
        XCTAssertEqual(tooltip(named, []), "Position 0 · \(Money.format(100_000, currency: "EUR")) · \(DepotFormat.percent(50, digits: 1))")
        XCTAssertEqual(tooltip(named, .amounts), "Position 0 · \(ReportRedaction.placeholder)")
        XCTAssertEqual(tooltip(named, [.amounts, .labels]), "\(ReportRedaction.placeholder) · \(ReportRedaction.placeholder)")
        XCTAssertEqual(tooltip(account, .amounts), "Position 0 · \(ReportRedaction.placeholder)")
        XCTAssertEqual(tooltip(account, .personal), "\(ReportRedaction.placeholder) · \(ReportRedaction.placeholder)")
    }
}
