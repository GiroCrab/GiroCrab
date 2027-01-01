import XCTest

/// Jede Hauptansicht und die Seitenleiste sind auf iPhone und iPad erreichbar, und die
/// Buchungsliste lässt sich bis zum Ende scrollen.
final class NavigationTests: XCTestCase {
    func testBookingListOpens() {
        let app = launchApp(view: "alle")
        XCTAssertTrue(app.staticTexts["Alle Konten"].waitForExistence(timeout: 10))
    }

    func testEverydayBand() { assertTitle("Alltag & Konsum", in: "alltag") }
    func testSavingsPlanBand() { assertTitle("Sparpläne & Investitionen", in: "sparplaene") }
    func testWealthOpens() { assertWealthTitle("Vermögen, Alles", in: "vermoegen") }
    func testWealthCashBand() { assertWealthTitle("Vermögen, Cash", in: "vermoegen-cash") }
    func testWealthSecuritiesBand() { assertWealthTitle("Vermögen, Wertpapiere", in: "vermoegen-wertpapiere") }
    func testWealthDistributionsBand() { assertWealthTitle("Vermögen, Ausschüttungen", in: "vermoegen-ausschuettungen") }
    func testWealthTangiblesBand() { assertWealthTitle("Vermögen, Sachwerte", in: "vermoegen-sachwerte") }

