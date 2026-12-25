import XCTest
import WebKit
@testable import GiroCrabUI

/// #2074: Trade Republic's web app checks the user agent for iPhone/iPad/Android and then
/// shows only "get the app", without a login form. The login browser must ask for the
/// desktop website on every platform (macOS and iOS share `makeConfiguration`).
@MainActor
final class TradeRepublicWebLoginTests: XCTestCase {
    func testLoginBrowserRequestsTheDesktopWebsite() {
        let cfg = TRWebCoordinator.makeConfiguration(store: .nonPersistent())
        XCTAssertEqual(cfg.defaultWebpagePreferences.preferredContentMode, .desktop)
    }

    /// The session is kept in the vault only: the login window's browser store lives in
    /// memory, and the session is read from that store, not from the shared one.
    func testLoginBrowserKeepsNothingOnDisk() async throws {
        let store = WKWebsiteDataStore.nonPersistent()
        let cfg = TRWebCoordinator.makeConfiguration(store: store)
        XCTAssertFalse(cfg.websiteDataStore.isPersistent)
        XCTAssertTrue(cfg.websiteDataStore === store)
        let cookie = try XCTUnwrap(HTTPCookie(properties: [
            .domain: "app.traderepublic.com", .path: "/", .name: "tr_session", .value: "invented", .secure: true,
        ]))
        await store.httpCookieStore.setCookie(cookie)
        let found = await WebLoginSheet.trCookies(in: store)
        XCTAssertEqual(found, "tr_session=invented")
        let other = await WebLoginSheet.trCookies(in: .nonPersistent())
        XCTAssertNil(other)
    }

    /// A login kept by an earlier version in the shared browser store goes when the
    /// vault opens, without waiting for the login window; once per device.
    func testEarlierBrowserLoginGoesOnceWithoutTheLoginWindow() async throws {
        let shared = WKWebsiteDataStore.default().httpCookieStore
        let cookie = try XCTUnwrap(HTTPCookie(properties: [
            .domain: "app.traderepublic.com", .path: "/", .name: "tr_session", .value: "invented", .secure: true,
        ]))
        AppDefaults.store.removeObject(forKey: WebLoginSheet.earlierWebDataClearedKey)
        await shared.setCookie(cookie)

        await WebLoginSheet.clearEarlierWebDataOnce()
        let afterFirst = await WebLoginSheet.trCookies(in: .default())
        XCTAssertNil(afterFirst)

        await shared.setCookie(cookie)
        await WebLoginSheet.clearEarlierWebDataOnce()
        let afterSecond = await WebLoginSheet.trCookies(in: .default())
        XCTAssertEqual(afterSecond, "tr_session=invented")
        await shared.deleteCookie(cookie)
    }
}
