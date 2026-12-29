import GiroCrabCore
import JavaScriptCore
import XCTest
@testable import GiroCrabUI

/// The portal's interface is undocumented; these tests pin down what the page script does with
/// the answers of a fake portal, using invented data only.
final class CommerzbankCardsTests: XCTestCase {
    func testPortalDomainsAllowTheBankOnly() {
        let domains = PortalDomains(kind: .commerzbankCards)
        XCTAssertTrue(domains.allows("firmenkartenportal.commerzbank.com"))
        XCTAssertFalse(domains.allows("firmenkartenportal.commerzbank.com.evil.example"))
        // navigation inside the bank's own domain is allowed; the page script and the stored
        // login are bound to the portal's exact host (tests below)
        XCTAssertTrue(domains.allows("www.commerzbank.com"))
        XCTAssertFalse(domains.allows("example.com"))
        XCTAssertEqual(ConnectorKind.commerzbankCards.portalURL?.host, "firmenkartenportal.commerzbank.com")
        XCTAssertEqual(ConnectorKind.commerzbankCards.portalURL?.scheme, "https")
    }

    func testScriptNeverTouchesCookiesOrStorage() {
        for forbidden in ["document.cookie", "localStorage", "sessionStorage", "postMessage"] {
            XCTAssertFalse(CommerzbankCardsScripts.hook.contains(forbidden), forbidden)
        }
    }

    @MainActor
    func testStoredLoginIsOnlyFilledOnTheSignInPage() {
        XCTAssertTrue(CommerzbankCardsWebSheet.isSignInPage(CommerzbankCardsScripts.loginURL))
        for other in ["http://firmenkartenportal.commerzbank.com/login-business", "https://firmenkartenportal.commerzbank.com/",
                      "https://firmenkartenportal.commerzbank.com.evil.example/login-business",
                      "https://example.com/login-business"] {
            XCTAssertFalse(CommerzbankCardsWebSheet.isSignInPage(URL(string: other)), other)
        }
        XCTAssertFalse(CommerzbankCardsWebSheet.isSignInPage(nil))
    }

    /// The code of the second factor is asked for on the same address: the stored password
    /// must not be typed into its fields.
    func testCodeFieldsAreNotTheSignInForm() {
        func isForm(_ maxLengths: [Int], origin: String = CommerzbankCardsScripts.origin) -> Bool? {
            let context = JSContext()!
            context.evaluateScript("var location = {origin: '\(origin)'};")
            context.evaluateScript("var document = {querySelectorAll: () => \(maxLengths).map(n => ({maxLength: n}))};")
            return context.evaluateScript(CommerzbankCardsScripts.signInForm)?.toBool()
        }
        XCTAssertEqual(isForm([-1]), true)
        XCTAssertEqual(isForm([64]), true)
        XCTAssertEqual(isForm([-1], origin: "https://example.com"), false)
        XCTAssertEqual(isForm([]), false)
        XCTAssertEqual(isForm([1]), false)
        XCTAssertEqual(isForm([6]), false)
        XCTAssertEqual(isForm([1, 1, 1, 1, 1, 1]), false)
        XCTAssertEqual(isForm([-1, 1, 1, 1, 1, 1, 1]), false)
    }

    // MARK: page script in JavaScriptCore

