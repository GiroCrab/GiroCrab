import XCTest
@testable import GiroCrabUI

final class InspectorWidthTests: XCTestCase {
    func testDraggingLeftWidensAndRightNarrows() {
        XCTAssertEqual(InspectorWidth.dragged(from: 320, translation: -20, textScale: 1), 340)
        XCTAssertEqual(InspectorWidth.dragged(from: 320, translation: 20, textScale: 1), 300)
    }

    func testWidthIsClamped() {
        XCTAssertEqual(InspectorWidth.dragged(from: 320, translation: -500, textScale: 1), InspectorWidth.maximum)
        XCTAssertEqual(InspectorWidth.dragged(from: 320, translation: 500, textScale: 1), InspectorWidth.minimum)
    }

    /// The column is drawn `width * textScale` wide, so the edge follows the pointer 1:1 (#828).
    func testEdgeFollowsPointerAtLargerTextSize() {
        for scale: CGFloat in [1, 1.15, 1.3] {
            let start: CGFloat = 300
            let width = InspectorWidth.dragged(from: start, translation: -23, textScale: scale)
            XCTAssertEqual(width * scale - start * scale, 23, accuracy: 0.0001)
        }
    }

    func testSameTranslationGivesSameWidth() {
        // Drag state is keyed on the start width, not the current one: no feedback per event.
        let first = InspectorWidth.dragged(from: 320, translation: -30, textScale: 1.15)
        let again = InspectorWidth.dragged(from: 320, translation: -30, textScale: 1.15)
        XCTAssertEqual(first, again)
    }
}

final class SplitDragGateTests: XCTestCase {
    func testMouseDragFreezesColumnAtItsWidthBeforeTheFirstStep() {
        var gate = SplitDragGate()
        gate.resizeStep(liveWidth: 900, mouseDown: true, windowResizing: false)
        gate.resizeStep(liveWidth: 850, mouseDown: true, windowResizing: false) // later steps do not move it
        XCTAssertEqual(gate.frozenWidth, 900)
    }

    func testReleaseEndsTheFreezeInTheTimerAndInTheNextStep() {
        var gate = SplitDragGate()
        gate.resizeStep(liveWidth: 900, mouseDown: true, windowResizing: false)
        gate.poll(mouseDown: true)
        XCTAssertEqual(gate.frozenWidth, 900)
        gate.poll(mouseDown: false)
        XCTAssertNil(gate.frozenWidth)
        gate.resizeStep(liveWidth: 900, mouseDown: true, windowResizing: false)
        gate.resizeStep(liveWidth: 800, mouseDown: false, windowResizing: false) // final step after release
        XCTAssertNil(gate.frozenWidth)
    }

    func testWindowResizeAndToggleAreNeverFrozen() {
        var gate = SplitDragGate()
        gate.resizeStep(liveWidth: 900, mouseDown: true, windowResizing: true) // window edge dragged
        XCTAssertNil(gate.frozenWidth)
        gate.resizeStep(liveWidth: 900, mouseDown: false, windowResizing: false) // sidebar toggle animation
        XCTAssertNil(gate.frozenWidth)
    }
}

final class InspectorMarkerTests: XCTestCase {
    func testMarkerMovesRightWhenInspectorGetsNarrower() {
        XCTAssertEqual(InspectorWidth.markerOffset(current: 320, preview: 300, textScale: 1), 20)
        XCTAssertEqual(InspectorWidth.markerOffset(current: 320, preview: 350, textScale: 1.3), -39, accuracy: 0.0001)
        XCTAssertEqual(InspectorWidth.markerOffset(current: 320, preview: 320, textScale: 1), 0)
    }
}
