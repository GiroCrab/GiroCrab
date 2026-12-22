import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Several Amex cards behind one login (#243): responses are grouped by a hash
/// of the card token, and only the card shown first is named from the switcher.
@MainActor
final class PortalCardsTests: XCTestCase {
    private let tx = #"{"transactions":[]}"#
    private let url = "https://global.americanexpress.com/api/servicing/v1/financials/transactions"

    func testCardKeyIsAShortStableHash() {
        XCTAssertEqual(PortalBrowser.cardKey(""), "")
        let k = PortalBrowser.cardKey("token-1")
        XCTAssertEqual(k.count, 16)
        XCTAssertEqual(k, PortalBrowser.cardKey("token-1"))
        XCTAssertNotEqual(k, PortalBrowser.cardKey("token-2"))
        XCTAssertFalse(k.contains("token"))
    }

    func testResponsesKeepTheirCard() {
        let b = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(kind: .americanExpress))
        b.captured(tx, url: url, card: "token-1")
        b.captured(tx, url: url)
        XCTAssertEqual(b.bodyCards, [PortalBrowser.cardKey("token-1"), ""])
        XCTAssertEqual(b.listCard, PortalBrowser.cardKey("token-1"))
        // side requests may carry the login's other cards: they don't move the list card
        b.captured(#"{"balance":1}"#, url: "https://global.americanexpress.com/api/servicing/v1/financials/balances",
                   card: "token-2")
        XCTAssertEqual(b.listCard, PortalBrowser.cardKey("token-1"))
        XCTAssertEqual(b.cardKeys.count, 2)
        b.labelCurrentCard(name: "American Express® Card", number: "11111")
        b.labelCurrentCard(name: "American Express® Card", number: "11111")
        XCTAssertEqual(b.cards.map(\.key), [PortalBrowser.cardKey("token-1")])
        XCTAssertEqual(b.cards.map(\.number), ["11111"])
        b.teardown()
    }

    func testOnlyTheBookingListNamesACard() {
        XCTAssertTrue(PortalBrowser.isBookingList(url + "?limit=1000&status=posted"))
        XCTAssertFalse(PortalBrowser.isBookingList("https://global.americanexpress.com/api/servicing/v1/financials/transaction_summary"))
        XCTAssertFalse(PortalBrowser.isBookingList("https://global.americanexpress.com/api/servicing/v1/financials/balances"))
    }

    /// The card round does not depend on the older-periods mode, which the first sync of
    /// a connection switches on: it used to hide the page for good (#1010).
    func testCardSwitchRunsWhenThePageIsQuiet() {
        XCTAssertTrue(PortalWebSheet.switchesCard(isAmex: true, recognized: 3, away: false, quietFor: 5))
        XCTAssertFalse(PortalWebSheet.switchesCard(isAmex: true, recognized: 3, away: false, quietFor: 2))
        XCTAssertFalse(PortalWebSheet.switchesCard(isAmex: true, recognized: 0, away: false, quietFor: 5))
        XCTAssertFalse(PortalWebSheet.switchesCard(isAmex: true, recognized: 3, away: true, quietFor: 5))
        XCTAssertFalse(PortalWebSheet.switchesCard(isAmex: false, recognized: 3, away: false, quietFor: 5))
    }

    /// A card round that never finishes gives up instead of blocking the import (#1010).
    func testCardRoundGivesUpAfterTheTimeout() {
        let start = Date(timeIntervalSince1970: 1_000_000)
        XCTAssertFalse(PortalWebSheet.cardRoundTimedOut(since: nil, now: start))
        XCTAssertFalse(PortalWebSheet.cardRoundTimedOut(since: start, now: start.addingTimeInterval(30)))
        XCTAssertTrue(PortalWebSheet.cardRoundTimedOut(since: start,
                                                        now: start.addingTimeInterval(PortalWebSheet.cardRoundTimeout + 1)))
    }

    /// The Amex user name is a vault secret next to the login's PIN (password), so the
    /// core deletes it with the connection.
    func testPortalLoginKeyIsASecretOfTheConnection() {
        XCTAssertEqual(AppModel.portalLoginKey(7), "pin.conn.7.login")
        XCTAssertTrue(AppModel.portalLoginKey(7).hasPrefix("pin."))
    }

    func testPortalPasswordCannotBeMarkedSavedWithoutASecret() {
        XCTAssertFalse(ConnectionEditSheet.portalPasswordReady(store: true, entered: "", hasSaved: false))
        XCTAssertFalse(ConnectionEditSheet.portalPasswordReady(store: true, entered: "   ", hasSaved: false))
        XCTAssertTrue(ConnectionEditSheet.portalPasswordReady(store: true, entered: "new-password", hasSaved: false))
        XCTAssertTrue(ConnectionEditSheet.portalPasswordReady(store: true, entered: "", hasSaved: true))
        XCTAssertFalse(ConnectionEditSheet.portalPasswordReady(store: true, entered: "   ", hasSaved: true))
        XCTAssertFalse(ConnectionEditSheet.portalPasswordReady(store: true, entered: "\t\n", hasSaved: true))
        XCTAssertTrue(ConnectionEditSheet.portalPasswordReady(store: false, entered: "", hasSaved: false))
    }

    func testAmazonVisaUnrelatedEditsLeaveLegacyCredentialsUntouched() {
        func shouldSave(store: Bool = true, initialStore: Bool = true,
                        email: String = "", initialEmail: String = "", code: String = "") -> Bool {
            ConnectionEditSheet.shouldSavePortalCredentials(amazonVisa: true, store: store,
                initialStore: initialStore, user: email, initialUser: initialEmail, entered: code)
        }
        XCTAssertFalse(shouldSave()) // Legacy stored code, no valid email.
        XCTAssertFalse(shouldSave(store: false, initialStore: false))
        XCTAssertFalse(shouldSave(email: "max@example.com", initialEmail: "max@example.com"))
        XCTAssertTrue(shouldSave(email: "max@example.com"))
        XCTAssertTrue(shouldSave(code: "0123"))
        XCTAssertTrue(shouldSave(store: false))
        XCTAssertTrue(shouldSave(initialStore: false))
    }

    func testPortalsSupportStoredLogin() {
        XCTAssertTrue(AppModel.supportsStoredPortalLogin(.americanExpress))
        XCTAssertTrue(AppModel.supportsStoredPortalLogin(.amazonVisa))
        // Schwäbisch Hall fills in the vault-stored login like the card portals (#1946).
        XCTAssertTrue(AppModel.supportsStoredPortalLogin(.schwaebischHall))
        XCTAssertTrue(AppModel.supportsStoredPortalLogin(.airPlus))
        XCTAssertFalse(AppModel.supportsStoredPortalLogin(.tradeRepublic))
        XCTAssertFalse(AppModel.supportsStoredPortalLogin(.edenred))
    }
}
