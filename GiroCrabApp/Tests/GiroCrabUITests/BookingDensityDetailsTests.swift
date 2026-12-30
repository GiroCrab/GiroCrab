import XCTest
#if os(macOS)
import AppKit
import SwiftUI
#endif
@testable import GiroCrabUI

/// Inline details of the selected booking per list density (#1748).
final class BookingDensityDetailsTests: XCTestCase {
    func testStandardKeepsSelectedRowAtTwoLines() {
        // the inspector shows the details of the selected booking
        XCTAssertFalse(BookingDensity.standard.showsDetails(isActive: true))
    }

    func testStandardKeepsUnselectedRowsCollapsed() {
        XCTAssertFalse(BookingDensity.standard.showsDetails(isActive: false))
    }

    func testCompactBehaviourUnchanged() {
        XCTAssertTrue(BookingDensity.compact.showsDetails(isActive: true))
        XCTAssertFalse(BookingDensity.compact.showsDetails(isActive: false))
    }

    func testSpaciousAlwaysShowsDetails() {
        XCTAssertTrue(BookingDensity.spacious.showsDetails(isActive: true))
        XCTAssertTrue(BookingDensity.spacious.showsDetails(isActive: false))
    }

    func testStandardRowTurnsSpaciousOnlyWhenActiveAndInspectorHidden() {
        XCTAssertEqual(BookingDensity.standard.rowDensity(isActive: true, inspectorShown: false, detailOnSelection: true), .spacious)
        XCTAssertEqual(BookingDensity.standard.rowDensity(isActive: false, inspectorShown: false, detailOnSelection: true), .standard)
        XCTAssertEqual(BookingDensity.standard.rowDensity(isActive: true, inspectorShown: true, detailOnSelection: true), .standard)
    }

    func testStandardRowStaysWhenSettingIsOff() {
        XCTAssertEqual(BookingDensity.standard.rowDensity(isActive: true, inspectorShown: false, detailOnSelection: false), .standard)
    }

    func testOtherDensitiesIgnoreHiddenInspector() {
        XCTAssertEqual(BookingDensity.compact.rowDensity(isActive: true, inspectorShown: false, detailOnSelection: true), .compact)
        XCTAssertEqual(BookingDensity.spacious.rowDensity(isActive: false, inspectorShown: false, detailOnSelection: true), .spacious)
    }

    func testClickInStandardDoesNotPinRowToTop() {
        // A click expands the row in place instead of scrolling the list (#993).
        XCTAssertNil(SelectionScrollAnchor.anchor(density: .standard, byKeyboard: false))
    }

    #if os(macOS)
    @MainActor
    func testDetailColumnsAlignOnlyWhenEveryFieldStillFits() {
        let flow = BookingDetailFlow(horizontalSpacing: 10, verticalSpacing: 4)
        func layout(_ widths: [CGFloat], width: CGFloat) -> BookingDetailFlow.Arrangement {
            let sizes = widths.map { CGSize(width: $0, height: 15) }
            return flow.arrangement(width: width, ideal: sizes, lineAdvance: 15, sampleHeight: 30) { index, _ in sizes[index] }
        }
        let aligned = layout([80, 30, 50, 30], width: 140)
        XCTAssertEqual(aligned.frames.map(\.minX), [0, 90, 0, 90])
        XCTAssertEqual(aligned.lines, 2)

        // Moving the second field would push the third field off its row.
        let tooNarrow = layout([80, 30, 50, 20, 40], width: 140)
        XCTAssertEqual(tooNarrow.frames.map(\.minX), [0, 90, 0, 60, 90])
        XCTAssertEqual(tooNarrow.lines, 2)

        // A later pair can still align when the preceding pair does not fit.
        let laterPair = layout([100, 20, 50, 20, 20, 70, 30], width: 140)
        XCTAssertEqual(laterPair.frames.map(\.minX), [0, 110, 0, 80, 110, 0, 80])
        XCTAssertEqual(laterPair.lines, 3)
    }

