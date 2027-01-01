import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The header of a group shows the last fetch of that group's accounts only, not the newest fetch of all banks.
@MainActor
final class HeaderSyncTextTests: XCTestCase {
    func testSpanTextCoversOnlyGivenFetches() throws {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let t = Int64(now.timeIntervalSince1970)
        XCTAssertNil(AppModel.syncSpanText([]))

        let never = try XCTUnwrap(AppModel.syncSpanText([("A", nil)]))
        XCTAssertEqual(never.text, String(localized: "Noch nie"))

        let one = try XCTUnwrap(AppModel.syncSpanText([("A", t - 3 * 86_400)]))
        let same = try XCTUnwrap(AppModel.syncSpanText([("A", t - 3 * 86_400), ("B", t - 3 * 86_400)]))
        XCTAssertEqual(one.text, same.text, "equal times show one point in time")

        let span = try XCTUnwrap(AppModel.syncSpanText([("Alt", t - 3 * 86_400), ("Neu", t - 60)]))
        for end in [now.addingTimeInterval(-3 * 86_400), now.addingTimeInterval(-60)] {
            XCTAssertTrue(span.text.contains(end.formatted(date: .omitted, time: .shortened)), "both ends of the span: \(span.text)")
        }
        XCTAssertEqual(one.text, now.addingTimeInterval(-3 * 86_400).formatted(date: .numeric, time: .shortened),
                       "worded like a single account")
        let lines = try XCTUnwrap(span.help).split(separator: "\n")
        XCTAssertEqual(lines.count, 2)
        XCTAssertTrue(lines[0].hasPrefix("Neu: "), "newest first")

        let partly = try XCTUnwrap(AppModel.syncSpanText([("A", t - 60), ("B", nil)]))
        XCTAssertEqual(partly.text, String(localized: "Teilweise noch nie"))
    }

    /// #4295: "in 0 Sekunden" right after a fetch; a bank clock slightly ahead must not read as future either.
    /// The sidebar's foot; the band names the time itself.
    func testFetchUnderAMinuteAgoIsJustNow() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let connection = try XCTUnwrap(model.connections.first)
        let justNow = String(localized: "gerade eben")
        model.groups = []
        func text(age: Int64) -> String {
            var c = connection
            c.lastSyncUnix = Int64(Date().timeIntervalSince1970) - age
            model.connections = [c]
            return model.lastSyncText
        }
        for age: Int64 in [-5, 0, 50] {
            XCTAssertEqual(text(age: age), String(localized: "Aktualisiert \(justNow)"), "\(age) s")
        }
        XCTAssertFalse(text(age: 61).contains(justNow))
        // Another device's clock may be hours ahead (fetch times are synced): that is not "just now".
        XCTAssertFalse(text(age: -7_200).contains(justNow))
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
        model.sidebarSelection = .newBookings
        XCTAssertNil(model.headerSyncText)
    }

    /// The account filter narrows the figure of a category, a group and „Alle Konten“: the time is that of the same accounts.
    func testAccountFilterNarrowsTheFetchTime() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let online = model.allAccounts.filter { $0.connectionId != nil && !model.isOffline($0.id) && $0.kind != .order }
        let chosen = try XCTUnwrap(online.first { a in online.contains { $0.connectionId != a.connectionId } })
        let offline = try XCTUnwrap(model.allAccounts.first { model.isOffline($0.id) })
        let now = Int64(Date().timeIntervalSince1970), weekAgo = now - 7 * 86_400
        model.connections = model.connections.map { c in
            var c = c
            c.lastSyncUnix = c.id == chosen.connectionId ? weekAgo : now
            return c
        }
        model.groups = model.groups.map { g in
            var g = g
            g.accounts = g.accounts.map { a in var a = a; a.lastFetchUnix = nil; return a }
            return g
        }
        let group = try XCTUnwrap(model.groups.first { g in g.accounts.contains { $0.id == chosen.id } })
        let category = try XCTUnwrap(model.categories.first)
        let several = SidebarItem.categories(model.categories.prefix(2).map(\.id))
        for selection: SidebarItem in [.allAccounts, .category(category.id), several, .uncategorized, .group(group.id)] {
            model.sidebarSelection = selection
            model.categoryAccountFilter = [chosen.id]
            XCTAssertEqual(model.categoryAccountIDs, [chosen.id], "\(selection)")
            XCTAssertEqual(try XCTUnwrap(model.headerSyncText).text, AppModel.syncSpanText([("x", weekAgo)])?.text, "\(selection)")
        }
        for selection: SidebarItem in [.allAccounts, .category(category.id), several] {
            model.sidebarSelection = selection
            model.categoryAccountFilter = [offline.id]
            XCTAssertEqual(model.categoryAccountIDs, [offline.id], "\(selection)")
            XCTAssertNil(model.headerSyncText, "never fetched: \(selection)")
        }
        // an order account's import does not count, also when it is chosen
        let orders = try XCTUnwrap(model.allAccounts.first { $0.kind == .order && $0.connectionId != nil && $0.connectionId != chosen.connectionId })
        for selection: SidebarItem in [.allAccounts, .category(category.id), several, .uncategorized] {
            model.sidebarSelection = selection
            model.categoryAccountFilter = [chosen.id, orders.id]
            XCTAssertEqual(Set(model.categoryAccountIDs), [chosen.id, orders.id], "\(selection)")
            XCTAssertEqual(try XCTUnwrap(model.headerSyncText).text, AppModel.syncSpanText([("x", weekAgo)])?.text, "orders: \(selection)")
        }
    }
}
