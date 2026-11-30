import XCTest

/// Hilfen für die Navigations-UI-Tests (iPhone und iPad, Demo-Daten).
/// Lauf: `scripts/ui-nav-check.sh`.
extension XCTestCase {
    var isPad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    /// Startet die App mit Demo-Daten in der Hauptansicht `view` (`--view`, siehe `AppModel.swift`,
    /// Abschnitt `initialView`: alle, vermoegen, belege, geplant, lastschriften, abos …) und
    /// wartet, bis eine Navigationsleiste steht. Ein Sperr- oder Ladebildschirm hat keine.
    @discardableResult
    func launchApp(view: String = "alle", file: StaticString = #filePath, line: UInt = #line) -> XCUIApplication {
        continueAfterFailure = false
        let app = XCUIApplication()
        // Deutsch erzwingen: die Tests suchen deutsche Beschriftungen, egal in welcher Sprache der Simulator läuft
        app.launchArguments = ["--demo-seed", "--view", view, "-AppleLanguages", "(de)", "-AppleLocale", "de_DE"]
        app.launchEnvironment["GIROCRAB_DEMO_SEED"] = "1"
        app.launchEnvironment["GIROCRAB_NO_KEYCHAIN"] = "1"
        app.launch()
        XCTAssertTrue(app.navigationBars.firstMatch.waitForExistence(timeout: 30),
                      "Hauptansicht „\(view)“ erscheint nicht", file: file, line: line)
        return app
    }

    /// Öffnet die Seitenleiste: iPhone über „Zurück“, iPad über den Schalter links in der Navigationsleiste.
    func showSidebar(in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
        let back = app.buttons["BackButton"]
        let toggle = back.exists ? back : app.navigationBars.buttons.firstMatch
        XCTAssertTrue(toggle.waitForExistence(timeout: 5), "kein Schalter zur Seitenleiste", file: file, line: line)
        toggle.tap()
        XCTAssertTrue(app.staticTexts["Alle Konten"].waitForExistence(timeout: 10),
                      "Seitenleiste erscheint nicht", file: file, line: line)
    }

    /// Wischt `scrollView` nach oben, bis sich der sichtbare Inhalt nicht mehr ändert.
    /// `moved`: Zahl der Wischer, die etwas bewegt haben (0: nicht scrollbar).
    /// `reachedEnd`: false, wenn `maxSwipes` ausgeschöpft wurde, ohne dass der Inhalt stillstand.
    @discardableResult
    func scrollToEnd(of scrollView: XCUIElement, maxSwipes: Int = 60) -> (moved: Int, reachedEnd: Bool) {
        func state() -> String { scrollView.staticTexts.allElementsBoundByIndex.map(\.label).joined(separator: "|") }
        var moved = 0
        var last = state()
        for _ in 0..<maxSwipes {
            scrollView.swipeUp(velocity: .fast)
            let now = state()
            if now == last { return (moved, true) }
            moved += 1
            last = now
        }
        return (moved, false)
    }
}
