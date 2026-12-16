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

    func testCodeStepWithFixedEmailAfterSessionExpiry() async throws {
        for field in [
            "<input type='email' readonly value='max@example.com'>",
            "<input type='email' disabled value='max@example.com'>",
            "<span>max@example.com</span>"
        ] {
            try await withBrowser(html: "<form>\(field)<input id='pw' type='password' autocomplete='current-password'></form>",
                                  path: "/transactions") { browser in
                let detected = await browser.hasLoginForm(onlyHost: "portal.example", usernameFirst: true)
                XCTAssertEqual(detected, true)
                let filled = await browser.fillLogin(user: "max@example.com", password: "fake-code",
                    onlyHost: "portal.example", usernameFirst: true, requireLoginForm: true)
                XCTAssertTrue(filled)
                let code = try await browser.webView.evaluateJavaScript("document.getElementById('pw').value") as? String
                XCTAssertEqual(code, "fake-code")
                let account = try await browser.webView.evaluateJavaScript(
                    "document.querySelector('input[type=email], span').value || document.querySelector('span').textContent") as? String
                XCTAssertEqual(account, "max@example.com")
            }
        }
    }

    func testCodeStepNeverFillsAnotherOrUnverifiedAccount() async throws {
        for field in [
            "<input type='email' readonly value='other@example.com'>",
            "<span>other@example.com</span>",
            "<input type='email' readonly>",
            "<span>max@example.com</span><span>other@example.com</span>",
            ""
        ] {
            try await withBrowser(html: "<form>\(field)<input id='pw' type='password' autocomplete='current-password'></form>") { browser in
                // Even a URL suggesting login is not enough to disclose the code.
                _ = await browser.fillLogin(user: "max@example.com", password: "fake-code",
                    onlyHost: "portal.example", usernameFirst: true)
                let code = try await browser.webView.evaluateJavaScript("document.getElementById('pw').value") as? String
                XCTAssertEqual(code, "")
            }
        }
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
