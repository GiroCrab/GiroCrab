#if os(macOS)
import GiroCrabCore
import SwiftUI
import XCTest
@testable import GiroCrabUI

// test: serial-defaults
/// „Abrufzeit“ (Ansicht anpassen) decides in every head whether the fetch time is there, once and in one wording.
@MainActor
final class FetchTimeOptionTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws {
        for key in [ViewLayout.lastFetchKey, ViewLayout.compactHeaderKey] { UserDefaults.standard.removeObject(forKey: key) }
        model = nil
    }

    private func draw(_ view: some View, on: Bool?, redaction: ReportRedaction = []) throws -> DrawnContent {
        if let on { UserDefaults.standard.set(on, forKey: ViewLayout.lastFetchKey) }
        else { UserDefaults.standard.removeObject(forKey: ViewLayout.lastFetchKey) }
        return try DrawnContent(view.environment(model).environment(\.reportRedaction, redaction)
            .defaultAppStorage(.standard).frame(width: 900))
    }

    private func assertFollowsTheOption(_ view: some View, _ time: String, file: StaticString = #filePath, line: UInt = #line) throws {
        let time = time.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        let on = try draw(view, on: true).text
        XCTAssertEqual(try draw(view, on: nil).text, on, "on by default", file: file, line: line)
        XCTAssertEqual(on.components(separatedBy: time).count, 2, "once: \(on)", file: file, line: line)
        XCTAssertFalse(try draw(view, on: false).text.contains(time), file: file, line: line)
        XCTAssertFalse(try draw(view, on: true, redaction: .personal).text.contains(time), "personal", file: file, line: line)
    }

    private func card(_ account: Account, extra: String?) -> some View {
        AssetHeaderCard(account: account, title: "Depot", valueCents: 100, valueLabel: "Wert", bandExtra: extra, plain: true,
                        subtitle: { Text(verbatim: "Unterzeile") }, valueNote: { EmptyView() },
                        accessory: { EmptyView() }, actions: { _ in EmptyView() })
    }

    func testDepotShowsItAtTheEndOfTheBandsLine() throws {
        let depot = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage && $0.connectionId != nil })
        let time = try XCTUnwrap(model.lastFetchText(for: depot, absolute: true)).text
        for extra in [nil, "Gewinn"] { try assertFollowsTheOption(card(depot, extra: extra), time) }
        let on = try draw(card(depot, extra: "Gewinn"), on: true)
        XCTAssertEqual(on.size.height, try draw(card(depot, extra: "Gewinn"), on: false).size.height)
        XCTAssertEqual(try on.frame(of: "Gewinn").midY, try on.frame(of: time).midY, accuracy: 2, "the same line")
        XCTAssertGreaterThan(try on.frame(of: time).minX, try on.frame(of: "Gewinn").maxX)
        XCTAssertEqual(try on.frame(of: time).maxX, try draw(card(depot, extra: nil), on: true).frame(of: time).maxX, accuracy: 1)
    }

    /// The time goes before anything else is cut off, and the band keeps its height.
    func testNarrowBandDropsTheTimeFirst() throws {
        let amount = "Verfügbar 2.400,00 € von 5.000,00 € (berechnet)"
        let fetch = try XCTUnwrap(BandFetch(("29.12.2026, 17:46", nil), title: "Visa Gold Kreditkarte", follows: true))
        func band(_ width: CGFloat) throws -> DrawnContent {
            try DrawnContent(ViewBand(fetch: fetch) { Text(verbatim: "Visa Gold Kreditkarte") } value: { Text(verbatim: "−642,80 €") }
                caption: { Text(verbatim: "Kontostand") } extra: { Text(verbatim: amount) }.frame(width: width))
        }
        var shown: [Bool] = []
        for width in stride(from: CGFloat(800), through: 400, by: -20) {
            let drawn = try band(width)
            XCTAssertTrue(drawn.text.contains(amount), "\(width): \(drawn.text)")
            XCTAssertEqual(drawn.size.height, ViewLayout.bandHeight, "\(width)")
            shown.append(drawn.text.contains(fetch.text))
        }
        XCTAssertEqual(shown.first, true)
        XCTAssertEqual(shown.last, false)
        XCTAssertEqual(shown, shown.filter { $0 } + shown.filter { !$0 }, "it does not come back")
        XCTAssertEqual(BandFetch.twoLines("Visa Gold Kreditkarte"), ["Visa Gold", "Kreditkarte"])
        XCTAssertTrue(fetch.tooltip.contains(fetch.text))
    }

    /// Wherever the card's available amount stands, the time stays at the end of the band's line.
    func testCardAmountPlacementDoesNotMoveTheTime() throws {
        let card = try XCTUnwrap(model.allAccounts.first { $0.kind == .creditCard && $0.creditLimitCents != nil && $0.connectionId != nil })
        model.sidebarSelection = .account(card.id)
        let time = try XCTUnwrap(model.lastFetchText(for: card, absolute: true)).text
        defer { UserDefaults.standard.removeObject(forKey: ViewLayout.headerCardAvailabilityPlacementKey) }
        let frames = try CardAvailabilityPlacement.allCases.map { placement in
            UserDefaults.standard.set(placement.rawValue, forKey: ViewLayout.headerCardAvailabilityPlacementKey)
            return try draw(StreamHeaderCard(part: .band), on: true).frame(of: time)
        }
        XCTAssertEqual(frames[0].maxX, frames[1].maxX, accuracy: 1)
        XCTAssertEqual(frames[0].midY, frames[1].midY, accuracy: 1)
    }

    private func depotBand(_ depot: Account) -> some View {
        AssetHeaderCard(account: depot, title: "Depot", valueCents: 100, valueLabel: "Wert", bandExtra: "7 Positionen", showsIdentity: true,
                        plain: true, subtitle: { EmptyView() }, valueNote: { EmptyView() }, accessory: { EmptyView() }, actions: { _ in EmptyView() })
    }

    /// A depot follows the account's switches: bank, number, holder, then the count and the fetch time on one line.
    func testDepotBandFollowsTheAccountsSwitches() throws {
        let keys = [ViewLayout.headerBankNameKey, ViewLayout.headerAccountIdentifierKey, ViewLayout.headerAccountHolderKey]
        defer { keys.forEach { UserDefaults.standard.removeObject(forKey: $0) } }
        let depot = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage && !$0.accountNumber.isEmpty })
        let time = try XCTUnwrap(model.lastFetchText(for: depot, absolute: true)).text
        let personal = [depot.bankName, String(localized: "Depotnr. \(depot.accountNumber)"), depot.owner]
        let shown = try draw(depotBand(depot), on: true)
        let frames = try (personal + ["7 Positionen", time]).map { try shown.frame(of: $0) }
        for (left, right) in zip(frames, frames.dropFirst()) {
            XCTAssertLessThan(left.maxX, right.minX)
            XCTAssertEqual(left.midY, right.midY, accuracy: 2, "the same line")
        }
        let hidden = try draw(depotBand(depot), on: true, redaction: .personal)
        for text in personal { XCTAssertFalse(hidden.text.contains(text), text) }
        for (key, text) in zip(keys, personal) {
            UserDefaults.standard.set(false, forKey: key)
            let drawn = try draw(depotBand(depot), on: true)
            XCTAssertFalse(drawn.text.contains(text), text)
            XCTAssertEqual(drawn.size.height, shown.size.height)
        }
        XCTAssertTrue(try draw(depotBand(depot), on: true).text.contains("7 Positionen"))
    }

    func testDepotWithoutANumberShowsNoLabelForIt() throws {
        let depot = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage && $0.accountNumber.isEmpty && $0.iban.isEmpty })
        let text = try draw(depotBand(depot), on: true).text
        XCTAssertTrue(text.contains(depot.owner), text)
        XCTAssertFalse(text.contains(String(localized: "Depotnr. \("")").trimmingCharacters(in: .whitespaces)), text)
    }

    /// Too little room: the time goes first, then the count, the holder, the number, the bank.
    func testNarrowDepotBandDropsDetailsInOrder() throws {
        let depot = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage && !$0.accountNumber.isEmpty })
        let time = try XCTUnwrap(model.lastFetchText(for: depot, absolute: true)).text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        let order = [depot.bankName, depot.accountNumber, depot.owner, "7 Positionen", time]
        var counts: [Int] = []
        for width in stride(from: CGFloat(800), through: 240, by: -20) {
            let text = try DrawnContent(depotBand(depot).environment(model).defaultAppStorage(.standard).frame(width: width)).text
            let shown = order.map(text.contains)
            XCTAssertEqual(shown, shown.sorted { $0 && !$1 }, "\(width): \(text)")
            counts.append(shown.filter { $0 }.count)
        }
        XCTAssertEqual(counts, counts.sorted(by: >), "nothing comes back")
        XCTAssertEqual(counts.first, order.count)
        XCTAssertLessThanOrEqual(try XCTUnwrap(counts.last), 2)
    }

    /// The window of the menu bar has a switch of its own; the app's privacy mode hides the time there too.
    func testMenuBarWindowHidesTheTimeInPrivacyMode() throws {
        let keys = [PrivacyMode.enabledKey, PrivacyMode.scopeKey, MenuBarSummary.privateKey, MenuBarSummary.accountsKey, MenuBarSummary.focusKey]
        defer { keys.forEach { UserDefaults.standard.removeObject(forKey: $0) } }
        let giro = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking && $0.connectionId != nil })
        UserDefaults.standard.set(String(giro.id), forKey: MenuBarSummary.accountsKey)
        UserDefaults.standard.set(String(giro.id), forKey: MenuBarSummary.focusKey)
        let time = try XCTUnwrap(model.lastFetchText(for: giro, absolute: true)).text
            .split(whereSeparator: \.isWhitespace).joined(separator: " ")
        for (enabled, scope, shown) in [(false, PrivacyMode.Scope.personal, true), (true, .amounts, true), (true, .personal, false)] {
            UserDefaults.standard.set(enabled, forKey: PrivacyMode.enabledKey)
            UserDefaults.standard.set(scope.rawValue, forKey: PrivacyMode.scopeKey)
            XCTAssertEqual(try draw(MenuBarPopover(), on: true).text.contains(time), shown, "\(enabled) \(scope)")
        }
    }

    func testAccountsWithoutAFetchShowNothing() throws {
        let offline = try XCTUnwrap(model.allAccounts.first { model.isOffline($0.id) })
        XCTAssertEqual(try draw(card(offline, extra: nil), on: true).text, try draw(card(offline, extra: nil), on: false).text)
    }

    func testBookingHeadsFollowTheOption() throws {
        UserDefaults.standard.set(true, forKey: ViewLayout.compactHeaderKey) // no diagram
        let giro = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking && $0.connectionId != nil })
        let group = try XCTUnwrap(model.groups.first { g in g.accounts.contains { $0.connectionId != nil && $0.kind != .brokerage } })
        for selection: SidebarItem in [.account(giro.id), .group(group.id), .allAccounts] {
            model.sidebarSelection = selection
            let time = try XCTUnwrap(selection == .account(giro.id)
                ? model.lastFetchText(for: giro, absolute: true)?.text : model.headerSyncText?.text)
            try assertFollowsTheOption(VStack { StreamHeaderCard(part: .band); StreamHeaderCard(part: .diagram) }, time)
        }
    }
}
#endif
