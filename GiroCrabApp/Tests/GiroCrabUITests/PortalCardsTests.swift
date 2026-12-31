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

    func testVisaCoverageOnlyUsesBookingListResponses() {
        let b = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(kind: .amazonVisa))
        let base = "https://kunden.openbankpay.com/api/cards/"
        b.captured(#"{"currentBalance":0}"#, url: base + "balance")
        b.captured(tx, url: base + "transactions", method: "GET", httpStatus: 200)
        b.captured(#"{"statements":[]}"#, url: base + "statements")
        XCTAssertEqual(b.visaBookingPages.map(\.body), [tx])
        XCTAssertFalse(b.visaCaptureTruncated)
        b.teardown()
    }

    func testVisaCoverageRepairsAnImmediateFailedGetForTheSameCursor() {
        let b = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(kind: .amazonVisa))
        defer { b.teardown() }
        let base = "https://kunden.openbankpay.com/api/cards/transactions"
        let first = #"{"metadata":{"hasPendingRecords":false,"nextCursor":"demo"},"hasMultipleCards":false,"elements":[]}"#
        let last = #"{"metadata":{"hasPendingRecords":false,"nextCursor":null},"hasMultipleCards":false,"elements":[]}"#
        let failure = #"{"demoError":true}"#
        b.captured(first, url: base, method: "GET", httpStatus: 200)
        b.captured(failure, url: base + "?cursor=demo", method: "GET", httpStatus: 403)
        // The failure must block coverage, even if a later page looks valid.
        XCTAssertEqual(b.visaBookingPages.map(\.body), [first, "{}"])
        b.captured(failure, url: base + "?cursor=demo", method: "GET", httpStatus: 403)
        XCTAssertEqual(b.visaBookingPages.map(\.body), [first, "{}"])
        b.captured(last, url: base + "?cursor=demo", method: "GET", httpStatus: 200)
        XCTAssertEqual(b.visaBookingPages.map(\.body), [first, last])
        // Evidence repair must not change the normal booking capture/import.
        XCTAssertEqual(b.bodies, [first, failure, failure, last])
    }

    func testVisaCoverageDoesNotSkipUnprovenGaps() {
        let base = "https://kunden.openbankpay.com/api/cards/transactions"
        let failure = #"{"demoError":true}"#
        let last = #"{"metadata":{"hasPendingRecords":false,"nextCursor":null},"hasMultipleCards":false,"elements":[]}"#
        // A different cursor, different card, POST, or implicit server-side
        // paging is not evidence that the missing page was retried.
        let cases = [
            ("GET", base + "?cursor=a", base + "?cursor=b", "demo-card", "demo-card"),
            ("GET", base + "?cursor=a", base + "?cursor=a", "demo-card", "other-card"),
            ("POST", base + "?cursor=a", base + "?cursor=a", "demo-card", "demo-card"),
            ("GET", base, base, "demo-card", "demo-card")
        ]
        for (method, failedURL, retryURL, failedCard, retryCard) in cases {
            let b = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(kind: .amazonVisa))
            b.captured(failure, url: failedURL, card: failedCard, method: method, httpStatus: 403)
            b.captured(last, url: retryURL, card: retryCard, method: method, httpStatus: 200)
            XCTAssertEqual(b.visaBookingPages.map(\.body), ["{}", method == "POST" ? "{}" : last])
            b.teardown()
        }

        let b = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(kind: .amazonVisa))
        defer { b.teardown() }
        b.captured(failure, url: base + "?cursor=a", method: "GET", httpStatus: 200)
        b.captured(last, url: base + "?cursor=a", method: "GET", httpStatus: 200)
        // A successful HTTP response of an unknown shape may contain a
        // different history format. Do not silently drop it.
        XCTAssertEqual(b.visaBookingPages.map(\.body), [failure, last])
    }

    func testVisaCoverageDoesNotUseAnHttpErrorAsExhaustionEvidence() {
        let b = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(kind: .amazonVisa))
        defer { b.teardown() }
        let base = "https://kunden.openbankpay.com/api/cards/transactions"
        let last = #"{"metadata":{"hasPendingRecords":false,"nextCursor":null},"hasMultipleCards":false,"elements":[]}"#
        b.captured(last, url: base + "?cursor=a", method: "GET", httpStatus: 503)
        XCTAssertEqual(b.visaBookingPages.map(\.body), ["{}"])
        b.captured(last, url: base + "?cursor=b", method: "GET", httpStatus: 200)
        b.captured(last, url: base + "?cursor=a", method: "GET", httpStatus: 200)
        // A later matching URL cannot repair a gap after another page.
        XCTAssertEqual(b.visaBookingPages.map(\.body), ["{}", last, last])
    }

    func testVisaIdenticalSuccessfulGetDoesNotBreakCursorChain() {
        let b = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(kind: .amazonVisa))
        defer { b.teardown() }
        let base = "https://kunden.openbankpay.com/api/cards/transactions"
        let first = #"{"metadata":{"hasPendingRecords":false,"nextCursor":"p2"},"hasMultipleCards":false,"elements":[]}"#
        let last = #"{"metadata":{"hasPendingRecords":false},"hasMultipleCards":false,"elements":[]}"#
        b.captured(first, url: base, method: "GET", httpStatus: 200)
        b.captured(first, url: base, method: "GET", httpStatus: 200)
        b.captured(last, url: base + "?cursor=p2", method: "GET", httpStatus: 200)
        b.captured(last, url: base + "?cursor=p2", method: "GET", httpStatus: 200)
        XCTAssertEqual(b.visaBookingPages.map(\.body), [first, last])
        // Different requests remain separate, even when their bodies match.
        b.captured(last, url: base + "?cursor=p3", method: "GET", httpStatus: 200)
        XCTAssertEqual(b.visaBookingPages.map(\.body), [first, last, last])
    }

    func testVisaTrafficRecordsFailuresWithoutJsonAndTracksInFlight() {
        let b = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(kind: .amazonVisa))
        defer { b.teardown() }
        let url = "https://kunden.openbankpay.com/api/cards/transactions?cursor=demo"
        let last = #"{"metadata":{"hasPendingRecords":false,"nextCursor":null},"hasMultipleCards":false,"elements":[]}"#
        b.visaTraffic(event: "begin", id: "demo:1", body: nil, url: url,
                      card: "", method: "GET", httpStatus: nil)
        XCTAssertTrue(b.visaTrafficPending)
        b.visaTraffic(event: "end", id: "demo:1", body: "", url: url,
                      card: "", method: "GET", httpStatus: 0)
        XCTAssertFalse(b.visaTrafficPending)
        XCTAssertEqual(b.visaBookingPages.map(\.body), ["{}"])
        XCTAssertTrue(b.bodies.isEmpty)
        b.visaTraffic(event: "begin", id: "demo:2", body: nil, url: url,
                      card: "", method: "GET", httpStatus: nil)
        b.visaTraffic(event: "end", id: "demo:2", body: last, url: url,
                      card: "", method: "GET", httpStatus: 200)
        XCTAssertEqual(b.visaBookingPages.map(\.body), [last])
        XCTAssertEqual(b.visaBookingPages.map(\.cursor), ["demo"])
        XCTAssertEqual(b.bodies, [last])
        // A 200 response without JSON is not a proven list page either.
        b.visaTraffic(event: "begin", id: "demo:3", body: nil, url: url,
                      card: "", method: "GET", httpStatus: nil)
        b.visaTraffic(event: "end", id: "demo:3", body: "", url: url,
                      card: "", method: "GET", httpStatus: 200)
        XCTAssertEqual(b.visaBookingPages.map(\.body), [last, "{}"])
    }

    func testVisaDocumentReplacementRecoversAfterAbandonedTraffic() {
        let b = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(kind: .amazonVisa))
        defer { b.teardown() }
        let url = "https://kunden.openbankpay.com/api/cards/transactions"
        b.visaTraffic(event: "begin", id: "old:1", body: nil, url: url,
                      card: "", method: "GET", httpStatus: nil)
        XCTAssertTrue(b.visaTrafficPending)
        let bookingRevision = b.visaBookingRevision
        let proofRevision = b.visaCaptureRevision
        b.visaDocumentReplaced()
        XCTAssertFalse(b.visaTrafficPending)
        XCTAssertFalse(b.visaCaptureTruncated)
        XCTAssertTrue(b.visaBookingPages.isEmpty)
        XCTAssertEqual(b.visaBookingRevision, bookingRevision)
        XCTAssertGreaterThan(b.visaCaptureRevision, proofRevision)
        b.visaTraffic(event: "begin", id: "fresh:1", body: nil, url: url,
                      card: "", method: "GET", httpStatus: nil)
        b.visaTraffic(event: "end", id: "old:1", body: tx, url: url,
                      card: "", method: "GET", httpStatus: 200)
        // The late old response is available for import, but not for proof.
        XCTAssertEqual(b.bodies, [tx])
        XCTAssertTrue(b.visaBookingPages.isEmpty)
        XCTAssertTrue(b.visaTrafficPending)
        b.visaTraffic(event: "end", id: "fresh:1", body: tx, url: url,
                      card: "", method: "GET", httpStatus: 200)
        XCTAssertFalse(b.visaTrafficPending)
        XCTAssertFalse(b.visaCaptureTruncated)
        XCTAssertEqual(b.visaBookingPages.map(\.body), [tx])
        XCTAssertEqual(b.bodies, [tx, tx])
        XCTAssertGreaterThan(b.visaBookingRevision, bookingRevision)
    }

    func testVisaLongHistoryKeepsProofAcrossMultipleBufferFlushes() {
        let b = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(kind: .amazonVisa))
        defer { b.teardown() }
        let url = "https://kunden.openbankpay.com/api/cards/transactions"
        let count = 650
        var flushes = 0
        for i in 0..<count {
            let next = i + 1 == count ? "null" : "\"\(i + 1)\""
            let row = #"{"id":"demo-\#(i)","date":"2025-01-01","amount":-12,"transactionStatusCode":"LIQUIDATED"}"#
            let body = #"{"metadata":{"hasPendingRecords":false,"nextCursor":\#(next)},"hasMultipleCards":false,"elements":[\#(row)]}"#
            b.captured(body, url: i == 0 ? url : url + "?cursor=\(i)", card: "demo-card",
                       method: "GET", httpStatus: 200)
            if b.visaNeedsFlush {
                flushes += 1
                b.markVisaBodiesStored(through: b.visaBodySequence)
                XCTAssertFalse(b.visaNeedsFlush)
            }
        }
        XCTAssertEqual(flushes, 2)
        XCTAssertFalse(b.visaCaptureTruncated)
        XCTAssertEqual(b.visaBookingPages.count, count)
        XCTAssertNil(b.visaBookingPages.first?.cursor)
        XCTAssertEqual(b.visaBookingPages.last?.cursor, String(count - 1))
        // Retaining the exact bodies also retains card and pending-charge
        // information needed by the last import, not just cursor metadata.
        XCTAssertEqual(b.bodies, b.visaBookingPages.map(\.body))
        XCTAssertEqual(b.bodyCards, Array(repeating: PortalBrowser.cardKey("demo-card"), count: count))
        let proof = b.visaBookingPages.map(\.body)
        let side = "https://kunden.openbankpay.com/api/cards/balance"
        for _ in 0..<120 { b.captured(#"{"currentBalance":0}"#, url: side) }
        XCTAssertEqual(b.bodies, proof)
        XCTAssertEqual(b.visaBookingPages.map(\.body), proof)
        XCTAssertTrue(b.hasUnstoredVisaBookings)
        b.markVisaBodiesStored(through: b.visaBodySequence)
        XCTAssertFalse(b.hasUnstoredVisaBookings)
        // Retired, already stored bodies no longer occupy the proof's space.
        b.visaDocumentReplaced()
        XCTAssertTrue(b.visaBookingPages.isEmpty)
        XCTAssertEqual(b.bodies.count, 300)
        b.captured(tx, url: url, card: "demo-card", method: "GET", httpStatus: 200)
        XCTAssertFalse(b.visaCaptureTruncated)
        XCTAssertEqual(b.visaBookingPages.map(\.body), [tx])
        XCTAssertEqual(b.bodies.count, 300)
    }

    func testVisaStoredDuplicateBodiesCanBeEvictedWithoutLosingProof() {
        let b = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(kind: .amazonVisa))
        defer { b.teardown() }
        let url = "https://kunden.openbankpay.com/api/cards/transactions"
        let first = #"{"metadata":{"hasPendingRecords":false,"nextCursor":"p2"},"hasMultipleCards":false,"elements":[]}"#
        let last = #"{"metadata":{"hasPendingRecords":false},"hasMultipleCards":false,"elements":[]}"#
        b.captured(first, url: url, method: "GET", httpStatus: 200)
        for _ in 0..<350 {
            b.captured(first, url: url, method: "GET", httpStatus: 200)
            if b.visaNeedsFlush { b.markVisaBodiesStored(through: b.visaBodySequence) }
        }
        b.markVisaBodiesStored(through: b.visaBodySequence)
        b.captured(last, url: url + "?cursor=p2", method: "GET", httpStatus: 200)
        XCTAssertFalse(b.visaCaptureTruncated)
        XCTAssertFalse(b.visaNeedsFlush)
        XCTAssertEqual(b.bodies.count, 300)
        XCTAssertEqual(b.visaBookingPages.map(\.body), [first, last])
    }

    func testVisaInvalidTrafficStillFailsClosedAfterDocumentReplacement() {
        let b = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(kind: .amazonVisa))
        defer { b.teardown() }
        let url = "https://kunden.openbankpay.com/api/cards/transactions"
        b.visaTraffic(event: "begin", id: "invalid-id", body: nil, url: url,
                      card: "", method: "GET", httpStatus: nil)
        XCTAssertTrue(b.visaCaptureTruncated)
        b.visaDocumentReplaced()
        b.captured(tx, url: url, method: "GET", httpStatus: 200)
        XCTAssertTrue(b.visaCaptureTruncated)
        XCTAssertTrue(b.visaBookingPages.isEmpty)
        XCTAssertEqual(b.bodies, [tx])
    }

    func testVisaFreshDocumentCanEstablishIndependentEvidence() {
        let b = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(kind: .amazonVisa))
        defer { b.teardown() }
        let url = "https://kunden.openbankpay.com/api/cards/transactions"
        b.captured(tx, url: url, method: "GET", httpStatus: 200)
        b.captured(tx, url: url + "?cursor=unlinked", method: "GET", httpStatus: 200)
        let revision = b.visaCaptureRevision
        let bookingRevision = b.visaBookingRevision
        b.visaDocumentReplaced()
        XCTAssertFalse(b.visaCaptureTruncated)
        XCTAssertTrue(b.visaBookingPages.isEmpty)
        XCTAssertGreaterThan(b.visaCaptureRevision, revision)
        XCTAssertEqual(b.visaBookingRevision, bookingRevision)
        b.captured(tx, url: url, method: "GET", httpStatus: 200)
        XCTAssertGreaterThan(b.visaBookingRevision, bookingRevision)
        XCTAssertEqual(b.visaBookingPages.count, 1)
        XCTAssertNil(b.visaBookingPages.first?.cursor)
        XCTAssertEqual(b.bodies, [tx, tx, tx])
    }

    func testVisaFreshProofSurvivesEvictionOfOldAndSideResponses() {
        let b = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(kind: .amazonVisa))
        defer { b.teardown() }
        let url = "https://kunden.openbankpay.com/api/cards/transactions"
        let side = "https://kunden.openbankpay.com/api/cards/balance"
        // A previous document and unrelated side responses fill the raw buffer.
        for i in 0..<150 {
            b.captured(tx, url: url + "?cursor=old-\(i)", method: "GET", httpStatus: 200)
        }
        b.visaDocumentReplaced()
        for _ in 0..<160 { b.captured(#"{"currentBalance":0}"#, url: side) }
        XCTAssertFalse(b.visaCaptureTruncated)
        let first = #"{"metadata":{"hasPendingRecords":false,"nextCursor":"fresh"},"hasMultipleCards":false,"elements":[]}"#
        let last = #"{"metadata":{"hasPendingRecords":false},"hasMultipleCards":false,"elements":[]}"#
        b.captured(first, url: url, method: "GET", httpStatus: 200)
        b.captured(last, url: url + "?cursor=fresh", method: "GET", httpStatus: 200)
        XCTAssertFalse(b.visaCaptureTruncated)
        XCTAssertEqual(b.bodies.count, 300)
        XCTAssertEqual(b.visaBookingPages.map(\.body), [first, last])
        // Side responses must not evict an unstored booking from either document.
        for _ in 0..<300 { b.captured(#"{"currentBalance":0}"#, url: side) }
        XCTAssertFalse(b.visaCaptureTruncated)
        XCTAssertEqual(b.bodies.filter { $0 == tx }.count, 150)
        XCTAssertEqual(b.visaBookingPages.map(\.body), [first, last])
    }

    func testVisaEvictionDoesNotForgetAnotherCard() {
        let b = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(kind: .amazonVisa))
        defer { b.teardown() }
        let url = "https://kunden.openbankpay.com/api/cards/transactions"
        b.captured(tx, url: url, card: "old-card", method: "GET", httpStatus: 200)
        b.visaDocumentReplaced()
        for _ in 0..<300 {
            b.captured(tx, url: url, card: "fresh-card", method: "GET", httpStatus: 200)
        }
        XCTAssertTrue(b.visaNeedsFlush)
        b.markVisaBodiesStored(through: 1)
        XCTAssertFalse(b.visaNeedsFlush)
        XCTAssertFalse(b.visaCaptureTruncated)
        XCTAssertEqual(b.bodies.count, 300)
        XCTAssertEqual(b.cardKeys.count, 2)
    }

    func testVisaBufferFlushDoesNotLoseRetiredOrLateBookingBodies() {
        let b = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains(kind: .amazonVisa))
        defer { b.teardown() }
        let url = "https://kunden.openbankpay.com/api/cards/transactions"
        let old = #"{"elements":[{"id":"old"}]}"#
        let fresh = #"{"elements":[{"id":"fresh"}]}"#
        let late = #"{"elements":[{"id":"late"}]}"#
        for i in 0..<150 {
            b.captured(old, url: url + "?cursor=old-\(i)", method: "GET", httpStatus: 200)
        }
        b.visaDocumentReplaced()
        for i in 0..<151 {
            b.captured(fresh, url: url + "?cursor=fresh-\(i)", method: "GET", httpStatus: 200)
        }
        XCTAssertTrue(b.visaNeedsFlush)
        XCTAssertFalse(b.visaCaptureTruncated)
        XCTAssertEqual(b.bodies.count, 301)
        XCTAssertEqual(b.bodies.filter { $0 == old }.count, 150)
        let storedThrough = b.visaBodySequence
        b.captured(late, url: url + "?cursor=late", method: "GET", httpStatus: 200)
        // The asynchronous store only committed the preceding snapshot.
        b.markVisaBodiesStored(through: storedThrough)
        XCTAssertFalse(b.visaNeedsFlush)
        XCTAssertFalse(b.visaCaptureTruncated)
        XCTAssertTrue(b.bodies.contains(late))
        XCTAssertTrue(b.hasUnstoredVisaBookings)
        XCTAssertEqual(b.bodyCards.count, b.bodies.count)
        b.markVisaBodiesStored(through: b.visaBodySequence)
        XCTAssertFalse(b.hasUnstoredVisaBookings)
    }

    func testVisaWriteGateClosesAfterStartedWriteAndRejectsLaterWrites() {
        let gate = VisaPortalWriteGate()
        let entered = DispatchSemaphore(value: 0)
        let closeStarted = DispatchSemaphore(value: 0)
        let release = DispatchSemaphore(value: 0)
        let finished = DispatchSemaphore(value: 0)
        let closedAfterWrite = DispatchSemaphore(value: 0)
        let closeDone = DispatchSemaphore(value: 0)
        defer { release.signal() }
        DispatchQueue.global().async {
            _ = try? gate.run {
                entered.signal()
                guard release.wait(timeout: .now() + 5) == .success else { return }
                finished.signal()
            }
        }
        XCTAssertEqual(entered.wait(timeout: .now() + 5), .success)
        DispatchQueue.global().async {
            closeStarted.signal()
            gate.close()
            if finished.wait(timeout: .now()) == .success { closedAfterWrite.signal() }
            closeDone.signal()
        }
        XCTAssertEqual(closeStarted.wait(timeout: .now() + 5), .success)
        release.signal()
        XCTAssertEqual(closeDone.wait(timeout: .now() + 5), .success)
        XCTAssertEqual(closedAfterWrite.wait(timeout: .now()), .success)
        XCTAssertThrowsError(try gate.run { XCTFail("write after vault lock") })
    }

    func testVisaEmptyImportAndLateBookingCloseRules() {
        XCTAssertFalse(PortalWebSheet.canImport(recognized: 0, visaComplete: false, visaNeedsFlush: false))
        XCTAssertTrue(PortalWebSheet.canImport(recognized: 0, visaComplete: true, visaNeedsFlush: false))
        XCTAssertTrue(PortalWebSheet.canImport(recognized: 0, visaComplete: false, visaNeedsFlush: true))
        XCTAssertTrue(PortalWebSheet.canImport(recognized: 1, visaComplete: false, visaNeedsFlush: false))
        XCTAssertTrue(PortalWebSheet.visaNeedsFollowUp(fromButton: true, prepared: true,
                                                       bookingRevision: 10, latest: 11))
        XCTAssertFalse(PortalWebSheet.visaNeedsFollowUp(fromButton: true, prepared: false,
                                                        bookingRevision: 10, latest: 11))
        XCTAssertFalse(PortalWebSheet.visaNeedsFollowUp(fromButton: true, prepared: true,
                                                        bookingRevision: 10, latest: 10))
        XCTAssertTrue(PortalWebSheet.visaNeedsFollowUp(fromButton: false, prepared: false,
                                                       bookingRevision: 10, latest: 11))
        // An SMS dialog opened during statement download blocks either way
        // of completing a prepared import, even without new bookings.
        XCTAssertTrue(PortalWebSheet.visaNeedsFollowUp(fromButton: false, prepared: true,
                                                       bookingRevision: 10, latest: 10, interactionActive: true))
        XCTAssertTrue(PortalWebSheet.visaNeedsFollowUp(fromButton: true, prepared: true,
                                                       bookingRevision: 10, latest: 10, interactionActive: true))
        XCTAssertFalse(PortalWebSheet.visaNeedsFollowUp(fromButton: true, prepared: false,
                                                        bookingRevision: 10, latest: 10, interactionActive: true))
    }

    func testVisaHistoryRequiresTheRequestedBoundaryAndKeepsIncompleteSheetOpen() {
        var pager = PortalBrowser.Pager()
        pager.readable = true
        let bounded = VisaPortalHistory(since: "2026-01-01", request: "90",
            requestInstance: nil, retryMarker: nil, sessionId: "demo", startedOn: "2026-12-23", maximum: false, singleAccount: true, knownAccount: nil)
        let maximum = VisaPortalHistory(since: nil, request: "max",
            requestInstance: nil, retryMarker: nil, sessionId: "demo", startedOn: "2026-12-23", maximum: true, singleAccount: true, knownAccount: nil)
        let bootstrap = VisaPortalHistory(since: nil, request: nil,
            requestInstance: nil, retryMarker: nil, sessionId: "demo", startedOn: "2026-12-23",
            maximum: false, singleAccount: true, knownAccount: 1)
        let exhausted = VisaPortalCoverage(reached: false, exhausted: true, restartNeeded: false)
        XCTAssertTrue(PortalWebSheet.visaComplete(target: bootstrap, coverage: exhausted, pager: pager))
        XCTAssertFalse(PortalWebSheet.visaComplete(target: bounded, coverage: exhausted, pager: pager))
        XCTAssertTrue(PortalWebSheet.visaComplete(target: maximum, coverage: exhausted, pager: pager))
        // Visible but disabled ordinary paging is not more data when the
        // actual list has a verified terminal page. An enabled button is.
        pager.more = true
        pager.moreEnabled = true
        XCTAssertFalse(PortalWebSheet.visaComplete(target: maximum, coverage: exhausted, pager: pager))
        pager.moreEnabled = false
        XCTAssertTrue(PortalWebSheet.visaComplete(target: maximum, coverage: exhausted, pager: pager))
        XCTAssertFalse(PortalWebSheet.visaComplete(target: bounded, coverage: exhausted, pager: pager))
        // A disabled unlock still represents potentially missing history.
        pager.older = true
        pager.olderEnabled = false
        XCTAssertFalse(PortalWebSheet.visaComplete(target: bootstrap, coverage: exhausted, pager: pager))
        XCTAssertFalse(PortalWebSheet.visaComplete(target: maximum, coverage: exhausted, pager: pager))
        let reached = VisaPortalCoverage(reached: true, exhausted: false, restartNeeded: false)
        XCTAssertTrue(PortalWebSheet.visaComplete(target: bounded, coverage: reached, pager: pager))
        pager.trafficPending = true
        XCTAssertFalse(PortalWebSheet.visaComplete(target: bounded, coverage: reached, pager: pager))
        XCTAssertTrue(PortalWebSheet.keepsPortalOpen(isVisa: true, visaComplete: false, older: false,
                                                    firstSync: false, statementsLoadedByHand: false))
        XCTAssertFalse(PortalWebSheet.keepsPortalOpen(isVisa: true, visaComplete: true, older: true,
                                                     firstSync: true, statementsLoadedByHand: false))
    }

    func testVisaCoverageCacheOnlyReusesTheExactProofAndVaultGeneration() {
        typealias Key = PortalWebSheet.VisaCoverageCache.Key
        let key = Key(sessionID: "demo", captureRevision: 7, vaultRevision: 1, totalsVersion: 4)
        let cache = PortalWebSheet.VisaCoverageCache(key: key,
            coverage: VisaPortalCoverage(reached: true, exhausted: false, restartNeeded: false))
        XCTAssertEqual(cache.value(for: key)?.reached, true)
        XCTAssertNil(cache.value(for: Key(sessionID: "other", captureRevision: 7, vaultRevision: 1, totalsVersion: 4)))
        XCTAssertNil(cache.value(for: Key(sessionID: "demo", captureRevision: 8, vaultRevision: 1, totalsVersion: 4)))
        XCTAssertNil(cache.value(for: Key(sessionID: "demo", captureRevision: 7, vaultRevision: 2, totalsVersion: 4)))
        XCTAssertNil(cache.value(for: Key(sessionID: "demo", captureRevision: 7, vaultRevision: 1, totalsVersion: 5)))
    }

    func testVisaTargetRefreshKeepsProofOnlyForAnUnchangedChoiceAndRetry() {
        func target(session: String = "fresh", instance: String? = "choice",
                    marker: String? = nil, since: String? = "2026-01-01",
                    request: String? = "90", single: Bool = true, account: Int64? = 1,
                    started: String = "2026-12-23", maximum: Bool = false) -> VisaPortalHistory {
            VisaPortalHistory(since: since, request: request, requestInstance: instance,
                retryMarker: marker, sessionId: session, startedOn: started, maximum: maximum,
                singleAccount: single, knownAccount: account)
        }
        let original = target(session: "original")
        XCTAssertEqual(PortalWebSheet.visaTargetRefresh(cached: original, fresh: target()), .unchanged)
        // The same range saved again belongs to a different request instance.
        XCTAssertEqual(PortalWebSheet.visaTargetRefresh(cached: original, fresh: target(instance: "new")),
                       .superseded)
        XCTAssertEqual(PortalWebSheet.visaTargetRefresh(cached: original, fresh: target(request: nil)),
                       .superseded)
        XCTAssertEqual(PortalWebSheet.visaTargetRefresh(cached: original, fresh: target(account: 2)),
                       .superseded)
        XCTAssertEqual(PortalWebSheet.visaTargetRefresh(cached: original, fresh: target(account: nil)),
                       .superseded)
        // The first import may have established the account identity.
        XCTAssertEqual(PortalWebSheet.visaTargetRefresh(cached: target(account: nil), fresh: original),
                       .refreshed)
        for fresh in [target(marker: "2026-01-01|other"), target(since: "2025-01-01"),
                      target(single: false), target(started: "2026-12-24"), target(maximum: true)] {
            XCTAssertEqual(PortalWebSheet.visaTargetRefresh(cached: original, fresh: fresh), .refreshed)
        }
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
        XCTAssertTrue(AppModel.supportsStoredPortalLogin(.commerzbankCards))
        XCTAssertTrue(AppModel.supportsStoredPortalLogin(.quirion))
        // The stored login is filled on this host only (#3961).
        XCTAssertEqual(ConnectorKind.quirion.portalURL?.host, "banking.quirion.de")
        XCTAssertFalse(AppModel.supportsStoredPortalLogin(.tradeRepublic))
        XCTAssertFalse(AppModel.supportsStoredPortalLogin(.edenred))
    }
}
