import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The header of a group shows the last fetch of that group's accounts only, not the newest fetch of all banks.
@MainActor
final class HeaderSyncTextTests: XCTestCase {
    func testSpanTextCoversOnlyGivenFetches() throws {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let t = Int64(now.timeIntervalSince1970)
        XCTAssertNil(AppModel.syncSpanText([], now: now))

        let never = try XCTUnwrap(AppModel.syncSpanText([("A", nil)], now: now))
        XCTAssertEqual(never.text, String(localized: "Noch nie aktualisiert"))

        let one = try XCTUnwrap(AppModel.syncSpanText([("A", t - 3 * 86_400)], now: now))
        let same = try XCTUnwrap(AppModel.syncSpanText([("A", t - 3 * 86_400), ("B", t - 3 * 86_400)], now: now))
        XCTAssertEqual(one.text, same.text, "equal times show one point in time")

        let span = try XCTUnwrap(AppModel.syncSpanText([("Alt", t - 3 * 86_400), ("Neu", t - 60)], now: now))
        let f = RelativeDateTimeFormatter()
        f.locale = .autoupdatingCurrent
        f.unitsStyle = .full
        let from = f.localizedString(for: now.addingTimeInterval(-3 * 86_400), relativeTo: now)
        let to = f.localizedString(for: now.addingTimeInterval(-60), relativeTo: now)
        XCTAssertEqual(span.text, String(localized: "Aktualisiert \(from) bis \(to)"), "both ends of the span")
        let lines = try XCTUnwrap(span.help).split(separator: "\n")
        XCTAssertEqual(lines.count, 2)
        XCTAssertTrue(lines[0].hasPrefix("Neu: "), "newest first")

        let partly = try XCTUnwrap(AppModel.syncSpanText([("A", t - 60), ("B", nil)], now: now))
        XCTAssertEqual(partly.text, String(localized: "Teilweise noch nie aktualisiert"))
    }

    /// #4295: "in 0 Sekunden" right after a fetch; a bank clock slightly ahead must not read as future either.
    func testFetchUnderAMinuteAgoIsJustNow() throws {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let t = Int64(now.timeIntervalSince1970)
        let justNow = String(localized: "gerade eben")
        for age: Int64 in [-5, 0, 59] {
            let text = try XCTUnwrap(AppModel.syncSpanText([("A", t - age)], now: now)).text
            XCTAssertEqual(text, String(localized: "Aktualisiert \(justNow)"), "\(age) s")
        }
        let minute = try XCTUnwrap(AppModel.syncSpanText([("A", t - 60)], now: now)).text
        XCTAssertFalse(minute.contains(justNow))
        // Another device's clock may be hours ahead (fetch times are synced): that is not "just now".
        let ahead = try XCTUnwrap(AppModel.syncSpanText([("A", t + 7_200)], now: now)).text
        XCTAssertFalse(ahead.contains(justNow))
    }

    func testGroupHeaderIgnoresOtherBanks() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let group = try XCTUnwrap(model.groups.first { g in g.accounts.contains { $0.connectionId != nil } })
        let inGroup = Set(group.accounts.compactMap(\.connectionId))
        try XCTSkipIf(model.connections.allSatisfy { inGroup.contains($0.id) }, "demo vault needs a bank outside the group")
        // Only a bank outside the group was just fetched; the group's banks (and accounts) a week ago.
        let now = Int64(Date().timeIntervalSince1970), weekAgo = now - 7 * 86_400
        model.connections = model.connections.map { c in
            var c = c
            c.lastSyncUnix = inGroup.contains(c.id) ? weekAgo : now
            return c
        }
        model.groups = model.groups.map { g in
            var g = g
            g.accounts = g.accounts.map { a in var a = a; a.lastFetchUnix = nil; return a }
            return g
        }
        model.sidebarSelection = .group(group.id)
        let text = try XCTUnwrap(model.headerSyncText).text
        XCTAssertEqual(text, AppModel.syncSpanText([("x", weekAgo)])?.text)
        model.sidebarSelection = .allAccounts
        XCTAssertNotEqual(try XCTUnwrap(model.headerSyncText).text, text)
        // Not an account list: the vault-wide status stays.
        model.sidebarSelection = .newBookings
        XCTAssertEqual(model.headerSyncText?.text, model.lastSyncText)
    }
}
