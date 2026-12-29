import XCTest

/// Buchungszeilen bei Bedienungshilfenschrift auf dem iPhone (#4082).
/// Lauf: `scripts/ui-nav-check.sh iphone LargeTextListTests`.
final class LargeTextListTests: XCTestCase {
    func testPayeeNamesStayReadableAtAccessibilitySizes() throws {
        try XCTSkipIf(isPad, "nur iPhone")
        let app = launchApp(extraArguments: ["--select", "Girokonto", "-compactHeader", "YES",
                                             "-UIPreferredContentSizeCategoryName",
                                             "UICTContentSizeCategoryAccessibilityXL"])
        func frame(of payee: String) -> CGRect {
            let name = app.buttons[payee].firstMatch
            // mit Wartezeit: direkt nach dem Start ist die Liste auf einem langsamen Rechner noch leer
            for _ in 0..<6 where !name.waitForExistence(timeout: 3) { app.swipeUp(velocity: .slow) }
            XCTAssertTrue(name.exists, "Empfängername „\(payee)“ fehlt")
            return name.frame
        }
        let long = frame(of: "Bäckerei Konditorei König")
        let short = frame(of: "Tim Hoffmann")
        XCTAssertGreaterThan(short.width, app.windows.firstMatch.frame.width / 3)
        XCTAssertGreaterThan(long.height, short.height * 1.5, "Langer Name bricht nicht um")
    }
}
