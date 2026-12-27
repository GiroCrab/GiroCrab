import XCTest

/// Buchungszeilen bei Bedienungshilfenschrift auf dem iPhone (#4082).
/// Lauf: `scripts/ui-nav-check.sh iphone LargeTextListTests`.
final class LargeTextListTests: XCTestCase {
    func testPayeeNamesStayReadableAtAccessibilitySizes() throws {
        try XCTSkipIf(isPad, "nur iPhone")
        let app = launchApp(extraArguments: ["--select", "Girokonto", "-compactHeader", "YES",
                                             "-UIPreferredContentSizeCategoryName",
                                             "UICTContentSizeCategoryAccessibilityXL"])
        let name = app.buttons["Tim Hoffmann"].firstMatch
        for _ in 0..<6 where !name.exists { app.swipeUp(velocity: .slow) }
        XCTAssertTrue(name.exists, "Empfängername fehlt")
        XCTAssertGreaterThan(name.frame.width, app.windows.firstMatch.frame.width / 3)
    }
}
