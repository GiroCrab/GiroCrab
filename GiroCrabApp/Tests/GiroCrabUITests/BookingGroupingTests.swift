#if os(macOS)
import SwiftUI
import Vision
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// What a level is grouped by (docs/GRUPPIEREN_UI.md).
final class BookingGroupingRulesTests: XCTestCase {
    /// 1 car: 2 fuel, 3 repairs. 10 leisure: 11 food (12 restaurants, 13 cafés), 14 cinema. 20 donations.
    private static let parents: Set<Int64?> = [nil, 1, 10, 11]

    private func scope(_ category: Int64? = nil, account: Bool = false, uncategorized: Bool = false) -> GroupingScope {
        GroupingScope(categoryID: category, hasNoCategories: uncategorized, isSingleAccount: account) { Self.parents.contains($0) }
    }

    private func groups(_ scope: GroupingScope) -> BookingGrouping {
        var g = BookingGrouping()
        g.enter(scope)
        g.setShown(true, in: scope)
        return g
    }

    private func category(_ id: Int64, direct: Bool = false) -> BookingGroupKey { .category(categoryId: id, direct: direct) }

    func testGoesDownTheCategoriesThenToTheRecipientsAndStaysThere() {
        var g = groups(scope())
        XCTAssertEqual(g.place.by, .category)
        g.open(category(10), of: .category, name: "Freizeit", in: scope())
        XCTAssertEqual(g.place.by, .category)
        g.open(category(14), of: .category, name: "Kino", in: scope())
        XCTAssertEqual(g.place.by, .counterparty, "no subcategories left")
        let recipients = g.place
        g.open(.counterparty(merchantKey: "x"), of: .counterparty, name: "X", in: scope())
        XCTAssertNil(g.place.by)
        XCTAssertEqual(g.chartPlace, recipients, "the chart stays and picks the recipient out")
        XCTAssertEqual(g.pickedKey, .counterparty(merchantKey: "x"))
        XCTAssertEqual(g.dimension, .counterparty)
        XCTAssertEqual(g.options(in: scope()), [.counterparty, .account])
        g.group(by: .account, in: scope())
        XCTAssertEqual(g.chartPlace, g.place, "divided further, the chart goes along")
        g.group(by: .counterparty, in: scope())
        XCTAssertEqual(g.chartPlace, recipients, "and comes back")
        g.goUp(to: 1)
        XCTAssertEqual(g.path.map(\.name), ["Freizeit"])
        XCTAssertEqual(g.place.by, .category)
    }

    func testAChoiceCountsForEveryGroupOfItsKind() {
        var g = groups(scope(1))
        g.group(by: .account, in: scope(1))
        g.enter(scope(10))
        XCTAssertEqual(g.place.by, .account, "another category with subcategories")
        g.enter(scope(20))
        XCTAssertEqual(g.place.by, .counterparty, "one without")
        g.group(by: .account, in: scope(20))
        g.enter(scope())
        XCTAssertEqual(g.place.by, .category)
        g.open(category(20), of: .category, name: "Spenden", in: scope())
        XCTAssertEqual(g.place.by, .account, "the same place, reached through the groups")
    }

    func testOffersOnlyWhatDividesTheBookings() {
        XCTAssertEqual(groups(scope(account: true)).options(in: scope(account: true)), [.category, .counterparty])
        XCTAssertEqual(groups(scope(uncategorized: true)).options(in: scope(uncategorized: true)), [.counterparty, .account])
        var g = groups(scope(1))
        g.open(category(1, direct: true), of: .category, name: "Direkt", in: scope(1))
        XCTAssertEqual(g.place.by, .counterparty, "bookings directly in a category have no subcategories")
    }

    func testAVanishedGroupTakesOnlyTheOnesBelowItAlong() {
        var g = groups(scope())
        g.group(by: .account, in: scope())
        g.open(.account(accountId: 1), of: .account, name: "Giro", in: scope())
        g.group(by: .category, in: scope())
        g.open(category(10), of: .category, name: "Freizeit", in: scope())
        g.open(category(14), of: .category, name: "Kino", in: scope())
        g.dropVanished(in: scope()) { $0.key != self.category(10) }
        XCTAssertEqual(g.path.map(\.name), ["Giro"])
        XCTAssertEqual(g.place.by, .category, "as it was divided there before")
    }

    func testAnotherChartKeepsTheOpenedGroups() {
        var g = groups(scope())
        g.open(category(10), of: .category, name: "Freizeit", in: scope())
        g.setShown(false, in: scope())
        XCTAssertTrue(g.path.isEmpty, "the list is whole")
        g.setShown(true, in: scope())
        XCTAssertEqual(g.path.map(\.name), ["Freizeit"])
        g.setShown(false, in: scope())
        g.enter(scope(1))
        g.setShown(true, in: scope(1))
        XCTAssertTrue(g.path.isEmpty)
    }

    func testWithoutSubcategoriesNothingIsDividedByCategory() {
        let flat = GroupingScope(categoryID: 1) { _ in false }
        var g = groups(scope(1))
        XCTAssertEqual(g.place.by, .category)
        g.leaveCategories(in: flat)
        XCTAssertEqual(g.place.by, .counterparty)
        XCTAssertEqual(g.options(in: flat), [.counterparty, .account])

        var inAccount = groups(scope(1))
        inAccount.group(by: .account, in: scope(1))
        inAccount.open(.account(accountId: 7), of: .account, name: "Giro", in: scope(1))
        XCTAssertEqual(inAccount.place.by, .category)
        inAccount.leaveCategories(in: flat)
        XCTAssertEqual(inAccount.path.map(\.name), ["Giro"])
        XCTAssertEqual(inAccount.place.by, .counterparty)

        // what ‹ › bring back stays when it does not need the subcategories
        g.group(by: .account, in: flat)
        var restored = BookingGrouping()
        restored.restore(g.place)
        restored.leaveCategories(in: flat)
        XCTAssertEqual(restored.place.by, .account)
    }

    func testAnEntryWithOnlyTheOtherDirectionDoesNotChangeTheWish() {
        var g = groups(scope(20))
        g.fallBack(to: .income)
        XCTAssertEqual(g.place.side, .income)
        g.enter(scope())
        XCTAssertEqual(g.place.side, .expenses)
        g.show(.income)
        g.enter(scope(1))
        XCTAssertEqual(g.place.side, .income)
    }
}

