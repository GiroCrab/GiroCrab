import XCTest
import CoreGraphics
import GiroCrabCore
@testable import GiroCrabUI

/// Problem melden (#301): diagnostics are scrubbed, the issue URL stays short,
/// manual masks are burnt into the picture, and a capture never undoes a newer one.
@MainActor
final class BugReportTests: XCTestCase {
    private func entry(_ message: String, head: String = "2026-11-14 10:00 · FinTS · manual · failed") -> BugReport.LogLine {
        BugReport.LogLine(head: head, message: message)
    }

    private func info(log: [BugReport.LogLine] = []) -> BugReport.Info {
        BugReport.Info(appVersion: "0.6.2 (Build 14)", system: "macOS Version 15.1", architecture: "arm64",
                       language: "de_DE", demo: false, connectors: ["Comdirect (REST)", "Sparkasse (FinTS)"],
                       logLines: log)
    }

    func testPersonalRedactionImpliesAmounts() {
        XCTAssertEqual(ReportRedaction.amounts.effective, .amounts)
        XCTAssertEqual(ReportRedaction.personal.effective, [.personal, .amounts])
        XCTAssertEqual(ReportRedaction([.personal, .labels]).effective, [.personal, .amounts, .labels])
        XCTAssertEqual(ReportRedaction.personal.masking("12,00 €", .amounts), "•••")
        XCTAssertEqual(ReportRedaction.amounts.masking("Girokonto"), "Girokonto")
        XCTAssertEqual(ReportRedaction.labels.masking("12,00 €", .amounts), "12,00 €")
    }

