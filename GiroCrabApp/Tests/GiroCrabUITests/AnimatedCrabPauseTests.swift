import XCTest
@testable import GiroCrabUI

final class AnimatedCrabPauseTests: XCTestCase {
    func testRunsOnlyWhileWindowIsActiveAndMotionAllowed() {
        XCTAssertFalse(AnimatedCrabLogoView.isAnimationPaused(reduceMotion: false, windowActive: true))
    }

    func testPausesWhenWindowIsInactive() {
        XCTAssertTrue(AnimatedCrabLogoView.isAnimationPaused(reduceMotion: false, windowActive: false))
    }

    func testPausesWithReduceMotionEvenWhenActive() {
        XCTAssertTrue(AnimatedCrabLogoView.isAnimationPaused(reduceMotion: true, windowActive: true))
        XCTAssertTrue(AnimatedCrabLogoView.isAnimationPaused(reduceMotion: true, windowActive: false))
    }

    func testFrameIntervalCapsRateAt30Fps() {
        XCTAssertEqual(AnimatedCrabLogoView.frameInterval, 1.0 / 30.0, accuracy: 0.0001)
    }
}
