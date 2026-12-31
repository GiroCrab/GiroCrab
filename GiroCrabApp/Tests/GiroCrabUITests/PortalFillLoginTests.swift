#if os(macOS)
import XCTest
import SwiftUI
import WebKit
import GiroCrabCore
@testable import GiroCrabUI

/// Real WebKit, local HTML with a fictional host as base URL, ephemeral storage, no network.
@MainActor
final class PortalFillLoginTests: XCTestCase {
    private func withBrowser<T>(html: String, path: String = "/login",
                                action: @MainActor (PortalBrowser) async throws -> T) async throws -> T {
        _ = NSApplication.shared
        let browser = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(["portal.example"]),
            captureTraffic: false, websiteDataStore: .nonPersistent())
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 900, height: 650),
            styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        browser.webView.frame = window.contentLayoutRect
        window.contentView = browser.webView
        // Reihenfolge: erst Browser abbauen, dann die WebView aus dem Fenster lösen, dann schließen.
        // Sonst wird die WebView aus einem Fenster heraus zerlegt (KVO-Absturz in WebKit/ScreenTime, #2545).
        defer {
            browser.teardown()
            window.contentView = nil
            window.close()
        }
        browser.webView.loadHTMLString("<html><body><script>window.fixtureReady=true;</script>" + html + "</body></html>",
                                       baseURL: URL(string: "https://portal.example" + path)!)
        var loaded = false
        for _ in 0..<200 {
            if (try? await browser.webView.evaluateJavaScript("window.fixtureReady") as? Bool) == true,
               !browser.webView.isLoading, browser.currentURL?.path == path { loaded = true; break }
            try await Task.sleep(for: .milliseconds(20))
        }
        XCTAssertTrue(loaded)
        return try await action(browser)
    }

    private func fill(existingUser: String, user: String = "fiktiv") async throws -> (Bool, String, String) {
        try await withBrowser(html: """
        <form><input id="user" name="username" value="\(existingUser)"><input id="pw" type="password"></form>
        """) { browser in
            if !presetPassword.isEmpty {
                _ = try await browser.webView.evaluateJavaScript("document.getElementById('pw').value = '\(presetPassword)'")
            }
            let result = await browser.fillLogin(user: user, password: "fiktiv-pw", onlyHost: onlyHost)
            let u = try await browser.webView.evaluateJavaScript("document.getElementById('user').value") as? String ?? ""
            let p = try await browser.webView.evaluateJavaScript("document.getElementById('pw').value") as? String ?? ""
            return (result, u, p)
        }
    }

    private var onlyHost: String?

    /// A password the user typed before the autofill ran (empty: none).
    private var presetPassword = ""

    func testVisaPagerPausesForSMSDialogAndResumesAfterItCloses() async throws {
        try await withBrowser(html: """
        <script>window.moreClicks = 0; window.authClicks = 0;</script>
        <button onclick="window.moreClicks++">Mehr anzeigen</button>
        <button>Umsätze anzeigen</button>
        <div id="sms" role="dialog" aria-modal="true">
          <input type="text" autocomplete="one-time-code">
          <button onclick="window.authClicks++">Weiter</button>
          <button disabled onclick="window.authClicks++">Bestätigen</button>
        </div>
        """, path: "/transactions") { browser in
            let paused = await browser.pager(clickMore: true)
            XCTAssertTrue(paused.readable)
            XCTAssertTrue(paused.more)
            XCTAssertTrue(paused.interaction.active)
            XCTAssertTrue(paused.interaction.modal)
            XCTAssertTrue(paused.interaction.codeField)
            XCTAssertTrue(paused.interaction.nextVisible)
            XCTAssertTrue(paused.interaction.nextEnabled)
            XCTAssertTrue(paused.interaction.confirmVisible)
            XCTAssertFalse(paused.interaction.confirmEnabled)
            XCTAssertTrue(paused.labels.isEmpty)
            let before = try await browser.webView.evaluateJavaScript("window.moreClicks") as? Int
            XCTAssertEqual(before, 0)
            _ = try await browser.webView.evaluateJavaScript("document.getElementById('sms').hidden = true")
            let probe = await browser.pager(clickMore: false)
            XCTAssertTrue(probe.readable)
            XCTAssertFalse(probe.interaction.active)
            XCTAssertTrue(probe.interaction.nextPresent)
            XCTAssertFalse(probe.interaction.nextVisible)
            let unchanged = try await browser.webView.evaluateJavaScript("window.moreClicks") as? Int
            XCTAssertEqual(unchanged, 0)
            let resumed = await browser.pager(clickMore: true)
            XCTAssertTrue(resumed.more)
            XCTAssertFalse(resumed.interaction.active)
            let after = try await browser.webView.evaluateJavaScript("window.moreClicks") as? Int
            let auth = try await browser.webView.evaluateJavaScript("window.authClicks") as? Int
            XCTAssertEqual(after, 1)
            XCTAssertEqual(auth, 0)
        }
    }

    /// The portal can expose a disabled confirmation without an accessible dialog
    /// role or a visible "Weiter" control. It still must not page in the background.
    func testVisaPagerPausesForDisabledConfirmationWithoutDialogRole() async throws {
        try await withBrowser(html: """
        <script>window.moreClicks = 0;</script>
        <button onclick="window.moreClicks++">Mehr anzeigen</button>
        <div><input type="tel"><input type="submit" value="Bestätigen" disabled></div>
        """, path: "/transactions") { browser in
            let paused = await browser.pager(clickMore: true)
            XCTAssertTrue(paused.readable)
            XCTAssertTrue(paused.interaction.active)
            XCTAssertFalse(paused.interaction.modal)
            XCTAssertTrue(paused.interaction.numericField)
            XCTAssertFalse(paused.interaction.nextPresent)
            XCTAssertTrue(paused.interaction.confirmPresent)
            XCTAssertTrue(paused.interaction.confirmVisible)
            XCTAssertFalse(paused.interaction.confirmEnabled)
            let clicks = try await browser.webView.evaluateJavaScript("window.moreClicks") as? Int
            XCTAssertEqual(clicks, 0)
        }
    }

    func testVisaPagerPausesForCodeFieldBeforeConfirmationAppears() async throws {
        try await withBrowser(html: """
        <script>window.moreClicks = 0;</script>
        <button onclick="window.moreClicks++">Mehr anzeigen</button>
        <input autocomplete="one-time-code"><button aria-disabled="true">Weiter</button>
        """, path: "/transactions") { browser in
            let paused = await browser.pager(clickMore: true)
            XCTAssertTrue(paused.readable)
            XCTAssertTrue(paused.interaction.active)
            XCTAssertTrue(paused.interaction.codeField)
            XCTAssertTrue(paused.interaction.nextVisible)
            XCTAssertFalse(paused.interaction.nextEnabled)
            XCTAssertFalse(paused.interaction.confirmPresent)
            let clicks = try await browser.webView.evaluateJavaScript("window.moreClicks") as? Int
            XCTAssertEqual(clicks, 0)
        }
    }

    func testVisaPagerRecognizesDisabledPagingAndWaitsForTraffic() async throws {
        try await withBrowser(html: """
        <script>window.moreClicks = 0; window.__gcVisaPending = 1;</script>
        <button id="more" onclick="window.moreClicks++">Mehr anzeigen</button>
        <button disabled>Umsätze anzeigen</button>
        """, path: "/transactions") { browser in
            let pending = await browser.pager(clickMore: true)
            XCTAssertTrue(pending.trafficPending)
            XCTAssertTrue(pending.older)
            XCTAssertFalse(pending.olderEnabled)
            XCTAssertTrue(pending.more)
            XCTAssertTrue(pending.moreEnabled)
            let before = try await browser.webView.evaluateJavaScript("window.moreClicks") as? Int
            XCTAssertEqual(before, 0)
            _ = try await browser.webView.evaluateJavaScript(
                "window.__gcVisaPending = 0; document.getElementById('more').disabled = true")
            let disabled = await browser.pager(clickMore: true)
            XCTAssertFalse(disabled.trafficPending)
            XCTAssertTrue(disabled.more)
            XCTAssertFalse(disabled.moreEnabled)
            XCTAssertTrue(disabled.older)
            XCTAssertFalse(disabled.olderEnabled)
            let after = try await browser.webView.evaluateJavaScript("window.moreClicks") as? Int
            XCTAssertEqual(after, 0)
            // Reactivation resumes ordinary paging; the authentication button
            // remains visible but is never clicked automatically.
            _ = try await browser.webView.evaluateJavaScript("document.getElementById('more').disabled = false")
            let resumed = await browser.pager(clickMore: true)
            XCTAssertTrue(resumed.moreEnabled)
            XCTAssertTrue(resumed.older)
            XCTAssertFalse(resumed.olderEnabled)
            let resumedClicks = try await browser.webView.evaluateJavaScript("window.moreClicks") as? Int
            XCTAssertEqual(resumedClicks, 1)
        }
    }

    func testEmptyUserFieldIsFilledTogetherWithPassword() async throws {
        let (ok, user, pw) = try await fill(existingUser: "")
        XCTAssertTrue(ok)
        XCTAssertEqual(user, "fiktiv")
        XCTAssertEqual(pw, "fiktiv-pw")
    }

    func testMatchingUserFieldKeepsUserAndFillsPassword() async throws {
        let (ok, user, pw) = try await fill(existingUser: "fiktiv")
        XCTAssertTrue(ok)
        XCTAssertEqual(user, "fiktiv")
        XCTAssertEqual(pw, "fiktiv-pw")
    }

    // another user signs in: nothing is written and the autofill ends (true), so the
    // poll does not try this page again every 1.5 s
    func testDifferentUserFieldEndsAutofillAndWritesNothing() async throws {
        let (ok, user, pw) = try await fill(existingUser: "anderer")
        XCTAssertTrue(ok)
        XCTAssertEqual(user, "anderer")
        XCTAssertEqual(pw, "")
    }

    // the page changed to another allowed host while the vault was read (#2244)
    func testAnotherHostThanTheRequiredOneGetsNothing() async throws {
        onlyHost = "sso.portal.example"
        let (ok, user, pw) = try await fill(existingUser: "")
        XCTAssertFalse(ok)
        XCTAssertEqual(user, "")
        XCTAssertEqual(pw, "")
    }

    func testTheRequiredHostIsFilled() async throws {
        onlyHost = "portal.example"
        let (ok, _, pw) = try await fill(existingUser: "")
        XCTAssertTrue(ok)
        XCTAssertEqual(pw, "fiktiv-pw")
    }

    // Commerzbank cards: the code of the second factor is asked for on the sign-in address
    func testSignInPathNeverFillsCodeFields() async throws {
        let form = "<form><input id='user' name='username'><input id='pw' type='password'></form>"
        let code = "<form><input name='username'>" + String(repeating: "<input type='password' maxlength='1'>", count: 6) + "</form>"
        for (html, path, expected) in [(form, "/login-business", true), (form, "/other", false), (code, "/login-business", false),
                                       ("<form><input name='username'><input type='password' maxlength='1'></form>", "/login-business", false),
                                       ("<form><input name='username'><input type='password' maxlength='6'></form>", "/login-business", false),
                                       ("<form><input name='username'><input type='password' autocomplete='one-time-code'></form>", "/login-business", false),
                                       ("<form><input type='password'></form>", "/login-business", false)] {
            try await withBrowser(html: html, path: path) { browser in
                let filled = await browser.fillLogin(user: "fiktiv", password: "fiktiv-pw", signInPath: "/login-business")
                XCTAssertEqual(filled, expected, html)
                let typed = try await browser.webView.evaluateJavaScript(
                    "Array.from(document.querySelectorAll('input')).some(i => i.value !== '')") as? Bool
                XCTAssertEqual(typed, expected, html)
                let password = try await browser.webView.evaluateJavaScript(
                    "Array.from(document.querySelectorAll('input[type=password]')).map(i => i.value).join('')") as? String
                XCTAssertEqual(password, expected ? "fiktiv-pw" : "", html)
            }
        }
    }

    func testSignInFormIsCheckedAgainAfterTheUsernameEvents() async throws {
        // the field becomes a code field, or a text field next to a new password field
        for change in ["pw.maxLength = 1", "pw.type = 'text'; pw.insertAdjacentHTML('afterend', '<input type=password>')"] {
            try await withBrowser(html: """
            <form><input name="username" oninput="const pw = document.getElementById('pw'); \(change)"><input id="pw" type="password"></form>
            """, path: "/login-business") { browser in
                let filled = await browser.fillLogin(user: "fiktiv", password: "fiktiv-pw", signInPath: "/login-business")
                XCTAssertFalse(filled, change)
                let password = try await browser.webView.evaluateJavaScript("document.getElementById('pw').value") as? String
                XCTAssertEqual(password, "", change)
            }
        }
    }

    func testTypedPasswordIsNotOverwritten() async throws {
        presetPassword = "selbst-getippt"
        let (ok, user, pw) = try await fill(existingUser: "")
        XCTAssertTrue(ok)
        XCTAssertEqual(user, "fiktiv")
        XCTAssertEqual(pw, "selbst-getippt")
    }

    func testPasswordAppearingAfterUsernameIsFilledOnNextPoll() async throws {
        try await withBrowser(html: """
        <form><input id="user" autocomplete="username"><input id="pw" type="password" hidden></form>
        """) { browser in
            let first = await browser.fillLogin(user: "fiktiv", password: "fiktiv-pw", usernameFirst: true)
            XCTAssertFalse(first)
            let user = try await browser.webView.evaluateJavaScript("document.getElementById('user').value") as? String
            XCTAssertEqual(user, "fiktiv")
            _ = try await browser.webView.evaluateJavaScript("document.getElementById('pw').hidden = false")
            let second = await browser.fillLogin(user: "fiktiv", password: "fiktiv-pw", usernameFirst: true)
            XCTAssertTrue(second)
            let password = try await browser.webView.evaluateJavaScript("document.getElementById('pw').value") as? String
            XCTAssertEqual(password, "fiktiv-pw")
        }
    }

    func testLoginFormAfterSessionExpiryOnSameURL() async throws {
        try await withBrowser(html: "<main>Übersicht</main>", path: "/transactions") { browser in
            XCTAssertFalse(browser.onLoginPage)
            var attempt = PortalWebSheet.StoredLoginAttempt()
            attempt.finished = true
            let before = await browser.hasLoginForm()
            XCTAssertEqual(before, false)
            XCTAssertFalse(attempt.shouldFill(loginPage: before == true, settled: before != nil))
            _ = try await browser.webView.evaluateJavaScript("""
            document.body.innerHTML = '<form><input name="username"><input id="pw" type="password" hidden></form>';
            """)
            let wrongHost = await browser.hasLoginForm(onlyHost: "other.example")
            XCTAssertEqual(wrongHost, false)
            let rejected = await browser.fillLogin(user: "fiktiv", password: "fiktiv-pw",
                                                   onlyHost: "other.example", requireLoginForm: true)
            XCTAssertFalse(rejected)
            let after = await browser.hasLoginForm(onlyHost: "portal.example")
            XCTAssertEqual(after, true)
            XCTAssertTrue(attempt.shouldFill(loginPage: after == true, settled: after != nil))
            attempt.finished = await browser.fillLogin(user: "fiktiv", password: "fiktiv-pw",
                                                       usernameFirst: true, requireLoginForm: true)
            XCTAssertFalse(attempt.finished)
            _ = try await browser.webView.evaluateJavaScript("document.getElementById('pw').hidden = false")
            XCTAssertTrue(attempt.shouldFill(loginPage: true, settled: true))
            attempt.finished = await browser.fillLogin(user: "fiktiv", password: "fiktiv-pw",
                                                       usernameFirst: true, requireLoginForm: true)
            XCTAssertTrue(attempt.finished)
            XCTAssertFalse(attempt.shouldFill(loginPage: true, settled: true))
            let password = try await browser.webView.evaluateJavaScript("document.getElementById('pw').value") as? String
            XCTAssertEqual(password, "fiktiv-pw")
        }
    }

    private func segmentedCode(email: String = "max@example.com", label: String = "Zugangscode",
                               attribute: String = "", preset: String = "") -> String {
        "<h2>Hallo \(email)</h2><button>Bearbeiten</button><form onsubmit='window.submitted=true; return false'>"
            + "<label>\(label)</label><input type='tel' maxlength='1' value='\(preset)' \(attribute)>"
            + String(repeating: "<input type='tel' maxlength='1' \(attribute)>", count: 3)
            + "<a href='#forgot'>Zugangscode vergessen?</a><button type='submit'>Login</button></form>"
    }

    private func fillSegmentedCode(html: String, path: String = "/login",
                                   entry: String = "https://portal.example/login") async throws -> (Bool, [String], Bool) {
        try await withBrowser(html: html, path: path) { browser in
            let filled = await browser.fillLogin(user: "max@example.com", password: "0123",
                usernameFirst: true, codeEntryURL: URL(string: entry))
            let values = try await browser.webView.evaluateJavaScript(
                "Array.from(document.querySelectorAll('input[type=tel]')).map(i => i.value)") as? [String] ?? []
            let submitted = try await browser.webView.evaluateJavaScript("window.submitted === true") as? Bool ?? false
            return (filled, values, submitted)
        }
    }

    func testAmazonVisaSegmentedAccessCodeFillsWithoutSubmitting() async throws {
        let (filled, digits, submitted) = try await fillSegmentedCode(html: segmentedCode())
        XCTAssertTrue(filled)
        XCTAssertEqual(digits, ["0", "1", "2", "3"])
        XCTAssertFalse(submitted)
    }

    func testSegmentedAccessCodeAcceptsCaseInsensitiveEmail() async throws {
        for email in ["MAX@example.com", "max@EXAMPLE.COM", "Max@Example.COM"] {
            let (filled, digits, submitted) = try await fillSegmentedCode(html: segmentedCode(email: email))
            XCTAssertTrue(filled)
            XCTAssertEqual(digits, ["0", "1", "2", "3"])
            XCTAssertFalse(submitted)
        }
    }

    func testSegmentedAccessCodeNeverFillsUnverifiedAccountOr2FA() async throws {
        for html in [segmentedCode(email: "other@example.com"),
                     segmentedCode(email: "max@other.example"),
                     segmentedCode(email: "max+other@example.com"),
                     segmentedCode(label: "Einmalcode"),
                     segmentedCode(label: "Code"),
                     segmentedCode(attribute: "autocomplete='one-time-code'"),
                     segmentedCode(email: "not-an-email"),
                     segmentedCode() + "<p>SMS-Code</p>"] {
            let (_, digits, submitted) = try await fillSegmentedCode(html: html)
            XCTAssertEqual(digits, ["", "", "", ""])
            XCTAssertFalse(submitted)
        }
        let (_, wrongPath, _) = try await fillSegmentedCode(html: segmentedCode(), path: "/transactions")
        XCTAssertEqual(wrongPath, ["", "", "", ""])
        let (_, wrongHost, _) = try await fillSegmentedCode(html: segmentedCode(), entry: "https://other.example/login")
        XCTAssertEqual(wrongHost, ["", "", "", ""])
        let (_, partial, _) = try await fillSegmentedCode(html: segmentedCode(preset: "9"))
        XCTAssertEqual(partial, ["9", "", "", ""])
    }

    /// The form of quirion's sign-in page (#3961), invented values: filled, never submitted.
    private let quirionForm = """
        <form onsubmit="window.submitted=true; return false">
        <input id="username" name="username" type="text" autocomplete="username">
        <input id="password" name="password" type="password" autocomplete="current-password">
        <button type="submit">Login</button><button type="button">Passwort vergessen</button></form>
        """

    private func fillQuirion(html: String, onlyHost: String = "portal.example") async throws -> (Bool, [String], Bool) {
        try await withBrowser(html: html) { browser in
            let filled = await browser.fillLogin(user: "max@example.com", password: "fiktiv-pw",
                                                 onlyHost: onlyHost, requireLoginForm: true)
            let values = try await browser.webView.evaluateJavaScript(
                "Array.from(document.querySelectorAll('input')).map(i => i.value)") as? [String] ?? []
            let submitted = try await browser.webView.evaluateJavaScript("window.submitted === true") as? Bool ?? false
            return (filled, values, submitted)
        }
    }

    func testQuirionLoginIsFilledButNotSubmitted() async throws {
        let (filled, values, submitted) = try await fillQuirion(html: quirionForm)
        XCTAssertTrue(filled)
        XCTAssertEqual(values, ["max@example.com", "fiktiv-pw"])
        XCTAssertFalse(submitted)
    }

    func testFilledQuirionLoginIsSubmittedOnce() async throws {
        let html = quirionForm.replacingOccurrences(of: "window.submitted=true", with: "window.count=(window.count||0)+1")
        try await withBrowser(html: html) { browser in
            func count() async throws -> Int { try await browser.webView.evaluateJavaScript("window.count || 0") as? Int ?? -1 }
            func fill() async -> Bool {
                await browser.fillLogin(user: "max@example.com", password: "fiktiv-pw", onlyHost: "portal.example", requireLoginForm: true)
            }
            // typed by the user, not filled in by GiroCrab
            _ = try await browser.webView.evaluateJavaScript("username.value = 'max@example.com'; password.value = 'getippt'; 1")
            _ = await fill()
            var sent = await browser.submitFilledLogin(onlyHost: "portal.example")
            XCTAssertFalse(sent)

            _ = try await browser.webView.evaluateJavaScript("password.value = ''; 1")
            _ = await fill()
            sent = await browser.submitFilledLogin(onlyHost: "banking.quirion.de")
            XCTAssertFalse(sent, "other host")
            _ = try await browser.webView.evaluateJavaScript("username.value = 'erika@example.com'; 1")
            sent = await browser.submitFilledLogin(onlyHost: "portal.example")
            XCTAssertFalse(sent, "other user")
            var clicks = try await count()
            XCTAssertEqual(clicks, 0)

            _ = try await browser.webView.evaluateJavaScript("username.value = 'max@example.com'; 1")
            sent = await browser.submitFilledLogin(onlyHost: "portal.example")
            XCTAssertTrue(sent)
            sent = await browser.submitFilledLogin(onlyHost: "portal.example")
            XCTAssertFalse(sent, "never twice")
            clicks = try await count()
            XCTAssertEqual(clicks, 1)
        }
    }

    func testQuirionLoginEditedOrReplacedSinceIsNotSubmitted() async throws {
        for change in ["password.value = 'anders'; password.dispatchEvent(new Event('input', {bubbles: true}))",
                       "var p = password.cloneNode(); p.value = 'fremd'; password.replaceWith(p)",
                       "var u = username.cloneNode(); u.value = 'max@example.com'; username.replaceWith(u)"] {
            try await withBrowser(html: quirionForm) { browser in
                let filled = await browser.fillLogin(user: "max@example.com", password: "fiktiv-pw", onlyHost: "portal.example", requireLoginForm: true)
                XCTAssertTrue(filled)
                _ = try await browser.webView.evaluateJavaScript(change + "; 1")
                let sent = await browser.submitFilledLogin(onlyHost: "portal.example")
                XCTAssertFalse(sent, change)
            }
        }
    }

    func testABugReportCaptureCountsAsRedactedNow() throws {
        let before = ReportRedactionState.shared.current
        defer { ReportRedactionState.shared.current = before }
        ReportRedactionState.shared.current = []
        try XCTSkipIf(PortalWebSheet.redactedNow(), "privacy mode is on here")
        ReportRedactionState.shared.current = .personal
        XCTAssertTrue(PortalWebSheet.redactedNow(), "nothing is filled or submitted")
    }

    func testHiddenQuirionFetchShowsItsWindowOnlyWhenStuck() {
        func needs(_ filled: Bool, _ submitted: Bool, _ polls: Int) -> Bool {
            QuirionSession.needsUser(loginFilled: filled, loginSubmitted: submitted, idlePolls: polls)
        }
        XCTAssertFalse(needs(false, false, 10), "the page is still loading")
        XCTAssertTrue(needs(false, false, 25))
        XCTAssertFalse(needs(true, false, 1))
        XCTAssertTrue(needs(true, false, 5), "the form did not take the login")
        XCTAssertFalse(needs(true, true, 5), "the portal is signing in")
        XCTAssertTrue(needs(true, true, 12), "code, approval or rejected password")
    }

    func testQuirionWindowFollowsTheSession() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        func add(_ kind: ConnectorKind) throws -> BankConnection {
            let id = try vault.addBankConnection(connector: kind, displayName: "Test", loginName: "demo")
            return try XCTUnwrap(try vault.listBankConnections().first { $0.id == id })
        }
        let airPlus = try add(.airPlus), quirion = try add(.quirion)
        model.webLoginConnection = airPlus
        XCTAssertEqual(model.presentedWebLogin?.id, airPlus.id, "other portals open their window at once")

        XCTAssertTrue(model.setConnectionPin(quirion.id, "fiktiv-pw"))
        try vault.setDocumentsFetch(connectionId: quirion.id, enabled: false)
        model.connections = try vault.listBankConnections()
        let session = QuirionSession(connection: quirion, model: model, dataStore: .nonPersistent())   // not started: no login, no polling
        defer { session.stop() }
        XCTAssertTrue(session.hidden)
        XCTAssertFalse(session.includeDocuments, "follows „Dokumente abrufen“")
        model.webLoginConnection = quirion
        model.quirionSession = session
        XCTAssertNil(model.presentedWebLogin)
        session.show()
        XCTAssertEqual(model.presentedWebLogin?.id, quirion.id)

        model.webLoginConnection = nil
        XCTAssertNil(model.quirionSession, "ends at once, not with the next view update")
        model.quirionSession = session
        model.webLoginConnection = quirion

        XCTAssertTrue(model.setConnectionPin(quirion.id, nil))
        let unsaved = QuirionSession(connection: quirion, model: model, dataStore: .nonPersistent())
        defer { unsaved.stop() }
        XCTAssertFalse(unsaved.hidden, "without a stored login the user signs in")

        model.releaseVaultState()   // what `lock()` runs (it leaves a demo vault open)
        XCTAssertNil(model.quirionSession, "no session keeps running behind the lock")

        model.webLoginConnection = quirion
        model.quirionSession = unsaved
        model.useVault(vault, demo: true)
        XCTAssertNil(model.webLoginConnection, "ids repeat across vaults")
        XCTAssertNil(model.quirionSession)
    }

    /// Closing waits for bookings being stored, and never ends a login that took over meanwhile.
    func testClosingAQuirionFetchWaitsForItsImport() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        let id = try vault.addBankConnection(connector: .quirion, displayName: "Test", loginName: "demo")
        let quirion = try XCTUnwrap(try vault.listBankConnections().first { $0.id == id })
        func open() -> QuirionSession {
            let session = QuirionSession(connection: quirion, model: model, dataStore: .nonPersistent())
            model.webLoginConnection = quirion
            model.quirionSession = session
            return session
        }
        let first = open()
        first.importing = true
        first.closeByUser()
        XCTAssertNotNil(model.webLoginConnection)
        model.webLoginConnection = nil   // a lock or vault switch ends it at once
        let second = open()
        XCTAssertTrue(first.endIfWanted())
        XCTAssertTrue(model.quirionSession === second, "the retired fetch closed the new one")
        second.closeByUser()
        XCTAssertNil(model.webLoginConnection)

        _ = open()
        model.resetQuirionSession(quirion)   // the stored e-mail changed
        XCTAssertNil(model.quirionSession, "the former user's page stayed open")
        XCTAssertNil(model.webLoginConnection)
    }

    /// "Speichern & abrufen" with a changed e-mail while a fetch is open: login closed and opened in
    /// one view update, which sees no change of its id. The new fetch must start all the same.
    func testAFetchRightAfterAChangedQuirionEmailGetsItsSession() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.bankingPolicy = BankingPolicy(publicKeys: [], store: MemoryBankingPolicyStore(),
                                            fetcher: nil, bundled: nil, distribution: .developerID,
                                            bundleVersion: "1")
        clearBankingBlock()  // the policy check cannot reach the network in a test run
        defer { clearBankingBlock() }
        let vault = try XCTUnwrap(model.vault)
        let id = try vault.addBankConnection(connector: .quirion, displayName: "Test", loginName: "kunde")
        let quirion = try XCTUnwrap(try vault.listBankConnections().first { $0.id == id })
        try vault.deleteBankConnection(connectionId: id)   // a login the vault does not know gets a web store that keeps nothing
        model.demoActive = false   // stands in for the own vault: the demo has no portal logins
        let former = QuirionSession(connection: quirion, model: model, dataStore: .nonPersistent())
        model.webLoginConnection = quirion
        model.quirionSession = former

        model.resetQuirionSession(quirion)
        model.connections = [quirion]
        model.showSettings = true   // on iPhone and iPad its window could not show over them
        model.requestFullSync(quirion)
        XCTAssertTrue(!model.showSettings && model.webLoginConnection == nil)
        model.settingsDismissed()
        for _ in 0..<100 where model.quirionSession == nil { try await Task.sleep(for: .milliseconds(50)) }
        let session = try XCTUnwrap(model.quirionSession, "the login stays open without a fetch and blocks the scheduled ones")
        XCTAssertFalse(session === former)
        model.webLoginConnection = nil   // ends it
        XCTAssertNil(model.quirionSession)
    }

    func testQuirionLoggedOutPage() {
        for (url, expected) in [("https://banking.quirion.de/logout/inactivity", true), ("https://banking.quirion.de/logout/", true),
                                ("https://banking.quirion.de/login/", false), ("https://example.com/logout", false)] {
            XCTAssertEqual(QuirionScripts.isLoggedOutPage(URL(string: url)), expected, url)
        }
    }

    func testQuirionLoginLeavesCodeStepAndOtherHostsAlone() async throws {
        let (code, codeValues, _) = try await fillQuirion(
            html: "<form><input name='code' autocomplete='one-time-code'><button type='submit'>Weiter</button></form>")
        XCTAssertFalse(code)
        XCTAssertEqual(codeValues, [""])
        let (other, otherValues, _) = try await fillQuirion(html: quirionForm, onlyHost: "banking.quirion.de")
        XCTAssertFalse(other)
        XCTAssertEqual(otherValues, ["", ""])
    }

    func testDOMOnlyLoginDoesNotFillPasswordChangeForm() async throws {
        try await withBrowser(html: """
        <form><input name="username"><input id="pw" type="password" autocomplete="new-password"></form>
        """, path: "/settings") { browser in
            let detected = await browser.hasLoginForm()
            XCTAssertEqual(detected, false)
            let filled = await browser.fillLogin(user: "fiktiv", password: "fiktiv-pw", requireLoginForm: true)
            XCTAssertFalse(filled)
            let password = try await browser.webView.evaluateJavaScript("document.getElementById('pw').value") as? String
            XCTAssertEqual(password, "")
        }
    }
}
#endif
