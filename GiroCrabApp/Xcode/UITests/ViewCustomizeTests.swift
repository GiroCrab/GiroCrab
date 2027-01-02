import XCTest

/// „Ansicht anpassen“ auf iPhone und iPad (docs/ANSICHTEN_UI.md): erreichbar aus ⋯ „Mehr“ und den Einstellungen,
/// und die Schalter wirken. Start und Seitenleiste: `NavigationSupport.swift`.
final class ViewCustomizeTests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    /// iPad quer: die Seitenleiste steht daneben und hat ein eigenes ⋯-Menü, gemeint ist das der Hauptspalte.
    func testOpensFromEveryMainView() {
        XCUIDevice.shared.orientation = isPad ? .landscapeLeft : .portrait
        defer { XCUIDevice.shared.orientation = .portrait }
        for view in ["alle", "vermoegen", "belege", "geplant"] {
            let app = launchApp(view: view)
            if isPad {
                XCTAssertTrue(app.navigationBars["GiroCrab"].waitForExistence(timeout: 10), "Seitenleiste steht nicht daneben")
            }
            openFromMenu(in: app)
            app.navigationBars["Ansicht anpassen"].buttons["Fertig"].tap()
            XCTAssertTrue(app.navigationBars["Ansicht anpassen"].waitForNonExistence(timeout: 5), "„Fertig“ schließt nicht")
        }
    }

    /// Hochkant ist die Seitenleiste ein Blatt und muss dem neuen weichen. Danach öffnen sich die Einstellungen wie gewohnt.
    func testOpensFromTheSidebarAndLeavesTheSettingsAlone() {
        XCUIDevice.shared.orientation = .portrait
        let app = launchApp()
        showSidebar(in: app)
        openFromMenu(in: app, bar: app.navigationBars["GiroCrab"])
        app.navigationBars["Ansicht anpassen"].buttons["Fertig"].tap()
        XCTAssertTrue(app.navigationBars["Ansicht anpassen"].waitForNonExistence(timeout: 5))

        app.navigationBars.buttons["Mehr"].firstMatch.tap()
        app.buttons["Einstellungen"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Einstellungen"].waitForExistence(timeout: 10), "Einstellungen öffnen sich nicht")
        app.buttons["Darstellung"].firstMatch.tap()
        let link = app.buttons["settings.customize"].firstMatch
        XCTAssertTrue(link.waitForExistence(timeout: 5), "kein Verweis in Einstellungen › Darstellung")
        link.tap()
        XCTAssertTrue(app.switches["Diagramm"].firstMatch.waitForExistence(timeout: 5), "der Verweis öffnet die Seite nicht")
        attachNavigationScreenshot("customize-settings")
    }

    func testStatisticsSwitchChangesTheList() {
        let app = launchApp()
        for shown in [false, true] {
            openFromMenu(in: app)
            attachNavigationScreenshot("customize-\(shown)")
            setSwitch("Auswertungen", to: shown, in: app)
            app.navigationBars["Ansicht anpassen"].buttons["Fertig"].tap()
            let analysis = app.descendants(matching: .any)["Cashflow-Analyse"].firstMatch
            XCTAssertTrue(shown ? analysis.waitForExistence(timeout: 5) : analysis.waitForNonExistence(timeout: 5),
                          "Auswertungen \(shown ? "fehlen" : "bleiben stehen")")
        }
    }

    func testSidebarPageHidesAPart() {
        let app = launchApp()
        openFromMenu(in: app)
        let link = app.buttons["Seitenleiste"].firstMatch
        for _ in 0..<4 where !(link.exists && link.isHittable) { app.swipeUp() }
        link.tap()
        XCTAssertTrue(app.navigationBars["Seitenleiste"].waitForExistence(timeout: 5), "die Seite „Seitenleiste“ öffnet sich nicht")
        attachNavigationScreenshot("customize-sidebar")
        setSwitch("Neue Umsätze", to: false, in: app)
        app.navigationBars["Seitenleiste"].buttons.firstMatch.tap()
        app.navigationBars["Ansicht anpassen"].buttons["Fertig"].tap()
        XCTAssertTrue(app.navigationBars["Ansicht anpassen"].waitForNonExistence(timeout: 5))
        let accounts = app.buttons["navigation.accounts"].firstMatch
        if accounts.waitForExistence(timeout: 5) { accounts.tap() }
        XCTAssertTrue(app.staticTexts["Alle Konten"].firstMatch.waitForExistence(timeout: 10), "Seitenleiste erscheint nicht")
        XCTAssertFalse(app.staticTexts["Neue Umsätze"].exists, "„Neue Umsätze“ steht noch in der Seitenleiste")
    }

    /// Der Knopf in der Fußzeile öffnet die Unterseite direkt. Hochkant ist die Seitenleiste ein Blatt, es muss der Seite
    /// weichen und nach „Fertig“ wieder dastehen.
    func testSidebarButtonOpensItsPageAndLeadsBack() {
        XCUIDevice.shared.orientation = .portrait
        let app = launchApp()
        showSidebar(in: app)
        for shown in [false, true] {
            openSidebarOptions(in: app)
            attachNavigationScreenshot("sidebar-page-\(shown)")
            setSwitch("Dokumente", to: shown, in: app)
            closeSidebarOptions(in: app)
            XCTAssertTrue(app.staticTexts["Neue Umsätze"].firstMatch.waitForExistence(timeout: 10), "Die Seitenleiste kommt nicht zurück")
            attachNavigationScreenshot("sidebar-back-\(shown)")
            app.navigationBars["GiroCrab"].buttons["Mehr"].firstMatch.tap()
            XCTAssertTrue(app.buttons["Einstellungen"].firstMatch.waitForExistence(timeout: 5))
            XCTAssertEqual(app.buttons["Ausgeblendete Seite öffnen"].exists, !shown, "Ausgeblendete Seiten im ⋯-Menü")
            XCTAssertFalse(app.keyboards.firstMatch.exists, "das ⋯-Menü blendet die Tastatur ein")
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.9)).tap()
            XCTAssertTrue(app.buttons["Einstellungen"].firstMatch.waitForNonExistence(timeout: 5), "⋯-Menü bleibt offen")
        }
        // zurück geht es auch zur ganzen Seite
        openSidebarOptions(in: app)
        app.navigationBars["Seitenleiste"].buttons["Ansicht anpassen"].firstMatch.tap()
        XCTAssertTrue(app.switches["Diagramm"].firstMatch.waitForExistence(timeout: 5), "„Zurück“ führt nicht zu „Ansicht anpassen“")
    }

    func testAccountHeaderPageChangesTheHeader() {
        let app = launchApp(extraArguments: ["--select", "musterbank"])
        let iban = app.staticTexts["DE89 3704 0044 0532 0130 00"].firstMatch
        for shown in [false, true] {
            openFromMenu(in: app)
            app.buttons["Kontokopf"].firstMatch.tap()
            XCTAssertTrue(app.navigationBars["Kontokopf"].waitForExistence(timeout: 5), "die Seite „Kontokopf“ öffnet sich nicht")
            setSwitch("IBAN", to: shown, in: app)
            attachNavigationScreenshot("customize-header-\(shown)")
            app.navigationBars["Kontokopf"].buttons.firstMatch.tap()
            app.navigationBars["Ansicht anpassen"].buttons["Fertig"].tap()
            XCTAssertTrue(shown ? iban.waitForExistence(timeout: 5) : iban.waitForNonExistence(timeout: 5),
                          "IBAN \(shown ? "fehlt" : "bleibt stehen")")
            attachNavigationScreenshot("header-\(shown)")
        }
    }

    /// Eine ausgeblendete Schaltfläche verschwindet über den Buchungen und steht im Menü „Filter“ (#4126).
    func testBookingHeaderPageMovesAButtonIntoTheFilterMenu() {
        let app = launchApp()
        let filters = app.descendants(matching: .any)["bookings.filters"].firstMatch
        let amount = app.buttons["Betrag"].firstMatch
        XCTAssertTrue(amount.waitForExistence(timeout: 10), "„Betrag“ fehlt ab Werk")
        openFromMenu(in: app)
        app.buttons["Kopfleiste"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Kopfleiste"].waitForExistence(timeout: 5), "die Seite „Kopfleiste“ öffnet sich nicht")
        setSwitch("Betrag", to: false, in: app)
        XCTAssertFalse(app.switches["Filter"].firstMatch.isEnabled, "„Filter“ lässt sich ausblenden")
        attachNavigationScreenshot("customize-booking-header")
        app.navigationBars["Kopfleiste"].buttons["Ansicht anpassen"].firstMatch.tap()
        app.navigationBars["Ansicht anpassen"].buttons["Fertig"].tap()
        XCTAssertTrue(amount.waitForNonExistence(timeout: 5), "„Betrag“ bleibt stehen")
        attachNavigationScreenshot("booking-header-without-amount")

        filters.buttons["Status: Alle"].firstMatch.tap()
        let entry = app.buttons["Betrag …"].firstMatch
        XCTAssertTrue(entry.waitForExistence(timeout: 5), "„Betrag …“ fehlt unter „Weitere Filter“")
        attachNavigationScreenshot("booking-header-filter-menu")
        entry.tap()
        XCTAssertTrue(app.staticTexts["Betrag ohne Vorzeichen."].firstMatch.waitForExistence(timeout: 5), "der Betragsfilter öffnet sich nicht")
    }

    private func openFromMenu(in app: XCUIApplication, bar: XCUIElement? = nil, file: StaticString = #filePath, line: UInt = #line) {
        // ohne `bar`: die Leiste der Hauptspalte; „GiroCrab“ heißt die der Seitenleiste
        let main = app.navigationBars.matching(NSPredicate(format: "identifier != 'GiroCrab'"))
            .containing(.button, identifier: "Mehr").firstMatch
        let more = (bar ?? main).buttons["Mehr"].firstMatch
        XCTAssertTrue(more.waitForExistence(timeout: 5), "kein ⋯-Menü („Mehr“)", file: file, line: line)
        more.tap()
        let entry = app.buttons["Ansicht anpassen …"].firstMatch
        XCTAssertTrue(entry.waitForExistence(timeout: 5), "⋯-Menü ohne „Ansicht anpassen …“", file: file, line: line)
        entry.tap()
        XCTAssertTrue(app.navigationBars["Ansicht anpassen"].waitForExistence(timeout: 10), "das Blatt öffnet sich nicht", file: file, line: line)
    }
}
