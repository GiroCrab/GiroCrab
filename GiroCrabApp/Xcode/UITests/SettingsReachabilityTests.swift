import XCTest

/// iOS/iPadOS: Einstellungen und Privatmodus (#2094) müssen im ⋯-Menü jeder Hauptansicht und der Seitenleiste
/// stehen, nicht nur in der Buchungsliste. Start, Ansichtswahl und Seitenleiste: `NavigationSupport.swift`.
final class SettingsReachabilityTests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    func testBookingList() { assertMenuReachable(view: "alle") }
    func testWealth() { assertMenuReachable(view: "vermoegen") }
    func testDocuments() { assertMenuReachable(view: "belege") }
    func testPlanned() { assertMenuReachable(view: "geplant") }
    func testDirectDebits() { assertMenuReachable(view: "lastschriften") }
    func testSubscriptions() { assertMenuReachable(view: "abos") }

    /// iPhone: die Wurzelansicht, zu der „Zurück“ führt. iPad: die Seitenleiste als Overlay über dem Detail.
    func testSidebar() {
        let app = launchApp(view: "alle")
        showSidebar(in: app)
        // nur die Navigationsleiste der Seitenleiste („GiroCrab“): als Overlay liegt die Buchungsliste noch dahinter
        assertMenuOffersSettings(in: app, bar: app.navigationBars["GiroCrab"], where: "Seitenleiste")
    }

    private func assertMenuReachable(view: String, file: StaticString = #filePath, line: UInt = #line) {
        let app = launchApp(view: view, file: file, line: line)
        assertMenuOffersSettings(in: app, where: "Ansicht „\(view)“", file: file, line: line)
    }

    /// Öffnet ⋯ („Mehr“), erwartet „Privatmodus“, tippt „Einstellungen“ und erwartet das Blatt.
    private func assertMenuOffersSettings(in app: XCUIApplication, bar: XCUIElement? = nil, where place: String,
                                          file: StaticString = #filePath, line: UInt = #line) {
        let more = (bar ?? app.navigationBars.firstMatch).buttons["Mehr"].firstMatch
        XCTAssertTrue(more.waitForExistence(timeout: 5), "\(place): kein ⋯-Menü („Mehr“)", file: file, line: line)
        more.tap()
        XCTAssertTrue(app.buttons["Privatmodus"].firstMatch.waitForExistence(timeout: 5), "\(place): ⋯-Menü ohne „Privatmodus“", file: file, line: line)
        app.buttons["Einstellungen"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Einstellungen"].waitForExistence(timeout: 10), "\(place): Einstellungen öffnen sich nicht", file: file, line: line)
    }
}
