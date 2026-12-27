import XCTest

/// Saldodiagramm bei größter Schrift auf dem iPhone (#4090).
/// Lauf: `scripts/ui-nav-check.sh iphone LargeTextChartTests`.
final class LargeTextChartTests: XCTestCase {
    func testBarChartHeaderStaysOnScreenAndNamesItsPeriod() throws {
        try XCTSkipIf(isPad, "nur iPhone")
        let app = launchApp(extraArguments: ["--select", "Girokonto", "-chart.balanceStyle", "bars",
                                             "-UIPreferredContentSizeCategoryName",
                                             "UICTContentSizeCategoryAccessibilityXXXL"])
        let width = app.windows.firstMatch.frame.width
        let menu = app.buttons["Balken je"].firstMatch
        XCTAssertTrue(menu.waitForExistence(timeout: 10))
        XCTAssertLessThanOrEqual(menu.frame.maxX, width)
        let years = app.staticTexts.matching(NSPredicate(format: "label MATCHES '20[0-9]{2}'"))
        XCTAssertTrue(years.element(boundBy: 1).waitForExistence(timeout: 10),
                      "erstes und letztes Jahr fehlen unter dem Diagramm")
    }
}
