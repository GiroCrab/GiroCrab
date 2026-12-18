import XCTest

/// Jede Hauptansicht und die Seitenleiste sind auf iPhone und iPad erreichbar, und die
/// Buchungsliste lässt sich bis zum Ende scrollen.
final class NavigationTests: XCTestCase {
    func testBookingListOpens() {
        let app = launchApp(view: "alle")
        XCTAssertTrue(app.staticTexts["Alle Konten"].waitForExistence(timeout: 10))
    }

    func testEverydayBand() { assertTitle("Alltag & Konsum", in: "alltag") }
    func testSavingsPlanBand() { assertTitle("Sparpläne & Perks", in: "sparplaene") }
    func testWealthOpens() { assertWealthTitle("Vermögen, Alles", in: "vermoegen") }
    func testWealthCashBand() { assertWealthTitle("Vermögen, Cash", in: "vermoegen-cash") }
    func testWealthSecuritiesBand() { assertWealthTitle("Vermögen, Wertpapiere", in: "vermoegen-wertpapiere") }
    func testWealthDistributionsBand() { assertWealthTitle("Vermögen, Ausschüttungen", in: "vermoegen-ausschuettungen") }
    func testWealthTangiblesBand() { assertWealthTitle("Vermögen, Sachwerte", in: "vermoegen-sachwerte") }

    func testTangiblesGroupingIsAvailableWithoutDiagram() {
        let app = launchApp(view: "vermoegen-sachwerte")
        XCTAssertTrue(app.staticTexts["wealth.band.title"].waitForExistence(timeout: 10))
        XCTAssertFalse(app.buttons["header.diagram"].isEnabled)
        let grouping = app.buttons["wealth.grouping"].firstMatch
        XCTAssertTrue(grouping.waitForExistence(timeout: 5))
        grouping.tap()
        let byClass = app.buttons["Nach Anlageklasse"].firstMatch
        XCTAssertTrue(byClass.waitForExistence(timeout: 5))
        byClass.tap()
        grouping.tap()
        let byPosition = app.buttons["Nach Position"].firstMatch
        XCTAssertTrue(byPosition.waitForExistence(timeout: 5))
        byPosition.tap()
    }

    func testWealthDiagramSwitchKeepsBandAndFilters() {
        let app = launchApp(view: "vermoegen")
        let switcher = app.buttons["header.diagram"].firstMatch
        let band = app.staticTexts["wealth.band.title"].firstMatch
        let diagram = app.descendants(matching: .any)["wealth.diagram"].firstMatch
        let filters = app.descendants(matching: .any)["wealth.filters"].firstMatch
        XCTAssertTrue(band.waitForExistence(timeout: 10))
        XCTAssertTrue(filters.exists)
        XCTAssertTrue(switcher.isEnabled)
        if !diagram.exists {
            switcher.tap()
        }
        XCTAssertTrue(diagram.waitForExistence(timeout: 5))
        switcher.tap()
        XCTAssertTrue(diagram.waitForNonExistence(timeout: 5))
        XCTAssertTrue(band.exists)
        XCTAssertTrue(filters.exists)
        switcher.tap()
        XCTAssertTrue(diagram.waitForExistence(timeout: 5))
    }
    func testDocumentsOpen() { assertTitle("Belege & Postbox", in: "belege") }
    func testPlannedOpens() { assertTitle("Geplant", in: "geplant") }
    func testDirectDebitsOpen() { assertTitle("Lastschriften", in: "lastschriften") }
    func testSubscriptionsOpen() { assertTitle("Abos & Verträge", in: "abos") }

    /// iPad: ein zweites Dokument ersetzt die Vorschau, ohne dass die App stehen bleibt (#2669).
    func testSecondDocumentReplacesThePreview() throws {
        try XCTSkipUnless(isPad, "Liste und Vorschau stehen nur auf dem iPad nebeneinander")
        let app = launchApp(view: "belege")
        for title in ["Musterbank – Kontoauszug", "Visa Gold – Kreditkartenabrechnung", "Musterbank – Kontoauszug"] {
            let row = app.staticTexts[title].firstMatch
            XCTAssertTrue(row.waitForExistence(timeout: 10), "kein Dokument „\(title)“")
            row.tap()
        }
        // eine hängende App beantwortet keine Abfrage
        XCTAssertTrue(app.staticTexts["Belege & Postbox"].waitForExistence(timeout: 10))
    }

    /// iPhone: die Wurzelansicht, zu der „Zurück“ führt. iPad: die Seitenleiste als Overlay.
    func testSidebarOpens() {
        let app = launchApp(view: "alle")
        showSidebar(in: app)
        XCTAssertTrue(app.staticTexts["Neue Umsätze"].exists, "Seitenleiste ohne „Neue Umsätze“")
        XCTAssertTrue(app.staticTexts["Vermögen"].exists, "Seitenleiste ohne „Vermögen“")
    }