@MainActor
final class BookingGroupingModelTests: XCTestCase {
    private func demo() -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.period = .all
        return model
    }

    private func settle(_ model: AppModel) async {
        for _ in 0..<1000 where model.isReloadingList { try? await Task.sleep(for: .milliseconds(5)) }
        XCTAssertFalse(model.isReloadingList, "the list is still loading")
    }

    private func page(_ model: AppModel) async throws -> GroupedPage {
        await model.loadGroupedPage()
        return try XCTUnwrap(model.groupedPage)
    }

    private func open(_ group: BookingGroup, in page: GroupedPage, _ model: AppModel) async {
        model.openGroup(group, in: page, uncategorized: model.uncategorizedLabel)
        await settle(model)
    }

    /// The rule of the whole feature: the bookings of an opened group are those that made its amount.
    func testAnOpenedGroupListsExactlyWhatWasClicked() async throws {
        for dimension in GroupingDimension.allCases {
            let model = demo()
            model.showGroups(true)
            model.groupBookings(by: dimension)
            let page = try await page(model)
            XCTAssertGreaterThan(page.groups.groups.count, 1, "\(dimension)")
            XCTAssertEqual(page.groups.totalCents, model.page.map { -$0.expenseCents }, "the list's own expenses")
            for group in page.groups.groups.prefix(6) {
                await open(group, in: page, model)
                let list = try XCTUnwrap(model.page)
                XCTAssertEqual(-list.expenseCents, group.sumCents, "\(dimension) \(group.name)")
                // like every list it also shows accounts no sum counts (orders already paid by card)
                let counted = model.bookings.filter { model.account(for: $0.accountId)?.includeInTotal ?? false }
                XCTAssertEqual(list.totalCount, UInt32(model.bookings.count), "all rows are loaded")
                XCTAssertEqual(counted.count, Int(group.bookingCount), "\(dimension) \(group.name)")
                model.goBack()
                await settle(model)
                XCTAssertTrue(model.grouping.path.isEmpty)
                XCTAssertEqual(model.grouping.place.by, dimension)
            }
        }
    }

    func testBackAndForwardWalkTheOpenedGroups() async throws {
        let model = demo()
        model.showGroups(true)
        let page = try await page(model), group = try XCTUnwrap(page.groups.groups.first)
        await open(group, in: page, model)
        model.goBack()
        XCTAssertTrue(model.grouping.path.isEmpty)
        XCTAssertTrue(model.showsGroups)
        model.goForward()
        XCTAssertEqual(model.grouping.path.map(\.key), [group.key])
        // another entry in the sidebar starts at its top, and back leads into the group again
        model.sidebarSelection = .uncategorized
        XCTAssertTrue(model.grouping.path.isEmpty)
        model.goBack()
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
        XCTAssertEqual(model.grouping.path.map(\.key), [group.key])
        await settle(model)
        XCTAssertEqual(model.page?.totalCount, group.bookingCount)
    }

    /// The last group leaves the chart as it is: a second click lets it go, one beside it changes over.
    func testAPickedGroupCanBeLetGoAndExchanged() async throws {
        let model = demo()
        model.showGroups(true)
        model.groupBookings(by: .counterparty)
        let page = try await page(model), groups = page.groups.groups
        await open(groups[0], in: page, model)
        let picked = try await self.page(model)
        XCTAssertEqual(picked.groups, page.groups, "the chart stays")
        XCTAssertTrue(picked.request.isSameLevel(as: page.request))
        XCTAssertEqual(model.grouping.pickedKey, groups[0].key)
        XCTAssertEqual(model.page?.totalCount, groups[0].bookingCount)
        await open(groups[1], in: page, model)
        XCTAssertEqual(model.grouping.path.map(\.key), [groups[1].key], "beside it, not inside it")
        await open(groups[1], in: page, model)
        XCTAssertTrue(model.grouping.path.isEmpty)
    }

    /// The figures of the list are about the opened group, a merchant's list knows none.
    func testTheFiguresFollowTheOpenedGroup() async throws {
        let model = demo()
        await settle(model)
        let whole = model.consumptionThisMonth + model.investedThisMonth
        model.showGroups(true)
        let page = try await page(model)
        await open(try XCTUnwrap(page.groups.groups.first), in: page, model)
        let flow = try XCTUnwrap(model.page?.flow)
        XCTAssertEqual([model.consumptionThisMonth, model.investedThisMonth], [flow.consumptionCents, flow.investedCents])
        XCTAssertNotEqual(model.consumptionThisMonth + model.investedThisMonth, whole)
        let booking = try XCTUnwrap(model.bookings.first)
        model.focusMerchant(of: booking)
        await settle(model)
        XCTAssertNotNil(model.merchantFocus)
        XCTAssertNil(model.currentFilter.side)
        model.leaveMerchantFocus()
        model.goUpInGroups(to: 0)
        await settle(model)
        XCTAssertEqual(model.consumptionThisMonth + model.investedThisMonth, whole)
    }

    /// A click on the chart of another level, which is on screen until the new one is loaded.
    func testAClickOnAnOldChartDoesNothing() async throws {
        let model = demo()
        model.showGroups(true)
        let page = try await page(model), groups = page.groups.groups
        await open(groups[0], in: page, model)
        await open(groups[1], in: page, model)
        XCTAssertEqual(model.grouping.path.map(\.key), [groups[0].key])
    }

    /// Both selections show the first level of their subcategories; only the bookings are others.
    func testAClickOnTheChartOfAnotherSelectionOpensNothing() async throws {
        let model = demo()
        let parents = model.categoryTree.filter { $0.children?.isEmpty == false && $0.category.totalCents < 0 }.map(\.id)
        XCTAssertGreaterThan(parents.count, 1)
        model.sidebarSelection = .category(parents[0])
        await settle(model)
        model.showGroups(true)
        let old = try await page(model), group = try XCTUnwrap(old.groups.groups.first)
        model.sidebarSelection = .category(parents[1])
        await settle(model)
        await open(group, in: old, model)
        XCTAssertTrue(model.grouping.path.isEmpty)
        XCTAssertEqual(model.currentFilter.categoryId, parents[1])
        let new = try await page(model), inside = try XCTUnwrap(new.groups.groups.first)
        await open(inside, in: new, model)
        XCTAssertEqual(model.grouping.path.map(\.key), [inside.key])
    }

    func testARenamedAccountIsRenamedInTheChart() async throws {
        let model = demo()
        model.showGroups(true)
        model.groupBookings(by: .account)
        let before = try await page(model), group = try XCTUnwrap(before.groups.groups.first)
        guard case .account(let id) = group.key else { return XCTFail("\(group.key)") }
        model.renameAccount(id, to: "Haushalt neu")
        let after = try await page(model)
        XCTAssertEqual(after.groups.groups.first { $0.key == group.key }?.name, "Haushalt neu")
        XCTAssertEqual(after.groups.totalCents, before.groups.totalCents)
    }

    /// The path, the printed header and what ‹ › bring back.
    func testOpenedGroupsFollowARename() async throws {
        let model = demo(), account = try await openLargest(.account, model)
        guard case .account(let accountID) = account.key else { return XCTFail("\(account.key)") }
        model.groupBookings(by: .category)
        let inside = try await page(model)
        let group = try XCTUnwrap(inside.groups.groups.first { $0.key != .uncategorized })
        guard case .category(let categoryID, false) = group.key else { return XCTFail("\(group.key)") }
        await open(group, in: inside, model)
        let named = { Array(model.exportReport(bookings: [], accountIDs: nil, period: .current, bookingIDs: nil, options: nil).filterNotes.dropFirst()) }
        XCTAssertEqual(named(), [account.name, group.name])
        model.renameAccount(accountID, to: "Haushalt neu")
        model.renameCategory(categoryID, to: "Alltag neu")
        await settle(model)
        XCTAssertEqual(named(), ["Haushalt neu", "Alltag neu"])
        let path = try DrawnContent(GroupingPath().environment(model).frame(width: 700))
        XCTAssertTrue(path.contains("Alltag neu"), path.text)
        model.goUpInGroups(to: 0)
        await settle(model)
        model.goBack()
        await settle(model)
        XCTAssertEqual(named(), ["Haushalt neu", "Alltag neu"])
    }

    /// A folder of only depots has no groups, so nobody could close one that was opened before.
    func testMovingTheOpenedAccountOutOfADepotFolderShowsTheWholeListAgain() async throws {
        let model = demo()
        let depot = try XCTUnwrap(model.allAccounts.first { model.depotKind(of: $0.id) == .securities && !$0.isArchived && $0.inTotal })
        _ = try await openLargest(.account, model)
        guard case .account(let opened)? = model.grouping.path.first?.key else { return XCTFail("no account") }
        XCTAssertNotEqual(model.depotKind(of: opened), .securities)
        let folder = try XCTUnwrap(model.createUserGroup(name: "Depot-Ordner", moving: depot.id))
        model.moveAccount(opened, to: folder)
        model.sidebarSelection = .userGroup(folder)
        await settle(model)
        let page = try await page(model)
        let group = try XCTUnwrap(page.groups.groups.first { $0.key == .account(accountId: opened) })
        model.groupBookings(by: .account)
        await open(group, in: page, model)
        XCTAssertEqual(model.currentFilter.openedAccount, opened)
        let account = try XCTUnwrap(model.account(for: opened))
        for (change, undo) in [
            ({ model.moveAccount(opened, to: nil) }, { model.moveAccount(opened, to: folder) }),
            ({ model.setAccountArchived(account, true) }, { model.setAccountArchived(account, false) }),
        ] {
            change()
            await settle(model)
            XCTAssertFalse(model.canGroupBookings)
            XCTAssertNil(model.currentFilter.openedAccount)
            XCTAssertFalse(model.kpiFollowsList)
            // an archived account stays in the folder, so its bookings may be listed, but not only they
            let whole = try XCTUnwrap(model.vault).listTransactions(filter: model.selectionFilter)
            XCTAssertEqual(model.bookings.map(\.id), whole.transactions.map(\.id))
            undo()
            await settle(model)
            XCTAssertEqual(model.currentFilter.openedAccount, opened, "groups again, and the path shows")
        }
    }

    /// The tiles count the list of the opened group, so a search narrows them, too.
    func testASearchNarrowsTheFiguresOfTheOpenedGroup() async throws {
        let model = demo()
        _ = try await openLargest(.category, model)
        let tiles = { [model.consumptionThisMonth, model.investedThisMonth] }, before = tiles()
        XCTAssertNotEqual(before, [0, 0])
        for (search, expected) in [("no such booking", [0, 0]), ("", before)] {
            model.searchText = search
            model.searchTask?.cancel() // its own reload after a pause would replace this one
            model.reloadListInBackground()
            await model.scopeLoadTask?.value
            XCTAssertEqual(model.bookings.isEmpty, !search.isEmpty)
            XCTAssertEqual(tiles(), expected)
        }
    }

    func testAnEntryWithOnlyIncomeShowsIt() async throws {
        let model = demo()
        let income = try XCTUnwrap(model.categoryTree.first { $0.category.totalCents > 0 })
        model.showGroups(true)
        model.sidebarSelection = .category(income.id)
        let page = try await page(model)
        XCTAssertEqual(model.grouping.place.side, .income)
        XCTAssertGreaterThan(page.groups.totalCents, 0)
        XCTAssertEqual(page.request, model.groupingRequest, "nothing to load again")
        let expenses = model.grouping.requestedPlace
        model.showGroupingSide(.expenses)
        XCTAssertEqual(model.grouping.requestedPlace, expenses, "wished for already: nothing loads again")
        XCTAssertEqual(model.grouping.place.side, .income, "the direction the chart shows")
        model.sidebarSelection = .allAccounts
        XCTAssertEqual(model.grouping.place.side, .expenses)
    }

    /// „Gruppen“ changes only the chart, and another chart shows the whole list again.
    func testSwitchingTheChart() async throws {
        let model = demo()
        let rows = model.bookings.map(\.id), selected = model.selectedBooking?.id
        model.showGroups(true)
        XCTAssertEqual(model.bookings.map(\.id), rows)
        XCTAssertEqual(model.selectedBooking?.id, selected)
        let page = try await page(model), group = try XCTUnwrap(page.groups.groups.first)
        await open(group, in: page, model)
        XCTAssertNotEqual(model.bookings.count, rows.count)
        model.showGroups(false)
        await settle(model)
        XCTAssertEqual(model.bookings.map(\.id), rows)
        XCTAssertNil(model.groupingRequest)
        model.goBack()
        XCTAssertEqual(model.grouping.path.map(\.key), [group.key])
    }

    /// Which lists have which chart: a search has no balance of its own, but it can be grouped.
    func testListsWithoutABalanceCanBeGrouped() {
        let model = demo()
        XCTAssertTrue(model.hasBalanceChart && model.canGroupBookings && model.hasDiagram)
        model.sidebarSelection = .uncategorized
        XCTAssertTrue(!model.hasBalanceChart && model.canGroupBookings && model.hasDiagram)
        model.sidebarSelection = .newBookings
        XCTAssertFalse(model.hasBalanceChart || model.canGroupBookings || model.hasDiagram)
    }

    /// Slices are what a depot's composition draws: no group below zero, shares of what is drawn, a colour of its own.
    func testSlicesLeaveOutGroupsBelowZero() {
        let model = demo()
        model.showGroups(true)
        func group(_ id: Int64, _ cents: Int64) -> BookingGroup {
            BookingGroup(key: .category(categoryId: id, direct: false), name: "\(id)", bookingCount: 3, sumCents: cents)
        }
        guard let request = model.groupingRequest else { return XCTFail("no groups") }
        let rest = BookingGroup(key: .uncategorized, name: "", bookingCount: 1, sumCents: 100)
        let groups = BookingGroups(groups: [group(1, 1_000), group(2, 500), rest, group(3, -1_250)], totalCents: 350,
                                   neutralCount: 0, otherCurrencyCount: 0)
        let slices = GroupSlices(GroupedPage(request: request, side: .expenses, groups: groups), uncategorized: "Ohne Kategorie")
        XCTAssertEqual(slices.slices.map(\.label), ["1", "2", "Ohne Kategorie"])
        XCTAssertEqual(slices.total, 1_600)
        XCTAssertEqual(Set(slices.slices.map { "\($0.color)" }).count, 3)
        XCTAssertEqual(slices.slices.compactMap(slices.group).map(\.sumCents), [1_000, 500, 100])
        XCTAssertFalse(slices.slices[0].personal, "category names are labels")
    }

    /// With bookings in the list, "no expenses" would be wrong: refunds used them up.
    func testEmptyChartTellsNoBookingsFromNothingLeftOver() throws {
        let model = demo()
        model.showGroups(true)
        let request = try XCTUnwrap(model.groupingRequest)
        func shown(_ side: FlowSide, _ cents: [Int64]) -> String? {
            let groups = cents.enumerated().map { BookingGroup(key: .account(accountId: Int64($0.offset)), name: "Konto", bookingCount: 2, sumCents: $0.element) }
            let page = GroupedPage(request: request, side: side, groups: BookingGroups(
                groups: groups, totalCents: cents.reduce(0, +), neutralCount: 0, otherCurrencyCount: 0))
            return GroupSlices(page, uncategorized: "").slices.isEmpty ? page.emptyChartText : nil
        }
        XCTAssertEqual(shown(.expenses, []), String(localized: "Keine Ausgaben im Zeitraum"))
        XCTAssertEqual(shown(.income, []), String(localized: "Keine Einnahmen im Zeitraum"))
        XCTAssertEqual(shown(.expenses, [0, -500]), String(localized: "Unterm Strich keine Ausgaben im Zeitraum"))
        XCTAssertEqual(shown(.income, [-500]), String(localized: "Unterm Strich keine Einnahmen im Zeitraum"))
        XCTAssertNil(shown(.expenses, [0, 500]))
    }

    /// Recipients and accounts are personal; the amounts of every group are covered with them.
    func testHiddenGroupsShowNeitherNamesNorAmounts() async throws {
        let model = demo()
        model.showGroups(true)
        model.groupBookings(by: .counterparty)
        let page = try await page(model), group = try XCTUnwrap(page.groups.groups.first)
        await open(group, in: page, model)
        let amount = Money.format(group.sumCents, currency: "EUR").filter { !$0.isWhitespace }, name = group.name.filter { !$0.isWhitespace }
        // the amount stands there right after the click, before the figures are read again
        let shown = try await text([], of: model)
        XCTAssertTrue(shown.contains(name) && shown.contains(amount), shown)
        let hidden = try await text([.personal, .amounts], of: model)
        XCTAssertFalse(hidden.contains(name) || hidden.contains(amount), hidden)
        XCTAssertTrue(hidden.contains("Ausgaben") || hidden.contains("Expenses"), hidden)
    }

    /// The path to an opened group starts with the tag from the sidebar, whose name can be a person's.
    func testThePathHidesTheNameOfATag() async throws {
        let model = demo(), tag = try XCTUnwrap(model.tags.first { $0.name == "Auto" })
        model.sidebarSelection = .tag(tag.id)
        await settle(model)
        let group = try await openLargest(.category, model)
        let name = group.title(uncategorized: model.uncategorizedLabel).filter { !$0.isWhitespace }
        let shown = try await text([], of: model)
        XCTAssertTrue(shown.contains("Auto") && shown.contains(name), shown)
        let hidden = try await text(.tagNames, of: model)
        XCTAssertFalse(hidden.contains("Auto"), hidden)
        XCTAssertTrue(hidden.contains(name), "control, a category is no tag: \(hidden)")
    }

    /// Read off the picture of a window: `DrawnContent` leaves out scroll views.
    private func text(_ hidden: ReportRedaction, of model: AppModel) async throws -> String {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 760, height: 220), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0
        defer { window.close() }
        let view = NSHostingView(rootView: GroupChart().padding(20).frame(width: 760, height: 220).background(Theme.card)
            .environment(\.chartAreaHeight, 180).environment(model).environment(\.reportRedaction, hidden))
        window.contentView = view
        window.orderFront(nil)
        try await Task.sleep(for: .milliseconds(300))
        let rep = try XCTUnwrap(NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 1520, pixelsHigh: 440, bitsPerSample: 8, samplesPerPixel: 4,
                                                 hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
        rep.size = view.bounds.size
        view.cacheDisplay(in: view.bounds, to: rep)
        let request = VNRecognizeTextRequest()
        request.recognitionLanguages = ["de-DE"]
        request.usesLanguageCorrection = false
        try VNImageRequestHandler(cgImage: XCTUnwrap(rep.cgImage)).perform([request])
        return (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: "\n").filter { $0 == "\n" || !$0.isWhitespace }
    }

    /// Opens the largest group of `dimension`, the way a click does.
    private func openLargest(_ dimension: GroupingDimension, _ model: AppModel) async throws -> BookingGroup {
        model.showGroups(true)
        model.groupBookings(by: dimension)
        let page = try await page(model), group = try XCTUnwrap(page.groups.groups.first)
        await open(group, in: page, model)
        XCTAssertEqual(model.grouping.path.map(\.key), [group.key])
        return group
    }

    func testAnExportOfAnOpenedAccountHoldsWhatTheListShows() async throws {
        let model = demo(), group = try await openLargest(.account, model)
        guard case .account(let id) = group.key else { return XCTFail("\(group.key)") }
        XCTAssertEqual(model.exportScopeAccountIDs, [id], "the sheet ticks only this account")
        let loaded = try await model.loadExportPage(accountIDs: [id], period: .current, bookingIDs: nil, options: nil)
        XCTAssertEqual(try XCTUnwrap(loaded).bookings.map(\.id), model.bookings.map(\.id))
        // the user's own choice in the sheet counts
        let other = try XCTUnwrap(model.allAccounts.first { $0.id != id && $0.kind == .checking })
        let chosen = model.exportFilter(accountIDs: [other.id], period: .current, options: nil)
        XCTAssertEqual(chosen.accountIds, [other.id])
        XCTAssertNil(chosen.openedAccount)
        // a bank statement is the whole account
        let statement = model.exportFilter(accountIDs: [id], period: .all, options: nil, ignoreListFilters: true)
        XCTAssertEqual(statement.accountIds, [id])
        XCTAssertNil(statement.openedAccount)
        XCTAssertNil(statement.side)
    }

    func testAPrintedGroupIsNamed() async throws {
        let model = demo()
        let notes = { model.exportPDFRequest(accountIDs: [], period: .current, bookingIDs: nil, options: ExportOptions()).filterNotes }
        XCTAssertEqual(notes(), [])
        let group = try await openLargest(.category, model)
        XCTAssertEqual(notes(), [PrintDirection.expenses.title, group.title(uncategorized: model.uncategorizedLabel)])
        model.showGroups(false)
        XCTAssertEqual(notes(), [], "the list is whole again")
    }

    /// The PDF has the account in its title, or others are chosen in the sheet; the printed list names every step.
    func testAPrintedGroupInsideAnAccountKeepsItsName() async throws {
        let model = demo(), account = try await openLargest(.account, model)
        guard case .account(let id) = account.key else { return XCTFail("\(account.key)") }
        model.groupBookings(by: .category)
        let inside = try await page(model)
        let group = try XCTUnwrap(inside.groups.groups.first { $0.key != .uncategorized })
        await open(group, in: inside, model)
        func notes(_ ids: [Int64]) -> [String] {
            model.exportPDFRequest(accountIDs: ids, period: .current, bookingIDs: nil, options: ExportOptions()).filterNotes
        }
        XCTAssertEqual(notes([id]), [PrintDirection.expenses.title, group.name])
        let printed = model.exportReport(bookings: [], accountIDs: nil, period: .current, bookingIDs: nil, options: nil)
        XCTAssertEqual(printed.filterNotes, [PrintDirection.expenses.title, account.name, group.name])
        let other = try XCTUnwrap(model.allAccounts.first { $0.id != id && $0.kind == .checking })
        XCTAssertEqual(notes([other.id]), [PrintDirection.expenses.title, group.name], "not the account that is left out")
    }

    func testTheSumBesideAGroupTheSelectionNoLongerHasIsZero() async throws {
        let model = demo(), group = try await openLargest(.counterparty, model)
        let whole = try await page(model)
        XCTAssertEqual(whole.sum(of: model.grouping.pickedKey), group.sumCents)
        XCTAssertEqual(whole.sum(of: nil), whole.groups.totalCents)
        let other = try XCTUnwrap(whole.groups.groups.first { $0.key != group.key && !group.name.contains($0.name) })
        model.searchText = other.name
        for _ in 0..<300 where model.currentFilter.search != other.name { try await Task.sleep(for: .milliseconds(10)) }
        await settle(model)
        let found = try await page(model)
        XCTAssertEqual(model.grouping.pickedKey, group.key)
        XCTAssertGreaterThan(found.groups.totalCents, 0)
        XCTAssertEqual(found.sum(of: model.grouping.pickedKey), 0)
    }

    /// The expenses are still on screen right after the switch to the income.
    func testAClickOnTheOldDirectionOpensNothing() async throws {
        let model = demo()
        model.showGroups(true)
        let expenses = try await page(model), group = try XCTUnwrap(expenses.groups.groups.first)
        model.showGroupingSide(.income)
        await open(group, in: expenses, model)
        XCTAssertTrue(model.grouping.path.isEmpty)
        model.showGroupingSide(.expenses)
        await open(group, in: expenses, model)
        XCTAssertEqual(model.grouping.path.map(\.key), [group.key])
    }

    /// Several categories picked in the sidebar: each is a group, and the header never names all with the sum of one.
    func testSeveralCategoriesCanBeGrouped() async throws {
        let model = demo()
        let tops = model.categoryTree.filter { $0.category.totalCents < 0 }.prefix(3)
        XCTAssertEqual(tops.count, 3)
        model.sidebarSelection = .categories(tops.map(\.id).sorted())
        await settle(model)
        XCTAssertTrue(!model.hasBalanceChart && model.canGroupBookings && model.hasDiagram)
        let rows = model.bookings.map(\.id), whole = try XCTUnwrap(model.headerBalance?.cents)
        let notes = { model.exportPDFRequest(accountIDs: [], period: .current, bookingIDs: nil, options: ExportOptions()).filterNotes }
        let picked = notes()
        XCTAssertEqual(picked.count, 1)
        model.showGroups(true)
        model.groupBookings(by: .category)
        let page = try await page(model)
        XCTAssertEqual(Set(page.groups.groups.map(\.key)), Set(tops.map { .category(categoryId: $0.id, direct: false) }))
        for group in page.groups.groups {
            await open(group, in: page, model)
            XCTAssertEqual(model.page.map { -$0.expenseCents }, group.sumCents, group.name)
            XCTAssertLessThan(model.bookings.count, rows.count)
            XCTAssertNil(model.headerBalance, "the sum of one group is not that of the title")
            XCTAssertEqual(notes(), [PrintDirection.expenses.title] + picked + [group.name])
            XCTAssertEqual(model.exportFilter(accountIDs: nil, period: .all, options: nil, ignoreListFilters: true).categoryIds, [])
            model.goUpInGroups(to: 0)
            let draws = expectation(description: "the header draws again with the whole list")
            withObservationTracking { XCTAssertNil(model.headerBalance, "the list of the group is still on screen") } onChange: { draws.fulfill() }
            await settle(model)
            await fulfillment(of: [draws], timeout: 5)
            XCTAssertEqual(model.headerBalance?.cents, whole)
            XCTAssertEqual(model.bookings.map(\.id), rows)
        }
    }

    /// Without subcategories an opened one is left; one of several picked categories stays open, also on the way back.
    func testSeveralCategoriesLeaveASubcategoryThatIsSwitchedOff() async throws {
        let model = demo()
        let parent = try XCTUnwrap(model.categoryTree.first { $0.children?.isEmpty == false && $0.category.totalCents < 0 })
        let other = try XCTUnwrap(model.categoryTree.first { $0.id != parent.id && $0.category.totalCents < 0 })
        model.sidebarSelection = .categories([parent.id, other.id].sorted())
        await settle(model)
        model.showGroups(true)
        model.groupBookings(by: .category)
        let all = try await page(model)
        await open(try XCTUnwrap(all.groups.groups.first { $0.key == .category(categoryId: parent.id, direct: false) }), in: all, model)
        let inside = try await page(model)
        await open(try XCTUnwrap(inside.groups.groups.first), in: inside, model)
        XCTAssertEqual(model.grouping.path.count, 2)
        model.includeSubcategories = false
        await settle(model)
        let picked = [BookingGroupKey.category(categoryId: parent.id, direct: false)]
        XCTAssertEqual(model.grouping.path.map(\.key), picked)
        XCTAssertNotEqual(model.grouping.place.by, .category, "nothing to divide it by")
        XCTAssertTrue(model.bookings.allSatisfy { $0.splitCount > 0 || $0.categoryId == parent.id }, "only bookings directly in it")
        model.goUpInGroups(to: 0)
        await settle(model)
        XCTAssertEqual(model.currentFilter.categoryIds, [parent.id, other.id].sorted())
        model.goBack()
        await settle(model)
        XCTAssertEqual(model.grouping.path.map(\.key), picked)
    }

    func testBackSkipsAGroupWhoseCategoryWasDeleted() async throws {
        let model = demo()
        await settle(model)
        model.showGroups(true)
        model.groupBookings(by: .category)
        let top = try await page(model)
        let group = try XCTUnwrap(top.groups.groups.first { if case .category = $0.key { true } else { false } })
        guard case .category(let id, _) = group.key else { return XCTFail("a category") }
        await open(group, in: top, model)
        model.goUpInGroups(to: 0)
        await settle(model)
        XCTAssertTrue(model.canGoBack, "back leads to the opened group")
        model.deleteCategory(id)
        await settle(model)
        XCTAssertNil(model.categoryTree.node(id))
        model.goBack()
        await settle(model)
        XCTAssertFalse(model.grouping.path.contains { $0.key == group.key })
        XCTAssertTrue(model.currentFilter.categoryIds.isEmpty)
    }

    /// The list would stay empty under the name of the deleted category.
    func testDeletingTheOpenedCategoryShowsTheWholeListAgain() async throws {
        enum Way: CaseIterable { case shown, anotherChart, otherDevice }
        for way in Way.allCases {
            let model = demo()
            await settle(model)
            let whole = try XCTUnwrap(model.page?.totalCount)
            let group = try await openLargest(.category, model)
            guard case .category(let id, _) = group.key else { return XCTFail("\(group.key)") }
            XCTAssertLessThan(try XCTUnwrap(model.page?.totalCount), whole)
            switch way {
            case .shown: model.deleteCategory(id)
            case .anotherChart:
                model.showGroups(false)
                await settle(model)
                model.deleteCategory(id)
                await settle(model)
                model.showGroups(true)
            case .otherDevice:
                try XCTUnwrap(model.vault).deleteCategory(id: id)
                model.reloadAllInBackground()
            }
            await settle(model)
            XCTAssertNil(model.categoryTree.node(id), "\(way)")
            XCTAssertEqual(model.grouping.path, [], "\(way)")
            XCTAssertEqual(model.page?.totalCount, whole, "\(way)")
            XCTAssertEqual(model.viewLocation?.grouping, model.navigationHistory.current?.grouping, "\(way)")
        }
    }

    func testBackDoesNotReopenASubcategoryThatIsSwitchedOff() async throws {
        let model = demo()
        let parent = try XCTUnwrap(model.categoryTree.first { $0.children?.isEmpty == false && $0.category.totalCents < 0 })
        model.sidebarSelection = .category(parent.id)
        await settle(model)
        _ = try await openLargest(.category, model)
        model.goUpInGroups(to: 0)
        await settle(model)
        model.includeSubcategories = false
        await settle(model)
        model.goBack()
        await settle(model)
        XCTAssertTrue(model.grouping.path.isEmpty)
        XCTAssertEqual(model.currentFilter.categoryId, parent.id)
    }

    /// The path stays the same, only the direction changes back: the list must follow.
    func testBackToTheOtherDirectionOfTheSameGroupReloadsTheList() async throws {
        let model = demo(), account = try XCTUnwrap(model.allAccounts.first { $0.kind == .cash })
        let parent = try XCTUnwrap(model.categoryTree.first { $0.children?.isEmpty == false && $0.category.totalCents < 0 })
        let below = try XCTUnwrap(parent.children?.first)
        func buy(_ category: Int64) throws -> Int64 {
            try model.saveManualBooking(accountId: account.id, bookingId: nil, setup: ManualBookingSetup(
                bookingDate: DateText.iso(Date()), amountCents: -5_00, counterparty: "Kiosk Probe", purpose: "", categoryId: category, note: ""))
        }
        let direct = try buy(parent.id), inside = try buy(below.id)
        model.sidebarSelection = .category(parent.id)
        await settle(model)
        model.showGroups(true)
        model.groupBookings(by: .counterparty)
        var shown = try await page(model)
        await open(try XCTUnwrap(shown.groups.groups.first { $0.name == "Kiosk Probe" }), in: shown, model)
        XCTAssertEqual(Set(model.bookings.map(\.id)), [direct, inside])
        model.groupBookings(by: .category)
        shown = try await page(model)
        await open(try XCTUnwrap(shown.groups.groups.first { $0.key == .category(categoryId: below.id, direct: false) }), in: shown, model)
        XCTAssertEqual(model.bookings.map(\.id), [inside])
        model.goUpInGroups(to: 1)
        model.showGroupingSide(.income)
        model.includeSubcategories = false
        await settle(model)
        XCTAssertEqual(model.bookings.map(\.id), [], "no income there")
        model.goBack()
        await settle(model)
        XCTAssertEqual(model.grouping.path.map(\.name), ["Kiosk Probe"])
        XCTAssertEqual(model.grouping.place.side, .expenses)
        XCTAssertEqual(model.bookings.map(\.id), [direct])
    }

    /// The investments have their own chart: without the path nothing would say why the list is short.
    func testAnotherScopeWithoutGroupsShowsTheWholeList() async throws {
        let model = demo(), group = try await openLargest(.category, model)
        func tiles() -> [Int64] { model.selectionFlow.map { [$0.0, $0.1, $0.2] } ?? [] }
        let groupTiles = tiles()
        model.scope = .investments
        await settle(model)
        XCTAssertFalse(model.showsGroups)
        XCTAssertNil(model.currentFilter.side)
        XCTAssertNil(model.currentFilter.categoryId)
        let shown = tiles()
        model.reloadSelectionKPIs()
        XCTAssertEqual(shown, tiles(), "the whole selection")
        XCTAssertNotEqual(shown, groupTiles)
        model.scope = .all
        await settle(model)
        XCTAssertEqual(tiles(), groupTiles)
        XCTAssertEqual(model.grouping.path.map(\.key), [group.key], "back where it was")
        XCTAssertEqual(model.page?.totalCount, UInt32(model.bookings.count))
        XCTAssertNotNil(model.currentFilter.side)
    }

    func testOtherCurrenciesAreThoseOfTheOpenedGroup() async throws {
        let model = demo(), vault = try XCTUnwrap(model.vault)
        let dollars = try vault.createOfflineAccount(name: "Reise", kind: .cash, currency: "USD", openingCents: 0)
        model.offlineStore.accountIDs.insert(dollars)
        model.reloadAccounts()
        _ = try model.saveManualBooking(accountId: dollars, bookingId: nil, setup: ManualBookingSetup(
            bookingDate: DateText.iso(Date()), amountCents: -99_00, counterparty: "Diner", purpose: "", categoryId: nil, note: ""))
        await settle(model)
        for _ in 0..<300 where model.otherCurrencyFlows.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(model.otherCurrencyFlows.map(\.currency), ["USD"], "the whole selection has them")
        _ = try await openLargest(.counterparty, model)
        for _ in 0..<300 where !model.otherCurrencyFlows.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(model.otherCurrencyFlows.map(\.currency), [], "this recipient was paid in euros")
        model.showGroups(false)
        for _ in 0..<300 where model.otherCurrencyFlows.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(model.otherCurrencyFlows.map(\.currency), ["USD"])
        model.focusMerchant(of: try XCTUnwrap(model.bookings.first { $0.currency == "EUR" && !$0.merchant.key.isEmpty }))
        for _ in 0..<300 where !model.otherCurrencyFlows.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(model.otherCurrencyFlows.map(\.currency), [], "neither was this merchant")
    }

    func testFiltersThatContradictTheOpenedGroup() async throws {
        let model = demo(), group = try await openLargest(.account, model)
        guard case .account(let id) = group.key else { return XCTFail("\(group.key)") }
        let other = try XCTUnwrap(model.accountFilterCandidates.first { $0.id != id && $0.kind == .checking })
        model.categoryAccountFilter = [other.id]
        await settle(model)
        XCTAssertEqual(model.page?.totalCount, 0, "no booking is in both accounts")

        // a category without its subcategories no longer holds the one that is open
        let parent = try XCTUnwrap(model.categoryTree.first { $0.children?.isEmpty == false && $0.category.totalCents < 0 })
        model.sidebarSelection = .category(parent.id)
        await settle(model)
        _ = try await openLargest(.category, model)
        model.includeSubcategories = false
        await settle(model)
        XCTAssertTrue(model.grouping.path.isEmpty)
        XCTAssertEqual(model.currentFilter.categoryId, parent.id)
        XCTAssertFalse(model.currentFilter.includeSubcategories)
    }

    /// „Buchung zeigen“ from a sheet, for a booking the opened group does not hold.
    func testAJumpToABookingLeavesTheOpenedGroup() async throws {
        let model = demo()
        await settle(model)
        let all = model.bookings
        _ = try await openLargest(.counterparty, model)
        let outside = try XCTUnwrap(all.first { b in !model.bookings.contains { $0.id == b.id } })
        model.revealBooking(outside.id)
        for _ in 0..<300 where model.selectedBookingID != outside.id { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(model.selectedBooking?.id, outside.id)
        XCTAssertTrue(model.grouping.path.isEmpty)
    }

    /// A search that only finds income shows income; without it the wanted expenses are back.
    func testTheWantedDirectionReturnsWithTheWholeList() async throws {
        let model = demo()
        model.showGroups(true)
        _ = try await page(model)
        XCTAssertEqual(model.grouping.place.side, .expenses)
        let income = try XCTUnwrap(model.categoryTree.first { $0.category.totalCents > 0 }?.id)
        model.directionFilter = .income
        model.amountFilter = AmountFilter(minCents: 1_000_00, maxCents: nil)
        await settle(model)
        _ = try await page(model)
        XCTAssertEqual(model.grouping.place.side, .income, "only category \(income) is left")
        model.directionFilter = .all
        model.amountFilter = AmountFilter()
        await settle(model)
        let whole = try await page(model)
        XCTAssertEqual(whole.side, .expenses)
        XCTAssertEqual(model.grouping.place.side, .expenses)
    }
}