    @MainActor
    func testCompactDetailsOnlyMoveForFourLinesAndAnActualSaving() {
        let cases: [([CGFloat], Int, Int)] = [
            ([60, 60, 95], 3, 2),
            ([35, 35, 60, 95], 3, 2), // Four fields but only three rows under the merchant.
            ([95, 95, 95, 95], 4, 4),
            ([60, 60, 95, 95], 4, 3),
            ([60, 60, 95, 60, 60, 95], 6, 4)
        ]
        for size in AppTextSize.allCases {
            let scale = size.scale
            let date = CompactBookingColumns.dateInset(scale: scale)
            let merchant = CompactBookingColumns.textInset(scale: scale)
            XCTAssertEqual(date, 20 * scale + 8, accuracy: 0.01)
            let indent = merchant - date
            let unit = indent / 60
            for (widths, normal, wide) in cases {
                let fields = widths.map { CGSize(width: $0 * unit, height: 15 * scale) }
                func layout(_ width: CGFloat, hasPurpose: Bool = true) -> BookingDetailFlow.Arrangement {
                    let flow = BookingDetailFlow(horizontalSpacing: 10 * unit, verticalSpacing: 4 * scale,
                                                 merchantIndent: indent, hasPurpose: hasPurpose)
                    return flow.arrangement(width: width * unit, ideal: fields, lineAdvance: 15 * scale,
                                            sampleHeight: 30 * scale) { index, _ in
                        XCTFail("Each field fits on its own")
                        return fields[index]
                    }
                }
                let moves = normal >= 4 && wide < normal
                let result = layout(160)
                XCTAssertEqual(result.lines, moves ? wide : normal)
                XCTAssertEqual(result.frames.first?.minX, moves ? 0 : indent)
                XCTAssertEqual(result.frames.first?.minY, moves ? 4 * scale : 0)
                XCTAssertTrue(result.frames.allSatisfy { $0.maxX <= result.size.width })
                let withoutPurpose = layout(160, hasPurpose: false)
                let gap = moves ? 4 * scale : 0
                XCTAssertEqual(withoutPurpose.frames.count, fields.count)
                for (field, original) in zip(withoutPurpose.frames, result.frames) {
                    XCTAssertEqual(field.minX, original.minX)
                    XCTAssertEqual(field.minY, original.minY - gap, accuracy: 0.01)
                }
                XCTAssertEqual(withoutPurpose.size.height, result.size.height - gap, accuracy: 0.01)
                XCTAssertEqual(layout(600).frames.first?.minX, indent)
                XCTAssertEqual(layout(160).frames, result.frames)
            }
        }
    }

    @MainActor
    func testWrapWithinOneFieldSuppliesFourthLineAtEveryTextSize() {
        for size in AppTextSize.allCases {
            let scale = size.scale
            let text = Text(verbatim: "Musterkonto Musterkonto")
                .appFont(.callout).fixedSize(horizontal: false, vertical: true)
            let ideal = NSHostingView(rootView: text.environment(\.textScale, scale)).fittingSize
            let width = ideal.width + 4
            let narrow = width * 0.65
            let gap = 4 * scale
            let view = BookingDetailFlow(horizontalSpacing: 20 * scale, verticalSpacing: gap,
                                         merchantIndent: width - narrow, hasPurpose: true) {
                BookingDetailFlow.lineSample
                text
                Color.clear.frame(width: narrow, height: ideal.height)
                Color.clear.frame(width: narrow, height: ideal.height)
            }.frame(width: width).environment(\.textScale, scale)
            // Three single-line rows, two gaps and the extra space after the purpose.
            XCTAssertEqual(NSHostingView(rootView: view).fittingSize.height, 3 * ideal.height + 3 * gap, accuracy: 1)
        }
    }

    @MainActor
    func testIBANUsesRemainingRowWidthBeforeWrapping() {
        let iban = Text("IBAN Gegenkonto: DE24 4306 0967 4011 2233 44")
            .appFont(.callout)
            .fixedSize(horizontal: false, vertical: true)
        let ideal = NSHostingView(rootView: iban).fittingSize
        func height(at width: CGFloat) -> CGFloat {
            NSHostingView(rootView: BookingDetailFlow(horizontalSpacing: 20, verticalSpacing: 4) {
                Color.clear.frame(width: 92, height: ideal.height)
                iban
            }.frame(width: width)).fittingSize.height
        }
        XCTAssertEqual(height(at: ideal.width + 113), ideal.height, accuracy: 1)
        XCTAssertEqual(height(at: ideal.width + 1), 2 * ideal.height + 4, accuracy: 1)
        XCTAssertGreaterThan(height(at: ideal.width / 2), 2 * ideal.height + 4)
    }
    #endif
}