    func testSmudgeBackgroundIgnoresTransparentPixels() throws {
        func image(_ rgba: [UInt8]) throws -> CGImage {
            var bytes = rgba
            let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
            let ctx = try XCTUnwrap(CGContext(data: &bytes, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                                              space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            return try XCTUnwrap(ctx.makeImage())
        }
        XCTAssertNil(RedactionSmudge.color(of: try image([0, 0, 0, 0]), at: .zero))
        XCTAssertNil(RedactionSmudge.color(of: try image([100, 100, 100, 128]), at: .zero))
        let white = try XCTUnwrap(RedactionSmudge.color(of: try image([255, 255, 255, 255]), at: .zero))
        XCTAssertEqual(white.components?.first ?? 0, 1, accuracy: 0.01)
    }

    func testHeaderKeepsVersionSystemAndConnectors() {
        let text = BugReport.diagnostics(info(), knownTerms: ["Sparkasse", "Giro"])
        XCTAssertTrue(text.contains("GiroCrab 0.6.2 (Build 14)"), text)
        XCTAssertTrue(text.contains("macOS Version 15.1 · arm64"), text)
        // Known terms only apply to log lines: the header has no user data.
        XCTAssertTrue(text.contains("Sparkasse (FinTS)"), text)
    }

    func testLogLinesLoseIbansNamesAmountsAndEmails() {
        let log = [entry("Konto DE89370400440532013000 von Erika Mustermann: Saldo 1.234,56 €, Kontakt erika@example.de")]
        let text = BugReport.diagnostics(info(log: log), knownTerms: ["Erika Mustermann"])
        for leak in ["DE89", "0532013000", "Erika", "1.234,56", "example.de"] {
            XCTAssertFalse(text.contains(leak), "\(leak) in \(text)")
        }
        XCTAssertTrue(text.contains("FinTS · manual · failed"), text)
    }

    func testAccountNamedLikeItsBankKeepsTheConnectorColumn() {
        let log = [entry("PayPal API: Zugriff verweigert", head: "2026-11-14 10:00 · PayPal · manual · failed"),
                   entry("")]
        let terms = BugReport.publicTermsRemoved(["PayPal", "Erika Mustermann", "erika mustermann", " "], banks: ["paypal"])
        XCTAssertEqual(terms, ["Erika Mustermann"])
        let text = BugReport.diagnostics(info(log: log), knownTerms: terms)
        XCTAssertTrue(text.contains("2026-11-14 10:00 · PayPal · manual · failed · PayPal API: Zugriff verweigert"), text)
        // the head is never sanitized, even with the bank as a term
        XCTAssertTrue(BugReport.diagnostics(info(log: log), knownTerms: ["PayPal"]).contains("· PayPal · manual"))
        XCTAssertTrue(text.hasSuffix("2026-11-14 10:00 · FinTS · manual · failed"), "an empty message keeps its line: \(text)")
    }

    func testIssueURLFitsAndDropsOldestLogLinesFirst() throws {
        // "·" and umlauts take 6 bytes each once percent-encoded
        let log = (0..<400).map { entry("Zeile \($0) · Zeitüberschreitung beim Verbindungsaufbau") }
        let url = BugReport.issueURL(info: info(log: log), knownTerms: [], withScreenshot: true)
        let items = try XCTUnwrap(URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems)
        let body = try XCTUnwrap(items.first { $0.name == "body" }?.value)
        XCTAssertEqual(url.host, "github.com")
        XCTAssertLessThanOrEqual(url.absoluteString.utf8.count, BugReport.maxURLLength)
        XCTAssertTrue(body.contains("Zeile 0 "), "newest line kept")
        XCTAssertFalse(body.contains("Zeile 399 "), "oldest line dropped")
        XCTAssertTrue(body.contains(BugReport.pasteHint))
        XCTAssertTrue(body.hasSuffix("```"), "code block closed")
    }

    func testPlusSignsSurviveGitHubsFormDecoding() throws {
        let url = BugReport.issueURL(info: info(log: [entry("", head: "2026-11-14 10:00 · FinTS · manual · ok · +12")]), knownTerms: [], withScreenshot: false)
        let query = try XCTUnwrap(URLComponents(url: url, resolvingAgainstBaseURL: false)?.percentEncodedQuery)
        XCTAssertFalse(query.contains("+"), query)
        XCTAssertTrue(query.contains("%2B12"), query)
    }

    func testBackticksInALogLineCannotEndTheCodeBlock() throws {
        let log = [entry("Antwort: ```json {} ``` @maintainer siehe #123")]
        let url = BugReport.issueURL(info: info(log: log), knownTerms: [], withScreenshot: false)
        let body = try XCTUnwrap(URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first { $0.name == "body" }?.value)
        XCTAssertTrue(body.contains("````text\n"), body)
        XCTAssertTrue(body.hasSuffix("\n````"), body)
    }

    func testOnlyCounterpartiesThatCanBeNamesBecomeTerms() {
        let terms = BugReport.counterpartyTerms(["Erika Mustermann", "Mustermann", "Müller", "Meier", "VISA", "Zinsen",
                                                 "Entgelt", "Online", "Gutschrift", "Kontoführung", "Lohn", "Ali",
                                                 "REWE Markt GmbH"])
        XCTAssertEqual(terms, ["Erika Mustermann", "Mustermann", "Müller", "Meier", "REWE Markt GmbH"])
    }

    func testIssueWithoutScreenshotHasNoPasteHint() throws {
        let url = BugReport.issueURL(info: info(), knownTerms: [], withScreenshot: false)
        let body = try XCTUnwrap(URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first { $0.name == "body" }?.value)
        XCTAssertFalse(body.contains(BugReport.pasteHint))
    }

    func testPresanitizedLogGivesTheSameIssue() {
        let log = [entry("Überweisung an Erika Mustermann abgelehnt")]
        let terms = ["Erika Mustermann"]
        let direct = BugReport.issueURL(info: info(log: log), knownTerms: terms, withScreenshot: true)
        let sanitized = BugReport.sanitizedLog(log, knownTerms: terms)
        XCTAssertEqual(sanitized, ["2026-11-14 10:00 · FinTS · manual · failed · Überweisung an [REDACTED] abgelehnt"])
        XCTAssertEqual(BugReport.issueURL(info: info(log: log), sanitizedLog: sanitized, sanitizedAppLog: [], withScreenshot: true), direct)
    }

    // MARK: app log (ADR 0007, #2171)

    private func appLogEntry(_ message: String, count: UInt32 = 1) -> AppLogEntry {
        AppLogEntry(firstSeenMs: 1_795_000_000_000, lastSeenMs: 1_795_200_000_000, count: count,
                    severity: .error, message: message)
    }

    func testAppLogIsAttachedByDefaultOnlyWithAVaultOpen() {
        var options = BugReport.Options()
        XCTAssertTrue(options.includesAppLog(vaultOpen: true))
        XCTAssertFalse(options.includesAppLog(vaultOpen: false))
        // a choice made in one state says nothing about the other
        options.includeAppLogWithoutVault = true
        options.includeAppLog = false
        XCTAssertFalse(options.includesAppLog(vaultOpen: true))
        XCTAssertTrue(options.includesAppLog(vaultOpen: false))
    }

    func testAppLogPassesTheVaultsKnownTerms() {
        var report = info()
        report.appLogLines = BugReport.appLogLines([
            appLogEntry("Tresor-Abgleich: Erika Mustermann nicht abgeschlossen", count: 3), appLogEntry("einmalig"),
        ])
        let lines = BugReport.diagnostics(report, knownTerms: ["Erika Mustermann"]).components(separatedBy: "\n")
        let year = "2026"
        let since = String(localized: "seit \(year)")
        XCTAssertFalse(lines.contains { $0.contains("Erika") }, "\(lines)")
        XCTAssertTrue(lines.contains { $0.contains("· error · 3× \(since)-") && $0.hasSuffix("[REDACTED] nicht abgeschlossen") }, "\(lines)")
        XCTAssertTrue(lines.contains { $0.hasSuffix("· error · einmalig") }, "\(lines)")
        // without entries no empty heading
        XCTAssertFalse(BugReport.diagnostics(info(), knownTerms: []).contains(String(localized: "App-Protokoll (neueste zuerst):")))
    }

    func testDemoReportNeverHasTheRealAppLog() {
        AppLog.shared.record(event: .vaultSyncFailed(step: .mergeSnapshot, cause: .wrongKey))
        let real = BugReport.appLogEntries(demo: false).first?.message // newest first
        XCTAssertNotNil(real)
        let demo = BugReport.appLogEntries(demo: true)
        XCTAssertFalse(demo.isEmpty)
        XCTAssertFalse(demo.contains { $0.message == real })
    }

    func testEveryLogLineOfADemoReportIsMarked() {
        for demo in [true, false] {
            var report = info(log: [entry("Abruf")])
            report.demo = demo
            report.appLogLines = BugReport.appLogLines([appLogEntry("App")])
            let lines = BugReport.diagnostics(report, knownTerms: []).components(separatedBy: "\n")
                .filter { $0.hasSuffix("· Abruf") || $0.hasSuffix("· App") }
            XCTAssertEqual(lines.count, 2)
            XCTAssertTrue(lines.allSatisfy { $0.hasPrefix("Demo · ") == demo }, "\(lines)")
        }
    }

    func testLongLogsLeaveRoomForTheNewestOfBoth() throws {
        let long = String(repeating: "ä", count: 200)
        var report = info(log: (0..<15).map { entry("Abruf\($0) \(long)") })
        report.appLogLines = BugReport.appLogLines((0..<40).map { appLogEntry("App\($0) \(long)") })
        XCTAssertEqual(report.appLogLines.count, Int(BugReport.logEntries))
        let url = BugReport.issueURL(info: report, knownTerms: [], withScreenshot: true)
        XCTAssertLessThanOrEqual(url.absoluteString.utf8.count, BugReport.maxURLLength)
        let body = try XCTUnwrap(URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first { $0.name == "body" }?.value)
        XCTAssertTrue(body.contains("Abruf0 ") && body.contains("App0 "), body)
        XCTAssertFalse(body.contains("Abruf14 ") || body.contains("App14 "), body)
    }

    func testMasksAreBlackInTheComposedImage() throws {
        let size = 40
        let ctx = try XCTUnwrap(CGContext(data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: 0,
                                          space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1))
        ctx.fill(CGRect(x: 0, y: 0, width: size, height: size))
        let white = try XCTUnwrap(ctx.makeImage())
        // top-left quarter
        let image = try XCTUnwrap(BugReport.compose(white, masks: [CGRect(x: 0, y: 0, width: 0.5, height: 0.5)]))
        XCTAssertEqual(pixel(image, x: 5, y: 5), 0, "masked: black")
        XCTAssertEqual(pixel(image, x: 30, y: 30), 255, "unmasked: white")
        XCTAssertEqual(pixel(image, x: 30, y: 5), 255, "top right stays white")
        XCTAssertNotNil(BugReport.png(image))
    }

    func testSupersededCaptureLeavesTheNewerRedactionInPlace() async {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let first = Task { await BugReport.captureMainWindow(model: model, redaction: .personal, settle: .milliseconds(20)) }
        await Task.yield()
        XCTAssertEqual(model.reportRedaction, .personal)
        let second = Task { await BugReport.captureMainWindow(model: model, redaction: [.personal, .labels], settle: .milliseconds(400)) }
        await Task.yield()
        guard case .superseded = await first.value else { return XCTFail("the older capture must report .superseded") }
        XCTAssertEqual(model.reportRedaction, [.personal, .labels], "the older capture must not reset a newer one")
        guard case .noWindow = await second.value else { return XCTFail("no main window in unit tests") }
        XCTAssertEqual(model.reportRedaction, [], "restored after the last capture")
    }

    func testOptionsRedactPersonalDataOutsideTheDemo() {
        // #384 carries these through "Andere Ansicht aufnehmen"; the own
        // vault is always redacted, whatever the demo-only switch says.
        let off = BugReport.Options(autoRedact: false, hideLabels: true, includeLog: false)
        XCTAssertEqual(off.redaction(demo: false), [.personal, .labels])
        XCTAssertEqual(off.redaction(demo: true), [.labels])
        XCTAssertEqual(BugReport.Options().redaction(demo: true), .personal)
    }

    @MainActor
    func testLockingEndsAPendingPick() {
        // #384: the capture bar must not come back after the next unlock.
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.reportPick = BugReport.Options(hideLabels: true)
        model.releaseVaultState()
        XCTAssertNil(model.reportPick)
    }

    /// Red channel of the pixel at (x, y), origin top left.
    private func pixel(_ image: CGImage, x: Int, y: Int) -> UInt8 {
        var data = [UInt8](repeating: 0, count: 4)
        let ctx = CGContext(data: &data, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                            space: CGColorSpace(name: CGColorSpace.sRGB)!,
                            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(image, in: CGRect(x: -x, y: -(image.height - 1 - y), width: image.width, height: image.height))
        return data[0]
    }
}