/// The chosen chart and „Gruppieren nach“ outlast the app and the lock, an opened group does not.
@MainActor
final class RememberedGroupingTests: XCTestCase {
    private let shownKey = "bookings.groupsShown", groupByKey = "bookings.groupBy"
    private let realDataKey = "girocrab.hasRealData"
    private var hadRealData: Any?
    private var dir: URL!

    override func setUp() async throws {
        hadRealData = AppDefaults.store.object(forKey: realDataKey)
        forget()
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("groups-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    }

    override func tearDown() async throws {
        AppDefaults.store.set(hadRealData, forKey: realDataKey)
        forget()
        try? FileManager.default.removeItem(at: dir)
    }

    private func forget() { for key in [shownKey, groupByKey] { AppDefaults.store.removeObject(forKey: key) } }

    private func makeVault(_ name: String = "own") throws -> Vault {
        try AppModel.openSeededDemoVault(at: dir.appendingPathComponent("\(name).girocrab"), key: Data(repeating: 7, count: 32))
    }

    private func unlock(_ model: AppModel, _ vault: Vault) async {
        model.vaultState = .unlocking
        await model.adoptOpenedOwnVault(vault, isEmpty: false)
        model.stopAutoSync()
        XCTAssertEqual(model.vaultState, .open)
        XCTAssertFalse(model.isDemo)
    }

    /// The app started normally, with `vault` unlocked.
    private func launch(_ vault: Vault) async -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: [], environment: [:]))
        await unlock(model, vault)
        return model
    }

    private func openLargest(_ model: AppModel) async throws {
        await model.loadGroupedPage()
        let page = try XCTUnwrap(model.groupedPage)
        model.openGroup(try XCTUnwrap(page.groups.groups.first), in: page, uncategorized: model.uncategorizedLabel)
        await model.selectionLoadTask?.value
        XCTAssertEqual(model.grouping.path.count, 1)
    }

    func testTheChoiceOutlastsTheAppAnOpenedGroupDoesNot() async throws {
        let vault = try makeVault(), first = await launch(vault)
        XCTAssertFalse(first.showsGroups, "nothing chosen yet")
        first.showGroups(true)
        first.groupBookings(by: .account)
        try await openLargest(first)
        // kinds only: no name, no id, no direction
        XCTAssertEqual(AppDefaults.store.object(forKey: shownKey) as? Bool, true)
        XCTAssertEqual(AppDefaults.store.dictionary(forKey: groupByKey) as? [String: String], ["top.subcategories": "account"])

        let second = await launch(vault)
        XCTAssertTrue(second.showsGroups)
        XCTAssertEqual(second.grouping.dimension, .account)
        XCTAssertTrue(second.grouping.path.isEmpty)
        XCTAssertNil(second.groupedPage)
    }

    /// The vault opens before its categories are read: the groups must not stay with the recipients.
    func testRememberedGroupsStartWithTheCategories() async throws {
        AppDefaults.store.set(true, forKey: shownKey)
        let model = await launch(try makeVault())
        XCTAssertTrue(model.showsGroups)
        XCTAssertEqual(model.grouping.dimension, .category)
        XCTAssertEqual(model.navigationHistory.current?.grouping, model.grouping.place, "‹ › bring back the same")
    }

    func testAfterALockAndInAnotherVaultNoGroupIsOpen() async throws {
        let vault = try makeVault(), model = await launch(vault)
        model.showGroups(true)
        for next in [vault, try makeVault("other")] {
            try await openLargest(model)
            model.lock()
            XCTAssertEqual(model.vaultState, .locked)
            XCTAssertTrue(model.grouping.path.isEmpty)
            await unlock(model, next)
            XCTAssertTrue(model.showsGroups)
            XCTAssertEqual(model.grouping.dimension, .category)
            XCTAssertTrue(model.grouping.path.isEmpty)
            XCTAssertFalse(model.canGoBack)
        }
    }

    func testAnotherChartIsRememberedToo() async throws {
        let vault = try makeVault(), first = await launch(vault)
        first.showGroups(true)
        first.showGroups(false)
        XCTAssertEqual(AppDefaults.store.object(forKey: shownKey) as? Bool, false)
        let second = await launch(vault)
        XCTAssertFalse(second.showsGroups)
    }

    /// „Aus“ is a setting of its own and hides whichever chart is chosen, also after a restart.
    func testOffStaysOffWithGroupsBehindIt() async throws {
        let store = AppDefaults.store, hidden = store.object(forKey: ViewLayout.compactHeaderKey)
        defer { store.set(hidden, forKey: ViewLayout.compactHeaderKey) }
        let vault = try makeVault(), first = await launch(vault)
        first.showGroups(true)
        store.set(true, forKey: ViewLayout.compactHeaderKey)
        let second = await launch(vault)
        XCTAssertTrue(store.bool(forKey: ViewLayout.compactHeaderKey))
        XCTAssertTrue(second.showsGroups, "what shows when the diagram is switched on again")
    }

    func testBackAndForwardDoNotChangeWhatIsRemembered() async throws {
        let model = await launch(try makeVault())
        model.sidebarSelection = .documents
        model.sidebarSelection = .allAccounts
        model.showGroups(true)
        model.goBack()
        model.goBack()
        XCTAssertFalse(model.grouping.isShown, "the list as it was before")
        XCTAssertEqual(AppDefaults.store.object(forKey: shownKey) as? Bool, true)
        // choosing the chart ‹ already shows is a choice
        model.showGroups(false)
        XCTAssertEqual(AppDefaults.store.object(forKey: shownKey) as? Bool, false)
        model.goForward()
        model.goForward()
        XCTAssertTrue(model.grouping.isShown)
        XCTAssertEqual(AppDefaults.store.object(forKey: shownKey) as? Bool, false)
    }

    func testDamagedValuesFallBackToTheDefault() async throws {
        let vault = try makeVault()
        AppDefaults.store.set(["kaputt"], forKey: shownKey)
        AppDefaults.store.set("kaputt", forKey: groupByKey)
        let plain = await launch(vault)
        XCTAssertFalse(plain.showsGroups)
        plain.showGroups(true)
        XCTAssertEqual(plain.grouping.dimension, .category)

        // what is readable counts
        AppDefaults.store.set(["top.subcategories": "account", "category": "kaputt", "category.subcategories": 7, "x": "account"],
                              forKey: groupByKey)
        let partly = await launch(vault)
        XCTAssertEqual(partly.grouping.dimension, .account)
        partly.sidebarSelection = .category(try XCTUnwrap(partly.categoryTree.first { $0.children?.isEmpty == false }).id)
        XCTAssertEqual(partly.grouping.dimension, .category)
    }

    /// Pictures and tests start alike, and leave the user's choice alone.
    func testADemoLaunchNeitherReadsNorChangesTheChoice() {
        AppDefaults.store.set(true, forKey: shownKey)
        AppDefaults.store.set(["top.subcategories": "account"], forKey: groupByKey)
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertFalse(model.showsGroups)
        model.showGroups(true)
        XCTAssertEqual(model.grouping.dimension, .category)
        model.groupBookings(by: .counterparty)
        model.showGroups(false)
        XCTAssertEqual(AppDefaults.store.object(forKey: shownKey) as? Bool, true)
        XCTAssertEqual(AppDefaults.store.dictionary(forKey: groupByKey) as? [String: String], ["top.subcategories": "account"])
    }
}
#endif