    /// Kontrolle für das ⋯-Menü der Buchungsliste (bisher der einzige Weg zu den Einstellungen).
    func testBookingListMenuOpensSettings() {
        let app = launchApp(view: "alle")
        let more = app.navigationBars.buttons["Mehr"].firstMatch
        XCTAssertTrue(more.waitForExistence(timeout: 5), "kein ⋯-Menü („Mehr“)")
        more.tap()
        let entry = app.buttons["Einstellungen"].firstMatch
        XCTAssertTrue(entry.waitForExistence(timeout: 5), "⋯-Menü ohne „Einstellungen“")
        entry.tap()
        XCTAssertTrue(app.navigationBars["Einstellungen"].waitForExistence(timeout: 10), "Einstellungen öffnen sich nicht")

        let appearance = app.buttons["Darstellung"].firstMatch
        XCTAssertTrue(appearance.waitForExistence(timeout: 5))
        appearance.tap()

        XCTAssertFalse(app.buttons["Informationen zu Erscheinungsbild"].exists)
        XCTAssertFalse(app.buttons["Informationen zu Kopfband-Farbschema"].exists, "Farbe und Stil des Kopfbands sind im Farbstil aufgegangen")
        let info = app.buttons["Informationen zu Farbstil"]
        XCTAssertTrue(info.waitForExistence(timeout: 5))
        info.tap()
        let help = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", "Färbt Kopfband")).firstMatch
        XCTAssertTrue(help.waitForExistence(timeout: 5))
        appearance.tap()
        XCTAssertTrue(info.waitForExistence(timeout: 5))
        XCTAssertFalse(help.exists)
    }

    /// Die Demo-Daten haben 74 Buchungen: mehr als ein Bildschirm, also muss die Liste scrollen.
    func testBookingListScrollsToEnd() {
        let app = launchApp(view: "alle")
        XCTAssertTrue(app.staticTexts["Alle Konten"].waitForExistence(timeout: 10))
        // Kennung statt Position: auf dem iPad gibt es neben der Liste weitere Scroll-Container
        let list = app.descendants(matching: .any)["bookings.list"]
        XCTAssertTrue(list.exists, "keine Buchungsliste")
        let result = scrollToEnd(of: list)
        XCTAssertGreaterThan(result.moved, 1, "die Liste ließ sich nicht scrollen")
        XCTAssertTrue(result.reachedEnd, "das Ende der Liste wurde nicht erreicht")
    }

    /// iPad: ‹ › wechseln zwischen besuchten Ansichten. Das iPhone behält das Zurück des Systems.
    func testBackAndForwardButtons() {
        // ‹ › brauchen eine breite Spalte: im Querformat messen
        XCUIDevice.shared.orientation = .landscapeLeft
        defer { XCUIDevice.shared.orientation = .portrait }
        let app = launchApp(view: "alle")
        XCTAssertTrue(app.staticTexts["Alle Konten"].waitForExistence(timeout: 10))
        // by identifier: the iPhone's system back button is called „Zurück“ as well
        let previous = app.navigationBars.buttons["navigation.back"].firstMatch
        let next = app.navigationBars.buttons["navigation.forward"].firstMatch
        guard isPad else {
            XCTAssertFalse(previous.exists || next.exists, "iPhone mit ‹ ›")
            return
        }
        XCTAssertTrue(previous.waitForExistence(timeout: 5), "kein „Zurück“")
        XCTAssertFalse(previous.isEnabled, "„Zurück“ ohne Ziel")
        showSidebar(in: app)
        app.staticTexts["Vermögen"].firstMatch.tap()
        // mit offener Seitenleiste wird die Buchungsspalte zu schmal für ‹ ›
        app.buttons["Seitenleiste ausblenden"].firstMatch.tap()
        XCTAssertTrue(previous.waitForExistence(timeout: 5) && previous.isEnabled, "„Zurück“ bleibt deaktiviert")
        previous.tap()
        XCTAssertTrue(app.staticTexts["Alle Konten"].waitForExistence(timeout: 10), "„Zurück“ führt nicht zurück")
        XCTAssertTrue(next.isEnabled, "„Vor“ bleibt deaktiviert")
    }

    private func assertWealthTitle(_ title: String, in view: String, file: StaticString = #filePath, line: UInt = #line) {
        let app = launchApp(view: view, file: file, line: line)
        let band = app.staticTexts["wealth.band.title"].firstMatch
        XCTAssertTrue(band.waitForExistence(timeout: 10), file: file, line: line)
        XCTAssertEqual(band.label, title, file: file, line: line)
    }

    private func assertTitle(_ title: String, in view: String, file: StaticString = #filePath, line: UInt = #line) {
        let app = launchApp(view: view, file: file, line: line)
        XCTAssertTrue(app.staticTexts[title].firstMatch.waitForExistence(timeout: 10),
                      "Ansicht „\(view)“ zeigt „\(title)“ nicht", file: file, line: line)
    }
}
