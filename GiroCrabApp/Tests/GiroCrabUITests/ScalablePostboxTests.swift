import Foundation
import Testing
@testable import GiroCrabUI

@Suite("ScalablePostboxUI")
struct ScalablePostboxTests {
    @Test("Main-frame allowlist restricts embedded login window to Scalable HTTPS hosts")
    func allowedMainFrameURLs() {
        #expect(ScalableWebLoginSheet.allowsMainFrame(URL(string: "https://de.scalable.capital/secure-login")))
        #expect(ScalableWebLoginSheet.allowsMainFrame(URL(string: "https://secure.scalable.capital/u/login")))
        #expect(ScalableWebLoginSheet.allowsMainFrame(URL(string: "https://scalable.capital/")))

        #expect(!ScalableWebLoginSheet.allowsMainFrame(nil))
        #expect(!ScalableWebLoginSheet.allowsMainFrame(URL(string: "http://de.scalable.capital/secure-login")))
        #expect(!ScalableWebLoginSheet.allowsMainFrame(URL(string: "https://de.scalable.capital:8443/cockpit")))
        #expect(!ScalableWebLoginSheet.allowsMainFrame(URL(string: "https://scalable.capital.evil.example/")))
        #expect(!ScalableWebLoginSheet.allowsMainFrame(URL(string: "https://example.com/")))
    }

    @Test("Cockpit URL detection matches only authenticated Scalable cockpit and broker paths")
    func cockpitURLs() {
        #expect(ScalableWebLoginSheet.isCockpitURL(URL(string: "https://de.scalable.capital/cockpit/")))
        #expect(ScalableWebLoginSheet.isCockpitURL(URL(string: "https://de.scalable.capital/broker/")))

        #expect(!ScalableWebLoginSheet.isCockpitURL(nil))
        #expect(!ScalableWebLoginSheet.isCockpitURL(URL(string: "https://de.scalable.capital/secure-login")))
        #expect(!ScalableWebLoginSheet.isCockpitURL(URL(string: "https://secure.scalable.capital/cockpit/")))
        #expect(!ScalableWebLoginSheet.isCockpitURL(URL(string: "http://de.scalable.capital/cockpit/")))
        #expect(!ScalableWebLoginSheet.isCockpitURL(URL(string: "https://de.scalable.capital:8443/cockpit/")))
    }

    @Test("Cookie host filter and header builder accept only valid Scalable session cookies")
    func cookieFilteringAndHeader() {
        #expect(ScalableWebLoginSheet.isScalableCookieHost("de.scalable.capital"))
        #expect(ScalableWebLoginSheet.isScalableCookieHost(".scalable.capital"))
        #expect(ScalableWebLoginSheet.isScalableCookieHost("scalable.capital."))
        #expect(!ScalableWebLoginSheet.isScalableCookieHost("other.scalable.capital"))
        #expect(!ScalableWebLoginSheet.isScalableCookieHost("evil.example"))
        #expect(!ScalableWebLoginSheet.isScalableCookieHost(nil))

        func makeCookie(name: String, value: String, domain: String) -> HTTPCookie {
            HTTPCookie(properties: [
                .name: name,
                .value: value,
                .domain: domain,
                .path: "/",
            ])!
        }

        let valid = [
            makeCookie(name: "session", value: "tok123", domain: "de.scalable.capital"),
            makeCookie(name: "other", value: "ignored", domain: "thirdparty.example"),
        ]
        #expect(ScalableWebLoginSheet.cookieHeader(from: valid) == "session=tok123")

        let loggedOut = [
            makeCookie(name: "auth0Session", value: "false", domain: ".scalable.capital"),
            makeCookie(name: "consent", value: "1", domain: ".scalable.capital"),
        ]
        #expect(ScalableWebLoginSheet.cookieHeader(from: loggedOut) == nil)
    }
}
