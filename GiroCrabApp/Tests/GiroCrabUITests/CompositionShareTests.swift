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

    private func card(_ all: [DepotSlice], filter: Set<String>?, display: CompositionDisplay, width: CGFloat = 700) throws -> DrawnContent {
        let key = "test.composition.\(display.rawValue)", suite = testDefaultsSuite("composition")
        let store = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { store.removePersistentDomain(forName: suite) }
        store.set(display.rawValue, forKey: key)
        return try DrawnContent(SliceCompositionCard(slices: all, currency: "EUR", filter: .constant(filter), expandedKey: "test.expanded", displayKey: key,
                                                     grouping: { _ in EmptyView() }, footer: { EmptyView() })
            .defaultAppStorage(store).frame(width: width))
    }

    /// Choosing a slice moves nothing, also where the button has only room for its symbol.
    func testASelectionKeepsTheSizeOfTheCard() throws {
        let all = slices(12), clear = String(localized: "Filter aufheben")
        for display in CompositionDisplay.allCases {
            for width in [700, 250] as [CGFloat] {
                let plain = try card(all, filter: nil, display: display, width: width)
                let chosen = try card(all, filter: all[0].memberKeys, display: display, width: width)
                XCTAssertEqual(plain.size.height, chosen.size.height, accuracy: 0.5, "\(display) \(width)")
                guard display != .tiles else { continue } // the PDF gives no text of the title line there
                XCTAssertTrue(width < 700 || plain.text.contains(String(localized: "Zusammensetzung")), plain.text)
                XCTAssertFalse(plain.text.contains(clear))
                XCTAssertEqual(chosen.text.contains(clear), width == 700, "\(display) \(width): \(chosen.text)")
            }
        }
    }

    func testAFilterOfAnotherViewIsNotOffered() throws {
        let gone = try card(slices(5), filter: ["elsewhere"], display: .ring)
        let set = try card(slices(5), filter: ["k0"], display: .ring), clear = String(localized: "Filter aufheben")
        XCTAssertTrue(set.text.contains(clear))
        XCTAssertFalse(gone.text.contains(clear))
        XCTAssertTrue(gone.text.contains("Position 4"))
    }

    func testTheAmountsStandNearTheNames() throws {
        let wide = try card(slices(5), filter: nil, display: .ring, width: 1200)
        let name = try wide.frame(of: "Position 0"), amount = try wide.frame(of: Money.format(100_000, currency: "EUR"))
        XCTAssertGreaterThan(amount.minX, name.maxX)
        XCTAssertLessThan(amount.minX - name.maxX, 80)
    }

    /// The button is there exactly where something folds, unfolded or not, and never in the shared picture.
    func testTheRestFoldsOnlyWhereThereIsOne() throws {
        let open = String(localized: "Weitere aufklappen"), close = String(localized: "Weitere zusammenfassen")
        func text(_ display: CompositionDisplay, _ n: Int, foldsRing: Bool = true, showAll: Bool, shared: Bool = false) throws -> String {
            try DrawnContent(CompositionDrawing(display: display, all: slices(n), total: 1_000_000, currency: "EUR", foldsRing: foldsRing, showAll: showAll,
                                                toggleAll: shared ? nil : {}).frame(width: 700)).text
        }
        XCTAssertTrue(try text(.ring, 10, showAll: false).contains(open))
        XCTAssertTrue(try text(.ring, 10, showAll: true).contains(close))
        XCTAssertFalse(try text(.bars, 10, showAll: true).contains(close), "all ten are listed anyway")
        XCTAssertFalse(try text(.ring, 10, foldsRing: false, showAll: true).contains(close), "classes never fold")
        XCTAssertFalse(try text(.ring, 10, showAll: false, shared: true).contains(open))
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
