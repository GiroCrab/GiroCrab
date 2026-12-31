#if os(macOS) // the section is on the Mac only (`SidebarPart.offered`)
import SwiftUI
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
            XCTAssertEqual(row.netCents, listed(model), name)
            XCTAssertEqual(model.headerBalance?.cents, row.netCents)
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
        XCTAssertEqual(model.tagSums[trip]?.netCents, -10_00)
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
        model.searchTask?.cancel()  // the delayed search would replace this reload
        model.reloadListInBackground()
        await awaitList(model)
        XCTAssertFalse(model.bookings.isEmpty)
        XCTAssertNotEqual(listed(model), all, "the search leaves bookings out")
        XCTAssertEqual(model.headerBalance?.cents, listed(model))
        model.searchText = ""
        model.searchTask?.cancel()  // the delayed search would replace this reload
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
        XCTAssertEqual(row.netCents, listed(model))
        XCTAssertEqual(row.netOtherCurrencies.map(\.currency), ["USD"])
        XCTAssertEqual(row.netOtherCurrencies.map(\.cents), [listed(model, "USD")])
        XCTAssertEqual(model.headerBalance?.cents, row.netCents)
        XCTAssertEqual(model.page?.netOtherCurrencies.map(\.cents), [-12_34])
    }

    /// A zero in euros beside the dollars would read as „nothing spent“.
    func testTheTagChoiceNamesNoZeroBesideARealAmount() async throws {
        let model = demo()
        let vault = try XCTUnwrap(model.vault), trip = try vault.createTag(name: "Reise", colorHex: "").id
        let dollars = try vault.createOfflineAccount(name: "Dollar", kind: .cash, currency: "USD", openingCents: 0)
        let booking = try vault.saveManualBooking(accountId: dollars, bookingId: nil, setup: setup(-40_00))
        try vault.setBookingTags(bookingId: booking, tagIds: [trip])
        model.offlineStore.accountIDs.insert(dollars)
        model.reloadAccounts()
        let total = await model.loadTagTotals()
        XCTAssertEqual(total?[trip]?.amounts, [CurrencyAmount(currency: "USD", cents: -40_00)])

        let nothing = TagTotal(tagId: trip, bookingCount: 2, sumCents: 0, netCents: 0, netOtherCurrencies: [], otherCurrencies: [])
        XCTAssertEqual(TagChoiceTotal(nothing, listed: "CHF", lead: "EUR").amounts, [CurrencyAmount(currency: "EUR", cents: 0)])
    }

    /// The list of a loan in francs shows the rates another account pays: the sum is in francs, the euros stand beside it.
    func testALoanInAnotherCurrencyNamesTheRatesInEuros() async throws {
        let model = demo()
        let vault = try XCTUnwrap(model.vault), cash = try XCTUnwrap(model.allAccounts.first { $0.name == "Bargeld" })
        let loan = try vault.createOfflineLoan(name: "Kredit", currency: "CHF", originalCents: 1_000_00, remainingCents: 900_00)
        let iban = "DE02120300000000202051"
        try vault.setAccountIban(accountId: loan, iban: iban)
        let francs = try vault.createOfflineAccount(name: "Franken", kind: .cash, currency: "CHF", openingCents: 0)
        let trip = try vault.createTag(name: "Reise", colorHex: "").id
        for (account, cents) in [(cash.id, -500_00), (francs, -300_00)] as [(Int64, Int64)] {
            let rate = try vault.saveManualBooking(accountId: account, bookingId: nil, setup: setup(cents, purpose: "Rate \(iban)"))
            try vault.setBookingTags(bookingId: rate, tagIds: [trip])
        }
        model.offlineStore.accountIDs.formUnion([loan, francs])
        model.reloadAccounts()
        model.reloadTags()
        model.tagsCollapsed = false
        model.sidebarSelection = .tag(trip)
        model.categoryAccountFilter = [loan]
        await awaitList(model)
        await model.loadTagSums()
        let row = try XCTUnwrap(model.tagSums[trip])
        XCTAssertEqual(row.netCents, -300_00)
        XCTAssertEqual(row.netOtherCurrencies.map(\.cents), [-500_00])
        XCTAssertEqual(model.headerBalance?.cents, row.netCents)
        XCTAssertEqual(model.page?.netOtherCurrencies.map(\.cents), [-500_00])
        XCTAssertEqual(model.tagSumsCurrency, "CHF")
        XCTAssertEqual(model.balanceCurrency, "CHF")
        XCTAssertEqual(model.bookingBandFigure?.value, Money.format(-300_00, currency: "CHF"))
        // the choice of tags names the euros first, both sums stay the same
        let (euros, inFrancs) = (CurrencyAmount(currency: "EUR", cents: -500_00), CurrencyAmount(currency: "CHF", cents: -300_00))
        let choice = await model.loadTagTotals()
        XCTAssertEqual(choice?[trip]?.amounts, [euros, inFrancs])
        // without rates in euros the francs stand alone
        let inEuros = try XCTUnwrap(model.bookings.first { $0.accountId == cash.id }).id
        try vault.setBookingTags(bookingId: inEuros, tagIds: [])
        let left = await model.loadTagTotals()
        XCTAssertEqual(left?[trip]?.amounts, [inFrancs])
    }

    /// Two vaults can use the same ids for different tags.
    func testAnotherVaultStartsWithoutSums() async throws {
        let model = demo(), other = demo()
        model.tagsCollapsed = false
        await model.loadTagSums()
        XCTAssertFalse(model.tagSums.isEmpty)
        model.vaultState = .unlocking
        await model.adoptOpenedOwnVault(try XCTUnwrap(other.vault), isEmpty: true) // shows a demo vault of its own
        XCTAssertTrue(model.tagSums.isEmpty)
        await model.loadTagSums()
        XCTAssertFalse(model.tagSums.isEmpty)
    }

    /// Sums read for the period before never replace those of the new one.
    func testLateSumsAreDropped() async throws {
        let model = demo()
        model.tagsCollapsed = false
        // only the list of a tag has a period of its own that the sums follow
        model.sidebarSelection = .tag(try tag("Urlaub", model))
        func sums(_ period: Period) async -> [Int64: TagTotal] {
            model.period = period
            await awaitList(model)
            await model.loadTagSums()
            return model.tagSums
        }
        let year = await sums(.year(2000)), late = try XCTUnwrap(model.tagSumsRequest)
        let whole = await sums(.all)
        XCTAssertNotEqual(whole, year, "precondition: the late sums are others")
        await model.loadTagSums(late)
        XCTAssertEqual(model.tagSums, whole)
    }

    /// The number of bookings of a tag stays the same here, its sum does not.
    func testTheSumsAreReadAgainAfterEveryTagEdit() async throws {
        let model = demo()
        let vault = try XCTUnwrap(model.vault), account = try XCTUnwrap(model.allAccounts.first { $0.name == "Bargeld" })
        func book(_ cents: Int64) throws -> Int64 { try vault.saveManualBooking(accountId: account.id, bookingId: nil, setup: setup(cents)) }
        let split = try book(-30_00), first = try book(-5_00), other = try book(-7_00)
        try vault.setTransactionSplits(transactionId: split, splits: [
            TransactionSplitInput(uuid: nil, categoryId: nil, amountCents: -20_00, note: ""),
            TransactionSplitInput(uuid: nil, categoryId: nil, amountCents: -10_00, note: "")])
        let trip = try vault.createTag(name: "Reise", colorHex: "").id
        model.reloadTags()
        model.reloadBookings()
        model.tagsCollapsed = false
        let booking = try XCTUnwrap(try vault.listBookingsByIds(ids: [split]).first)
        for (part, sum) in zip(booking.parts, [-20_00, -30_00] as [Int64]) {
            model.addPartTag(named: "Reise", to: part, of: booking)
            await model.loadTagSums()
            XCTAssertEqual(model.tags.first { $0.id == trip }?.bookingCount, 1)
            XCTAssertEqual(model.tagSums[trip]?.netCents, sum)
        }
        model.removePartTag(trip, from: booking.parts[0], of: booking)
        model.addTag(trip, to: [first])
        await model.loadTagSums()
        XCTAssertEqual(model.tagSums[trip]?.netCents, -15_00)
        model.tagsCollapsed = true
        model.removeTag(trip, from: [first])
        model.addTag(trip, to: [other])
        model.tagsCollapsed = false
        await model.loadTagSums()
        XCTAssertEqual(model.tagSums[trip]?.netCents, -17_00, "edited while folded")
    }

    /// The figures above the list count the list: after a tag edit and during a search.
    func testTheFiguresFollowTheListOfATag() async throws {
        let model = demo()
        let auto = try tag("Auto", model)
        model.sidebarSelection = .tag(auto)
        await awaitList(model)
        func assertFigures(_ step: String) throws {
            let flow = try XCTUnwrap(model.page?.flow)
            XCTAssertEqual([model.consumptionThisMonth, model.investedThisMonth, model.incomeThisMonth],
                           [flow.consumptionCents, flow.investedCents, flow.incomeCents], step)
        }
        let before = model.consumptionThisMonth
        let expense = try XCTUnwrap(model.bookings.first { $0.amountCents < 0 && $0.splitCount == 0 })
        model.removeTag(auto, from: [expense.id])
        await awaitList(model)
        XCTAssertNotEqual(model.consumptionThisMonth, before)
        try assertFigures("tag taken off")
        let after = model.consumptionThisMonth
        model.searchText = try XCTUnwrap(model.bookings.first { $0.counterparty != model.bookings.last?.counterparty }?.counterparty)
        model.searchTask?.cancel()  // the delayed search would replace this reload
        model.reloadListInBackground()
        await awaitList(model)
        XCTAssertNotEqual(model.consumptionThisMonth, after)
        try assertFigures("search")
    }

    /// Several bookings of a tag's list get one tag after the other.
    func testTaggingInATagKeepsTheMultipleSelection() async throws {
        let model = demo()
        let auto = try tag("Auto", model), family = try tag("Familie", model)
        model.sidebarSelection = .tag(auto)
        await awaitList(model)
        let chosen = Set(model.bookings.filter { $0.splitCount == 0 }.prefix(3).map(\.id))
        XCTAssertEqual(chosen.count, 3)
        model.selectedBookingID = model.bookings.first { chosen.contains($0.id) }?.id
        model.selectedBookingIDs = chosen
        model.addTag(family, to: Array(chosen))
        await awaitList(model)
        XCTAssertEqual(model.selectedBookingIDs, chosen)
        let gone = try XCTUnwrap(chosen.first { $0 != model.selectedBookingID })
        model.removeTag(auto, from: [gone])
        await awaitList(model)
        XCTAssertEqual(model.selectedBookingIDs, chosen.subtracting([gone]), "what is left of it")
    }

    /// A refund linked to an expense lowers it in the row, the header and the list alike.
    func testALinkedRefundCountsTheSameInRowAndHeader() async throws {
        let model = demo()
        let vault = try XCTUnwrap(model.vault), account = try XCTUnwrap(model.allAccounts.first { $0.name == "Bargeld" })
        let expense = try vault.saveManualBooking(accountId: account.id, bookingId: nil, setup: setup(-60_00))
        let refund = try vault.saveManualBooking(accountId: account.id, bookingId: nil, setup: setup(40_00))
        let trip = try vault.createTag(name: "Reise", colorHex: "").id
        try vault.setBookingTags(bookingId: expense, tagIds: [trip])
        try vault.setNetRefundsInStats(on: true)
        await model.linkRefund(RefundEndpointPair(bookingID: refund, ownPart: "", paysBack: true, candidate: RefundCandidate(
            transactionId: expense, part: "", partLabel: "", accountId: account.id, bookingDate: DateText.iso(Date()), counterparty: "Laden",
            merchantName: "", amountCents: -60_00, openCents: 60_00, currency: "EUR", categoryId: nil)))
        model.reloadTags()
        model.tagsCollapsed = false
        model.sidebarSelection = .tag(trip)
        await awaitList(model)
        await model.loadTagSums()
        XCTAssertEqual(model.tagSums[trip]?.netCents, -20_00)
        XCTAssertEqual(model.headerBalance?.cents, -20_00)
    }

    private func setup(_ cents: Int64, purpose: String = "") -> ManualBookingSetup {
        ManualBookingSetup(bookingDate: DateText.iso(Date()), amountCents: cents, counterparty: "Laden", purpose: purpose,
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
        XCTAssertEqual(model.headerBalance?.cents, model.tagSums[auto]?.netCents)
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
            XCTAssertEqual(model.headerBalance?.cents ?? 0, model.tagSums[tag.id]?.netCents ?? 0, tag.name)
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

    /// The filters of the account views wait while a tag is shown; they must not bring a deleted tag back.
    func testADeletedTagLeavesTheWaitingFilters() throws {
        let model = demo()
        let auto = try tag("Auto", model), all = model.bookings.count
        model.toggleTagFilter(auto)
        XCTAssertLessThan(model.bookings.count, all, "control")
        model.sidebarSelection = .tag(auto)
        model.deleteTags([auto])
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
        XCTAssertFalse(model.tagFilter.isActive)
        XCTAssertEqual(model.bookings.count, all)
    }

    /// The deletion worked, reading the list afterwards does not: nothing of the tag stays under „Alle Konten“.
    func testADeletedTagLeavesNoListWhenReadingFails() throws {
        let model = demo()
        let vault = ListlessVault(unsafeFromHandle: try XCTUnwrap(model.vault).uniffiCloneHandle())
        model.useVault(vault, demo: true)
        model.period = .all
        let auto = try tag("Auto", model)
        model.sidebarSelection = .tag(auto)
        XCTAssertFalse(model.bookings.isEmpty, "control")
        vault.fails = true
        model.deleteTags([auto])
        XCTAssertEqual(model.shownSelection, .allAccounts)
        XCTAssertNil(model.page)
        XCTAssertTrue(model.bookings.isEmpty)
        XCTAssertNotNil(model.errorMessage)
    }

    /// The merge worked, reading the list afterwards does not: the sum of the old tag never stands under the new one.
    func testAMergedTagLeavesNoListWhenReadingFails() throws {
        let model = demo()
        let vault = ListlessVault(unsafeFromHandle: try XCTUnwrap(model.vault).uniffiCloneHandle())
        model.useVault(vault, demo: true)
        model.period = .all
        let auto = try tag("Auto", model), family = try tag("Familie", model)
        model.sidebarSelection = .tag(auto)
        XCTAssertFalse(model.bookings.isEmpty, "control")
        vault.fails = true
        model.mergeTags([auto], into: family)
        XCTAssertEqual(model.shownSelection, .tag(family))
        XCTAssertNil(model.page)
        XCTAssertTrue(model.bookings.isEmpty)
        XCTAssertNotNil(model.errorMessage)
        // the next successful reload shows the new tag
        vault.fails = false
        model.sidebarSelection = .tag(family)
        XCTAssertFalse(model.bookings.isEmpty)
    }

    /// Two lists lead back to the tag they were opened from; it may be gone by then.
    func testNothingLeadsBackToADeletedTag() throws {
        for merchant in [false, true] {
            let model = demo()
            let auto = try tag("Auto", model)
            model.sidebarSelection = .tag(auto)
            if merchant {
                model.focusMerchant(of: try XCTUnwrap(model.bookings.first { !$0.merchant.key.isEmpty }))
            } else {
                model.toggleUncategorizedPill()
            }
            XCTAssertNotEqual(model.sidebarSelection, .tag(auto), "control")
            model.deleteTags([auto])
            if merchant { model.leaveMerchantFocus() } else { model.toggleUncategorizedPill() }
            XCTAssertEqual(model.sidebarSelection, .allAccounts, "merchant: \(merchant)")
            XCTAssertFalse(model.bookings.isEmpty)
        }
    }

    /// In the list of a tag the chooser counts what ticking another one leaves of it.
    func testTheTagChoiceInATagCountsWhatItShows() async throws {
        let model = demo()
        let auto = try tag("Auto", model), urlaub = try tag("Urlaub", model)
        let everywhere = await model.loadTagTotals()
        model.sidebarSelection = .tag(auto)
        let counted = await model.loadTagTotals()
        model.toggleTagFilter(urlaub)
        XCTAssertEqual(counted?[urlaub].map { Int($0.bookingCount) }, model.bookings.count)
        XCTAssertNotEqual(counted?[urlaub]?.bookingCount, everywhere?[urlaub]?.bookingCount, "control: the tag has other bookings, too")
    }

    /// A tag can name a person or a place: privacy mode and bug reports hide it in the header, too.
    func testTheTitleIsAsPrivateAsATagName() throws {
        let model = demo()
        model.sidebarSelection = .tag(try tag("Auto", model))
        XCTAssertEqual(model.titlePrivacy, .tagNames)
        let title = { (hidden: ReportRedaction) in
            try DrawnContent(StreamHeaderCard(part: .band).environment(model).environment(\.reportRedaction, hidden).frame(width: 900))
        }
        XCTAssertTrue(try title([]).contains("Auto"), "control")
        let hidden = try title(.tagNames)
        XCTAssertTrue(hidden.contains("Summe im Zeitraum"), "control: the hidden header still has text to read")
        XCTAssertFalse(hidden.contains("Auto"))
        model.sidebarSelection = .allAccounts
        XCTAssertEqual(model.titlePrivacy, .labels)
    }

    /// A tag has no filters of its own that could be pinned, so no line stands alone at the start of the filter row.
    func testTheFilterRowOfATagStartsWithAFilter() throws {
        let model = demo(), rows = BookingHeaderLayout().visibleRows
        XCTAssertEqual(Array(rows.prefix(2)), [.item(.categorySums), .separator("standard")])
        model.sidebarSelection = .category(try XCTUnwrap(model.categoryTree.first).id)
        XCTAssertEqual(model.offeredHeaderRows(rows), rows)
        model.sidebarSelection = .tag(try XCTUnwrap(model.tags.first).id)
        XCTAssertEqual(model.offeredHeaderRows(rows), Array(rows.dropFirst(2)))
    }

    /// The sums on screen keep their currency until the ones for the new filters are read.
    func testTheSumsKeepTheirCurrencyUntilNewOnesAreRead() async throws {
        let model = demo()
        let vault = try XCTUnwrap(model.vault)
        let francs = try vault.createOfflineAccount(name: "Franken", kind: .cash, currency: "CHF", openingCents: 0)
        let auto = try tag("Auto", model)
        let booking = try vault.saveManualBooking(accountId: francs, bookingId: nil, setup: setup(-7_00))
        try vault.setBookingTags(bookingId: booking, tagIds: [auto])
        model.reloadAccounts()
        model.reloadTags()
        model.tagsCollapsed = false
        model.sidebarSelection = .tag(auto)
        await model.loadTagSums()
        let euros = try XCTUnwrap(model.tagSums[auto]?.netCents)
        XCTAssertNotEqual(euros, -7_00)
        XCTAssertEqual(model.tagSumsCurrency, "EUR")
        model.categoryAccountFilter = [francs]
        await awaitList(model)
        XCTAssertEqual(model.balanceCurrency, "CHF")
        XCTAssertEqual(model.tagSums[auto]?.netCents, euros)
        XCTAssertEqual(model.tagSumsCurrency, "EUR", "still the euros")
        await model.loadTagSums()
        XCTAssertEqual(model.tagSums[auto]?.netCents, -7_00)
        XCTAssertEqual(model.tagSumsCurrency, "CHF")
    }

    /// „Sparpläne & Investitionen“ says what all plans cost a month; under the name of a tag stands the tag's sum.
    func testTheBandShowsTheSumOfTheTagAmongInvestments() async throws {
        let model = demo()
        model.scope = .investments
        model.sidebarSelection = .allAccounts
        await awaitList(model)
        XCTAssertTrue(model.showsInvestmentDashboard)
        model.sidebarSelection = .tag(try tag("Auto", model))
        model.scope = .investments
        await awaitList(model)
        XCTAssertEqual(model.bookingBandTitle, "Auto")
        XCTAssertEqual(model.bookingBandFigure?.value, Money.format(listed(model)))
    }

    /// A booking selected unasked would be marked as checked by the auto review.
    func testNoOtherBookingIsSelectedWhenTheTagIsTakenOff() async throws {
        let model = demo()
        let auto = try tag("Auto", model), family = try tag("Familie", model)
        model.sidebarSelection = .tag(auto)
        await awaitList(model)
        let plain = model.bookings.filter { $0.splitCount == 0 }.map(\.id)
        XCTAssertGreaterThan(plain.count, 4)
        model.selectedBookingID = plain[1]
        model.removeTag(auto, from: [plain[1]])
        await awaitList(model)
        XCTAssertFalse(model.bookings.contains { $0.id == plain[1] })
        XCTAssertEqual(model.selectedBooking?.id, plain[1], "stays in the inspector")
        model.addTag(family, to: [plain[1]])
        XCTAssertEqual(model.selectedBooking?.tags.map(\.id).contains(family), true)
        // the focused one of several leaves: the others stay selected
        model.selectedBookingID = plain[2]
        model.selectedBookingIDs = [plain[2], plain[3], plain[4]]
        model.removeTag(auto, from: [plain[2]])
        await awaitList(model)
        XCTAssertEqual(model.selectedBookingIDs, [plain[3], plain[4]])
        model.removeTag(auto, from: [plain[3], plain[4]])
        await awaitList(model)
        XCTAssertFalse(model.bookings.isEmpty)
        XCTAssertNil(model.selectedBookingID)
    }

    /// ⌘-click after a booking left the list: what is deleted is what is highlighted.
    func testABookingThatLeftTheListIsNotSelectedWithOthers() async throws {
        let model = demo()
        let auto = try tag("Auto", model)
        model.sidebarSelection = .tag(auto)
        await awaitList(model)
        let plain = model.bookings.filter { $0.splitCount == 0 }.map(\.id)
        model.selectedBookingID = plain[0]
        model.removeTag(auto, from: [plain[0]])
        await awaitList(model)
        model.selectBooking(plain[1], toggle: true)
        XCTAssertEqual(model.selectedBookingIDs, [plain[1]])
        model.selectBooking(plain[2], toggle: true)
        model.askDeleteSelectedBookings()
        XCTAssertEqual(model.bookingsToDelete, [plain[1], plain[2]].sorted())
        model.selectBooking(plain[2], toggle: true)
        XCTAssertEqual(model.selectedBookingID, plain[1])
        // the same with ⇧: a single booking, since the start of the range is not in the list
        model.selectBooking(plain[1])
        model.removeTag(auto, from: [plain[1]])
        await awaitList(model)
        model.selectBooking(plain[3], extend: true)
        XCTAssertEqual(model.selectedBookingIDs, [plain[3]])
        model.removeTag(auto, from: [plain[3]])
        await awaitList(model)
        XCTAssertEqual(model.selectedBooking?.id, plain[3])
        model.selectAllBookings()
        XCTAssertEqual(model.selectedBookingIDs, Set(model.bookings.map(\.id)))
    }

    func testTheTagFilterAboveTheListKeepsTheBookingInTheInspector() async throws {
        let model = demo()
        let auto = try tag("Auto", model), family = try tag("Familie", model)
        model.sidebarSelection = .tag(auto)
        await awaitList(model)
        let booking = try XCTUnwrap(model.bookings.first { b in b.splitCount == 0 && !b.tags.contains { $0.id == family } }).id
        model.addTag(family, to: [booking])
        model.toggleTagFilter(family)
        await awaitList(model)
        model.selectedBookingID = booking
        model.removeTag(family, from: [booking])
        await awaitList(model)
        XCTAssertFalse(model.bookings.contains { $0.id == booking })
        XCTAssertEqual(model.selectedBooking?.id, booking)
    }

    /// The list needs one part with both tags; the booking still has both, on different parts.
    func testASplitBookingStaysInTheInspectorWhenNoPartHasBothTags() async throws {
        let model = demo()
        let vault = try XCTUnwrap(model.vault)
        let auto = try tag("Auto", model), family = try tag("Familie", model)
        let account = try XCTUnwrap(model.allAccounts.first { $0.name == "Bargeld" })
        let booking = try vault.saveManualBooking(accountId: account.id, bookingId: nil, setup: setup(-30_00))
        try vault.setTransactionSplits(transactionId: booking, splits: [
            TransactionSplitInput(uuid: nil, categoryId: nil, amountCents: -20_00, note: ""),
            TransactionSplitInput(uuid: nil, categoryId: nil, amountCents: -10_00, note: "")])
        let parts = try vault.listTransactionSplits(transactionId: booking).map(\.uuid)
        try vault.setPartTags(bookingId: booking, partUuid: parts[0], tagIds: [auto, family])
        try vault.setPartTags(bookingId: booking, partUuid: parts[1], tagIds: [family])
        model.sidebarSelection = .tag(auto)
        model.toggleTagFilter(family)
        await awaitList(model)
        model.selectedBookingID = booking
        let selected = try XCTUnwrap(model.selectedBooking)
        model.removePartTag(family, from: try XCTUnwrap(selected.parts.first { $0.uuid == parts[0] }), of: selected)
        await awaitList(model)
        XCTAssertFalse(model.bookings.contains { $0.id == booking })
        XCTAssertEqual(model.selectedBooking?.id, booking)
    }

    func testAMergedTagOpensTheOneItWentInto() async throws {
        let model = demo()
        let auto = try tag("Auto", model), family = try tag("Familie", model)
        model.sidebarSelection = .tag(auto)
        model.mergeTags([auto], into: family)
        await awaitList(model)
        XCTAssertEqual(model.sidebarSelection, .tag(family))
        XCTAssertEqual(model.title, "Familie")
        XCTAssertFalse(model.bookings.isEmpty)
    }

    /// The section reads its sums by itself: when it appears and after an edit.
    func testTheSectionReadsItsSums() async throws {
        let model = demo()
        let auto = try tag("Auto", model)
        model.sidebarSelection = .tag(auto)
        await awaitList(model)
        let booking = try XCTUnwrap(model.bookings.first { $0.splitCount == 0 }).id
        model.tagsCollapsed = false
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 100, height: 100), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0
        window.contentView = NSHostingView(rootView: Color.clear.modifier(TagSumsLoader()).environment(model))
        window.orderFront(nil)
        defer { window.close() }
        func wait(for count: UInt32) async throws {
            for _ in 0..<500 where model.tagSums[auto]?.bookingCount != count { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertEqual(model.tagSums[auto]?.bookingCount, count)
        }
        let count = UInt32(model.bookingCountLabel)
        try await wait(for: count)
        model.removeTag(auto, from: [booking])
        try await wait(for: count - 1)
    }

    // MARK: - Groups above the list of a tag (docs/GRUPPIEREN_UI.md)

    private func groups(_ model: AppModel) async throws -> GroupedPage {
        await model.loadGroupedPage()
        return try XCTUnwrap(model.groupedPage)
    }

    private func open(_ group: BookingGroup, in page: GroupedPage, _ model: AppModel) async {
        model.openGroup(group, in: page, uncategorized: model.uncategorizedLabel)
        await awaitList(model)
    }

    /// Opens a tag and the largest group in it, the way clicks do.
    @discardableResult
    private func openLargest(_ dimension: GroupingDimension, in id: Int64, _ model: AppModel) async throws -> BookingGroup {
        model.sidebarSelection = .tag(id)
        model.showGroups(true)
        model.groupBookings(by: dimension)
        await awaitList(model)
        let page = try await groups(model), group = try XCTUnwrap(page.groups.groups.first)
        await open(group, in: page, model)
        XCTAssertEqual(model.grouping.path.map(\.key), [group.key])
        return group
    }

    private func tiles(_ model: AppModel) -> [Int64] { [model.consumptionThisMonth, model.investedThisMonth, model.incomeThisMonth] }

    /// Like several categories: groups or no chart. A group lists what made its amount, all of it with the tag.
    func testTheBookingsOfATagAreGrouped() async throws {
        let model = demo()
        let auto = try tag("Auto", model)
        model.tagsCollapsed = false
        model.sidebarSelection = .tag(auto)
        await model.loadTagSums()
        XCTAssertTrue(!model.hasBalanceChart && model.canGroupBookings && model.hasDiagram)
        let rows = model.bookings.map(\.id), whole = try XCTUnwrap(model.headerBalance?.cents), wholeTiles = tiles(model)
        model.showGroups(true)
        XCTAssertEqual(model.bookings.map(\.id), rows, "nothing is opened yet")
        for dimension in GroupingDimension.allCases {
            model.groupBookings(by: dimension)
            let page = try await groups(model)
            XCTAssertFalse(page.groups.groups.isEmpty, "\(dimension)")
            XCTAssertEqual(page.groups.totalCents, model.page.map { -$0.expenseCents }, "\(dimension)")
            for group in page.groups.groups {
                await open(group, in: page, model)
                let list = try XCTUnwrap(model.page)
                XCTAssertEqual(-list.expenseCents, group.sumCents, "\(dimension) \(group.name)")
                XCTAssertFalse(model.bookings.isEmpty)
                XCTAssertTrue(model.bookings.allSatisfy { $0.tags.contains { $0.id == auto } })
                XCTAssertEqual(tiles(model), [list.flow.consumptionCents, list.flow.investedCents, list.flow.incomeCents])
                XCTAssertNil(model.headerBalance, "the sum of one group is not that of the tag in the title")
                XCTAssertNil(model.bookingBandFigure)
                XCTAssertEqual(model.tagSums[auto]?.netCents, whole)
                XCTAssertEqual(model.tagSumsRequest?.filter, model.tagSumsLoaded?.filter, "the sums in the sidebar do not follow a group")
                model.goUpInGroups(to: 0)
                await awaitList(model)
                XCTAssertEqual(model.bookings.map(\.id), rows)
                XCTAssertEqual(model.headerBalance?.cents, whole)
                XCTAssertEqual(tiles(model), wholeTiles)
            }
        }
    }

    /// #569: a group never mixes currencies; one account in dollars is grouped in dollars.
    func testGroupsOfATagKeepCurrenciesApart() async throws {
        let model = demo()
        let vault = try XCTUnwrap(model.vault), cash = try XCTUnwrap(model.allAccounts.first { $0.name == "Bargeld" })
        let dollars = try vault.createOfflineAccount(name: "Dollar", kind: .cash, currency: "USD", openingCents: 0)
        let trip = try vault.createTag(name: "Reise", colorHex: "").id
        for (account, cents) in [(cash.id, -30_00), (dollars, -12_34)] as [(Int64, Int64)] {
            try vault.setBookingTags(bookingId: try vault.saveManualBooking(accountId: account, bookingId: nil, setup: setup(cents)), tagIds: [trip])
        }
        model.offlineStore.accountIDs.insert(dollars)
        model.reloadAccounts()
        model.reloadTags()
        let shop = try await openLargest(.counterparty, in: trip, model)
        XCTAssertEqual(shop.sumCents, 30_00, "both were paid to the same recipient")
        XCTAssertEqual(model.groupedPage?.groups.otherCurrencyCount, 1)
        XCTAssertEqual(model.bookings.count, 2, "the list shows the dollars, too")
        XCTAssertEqual(model.page?.netCents, -30_00)
        XCTAssertEqual(model.page?.netOtherCurrencies, [CurrencyAmount(currency: "USD", cents: -12_34)])
        for _ in 0..<300 where model.otherCurrencyFlows.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(model.otherCurrencyFlows.map(\.currency), ["USD"], "named beside the tiles")
        let choice = await model.loadTagTotals()
        XCTAssertEqual(choice?[trip]?.amounts, [CurrencyAmount(currency: "EUR", cents: -30_00), CurrencyAmount(currency: "USD", cents: -12_34)])

        model.goUpInGroups(to: 0)
        model.categoryAccountFilter = [dollars]
        await awaitList(model)
        let page = try await groups(model)
        XCTAssertEqual(page.request.currency, "USD")
        XCTAssertEqual(page.groups.totalCents, 12_34)
        XCTAssertEqual(page.groups.otherCurrencyCount, 0)
        await open(try XCTUnwrap(page.groups.groups.first), in: page, model)
        XCTAssertEqual(model.shownCurrency, "USD")
        XCTAssertEqual(model.page?.netCents, -12_34)
        let inDollars = await model.loadTagTotals()
        XCTAssertEqual(inDollars?[trip]?.amounts, [CurrencyAmount(currency: "USD", cents: -12_34)])
    }

    /// A loan in francs: its whole list names the rates in euros first, a group of it is in francs like its sum.
    func testTheTagChoiceInAGroupOfALoanStartsWithTheCurrencyOfTheGroup() async throws {
        let model = demo()
        let vault = try XCTUnwrap(model.vault), cash = try XCTUnwrap(model.allAccounts.first { $0.name == "Bargeld" })
        let loan = try vault.createOfflineLoan(name: "Kredit", currency: "CHF", originalCents: 1_000_00, remainingCents: 900_00)
        let iban = "DE02120300000000202051"
        try vault.setAccountIban(accountId: loan, iban: iban)
        let francs = try vault.createOfflineAccount(name: "Franken", kind: .cash, currency: "CHF", openingCents: 0)
        let trip = try vault.createTag(name: "Reise", colorHex: "").id
        for (account, cents) in [(cash.id, -500_00), (francs, -300_00)] as [(Int64, Int64)] {
            let rate = try vault.saveManualBooking(accountId: account, bookingId: nil, setup: setup(cents, purpose: "Rate \(iban)"))
            try vault.setBookingTags(bookingId: rate, tagIds: [trip])
        }
        model.offlineStore.accountIDs.formUnion([loan, francs])
        model.reloadAccounts()
        model.reloadTags()
        model.sidebarSelection = .tag(trip)
        model.categoryAccountFilter = [loan]
        await awaitList(model)
        let (euros, inFrancs) = (CurrencyAmount(currency: "EUR", cents: -500_00), CurrencyAmount(currency: "CHF", cents: -300_00))
        let whole = await model.loadTagTotals()
        XCTAssertEqual(whole?[trip]?.amounts, [euros, inFrancs], "control")
        let group = try await openLargest(.counterparty, in: trip, model)
        XCTAssertEqual(group.sumCents, 300_00)
        XCTAssertEqual(model.groupedPage?.request.currency, "CHF")
        let opened = await model.loadTagTotals()
        XCTAssertEqual(opened?[trip]?.amounts, [inFrancs, euros])
    }

    func testBackAndForwardWalkTheGroupsOfATag() async throws {
        let model = demo()
        let auto = try tag("Auto", model), urlaub = try tag("Urlaub", model)
        let group = try await openLargest(.counterparty, in: auto, model)
        let rows = model.bookings.map(\.id)
        model.sidebarSelection = .tag(urlaub)
        await awaitList(model)
        XCTAssertTrue(model.grouping.path.isEmpty, "another tag starts at its top")
        XCTAssertTrue(model.showsGroups)
        model.goBack()
        await awaitList(model)
        XCTAssertEqual(model.sidebarSelection, .tag(auto))
        XCTAssertEqual(model.grouping.path.map(\.key), [group.key])
        XCTAssertEqual(model.bookings.map(\.id), rows)
        model.goBack()
        await awaitList(model)
        XCTAssertEqual(model.sidebarSelection, .tag(auto))
        XCTAssertTrue(model.grouping.path.isEmpty)
        XCTAssertGreaterThan(model.bookings.count, rows.count)
        model.goForward()
        model.goForward()
        await awaitList(model)
        XCTAssertEqual(model.sidebarSelection, .tag(urlaub))
        XCTAssertTrue(model.grouping.path.isEmpty)
    }

    /// Neither the tag nor the group in it stays, whether the groups show or another chart.
    func testDeletingATagClosesTheGroupInIt() async throws {
        for groupsShow in [true, false] {
            let model = demo()
            await awaitList(model)
            let whole = model.bookings.map(\.id), auto = try tag("Auto", model)
            let group = try await openLargest(.counterparty, in: auto, model)
            XCTAssertLessThan(model.bookings.count, whole.count, "control")
            if !groupsShow {
                model.showGroups(false)
                await awaitList(model)
            }
            model.deleteTags([auto])
            await awaitList(model)
            XCTAssertEqual(model.sidebarSelection, .allAccounts)
            XCTAssertEqual(model.bookings.map(\.id), whole)
            model.showGroups(true)
            await awaitList(model)
            XCTAssertEqual(model.grouping.path, [], "groups show: \(groupsShow)")
            XCTAssertEqual(model.bookings.map(\.id), whole)
            while model.canGoBack {
                model.goBack()
                await awaitList(model)
                XCTAssertNotEqual(model.sidebarSelection, .tag(auto))
                XCTAssertFalse(model.grouping.path.contains { $0.key == group.key })
            }
        }
    }

    func testAMergedTagOpensTheWholeListOfTheOneItWentInto() async throws {
        let model = demo()
        let auto = try tag("Auto", model), family = try tag("Familie", model)
        try await openLargest(.counterparty, in: auto, model)
        model.mergeTags([auto], into: family)
        await awaitList(model)
        XCTAssertEqual(model.sidebarSelection, .tag(family))
        XCTAssertEqual(model.grouping.path, [])
        XCTAssertNil(model.currentFilter.side)
        XCTAssertEqual(model.headerBalance?.cents, listed(model))
    }

    /// The group, its sum and the figures lose the booking with the tag.
    func testABookingLeavesTheOpenedGroupWithItsTag() async throws {
        let model = demo()
        let vault = try XCTUnwrap(model.vault), cash = try XCTUnwrap(model.allAccounts.first { $0.name == "Bargeld" })
        let trip = try vault.createTag(name: "Reise", colorHex: "").id
        let made = try [-10_00, -4_00].map { try vault.saveManualBooking(accountId: cash.id, bookingId: nil, setup: setup($0)) }
        for id in made { try vault.setBookingTags(bookingId: id, tagIds: [trip]) }
        model.reloadTags()
        let group = try await openLargest(.counterparty, in: trip, model)
        XCTAssertEqual(group.sumCents, 14_00)
        model.selectedBookingID = made[0]
        model.removeTag(trip, from: [made[0]])
        await awaitList(model)
        XCTAssertEqual(model.bookings.map(\.id), [made[1]])
        XCTAssertEqual(model.selectedBooking?.id, made[0], "still in the inspector for the next tag")
        XCTAssertEqual(tiles(model), [4_00, 0, 0])
        let page = try await groups(model)
        XCTAssertEqual(page.sum(of: model.grouping.pickedKey), 4_00)
    }

    /// An opened account gives the printout its title; the tag the bookings carry is named below it then.
    func testAPrintedGroupInATagNamesTheTag() async throws {
        let model = demo()
        let auto = try tag("Auto", model), group = try await openLargest(.account, in: auto, model)
        let ids = model.exportScopeAccountIDs
        XCTAssertEqual(group.key, .account(accountId: try XCTUnwrap(ids.first)))
        let ofAccount = model.exportPDFRequest(accountIDs: ids, period: .current, bookingIDs: nil, options: ExportOptions())
        XCTAssertEqual(ofAccount.title, group.name)
        XCTAssertEqual(ofAccount.filterNotes, [PrintDirection.expenses.title, "Tags: Auto"])
        XCTAssertEqual(ofAccount.filter.tagIds, [auto])
        let printed = model.exportReport(bookings: [], accountIDs: nil, period: .current, bookingIDs: nil, options: nil)
        XCTAssertEqual(printed.title, "Auto")
        XCTAssertEqual(printed.filterNotes, [PrintDirection.expenses.title, group.name])
        let loaded = try await model.loadExportPage(accountIDs: ids, period: .current, bookingIDs: nil, options: nil)
        XCTAssertEqual(try XCTUnwrap(loaded).bookings.map(\.id), model.bookings.map(\.id))
    }

    /// Also when account and tag have the same name: the title alone would look like the whole account.
    func testAnExportOfAnAccountNamedLikeTheTagStillNamesTheTag() throws {
        let model = demo()
        let cash = try XCTUnwrap(model.allAccounts.first { $0.name == "Bargeld" })
        let tag = try XCTUnwrap(model.vault).createTag(name: cash.name, colorHex: "").id
        model.reloadTags()
        model.sidebarSelection = .tag(tag)
        XCTAssertEqual(model.title, cash.name)
        let report = model.exportReport(bookings: [], accountIDs: [cash.id], period: .current, bookingIDs: nil, options: nil)
        XCTAssertEqual(report.title, cash.name)
        XCTAssertEqual(report.filterNotes, ["Tags: Bargeld"])
    }

    /// „Tags verwalten“ › bookings of one account, while a group is open in just that account.
    func testTheBookingsOfATagInAnAccountAreNotThoseOfAGroup() async throws {
        let model = demo()
        let auto = try tag("Auto", model)
        let account = try XCTUnwrap(model.bookings.first { $0.tags.contains { $0.id == auto } }).accountId
        model.sidebarSelection = .account(account)
        model.showGroups(true)
        model.groupBookings(by: .counterparty)
        await awaitList(model)
        let page = try await groups(model)
        await open(try XCTUnwrap(page.groups.groups.first), in: page, model)
        model.showBookings(ofTag: auto, account: account)
        await awaitList(model)
        XCTAssertEqual(model.grouping.path, [])
        XCTAssertNil(model.currentFilter.side)
        XCTAssertEqual(model.currentFilter.tagIds, [auto])
        XCTAssertFalse(model.bookings.isEmpty)
    }

    func testClickingATagReplacesTheSelection() {
        let tag = SidebarItem.tag(1)
        XCTAssertEqual(SidebarItem.combining([.account(1), tag], previous: .account(1)), tag)
        XCTAssertEqual(SidebarItem.combining([.category(1), tag], previous: .category(1)), tag)
    }
}

/// The demo vault, whose list cannot be read while `fails`.
private final class ListlessVault: Vault, @unchecked Sendable {
    private struct Failure: Error {}
    var fails = false

    override func listTransactions(filter: BookingFilter) throws -> BookingPage {
        if fails { throw Failure() }
        return try super.listTransactions(filter: filter)
    }
}
#endif