    func testTangiblesGroupingIsAvailableWithoutDiagram() {
        let app = launchApp(view: "vermoegen-sachwerte")
        XCTAssertTrue(app.staticTexts["wealth.band.title"].waitForExistence(timeout: 10))
        // mit Diagramm bringt die Zusammensetzung die Gruppierung mit, ohne steht sie in der Filterzeile
        let switcher = app.buttons["header.diagram"].firstMatch
        let diagram = app.descendants(matching: .any)["wealth.diagram"].firstMatch
        XCTAssertTrue(switcher.isEnabled)
        if !diagram.exists {
            switcher.tap()
        }
        XCTAssertTrue(diagram.waitForExistence(timeout: 5))
        switcher.tap()
        XCTAssertTrue(diagram.waitForNonExistence(timeout: 5))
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
        // das Diagramm für die folgenden Tests wieder einblenden
        switcher.tap()
        XCTAssertTrue(diagram.waitForExistence(timeout: 5))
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
    func testDirectDebitsOpen() { assertTitle("Lastschrifteinzug", in: "lastschriften") }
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

    /// Die Rückfrage vor dem Ersetzen einer Aufteilung gehört zum Detailblatt: Als Rückfrage des
    /// Hauptfensters schloss sie es (#1662).
    func testSplitQuestionKeepsTheDetailSheet() throws {
        try XCTSkipIf(isPad, "Das Detail steht auf dem iPad als Spalte neben der Liste")
        let app = launchApp(extraArguments: ["--select", "musterbank", "--pick", "split"])
        let done = app.buttons["Fertig"].firstMatch
        XCTAssertTrue(done.waitForExistence(timeout: 10), "Detailblatt öffnet sich nicht")
        app.swipeUp()
        app.staticTexts["Kategorie"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["Aufgeteilt in 2 Teile"].firstMatch.waitForExistence(timeout: 5))
        app.buttons["Alle Kategorien"].firstMatch.tap()
        app.buttons["Umbuchungen"].firstMatch.tap()
        for (answer, split) in [("Abbrechen", "Aufteilung bearbeiten …"), ("Aufteilung entfernen", "Aufteilen …")] {
            app.buttons["Tagesgeld"].firstMatch.tap()
            let question = app.alerts["Aufteilung entfernen?"]
            XCTAssertTrue(question.waitForExistence(timeout: 5), "keine Rückfrage")
            question.buttons[answer].tap()
            XCTAssertTrue(app.buttons[split].firstMatch.waitForExistence(timeout: 5), "nach „\(answer)“ fehlt „\(split)“")
            XCTAssertTrue(done.exists, "„\(answer)“ schließt das Detailblatt")
        }
    }

    /// Regelansicht: „Fertig“ steht genau einmal auf der Liste und auf dem Formular, „Alle Regeln anwenden“ bei der Liste.
    func testRulesCanBeAppliedAndClosed() {
        XCUIDevice.shared.orientation = .portrait
        // ohne Demo-Hinweis: Mit ihm wartet der Test je Menü eine Minute auf das Ende der Animationen
        let app = launchApp(extraArguments: ["--demo-sheet", "rules", "--screenshot", "/dev/null"])
        let add = app.buttons["Neue Regel"].firstMatch
        let done = app.buttons.matching(NSPredicate(format: "label == 'Fertig'"))
        XCTAssertTrue(add.waitForExistence(timeout: 10), "Regelliste öffnet sich nicht")
        XCTAssertEqual(done.count, 1, "„Fertig“ auf der Liste")
        app.navigationBars["Regeln"].buttons["Mehr"].tap()
        tapMenuEntry("Alle Regeln anwenden", in: app)
        let applied = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Regeln angewendet'")).firstMatch
        let visible = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == true AND isHittable == true"), object: applied)
        XCTAssertEqual(XCTWaiter.wait(for: [visible], timeout: 5), .completed, "„Alle Regeln anwenden“ meldet kein sichtbares Ergebnis")
        app.cells.element(boundBy: 1).tap()
        let save = app.buttons["Speichern & anwenden"].firstMatch
        XCTAssertTrue(save.waitForExistence(timeout: 5), "Formular öffnet sich nicht")
        XCTAssertEqual(done.count, 1, "„Fertig“ auf dem Formular")
        done.firstMatch.tap()
        // beides: „Fertig“ steht in jeder Spalte, zurück zur Liste genügt also nicht
        XCTAssertTrue(save.waitForNonExistence(timeout: 5), "„Fertig“ schließt das Formular nicht")
        XCTAssertTrue(done.firstMatch.waitForNonExistence(timeout: 5), "„Fertig“ schließt die Regeln nicht")
    }

    /// „Regel erstellen“ im Detailblatt zeigt die Regeln sofort, nicht erst nach dem Schließen der Details.
    func testRuleFromTheDetailSheetOpensAtOnce() throws {
        try XCTSkipIf(isPad, "Das Detail steht auf dem iPad als Spalte neben der Liste")
        let app = launchApp(extraArguments: ["--pick", "edeka"])
        let create = app.buttons["Regel erstellen"].firstMatch
        XCTAssertTrue(app.buttons["Fertig"].firstMatch.waitForExistence(timeout: 10), "Detailblatt öffnet sich nicht")
        for _ in 0..<6 where !(create.exists && create.isHittable) { app.swipeUp() }
        create.tap()
        let rules = app.buttons.matching(NSPredicate(format: "label IN {'Neue Regel', 'Speichern & anwenden'}")).firstMatch
        XCTAssertTrue(rules.waitForExistence(timeout: 5), "Regeln öffnen sich nicht")
    }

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

    /// Im iPad-Querformat bleibt die Seitenleiste auch bei Vor- und Zurück-Navigation sichtbar.
    func testBackAndForwardButtons() {
        // ‹ › brauchen eine breite Spalte: im Querformat messen
        XCUIDevice.shared.orientation = .landscapeLeft
        defer { XCUIDevice.shared.orientation = .portrait }
        let app = launchApp(view: "alle")
        XCTAssertTrue(app.staticTexts["Alle Konten"].waitForExistence(timeout: 10))
        let previous = app.navigationBars.buttons["navigation.back"].firstMatch
        let next = app.navigationBars.buttons["navigation.forward"].firstMatch
        guard isPad else {
            XCTAssertFalse(previous.exists || next.exists, "iPhone mit ‹ ›")
            return
        }
        XCTAssertTrue(previous.waitForExistence(timeout: 5), "kein „Zurück“")
        XCTAssertFalse(previous.isEnabled, "„Zurück“ ohne Ziel")
        showSidebar(in: app)
        attachNavigationScreenshot("navigation-landscape")
        app.staticTexts["Vermögen"].firstMatch.tap()
        XCTAssertTrue(previous.waitForExistence(timeout: 5) && previous.isEnabled, "„Zurück“ bleibt deaktiviert")
        previous.tap()
        XCTAssertTrue(app.staticTexts["Alle Konten"].waitForExistence(timeout: 10), "„Zurück“ führt nicht zurück")
        XCTAssertTrue(next.isEnabled, "„Vor“ bleibt deaktiviert")
        XCTAssertTrue(app.staticTexts["Neue Umsätze"].exists)
        XCTAssertFalse(app.buttons["navigation.accounts"].exists)
    }

    /// Konten, Kategorien, Zahlungsansichten und Belege sind auf iPhone und iPad hoch aus jedem Tab erreichbar.
    func testSidebarButtonOpensFromEveryTab() {
        XCUIDevice.shared.orientation = .portrait
        let app = launchApp(view: "alle")
        for tab in ["Umsätze", "Vermögen", "Zahlungen", "Belege"] {
            let target = mainTab(tab, in: app)
            XCTAssertTrue(target.waitForExistence(timeout: 10), "kein Tab „\(tab)“")
            target.tap()
            let accounts = app.buttons["navigation.accounts"].firstMatch
            XCTAssertTrue(accounts.waitForExistence(timeout: 10), "kein Seitenleisten-Knopf im Tab „\(tab)“")
            accounts.tap()
            XCTAssertTrue(app.staticTexts["Neue Umsätze"].firstMatch.waitForExistence(timeout: 10),
                          "Seitenleiste öffnet sich im Tab „\(tab)“ nicht")
            app.buttons["navigation.accounts.done"].firstMatch.tap()
            XCTAssertTrue(accounts.waitForExistence(timeout: 10), "Seitenleiste schließt sich im Tab „\(tab)“ nicht")
        }
    }

    /// Auswahl in der Seitenleiste schließt das Blatt und wechselt die Ansicht.
    func testSidebarSelectionClosesTheSheet() {
        XCUIDevice.shared.orientation = .portrait
        let app = launchApp(view: "alle")
        showSidebar(in: app)
        app.staticTexts["Vermögen"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["wealth.band.title"].waitForExistence(timeout: 10), "Vermögen öffnet sich nicht")
        XCTAssertFalse(app.staticTexts["Neue Umsätze"].exists, "Die Seitenleiste bleibt offen")
    }

    /// „Seitenleiste anpassen“ in der Fußzeile: erreichbar, auch wenn alles aus ist; ausgeblendete Seiten stehen im ⋯-Menü der Leiste.
    func testSidebarPartsCanBeHidden() {
        XCUIDevice.shared.orientation = isPad ? .landscapeLeft : .portrait
        defer { XCUIDevice.shared.orientation = .portrait }
        let app = launchApp(view: "alle")
        showSidebar(in: app)
        openSidebarOptions(in: app)
        let parts = ["Neue Umsätze", "Vermögen", "Knöpfe und Suche bei „Konten“", "Zahlungen", "Dokumente", "Kategorien"]
        for part in parts {
            setSwitch(part, to: false, in: app)
        }
        attachNavigationScreenshot("sidebar-options-open")
        closeSidebarOptions(in: app)
        XCTAssertTrue(app.staticTexts["Alle Konten"].firstMatch.waitForExistence(timeout: 10), "Die Konten fehlen")
        XCTAssertFalse(app.staticTexts["Neue Umsätze"].exists, "„Neue Umsätze“ steht noch da")
        attachNavigationScreenshot("sidebar-all-hidden")
        app.navigationBars["GiroCrab"].buttons["Mehr"].firstMatch.tap()
        tapMenuEntry("Ausgeblendete Seite öffnen", in: app)
        tapMenuEntry("Lastschrifteinzug", in: app)
        XCTAssertTrue(app.staticTexts["Lastschrifteinzug"].firstMatch.waitForExistence(timeout: 10), "Ausgeblendete Seite öffnet sich nicht")

        if !isPad { app.buttons["navigation.accounts"].firstMatch.tap() }
        openSidebarOptions(in: app)
    }

    /// Die offene Seite bleibt offen, wenn ihre Zeile verschwindet; eine Kontensuche endet mit ihrem Feld.
    func testHidingKeepsThePageAndEndsTheAccountSearch() {
        XCUIDevice.shared.orientation = isPad ? .landscapeLeft : .portrait
        defer { XCUIDevice.shared.orientation = .portrait }
        let app = launchApp(view: "lastschriften")
        showSidebar(in: app)
        let search = app.textFields["Konten suchen"].firstMatch
        XCTAssertTrue(search.waitForExistence(timeout: 5), "Kontensuche fehlt")
        search.tap()
        search.typeText("PayPal\n")
        let other = app.staticTexts["Bargeld"].firstMatch
        XCTAssertTrue(other.waitForNonExistence(timeout: 5), "Die Suche filtert nicht")
        openSidebarOptions(in: app)
        setSwitch("Knöpfe und Suche bei „Konten“", to: false, in: app)
        setSwitch("Zahlungen", to: false, in: app)
        closeSidebarOptions(in: app)
        XCTAssertFalse(search.exists, "Das Suchfeld steht noch da")
        XCTAssertTrue(other.waitForExistence(timeout: 5), "Die Suche wirkt ohne Feld weiter")
        XCTAssertFalse(app.staticTexts["Geplant"].exists, "„Zahlungen“ steht noch in der Seitenleiste")
        attachNavigationScreenshot("sidebar-open-page-hidden")

        openSidebarOptions(in: app)
        setSwitch("Knöpfe und Suche bei „Konten“", to: true, in: app)
        closeSidebarOptions(in: app)
        XCTAssertTrue(search.waitForExistence(timeout: 5), "Das Suchfeld kommt nicht zurück")
        XCTAssertNotEqual(search.value as? String, "PayPal", "Der alte Suchtext steht noch im Feld")
        XCTAssertTrue(other.exists, "Die Suche filtert wieder")
        if !isPad { app.buttons["navigation.accounts.done"].firstMatch.tap() }
        XCTAssertTrue(app.staticTexts["Lastschrifteinzug"].firstMatch.waitForExistence(timeout: 5), "Die offene Seite wechselt")
    }

    /// Kontenansicht und Archiv stehen auch auf der Seite, damit sie ohne die Knöpfe bei „Konten“ erreichbar bleiben.
    func testSidebarOptionsSwitchAccountViewAndArchive() {
        XCUIDevice.shared.orientation = isPad ? .landscapeLeft : .portrait
        defer { XCUIDevice.shared.orientation = .portrait }
        let app = launchApp(view: "alle")
        showSidebar(in: app)
        let account = app.staticTexts["Bargeld"].firstMatch
        XCTAssertTrue(account.waitForExistence(timeout: 5), "Konto „Bargeld“ fehlt")
        // auf die Stelle, nicht auf das Element: iOS 26 hält den Text in der Zeile für nicht treffbar
        let row = account.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        // Auf dem iPhone reicht die Zeile bis an die Fußzeile, und ein Druck dort öffnet nichts: erst nach oben ziehen, ohne Schwung
        let footer = app.buttons["sidebar.options"].firstMatch.frame
        if account.frame.maxY + account.frame.height > footer.minY {
            row.withOffset(CGVector(dx: 0, dy: -150)).press(forDuration: 0.05, thenDragTo: row.withOffset(CGVector(dx: 0, dy: -350)),
                                                            withVelocity: .slow, thenHoldForDuration: 0.3)
        }
        XCTAssertLessThan(account.frame.maxY, footer.minY, "„Bargeld“ liegt unter der Fußzeile")
        row.press(forDuration: 1.2)
        tapMenuEntry("Konto archivieren …", in: app, menuStartingWith: "Einstellungen …")
        tapMenuEntry("Archivieren", in: app)
        XCTAssertTrue(app.buttons["Archivieren"].waitForNonExistence(timeout: 5), "Die Rückfrage bleibt offen")
        XCTAssertTrue(account.exists, "Das archivierte Konto fehlt, obwohl das Archiv angezeigt wird")

        openSidebarOptions(in: app)
        setSwitch("Knöpfe und Suche bei „Konten“", to: false, in: app)
        setSwitch("Archivierte Konten anzeigen", to: false, in: app)
        attachNavigationScreenshot("sidebar-options-archive")
        closeSidebarOptions(in: app)
        XCTAssertTrue(account.waitForNonExistence(timeout: 5), "Das archivierte Konto steht noch da")

        openSidebarOptions(in: app)
        let accountView = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Konten anzeigen'")).firstMatch
        XCTAssertTrue(accountView.waitForExistence(timeout: 5), "Kontenansicht fehlt auf der Seite")
        accountView.tap()
        tapMenuEntry("Nach Bank", in: app)
        closeSidebarOptions(in: app)
        XCTAssertTrue(app.staticTexts["Alltag"].firstMatch.waitForNonExistence(timeout: 5), "Die Kontenansicht wechselt nicht")
        XCTAssertTrue(app.staticTexts["Musterbank"].firstMatch.waitForExistence(timeout: 5), "Die Bank fehlt als Gruppe")
    }

    /// `first`: der oberste Eintrag eines Menüs, das länger ist als der Bildschirm. Einträge unterhalb des Bildes
    /// müssen vor dem Rollen nicht vorhanden sein.
    private func tapMenuEntry(_ title: String, in app: XCUIApplication, menuStartingWith first: String? = nil) {
        let entry = app.buttons[title].firstMatch
        XCTAssertTrue(app.buttons[first ?? title].firstMatch.waitForExistence(timeout: 5),
                      first == nil ? "Menüeintrag „\(title)“ fehlt oder das Menü ist zu" : "Das Menü öffnet sich nicht")
        // Ein langes Menü erst rollen, dann tippen: `tap()` rollt selbst und tippt sofort, das ging in der CI ins Leere.
        let menu = app.collectionViews.containing(NSPredicate(format: "label IN %@", [title, first ?? title])).firstMatch
        for _ in 0..<3 where !(entry.exists && entry.isHittable) && menu.exists { menu.swipeUp() }
        XCTAssertTrue(entry.exists, "Menüeintrag „\(title)“ fehlt")
        entry.tap()
    }

    /// iPad quer: die Seitenleiste steht zunächst da, lässt sich mit dem Systemknopf aus- und einblenden.
    func testIPadLandscapeSidebarCanBeHidden() throws {
        try XCTSkipUnless(isPad, "Feste Seitenleiste nur auf dem iPad")
        XCUIDevice.shared.orientation = .landscapeLeft
        defer { XCUIDevice.shared.orientation = .portrait }
        let app = launchApp(view: "alle", extraArguments: ["--screenshot", "/dev/null"]) // ohne Demo-Hinweis
        XCTAssertTrue(app.staticTexts["Neue Umsätze"].firstMatch.waitForExistence(timeout: 10), "Seitenleiste steht nicht")
        attachNavigationScreenshot("navigation-landscape-visible")
        let toggle = app.buttons.matching(NSPredicate(format: "identifier == 'ToggleSidebar' OR label BEGINSWITH 'Seitenleiste'")).firstMatch
        XCTAssertTrue(toggle.waitForExistence(timeout: 10), "kein Seitenleisten-Umschalter")
        toggle.tap()
        let hidden = NSPredicate(format: "exists == false")
        expectation(for: hidden, evaluatedWith: app.staticTexts["Neue Umsätze"].firstMatch)
        waitForExpectations(timeout: 10)
        attachNavigationScreenshot("navigation-landscape-hidden")
        toggle.tap()
        XCTAssertTrue(app.staticTexts["Neue Umsätze"].firstMatch.waitForExistence(timeout: 10), "Seitenleiste kommt nicht zurück")
    }

    /// The booking list's tag filter (#3876): the header button opens the choice, a ticked tag filters.
    func testTagFilterOpensAndFilters() {
        let app = launchApp(view: "alle")
        let button = app.buttons["Tags"].firstMatch
        XCTAssertTrue(button.waitForExistence(timeout: 10))
        let title = app.staticTexts["Nach Tags filtern"]
        // a demo booking on the first screen that does not carry the tag „Auto“
        let untagged = app.descendants(matching: .any)["bookings.list"].descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS 'EDEKA'")).firstMatch
        XCTAssertTrue(untagged.waitForExistence(timeout: 10))
        func close() {
            let outside = app.otherElements["PopoverDismissRegion"].firstMatch // iPad
            if outside.exists {
                outside.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.95)).tap()
            } else {
                app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.1)).tap()
            }
            XCTAssertTrue(title.waitForNonExistence(timeout: 5), "a tap outside closes the choice")
        }
        button.tap()
        XCTAssertTrue(title.waitForExistence(timeout: 5))
        let tag = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Auto'")).firstMatch
        XCTAssertTrue(tag.waitForExistence(timeout: 5))
        tag.tap()
        XCTAssertTrue(tag.isSelected)
        close()
        let active = app.buttons["Tags: 1"].firstMatch
        XCTAssertTrue(active.waitForExistence(timeout: 5))
        XCTAssertTrue(untagged.waitForNonExistence(timeout: 5), "the list hides bookings without the tag")
        active.tap()
        XCTAssertTrue(title.waitForExistence(timeout: 5))
        let reset = app.buttons["Zurücksetzen"].firstMatch
        XCTAssertTrue(reset.isHittable, "reset stays in view below the list")
        reset.tap()
        XCTAssertFalse(tag.isSelected)
        close()
        XCTAssertTrue(untagged.waitForExistence(timeout: 5), "reset brings the bookings back")
    }

    /// Alle / Alltag / Sparpläne ist auf iPhone und iPad eine System-Segmentleiste und schaltet die Ansicht um.
    func testScopeSegmentsSwitchTheView() {
        XCUIDevice.shared.orientation = .portrait
        let app = launchApp(view: "alle")
        let segments = app.segmentedControls["bookings.scope"].firstMatch
        XCTAssertTrue(segments.waitForExistence(timeout: 10), "keine Segmentleiste")
        XCTAssertEqual(segments.buttons.count, 3)
        segments.buttons.element(boundBy: 1).tap()
        XCTAssertTrue(app.staticTexts["Alltag & Konsum"].firstMatch.waitForExistence(timeout: 10), "Alltag öffnet sich nicht")
        segments.buttons.element(boundBy: 2).tap()
        XCTAssertTrue(app.staticTexts["Sparpläne & Investitionen"].firstMatch.waitForExistence(timeout: 10), "Sparpläne öffnen sich nicht")
        segments.buttons.element(boundBy: 0).tap()
        XCTAssertTrue(app.staticTexts["Alle Konten"].firstMatch.waitForExistence(timeout: 10))
    }

    /// Mit Bedienungshilfen-Textgrößen würden Segmente Namen abschneiden: dann wählt ein System-Menü die Ansicht.
    func testScopeMenuWithAccessibilityTextSize() {
        XCUIDevice.shared.orientation = .portrait
        let app = launchApp(view: "alle", extraArguments: ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXL"])
        XCTAssertFalse(app.segmentedControls["bookings.scope"].exists)
        let menu = app.buttons["bookings.scope"].firstMatch
        XCTAssertTrue(menu.waitForExistence(timeout: 10), "kein Auswahlmenü")
        menu.tap()
        let entry = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Alltag")).firstMatch
        XCTAssertTrue(entry.waitForExistence(timeout: 5), "„Alltag“ fehlt im Menü")
        entry.tap()
        XCTAssertTrue(app.staticTexts["Alltag & Konsum"].firstMatch.waitForExistence(timeout: 10))
    }

    /// „+“ in der Regelliste öffnet das Formular, auch nach dem Zurückgehen wieder.
    func testNewRuleOpensTheForm() {
        let app = launchApp(extraArguments: ["--demo-sheet", "rules"])
        let add = app.buttons["Neue Regel"].firstMatch
        let save = app.buttons["Speichern & anwenden"].firstMatch
        XCTAssertTrue(add.waitForExistence(timeout: 10), "Regelliste öffnet sich nicht")
        for _ in 1...2 {
            add.tap()
            XCTAssertTrue(save.waitForExistence(timeout: 5), "„+“ öffnet kein Formular")
            let back = app.buttons["BackButton"].firstMatch // fehlt, wo Liste und Formular nebeneinander stehen
            if back.exists { back.tap() }
            XCTAssertTrue(add.waitForExistence(timeout: 5), "kein Weg zurück zur Liste")
        }
    }

    func testRuleFromABookingOpensTheForm() {
        let app = launchApp(view: "alle")
        let booking = app.descendants(matching: .any)["bookings.list"].descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS 'EDEKA'")).firstMatch
        XCTAssertTrue(booking.waitForExistence(timeout: 10))
        booking.press(forDuration: 1.2)
        tapMenuEntry("Regel für diesen Händler erstellen …", in: app)
        XCTAssertTrue(app.buttons["Speichern & anwenden"].firstMatch.waitForExistence(timeout: 5), "Aus der Buchung öffnet sich kein Formular")
    }

    func testPortraitTabsRestorePaymentView() {
        XCUIDevice.shared.orientation = .portrait
        let app = launchApp(view: "alle")
        let wealth = mainTab("Vermögen", in: app)
        let payments = mainTab("Zahlungen", in: app)
        let documents = mainTab("Belege", in: app)
        let bookings = mainTab("Umsätze", in: app)
        XCTAssertTrue(payments.waitForExistence(timeout: 10))
        XCTAssertTrue(documents.isHittable, "Belege muss ohne Überlauf erreichbar sein")
        attachNavigationScreenshot("navigation-portrait")
        if isPad {
            XCTAssertLessThan(payments.frame.midY, app.frame.height / 3)
        } else {
            XCTAssertGreaterThan(payments.frame.midY, app.frame.height * 2 / 3)
        }

        payments.tap()
        XCTAssertTrue(app.staticTexts["Geplant"].firstMatch.waitForExistence(timeout: 10))
        app.buttons["navigation.payments"].tap()
        app.buttons["Lastschrifteinzug"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["Lastschrifteinzug"].firstMatch.waitForExistence(timeout: 10))
        wealth.tap()
        XCTAssertTrue(app.staticTexts["wealth.band.title"].waitForExistence(timeout: 10))
        documents.tap()
        XCTAssertTrue(app.staticTexts["Belege & Postbox"].firstMatch.waitForExistence(timeout: 10))
        payments.tap()
        XCTAssertTrue(app.staticTexts["Lastschrifteinzug"].firstMatch.waitForExistence(timeout: 10))
        bookings.tap()
        XCTAssertTrue(app.staticTexts["Alle Konten"].firstMatch.waitForExistence(timeout: 10))
    }

    /// Wiederwahl des aktuellen Eintrags im Seitenleisten-Sheet schließt es ebenfalls.
    func testReselectingCurrentEntryClosesTheSheet() {
        XCUIDevice.shared.orientation = .portrait
        let app = launchApp(view: "vermoegen")
        XCTAssertTrue(app.staticTexts["wealth.band.title"].waitForExistence(timeout: 10))
        showSidebar(in: app)
        app.staticTexts["Vermögen"].firstMatch.tap()
        let gone = NSPredicate(format: "exists == false")
        expectation(for: gone, evaluatedWith: app.staticTexts["Neue Umsätze"].firstMatch)
        waitForExpectations(timeout: 10)
    }

    /// iPad drehen mit offenen Belegen: Suchbegriff bleibt erhalten (die Ansicht wird unter neuem Parent gebaut).
    func testIPadRotationKeepsDocumentsSearch() throws {
        try XCTSkipUnless(isPad, "Layoutwechsel nur auf dem iPad")
        XCUIDevice.shared.orientation = .portrait
        defer { XCUIDevice.shared.orientation = .portrait }
        let app = launchApp(view: "belege")
        let search = app.buttons.matching(NSPredicate(format: "label IN %@", ["Suche", "Suchen", "Search"])).firstMatch
        let field = app.searchFields.firstMatch
        if !field.exists || !field.isHittable {
            XCTAssertTrue(search.waitForExistence(timeout: 10))
            search.tap()
        } else {
            field.tap()
        }
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        field.typeText("Rechnung")
        XCTAssertTrue(app.searchFields.matching(NSPredicate(format: "value == %@", "Rechnung")).firstMatch
            .waitForExistence(timeout: 10))
        XCUIDevice.shared.orientation = .landscapeLeft
        XCTAssertTrue(app.staticTexts["Neue Umsätze"].firstMatch.waitForExistence(timeout: 10), "Seitenleiste steht nicht")
        // Quer sitzt die Suche zugeklappt in der Symbolleiste: aufklappen, dann steht der Begriff im Feld.
        let kept = app.searchFields.matching(NSPredicate(format: "value == %@", "Rechnung")).firstMatch
        if !kept.exists, search.waitForExistence(timeout: 5) { search.tap() }
        XCTAssertTrue(kept.waitForExistence(timeout: 10), "Suchbegriff ging beim Drehen verloren")
    }

    func testToolbarSearchFocusesInPortrait() {
        XCUIDevice.shared.orientation = .portrait
        let app = launchApp(view: "alle")
        let field = app.searchFields.firstMatch
        if !field.exists || !field.isHittable {
            let search = app.buttons.matching(NSPredicate(
                format: "label IN %@", ["Suche", "Suchen", "Search"]
            )).firstMatch
            XCTAssertTrue(search.waitForExistence(timeout: 10))
            XCTAssertLessThan(search.frame.midY, app.frame.height / 3)
            search.tap()
        } else {
            XCTAssertLessThan(field.frame.midY, app.frame.height / 3)
            field.tap()
        }
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        field.typeText("EDEKA")
        // The simulator delivers keyboard events asynchronously during the toolbar animation.
        let entered = app.searchFields.matching(NSPredicate(format: "value == %@", "EDEKA")).firstMatch
        XCTAssertTrue(entered.waitForExistence(timeout: 10), "Das Suchfeld soll die gesamte Eingabe erhalten")
        XCTAssertFalse(app.staticTexts["Neue Umsätze"].exists, "Die Tastatur darf die iPad-Seitenleiste nicht einblenden")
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
