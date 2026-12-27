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
                               "-sidebar.showArchived", "YES"] + extraArguments // jeder Test beginnt mit der ganzen Seitenleiste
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
