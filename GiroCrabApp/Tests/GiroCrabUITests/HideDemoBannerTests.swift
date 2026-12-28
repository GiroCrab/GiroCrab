import XCTest
@testable import GiroCrabUI

/// `--hide-demo-banner`: demo banner off in an interactive start, always off for screenshots.
final class HideDemoBannerTests: XCTestCase {
    func testBannerIsShownByDefault() {
        XCTAssertFalse(LaunchOptions(arguments: ["--demo-seed"], environment: [:]).hidesDemoBanner)
    }

    func testArgumentAndEnvironmentHideTheBanner() {
        XCTAssertTrue(LaunchOptions(arguments: ["--demo-seed", "--hide-demo-banner"], environment: [:]).hidesDemoBanner)
        XCTAssertTrue(LaunchOptions(arguments: ["--demo-seed"], environment: ["GIROCRAB_HIDE_DEMO_BANNER": "1"]).hidesDemoBanner)
    }

    func testScreenshotHidesTheBanner() {
        XCTAssertTrue(LaunchOptions(arguments: ["--screenshot", "/tmp/x.png"], environment: [:]).hidesDemoBanner)
    }
}
