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

    func testResumeContinuesInPoseOfPauseStart() {
        // pause at a claw maximum, resume 1.2 s later (the wave period is 2.4 s)
        let pauseStart = Date(timeIntervalSinceReferenceDate: 0.6)
        let resume = pauseStart.addingTimeInterval(1.2)
        let before = AnimatedCrabLogoView.idleWave(at: pauseStart)
        let wallClock = AnimatedCrabLogoView.idleWave(at: resume)
        let resumed = AnimatedCrabLogoView.idleWave(
            at: AnimatedCrabLogoView.clockDate(resume, pausedTotal: 1.2)
        )
        XCTAssertEqual(resumed.claw, before.claw, accuracy: 0.0001)
        XCTAssertEqual(resumed.card, before.card, accuracy: 0.0001)
        XCTAssertGreaterThan(abs(wallClock.claw - before.claw), 5)
    }
}
