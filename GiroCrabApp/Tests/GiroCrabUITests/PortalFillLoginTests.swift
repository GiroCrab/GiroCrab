#if os(macOS)
import XCTest
import SwiftUI
import WebKit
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
