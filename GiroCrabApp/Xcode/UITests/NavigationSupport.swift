import XCTest

/// Hilfen für die Navigations-UI-Tests (iPhone und iPad, Demo-Daten).
/// Lauf: `scripts/ui-nav-check.sh`.
extension XCTestCase {
    var isPad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    /// Startet die App mit Demo-Daten in der Hauptansicht `view` (`--view`, siehe `AppModel.swift`,
    /// Abschnitt `initialView`: alle, vermoegen, belege, geplant, lastschriften, abos …) und
    /// wartet, bis eine Navigationsleiste steht. Ein Sperr- oder Ladebildschirm hat keine.
    @discardableResult
    func launchApp(view: String = "alle", extraArguments: [String] = [], file: StaticString = #filePath, line: UInt = #line) -> XCUIApplication {
        continueAfterFailure = false
        let app = XCUIApplication()
        // Deutsch erzwingen: die Tests suchen deutsche Beschriftungen, egal in welcher Sprache der Simulator läuft
        app.launchArguments = ["--demo-seed", "--view", view, "-AppleLanguages", "(de)", "-AppleLocale", "de_DE",
                               "-sidebar.hiddenParts", "()", "-sidebar.accountView", "byGroup",
                               "-sidebar.showArchived", "YES", // jeder Test beginnt mit der ganzen Seitenleiste
                               "-booking.header.layout", "()"] + extraArguments // und mit allen Schaltflächen der Kopfleiste
        app.launchEnvironment["GIROCRAB_DEMO_SEED"] = "1"
        app.launchEnvironment["GIROCRAB_NO_KEYCHAIN"] = "1"
        app.launch()
        XCTAssertTrue(app.navigationBars.firstMatch.waitForExistence(timeout: 30),
                      "Hauptansicht „\(view)“ erscheint nicht", file: file, line: line)
        return app
    }

    /// Auf breiten iPad-Querformatfenstern steht die Seitenleiste bereits neben der Hauptansicht.
    func showSidebar(in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
        let accounts = app.buttons["navigation.accounts"].firstMatch
        let newBookings = app.staticTexts["Neue Umsätze"].firstMatch
        if !newBookings.exists && accounts.waitForExistence(timeout: 8) { accounts.tap() }
        XCTAssertTrue(newBookings.waitForExistence(timeout: 10),
                      "Seitenleiste erscheint nicht", file: file, line: line)
    }

    func mainTab(_ title: String, in app: XCUIApplication) -> XCUIElement {
        let tab = app.tabBars.buttons[title].firstMatch
        return tab.exists ? tab : app.buttons[title].firstMatch
    }

    /// Wischt `scrollView` nach oben, bis sich der sichtbare Inhalt nicht mehr ändert.
    /// `moved`: Zahl der Wischer, die etwas bewegt haben (0: nicht scrollbar).
    /// `reachedEnd`: false, wenn `maxSwipes` ausgeschöpft wurde, ohne dass der Inhalt stillstand.
    @discardableResult
    func scrollToEnd(of scrollView: XCUIElement, maxSwipes: Int = 60) -> (moved: Int, reachedEnd: Bool) {
        // Eine Momentaufnahme je Wisch statt einer Abfrage je Text der Liste
        func labels(_ element: XCUIElementSnapshot) -> [String] {
            (element.elementType == .staticText ? [element.label] : []) + element.children.flatMap(labels)
        }
        func state() -> String {
            do { return labels(try scrollView.snapshot()).joined(separator: "|") }
            catch { XCTFail("keine Momentaufnahme: \(error)"); return "" }
        }
        var moved = 0
        var last = state()
        for _ in 0..<maxSwipes {
            scrollView.swipeUp(velocity: .fast)
            var now = state()
            // Der Simulator verschluckt gelegentlich einen Wisch: erst ein zweiter ohne Wirkung heißt Ende
            if now == last {
                scrollView.swipeUp(velocity: .fast)
                now = state()
            }
            if now == last { return (moved, true) }
            moved += 1
            last = now
        }
        return (moved, false)
    }
}

extension XCTestCase {
    func attachNavigationScreenshot(_ name: String) {
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    /// „Seitenleiste anpassen“ in der Fußzeile: öffnet „Ansicht anpassen“ › „Seitenleiste“.
    func openSidebarOptions(in app: XCUIApplication) {
        let entry = app.buttons["sidebar.options"].firstMatch
        XCTAssertTrue(entry.waitForExistence(timeout: 5), "Fußzeile ohne „Seitenleiste anpassen“")
        entry.tap()
        XCTAssertTrue(app.navigationBars["Seitenleiste"].waitForExistence(timeout: 10), "Die Seite „Seitenleiste“ öffnet sich nicht")
    }

    func closeSidebarOptions(in app: XCUIApplication) {
        app.navigationBars["Seitenleiste"].buttons["Fertig"].tap()
        XCTAssertTrue(app.navigationBars["Seitenleiste"].waitForNonExistence(timeout: 5), "„Fertig“ schließt nicht")
        XCTAssertTrue(app.buttons["sidebar.options"].firstMatch.waitForExistence(timeout: 10), "Die Seitenleiste kommt nicht zurück")
    }

    /// Der Schalter sitzt am Ende der Zeile, ein Tipp auf die Mitte träfe sonst nur den Text.
    func setSwitch(_ title: String, to on: Bool, in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
        let toggle = app.switches[title].firstMatch
        XCTAssertTrue(toggle.waitForExistence(timeout: 5), "kein Schalter „\(title)“", file: file, line: line)
        let wanted = on ? "1" : "0"
        // ein langsamer Rechner verschluckt manchmal einen Tipp, dann noch einmal
        for _ in 0..<2 where toggle.value as? String != wanted {
            let inner = toggle.switches.firstMatch
            (inner.exists ? inner : toggle).tap()
            // der neue Wert erscheint erst nach der Bewegung des Schalters
            let switched = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value == %@", wanted), object: toggle)
            _ = XCTWaiter().wait(for: [switched], timeout: 5)
        }
        XCTAssertEqual(toggle.value as? String, wanted, "„\(title)“ lässt sich nicht umschalten", file: file, line: line)
    }
}