    /// Just enough browser to run the hook (location, URL, XMLHttpRequest, timers) and a fake
    /// portal: card 0 is blocked and the one the portal shows, card 1 is its active replacement.
    private func makeContext(origin: String = CommerzbankCardsScripts.origin) -> JSContext {
        let context = JSContext()!
        var exception: String?
        context.exceptionHandler = { _, value in exception = value?.toString() }
        let polyfill = #"""
        var window = this;
        var location = {origin: 'ORIGIN', href: 'ORIGIN/'};
        window.calls = [];
        window.collected = null; window.failure = null;
        window.mockTotal = 33; window.maxDays = 100; window.replyStatus = 0;
        window.URL = function(u, base) {
          var s = String(u);
          if (!/^https?:/.test(s)) s = (base ? String(base).replace(/^(https?:\/\/[^\/]+).*$/, '$1') : '') + s;
          var m = s.match(/^(https?:\/\/[^\/?#]+)([^?#]*)/);
          this.origin = m[1]; this.pathname = m[2]; this.href = s;
        };
        window.setTimeout = function(f) { f(); return 1; };
        window.clearTimeout = function() {};
        function context(id, last4, status) {
          return {cardId: id, cardContext: {cardInfo: {card: {id: id, pan: last4}, validityStatus: status,
            panAlias: '990000000000000' + id, spentCard: '1.123,45', usageLimit: '5.000,00',
            holderName: 'must-not-leak', expirationDate: '2030-01-01T00:00:00.000+0100'}}};
        }
        function days(body) {
          var parse = function(s) { return Date.parse(s.replace(/([+-]\d\d)(\d\d)$/, '$1:$2')); };
          return (parse(body.dateTo) - parse(body.dateFrom)) / 86400000;
        }
        window.XMLHttpRequest = function() { this.listeners = []; this.status = 200; };
        XMLHttpRequest.prototype.open = function(m, u) { this.method = m; this.opened = u; };
        XMLHttpRequest.prototype.setRequestHeader = function(n, v) { (this.sent = this.sent || {})[n] = v; };
        XMLHttpRequest.prototype.addEventListener = function(n, f) { this.listeners.push(f); };
        XMLHttpRequest.prototype.send = function(b) {
          if (typeof this.onload !== 'function') return;   // the portal's own request: tests fire its listeners
          var body = b ? JSON.parse(b) : null;
          var path = new URL(this.opened, location.href).pathname.replace('/api/services/', '');
          window.calls.push({method: this.method, path: path, headers: this.sent, body: body});
          var answer = {};
          this.status = 200;
          if (path === 'login/auth/user-status') {
            answer = context(0, '0001', 'BLOCKED');
            answer.userInfo = {email: 'must-not-leak@example.com', cards: [{id: 0, pan: '0001'}, {id: 1, pan: '0002'}]};
          } else if (path === 'card-service/card/card-context-by-id') {
            answer = body.cardId === 1 ? context(1, '0002', 'ACTIVE') : context(0, '0001', 'BLOCKED');
          } else if (path === 'transaction/transactions') {
            if (window.replyStatus) this.status = window.replyStatus;
            else if (days(body) > window.maxDays + 1) this.status = 400;
            var rows = [];
            var first = (body.pageNumber - 1) * body.pageLimit;
            for (var i = first; i < Math.min(window.mockTotal, first + body.pageLimit); i++) {
              rows.push({transactionId: String(100000000000 + i), transactionStatus: 'R', transactionDescription: 'Kartenzahlung',
                cardIdValue: '0002', cardIdOriValue: '0002', category: 'WORK', exchange: '1.0584',
                merchant: {merchantName: 'BEISPIEL ' + i, merchantLocation: 'MUSTERSTADT', merchantNation: 'USA', merchantCode: 'must-not-leak'},
                originalCurrencyAmount: {amount: 11 + i, currency: 'USD', value: String(11 + i)},
                chargeCurrencyAmount: {amount: 10 + i, currency: 'EUR', value: String(10 + i)},
                fee: {amount: 0.15, currency: 'EUR', value: '0.15'},
                transactionDate: '2026-03-04T17:05:12', accountingDate: '2026-03-05', searchDate: '2026-03-05'});
            }
            answer = {cardId: body.cardId, transactions: rows, pageNumber: body.pageNumber, pageLimit: body.pageLimit, nextPage: body.pageNumber + 1};
          } else {
            this.status = 404;
          }
          this.responseText = JSON.stringify(answer);
          this.onload();
        };
        """#.replacingOccurrences(of: "ORIGIN", with: origin)
        context.evaluateScript(polyfill)
        context.evaluateScript(CommerzbankCardsScripts.hook)
        XCTAssertNil(exception)
        return context
    }

    /// The portal loads the booking list of the card it shows: the hook remembers that request's headers.
    private func portalLoadsBookingList(_ context: JSContext, status: Int = 200) {
        context.evaluateScript("""
        var x = new XMLHttpRequest();
        x.open('POST', 'https://firmenkartenportal.commerzbank.com/api/services/transaction/transactions');
        x.setRequestHeader('Authorization', 'Bearer invented-token');
        x.setRequestHeader('application', 'CoBa');
        x.status = \(status);
        x.responseText = '{"transactions":[]}';
        x.send(JSON.stringify({cardId: 0, dateFrom: 'a', dateTo: 'b', merchantName: 'suchwort', pageLimit: 15, pageNumber: 1}));
        x.listeners.forEach(function(f) { f.call(x); });
        """)
    }

    private func ready(_ context: JSContext) -> Bool {
        context.evaluateScript(CommerzbankCardsScripts.probe).toBool()
    }

    private func collect(_ context: JSContext) -> [String: Any]? {
        context.evaluateScript("""
        window.collected = null; window.failure = null;
        window.__gcCobaCards.collect().then(function(r) { window.collected = r; }, function(e) { window.failure = String(e.message); });
        """)
        guard let json = context.objectForKeyedSubscript("collected").toString(), json != "null", json != "undefined",
              let data = json.data(using: .utf8) else { return nil }
        return try? JSONSerialization.jsonObject(with: data) as? [String: Any]
    }

    func testNotReadyUntilThePortalLoadedTheBookingList() {
        let context = makeContext()
        XCTAssertFalse(ready(context))
        portalLoadsBookingList(context, status: 401)
        XCTAssertFalse(ready(context))
        portalLoadsBookingList(context)
        XCTAssertTrue(ready(context))
        // outside the portal nothing is installed
        XCTAssertFalse(ready(makeContext(origin: "https://example.com")))
    }

    func testFetchesTheActiveCardPageByPageAndHandsOverOnlyWhitelistedFields() throws {
        let context = makeContext()
        portalLoadsBookingList(context)
        let snapshot = try XCTUnwrap(collect(context))
        XCTAssertEqual(snapshot["version"] as? Int, 1)
        XCTAssertNotNil(snapshot["fetchedOn"] as? String)
        let cards = try XCTUnwrap(snapshot["cards"] as? [[String: Any]])
        XCTAssertEqual(cards.count, 2)
        // the blocked card is listed, but not fetched
        XCTAssertEqual(cards[0]["status"] as? String, "BLOCKED")
        XCTAssertNil(cards[0]["transactions"])
        XCTAssertEqual(cards[1]["id"] as? String, "9900000000000001")
        XCTAssertEqual(cards[1]["last4"] as? String, "0002")
        XCTAssertEqual(cards[1]["status"] as? String, "ACTIVE")
        XCTAssertEqual(cards[1]["spent"] as? String, "1.123,45")
        XCTAssertEqual(cards[1]["limit"] as? String, "5.000,00")
        XCTAssertEqual(cards[1]["currency"] as? String, "EUR")
        let rows = try XCTUnwrap(cards[1]["transactions"] as? [[String: Any]])
        XCTAssertEqual(rows.count, 33)
        XCTAssertEqual(rows[0]["id"] as? String, "100000000000")
        XCTAssertEqual(rows[32]["amount"] as? Double, 42)
        XCTAssertEqual(rows[0]["fee"] as? Double, 0.15)
        XCTAssertEqual(Set(rows[0].keys), ["id", "status", "description", "cardLast4", "merchant", "location", "nation", "amount",
            "currency", "originalAmount", "originalCurrency", "fee", "feeCurrency", "transactionDate", "accountingDate"])
        let collected = context.objectForKeyedSubscript("collected").toString() ?? ""
        XCTAssertFalse(collected.contains("must-not-leak"))
        XCTAssertFalse(collected.contains("invented-token"))

        // 400 days are refused by the fake portal, 90 days are answered in three pages;
        // afterwards the portal is switched back to the card it showed
        let calls = try XCTUnwrap(context.evaluateScript("""
        JSON.stringify(window.calls.map(function(c) { return [c.method, c.path, c.body ? c.body.cardId : null, c.body ? (c.body.pageNumber || 0) : 0,
          c.headers['Authorization'], c.headers['application'], c.body ? ('merchantName' in c.body) : false]; }))
        """).toString())
        let token = #""Bearer invented-token","CoBa",false]"#
        XCTAssertEqual(calls, "["
            + #"["GET","login/auth/user-status",null,0,"# + token + ","
            + #"["POST","card-service/card/card-context-by-id",1,0,"# + token + ","
            + #"["POST","transaction/transactions",1,1,"# + token + ","
            + #"["POST","transaction/transactions",1,1,"# + token + ","
            + #"["POST","transaction/transactions",1,2,"# + token + ","
            + #"["POST","transaction/transactions",1,3,"# + token + ","
            + #"["POST","card-service/card/card-context-by-id",0,0,"# + token + "]")
        let stamp = try XCTUnwrap(context.evaluateScript("window.calls[2].body.dateFrom").toString())
        XCTAssertNotNil(stamp.range(of: #"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}[+-]\d{4}$"#, options: .regularExpression), stamp)
    }

    func testReportsHTTPFailuresAndForgetsTheSessionAfterLogout() throws {
        let context = makeContext()
        portalLoadsBookingList(context)
        context.evaluateScript("window.replyStatus = 401;")
        XCTAssertNil(collect(context))
        XCTAssertEqual(context.objectForKeyedSubscript("failure").toString(),
            "Commerzbank Firmenkartenportal: Abruf fehlgeschlagen (HTTP 401). Bitte erneut anmelden.")
        XCTAssertFalse(ready(context))
        // every range refused: nothing is handed over, the session stays
        context.evaluateScript("window.replyStatus = 0; window.maxDays = 5;")
        portalLoadsBookingList(context)
        XCTAssertNil(collect(context))
        XCTAssertEqual(context.objectForKeyedSubscript("failure").toString(),
            "Commerzbank Firmenkartenportal: Die Umsatzliste konnte nicht vollständig abgerufen werden.")
        XCTAssertTrue(ready(context))
    }
}
