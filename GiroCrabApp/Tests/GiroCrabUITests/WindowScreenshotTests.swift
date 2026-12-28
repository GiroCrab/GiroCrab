#if os(macOS)
import AppKit
import XCTest
@testable import GiroCrabUI

@MainActor
final class WindowScreenshotTests: XCTestCase {
    private final class CaptureWindow: NSWindow {
        var key = false
        var main = false
        var testAttachedSheet: NSWindow?
        var activationCount = 0
        override var isKeyWindow: Bool { key }
        override var isMainWindow: Bool { main }
        override var attachedSheet: NSWindow? { testAttachedSheet }
        override func makeKeyAndOrderFront(_ sender: Any?) { activationCount += 1 }
    }

    func testActiveAndInactiveModesUseOnlyTheRequestedActivation() {
        for value in [nil, "0", "true", "1"] as [String?] {
            let window = CaptureWindow()
            var activates = 0, deactivates = 0
            let environment = value.map { ["GIROCRAB_SCREENSHOT_INACTIVE": $0] } ?? [:]
            let inactive = WindowScreenshot.prepareNativeCapture(window: window, environment: environment,
                activate: { activates += 1 }, deactivate: { deactivates += 1 })
            XCTAssertEqual(inactive, value == "1")
            XCTAssertEqual(activates, inactive ? 0 : 1)
            XCTAssertEqual(deactivates, inactive ? 1 : 0)
            XCTAssertEqual(window.activationCount, inactive ? 0 : 1)
        }
    }

    func testCaptureFollowsSheetsAndReportsTargetAndParentIndependently() {
        let parent = CaptureWindow(), sheet = CaptureWindow(), nested = CaptureWindow()
        parent.main = true
        sheet.key = true
        XCTAssertTrue(WindowScreenshot.captureTarget(for: parent) === parent)
        parent.testAttachedSheet = sheet
        XCTAssertTrue(WindowScreenshot.captureTarget(for: parent) === sheet)
        XCTAssertEqual(WindowScreenshot.captureState(target: sheet, parent: parent),
            "screenshot target key=true, main=false; parent key=false, main=true")
        sheet.testAttachedSheet = nested
        XCTAssertTrue(WindowScreenshot.captureTarget(for: parent) === nested)
        XCTAssertEqual(WindowScreenshot.captureState(target: nested, parent: parent),
            "screenshot target key=false, main=false; parent key=false, main=true")
    }

    func testScreenshotWindowSelectsOnlyTheNamedWindow() {
        let ids = ["main-1", "com_apple_SwiftUI_Settings_window", "rule-editor", "bug-report"]
        func picked(_ named: String?, settings: Bool = false) -> [String] {
            ids.filter { WindowScreenshot.isWanted(identifier: $0, width: 900, named: named, settings: settings) }
        }
        XCTAssertEqual(picked("rules"), ["rule-editor"])
        XCTAssertEqual(picked("report"), ["bug-report"])
        XCTAssertEqual(picked("unknown"), [], "a typo must not capture another window")
        XCTAssertEqual(picked(nil), ["main-1"])
        XCTAssertEqual(picked(nil, settings: true), ["com_apple_SwiftUI_Settings_window"])
        let options = LaunchOptions(arguments: ["--screenshot-window", "Rules"], environment: [:])
        XCTAssertEqual(options.screenshotWindow, "rules")
    }

    func testCaptureStateLogDoesNotExposeWindowTitles() {
        let parent = CaptureWindow(), target = CaptureWindow()
        parent.title = "Max Mustermann – DE89370400440532013000"
        target.title = "Beleg – 123,45 EUR"
        for active in [false, true] {
            target.key = active
            let log = WindowScreenshot.captureState(target: target, parent: parent)
            XCTAssertFalse(log.contains(parent.title))
            XCTAssertFalse(log.contains(target.title))
            XCTAssertEqual(log, "screenshot target key=\(active), main=false; parent key=false, main=false")
        }
    }
}
#endif
