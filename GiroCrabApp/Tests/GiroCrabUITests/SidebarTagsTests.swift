import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Tags as entries of the sidebar (docs/SEITENLEISTE_TAGS_UI.md).
@MainActor
final class SidebarTagsTests: XCTestCase {
    override func setUp() async throws { AppDefaults.store.removeObject(forKey: SidebarPart.tagsCollapsedKey) }
    override func tearDown() async throws { AppDefaults.store.removeObject(forKey: SidebarPart.tagsCollapsedKey) }

    private func demo() -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.period = .all
        return model
    }

    private func tag(_ name: String, _ model: AppModel) throws -> Int64 {
        try XCTUnwrap(model.tags.first { $0.name == name }?.id, "no tag \(name)")
    }

    /// Nobody pays for sums they do not see: folded or hidden, the section reads nothing.
    func testTheSectionStartsFoldedAndReadsNoSums() async throws {
        let model = demo()
        XCTAssertTrue(model.tagsCollapsed)
        XCTAssertNil(model.tagSumsRequest)
        model.tagsCollapsed = false
        XCTAssertNotNil(model.tagSumsRequest)
        XCTAssertFalse(demo().tagsCollapsed, "remembered")
        model.setShownInSidebar(.tags, false)
        defer { model.setShownInSidebar(.tags, true) }
        XCTAssertNil(model.tagSumsRequest)
    }

    /// What the rows on screen add up to in `currency`: of a split booking only the parts the list shows.
    private func listed(_ model: AppModel, _ currency: String = "EUR") -> Int64 {
        model.bookings.filter { $0.currency == currency }.reduce(0) { $0 + ($1.shownCents ?? $1.amountCents) }
    }

    private func awaitList(_ model: AppModel) async {
        await model.selectionLoadTask?.value
        await model.scopeLoadTask?.value
    }

    func testATagListsItsBookingsAndTheHeaderShowsTheSumOfTheRow() async throws {
        let model = demo()
        model.tagsCollapsed = false
        await model.loadTagSums()
        for name in ["Auto", "Urlaub"] {
            let id = try tag(name, model), row = try XCTUnwrap(model.tagSums[id])
            model.sidebarSelection = .tag(id)
            XCTAssertEqual(model.title, name)
            XCTAssertFalse(model.bookings.isEmpty)
            XCTAssertTrue(model.bookings.allSatisfy { $0.tags.contains { $0.id == id } })
            XCTAssertEqual(model.bookingCountLabel, Int(row.bookingCount))
            XCTAssertEqual(row.sumCents, listed(model), name)
            XCTAssertEqual(model.headerBalance?.cents, row.sumCents)
        }
    }

    /// Of a split booking only the part with the tag counts, in the row and in the header.
    func testOnlyThePartWithTheTagCounts() async throws {
        let model = demo()
        let vault = try XCTUnwrap(model.vault)
        let account = try XCTUnwrap(model.allAccounts.first { $0.name == "Bargeld" })
        let booking = try vault.saveManualBooking(accountId: account.id, bookingId: nil, setup: setup(-30_00))
        try vault.setTransactionSplits(transactionId: booking, splits: [
            TransactionSplitInput(uuid: nil, categoryId: nil, amountCents: -20_00, note: ""),
            TransactionSplitInput(uuid: nil, categoryId: nil, amountCents: -10_00, note: "")])
        let part = try XCTUnwrap(try vault.listTransactionSplits(transactionId: booking).first { $0.amountCents == -10_00 }?.uuid)
        let trip = try vault.createTag(name: "Teil", colorHex: "").id
        try vault.setPartTags(bookingId: booking, partUuid: part, tagIds: [trip])
        model.reloadTags()
        model.tagsCollapsed = false
        model.sidebarSelection = .tag(trip)
        await model.loadTagSums()
        XCTAssertEqual(model.bookings.map(\.id), [booking])
        XCTAssertEqual(model.tagSums[trip]?.sumCents, -10_00)
        XCTAssertEqual(model.headerBalance?.cents, -10_00)
    }

    /// The sum above the list is that of the list, whatever narrows it.
    func testTheHeaderFollowsTheSearchAndTheTagFilter() async throws {
        let model = demo()
        let auto = try tag("Auto", model), urlaub = try tag("Urlaub", model)
        model.sidebarSelection = .tag(auto)
        let all = try XCTUnwrap(model.headerBalance?.cents)
        let word = try XCTUnwrap(model.bookings.first { $0.counterparty != model.bookings.last?.counterparty }?.counterparty)
        model.searchText = word
        model.reloadListInBackground()
        await awaitList(model)
        XCTAssertFalse(model.bookings.isEmpty)
        XCTAssertNotEqual(listed(model), all, "the search leaves bookings out")
        XCTAssertEqual(model.headerBalance?.cents, listed(model))
        model.searchText = ""
        model.reloadListInBackground()
        await awaitList(model)
        model.toggleTagFilter(urlaub)
        await awaitList(model)
        XCTAssertEqual(model.headerBalance?.cents, listed(model))
    }

    /// „Ohne Tag“ above the list of a tag: no booking is both.
    func testATagWithoutAnyTagIsEmpty() async throws {
        let model = demo()
        model.sidebarSelection = .tag(try tag("Auto", model))
        model.toggleUntaggedFilter()
        await awaitList(model)
        XCTAssertEqual(model.bookings.map(\.id), [])
        XCTAssertEqual(model.bookingCountLabel, 0)
        XCTAssertEqual(model.headerBalance?.cents, 0)
    }

    /// #569: other currencies stand beside the sum, never in it.
    func testOtherCurrenciesAreNamed() async throws {
        let model = demo()
        let vault = try XCTUnwrap(model.vault), auto = try tag("Auto", model)
        let dollars = try vault.createOfflineAccount(name: "Dollar", kind: .cash, currency: "USD", openingCents: 0)
        let booking = try vault.saveManualBooking(accountId: dollars, bookingId: nil, setup: setup(-12_34))
        try vault.setBookingTags(bookingId: booking, tagIds: [auto])
        model.offlineStore.accountIDs.insert(dollars)
        model.reloadAccounts()
        model.tagsCollapsed = false
        model.sidebarSelection = .tag(auto)
        await model.loadTagSums()
        let row = try XCTUnwrap(model.tagSums[auto])
        XCTAssertEqual(row.sumCents, listed(model))
        XCTAssertEqual(row.otherCurrencies.map(\.currency), ["USD"])
        XCTAssertEqual(row.otherCurrencies.map(\.cents), [listed(model, "USD")])
        XCTAssertEqual(model.headerBalance?.cents, row.sumCents)
        XCTAssertEqual(model.page?.netOtherCurrencies.map(\.cents), [-12_34])
    }

    /// Two vaults can use the same ids for different tags.
    func testAnotherVaultStartsWithoutSums() async throws {
        let model = demo(), other = demo()
        model.tagsCollapsed = false
        await model.loadTagSums()
        XCTAssertFalse(model.tagSums.isEmpty)
        await model.adoptOpenedOwnVault(try XCTUnwrap(other.vault), isEmpty: true) // shows a demo vault of its own
        XCTAssertTrue(model.tagSums.isEmpty)
        await model.loadTagSums()
        XCTAssertFalse(model.tagSums.isEmpty)
    }

    /// Sums read for the period before never replace those of the new one.
    func testLateSumsAreDropped() async throws {
        let model = demo()
        model.tagsCollapsed = false
        await model.loadTagSums()
        let whole = model.tagSums
        model.period = .months12
        let late = Task { await model.loadTagSums() }
        await Task.yield() // the read of twelve months is on its way
        model.period = .all
        await late.value
        XCTAssertEqual(model.tagSums, whole)
    }

    private func setup(_ cents: Int64) -> ManualBookingSetup {
        ManualBookingSetup(bookingDate: DateText.iso(Date()), amountCents: cents, counterparty: "Laden", purpose: "",
                           categoryId: nil, note: "")
    }

    func testTheTagFilterAboveTheListNarrowsFurther() throws {
        let model = demo()
        let auto = try tag("Auto", model), urlaub = try tag("Urlaub", model)
        model.sidebarSelection = .tag(urlaub)
        let onlyUrlaub = Set(model.bookings.map(\.id))
        model.sidebarSelection = .tag(auto)
        let both = onlyUrlaub.intersection(model.bookings.map(\.id))
        XCTAssertFalse(both.isEmpty, "the demo has a booking with both")
        model.toggleTagFilter(urlaub)
        XCTAssertEqual(Set(model.bookings.map(\.id)), both)
    }

    /// The filters are those all categories share; a tag has none of its own to pin.
    func testATagSharesTheFiltersOfTheCategories() async throws {
        let model = demo()
        model.tagsCollapsed = false
        let auto = try tag("Auto", model)
        model.sidebarSelection = .category(try XCTUnwrap(model.categories.first?.id))
        model.directionFilter = .expense
        model.sidebarSelection = .tag(auto)
        XCTAssertEqual(model.directionFilter, .expense)
        await model.loadTagSums()
        XCTAssertEqual(model.headerBalance?.cents, model.tagSums[auto]?.sumCents)
        XCTAssertFalse(model.showsCategorySumsPin)
        let pinned = model.pinnedCategoryKeys
        model.toggleCategoryPin()
        XCTAssertEqual(model.pinnedCategoryKeys, pinned)
        model.sidebarSelection = .allAccounts
        XCTAssertEqual(model.directionFilter, .all)
    }

    /// The sum of the row stays the one of the list below when a booking filter is on.
    func testTheSumsFollowTheBookingFilter() async throws {
        let model = demo()
        model.tagsCollapsed = false
        model.scope = .everyday
        for tag in model.tags {
            model.sidebarSelection = .tag(tag.id)
            model.scope = .everyday
            await model.loadTagSums()
            XCTAssertEqual(model.headerBalance?.cents ?? 0, model.tagSums[tag.id]?.sumCents ?? 0, tag.name)
            XCTAssertEqual(model.bookingCountLabel, Int(model.tagSums[tag.id]?.bookingCount ?? 0), tag.name)
        }
    }

    func testABookingLeavesTheListWithItsTag() async throws {
        let model = demo()
        let auto = try tag("Auto", model)
        model.sidebarSelection = .tag(auto)
        let booking = try XCTUnwrap(model.bookings.first { $0.splitCount == 0 }), count = model.bookingCountLabel
        model.removeTag(auto, from: [booking.id])
        await model.scopeLoadTask?.value
        XCTAssertFalse(model.bookings.contains { $0.id == booking.id })
        XCTAssertEqual(model.bookingCountLabel, count - 1)
    }

    func testADeletedTagEndsTheSelection() throws {
        let model = demo()
        let auto = try tag("Auto", model)
        model.sidebarSelection = .tag(auto)
        try XCTUnwrap(model.vault).deleteTag(id: auto)
        model.reloadTags()
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
        XCTAssertFalse(model.exists(ViewLocation(item: .tag(auto))))
        model.goBack()
        XCTAssertNotEqual(model.sidebarSelection, .tag(auto), "back never opens a tag that is gone")
    }

    /// A tag can name a person or a place: privacy mode and bug reports hide it in the header, too.
    func testTheTitleIsAsPrivateAsATagName() throws {
        let model = demo()
        model.sidebarSelection = .tag(try tag("Auto", model))
        XCTAssertEqual(model.titlePrivacy, .tagNames)
        model.sidebarSelection = .allAccounts
        XCTAssertEqual(model.titlePrivacy, .labels)
    }

    func testClickingATagReplacesTheSelection() {
        let tag = SidebarItem.tag(1)
        XCTAssertEqual(SidebarItem.combining([.account(1), tag], previous: .account(1)), tag)
        XCTAssertEqual(SidebarItem.combining([.category(1), tag], previous: .category(1)), tag)
    }
}
