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

    func testBudgetTitleDoesNotBreakIntoLetters() throws {
        try XCTSkipIf(isPad, "nur iPhone")
        let app = launchApp(extraArguments: ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryXXXL",
                                             "-budgetsCollapsed", "YES"])
        let analysis = app.descendants(matching: .any).matching(NSPredicate(format: "label == 'Cashflow-Analyse'")).firstMatch
        for _ in 0..<6 where !analysis.waitForExistence(timeout: 4) || !analysis.isHittable { app.swipeUp(velocity: .slow) }
        analysis.tap()
        let title = app.buttons["„Monatsbudgets“ ausklappen"].firstMatch
        XCTAssertTrue(title.waitForExistence(timeout: 10))
        let amounts = app.staticTexts.matching(NSPredicate(format: "label CONTAINS '€ / '")).firstMatch
        XCTAssertTrue(amounts.waitForExistence(timeout: 10), "erst die Beträge machen es eng")
        XCTAssertGreaterThan(title.frame.width, title.frame.height * 2, "der Titel steht nicht in einer Zeile")
        attachNavigationScreenshot("cashflow-large-text")
    }
}
