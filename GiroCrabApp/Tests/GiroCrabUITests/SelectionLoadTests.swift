import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// A selection made in the UI loads in the background; everything else stays synchronous.
@MainActor
final class SelectionLoadTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        // placeholder at once, so the loading state can be checked deterministically
        model.selectionPlaceholderDelay = .zero
        XCTAssertEqual(model.vaultState, .open)
        XCTAssertNil(model.errorMessage)
    }

    override func tearDown() async throws {
        model = nil
        // `interactivePeriod` remembers the period for the next launch (#840)
        AppDefaults.store.removeObject(forKey: AppModel.lastPeriodKey)
    }

    private func expectedIDs() throws -> [Int64] {
        try XCTUnwrap(model.vault).listTransactions(filter: model.currentFilter).transactions.map(\.id)
    }

    /// Waits for the background load to publish `expected` and the figures that follow the list;
    /// `whileWaiting` looks at each state before the list.
    private func awaitBookings(_ expected: [Int64], whileWaiting: () -> Void = {}) async throws {
        for _ in 0..<1500 {
            if model.bookings.map(\.id) == expected { await model.selectionLoadTask?.value; return }
            whileWaiting()
            try await Task.sleep(for: .milliseconds(2))
        }
        XCTFail("The background selection load did not publish its bookings")
    }

    /// The state a synchronous change to the same selection produces.
    private func assertMatchesSynchronousLoad(file: StaticString = #filePath, line: UInt = #line) throws {
        let bookings = model.bookings.map(\.id), flow = model.selectionFlow, history = model.history.map(\.balanceCents)
        let recurring = model.recurring.map(\.baseKey), categories = model.categories.map(\.totalCents)
        let selection = model.sidebarSelection, period = model.period
        model.sidebarSelection = selection
        model.period = period
        XCTAssertEqual(model.bookings.map(\.id), bookings, file: file, line: line)
        XCTAssertEqual(model.selectionFlow?.consumption, flow?.consumption, file: file, line: line)
        XCTAssertEqual(model.selectionFlow?.invested, flow?.invested, file: file, line: line)
        XCTAssertEqual(model.selectionFlow?.income, flow?.income, file: file, line: line)
        XCTAssertEqual(model.history.map(\.balanceCents), history, file: file, line: line)
        XCTAssertEqual(model.recurring.map(\.baseKey), recurring, file: file, line: line)
        XCTAssertEqual(model.categories.map(\.totalCents), categories, file: file, line: line)
    }

    /// A load that ends before the placeholder shows never changes `isLoadingSelection`; a view that
    /// asked `selectionSettled` (the Sachwerte chart) must still be told that the load is over.
    func testSettledStateIsObservableWhenAFastLoadEndsWithoutAPlaceholder() async throws {
        model.selectionPlaceholderDelay = .seconds(60)
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.interactiveSidebarSelection = .account(account.id)
        XCTAssertFalse(model.selectionSettled, "the load is running")
        XCTAssertFalse(model.isLoadingSelection, "and no placeholder shows")
        let changed = expectation(description: "the settled state notifies its observers")
        withObservationTracking { _ = model.selectionSettled } onChange: { changed.fulfill() }
        await fulfillment(of: [changed], timeout: 5)
        XCTAssertTrue(model.selectionSettled)
    }

    /// #2781: the chart's currency changes with its points, not with the click. While another
    /// selection loads, the dollar series still on screen keeps its dollar label.
    func testChartCurrencyChangesWithTheShownHistoryNotWithTheRequestedSelection() async throws {
        model.selectionPlaceholderDelay = .seconds(60)
        let usd = try XCTUnwrap(model.vault).createOfflineAccount(name: "Dollar (2781)", kind: .cash, currency: "USD", openingCents: 0)
        model.offlineStore.accountIDs.insert(usd)
        model.reloadAccounts()
        model.sidebarSelection = .account(usd)
        XCTAssertEqual(model.historyCurrency, "USD")
        let dollars = model.history

        model.interactiveSidebarSelection = .allAccounts
        XCTAssertFalse(model.selectionSettled, "the load is running")
        XCTAssertEqual(model.history, dollars)
        XCTAssertEqual(model.historyCurrency, "USD", "the dollar series is still shown")
        for _ in 0..<1500 where !model.selectionSettled { try await Task.sleep(for: .milliseconds(2)) }
        XCTAssertTrue(model.selectionSettled)
        XCTAssertNotEqual(model.history, dollars)
        XCTAssertEqual(model.historyCurrency, "EUR")
    }

    func testCategoryFilterCanExcludeSubcategoriesAcrossSelections() async throws {
        let child = try XCTUnwrap(model.categories.first { $0.sfSymbol == "cart" && $0.parentId != nil })
        let parentID = try XCTUnwrap(child.parentId)
        model.sidebarSelection = .category(parentID)
        model.period = .all
        let childRows = model.bookings.filter { $0.categoryId == child.id }
        let childBooking = try XCTUnwrap(childRows.first)
        let directBooking = try XCTUnwrap(childRows.dropFirst().first)
        try XCTUnwrap(model.vault).setTransactionCategory(transactionId: directBooking.id, categoryId: parentID)
        model.reloadBookings()

        XCTAssertTrue(model.includeSubcategories)
        XCTAssertTrue(model.bookings.contains { $0.id == childBooking.id })
        XCTAssertTrue(model.bookings.contains { $0.id == directBooking.id })

        model.interactiveIncludeSubcategories = false
        try await awaitBookings(try expectedIDs())
        XCTAssertFalse(model.bookings.contains { $0.id == childBooking.id })
        XCTAssertTrue(model.bookings.contains { $0.id == directBooking.id })
        XCTAssertTrue(model.hasActiveListFilters)

        model.sidebarSelection = .category(child.id)
        XCTAssertFalse(model.currentFilter.includeSubcategories)
        model.sidebarSelection = .allAccounts
        XCTAssertFalse(model.showsSubcategoryFilter)
        XCTAssertTrue(model.currentFilter.includeSubcategories)
        model.sidebarSelection = .category(parentID)
        XCTAssertFalse(model.currentFilter.includeSubcategories)
        XCTAssertFalse(model.bookings.contains { $0.id == childBooking.id })

        model.resetListFilters()
        XCTAssertTrue(model.currentFilter.includeSubcategories)
        XCTAssertTrue(model.bookings.contains { $0.id == childBooking.id })
    }

    func testInteractiveAccountSwitchLoadsInBackground() async throws {
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        XCTAssertFalse(model.bookings.isEmpty)

        model.interactiveSidebarSelection = .account(account.id)
        XCTAssertEqual(model.sidebarSelection, .account(account.id))
        XCTAssertTrue(model.isLoadingSelection)
        XCTAssertEqual(model.shownSelection, .account(account.id), "the placeholder shows under the new title")
        XCTAssertTrue(model.bookings.isEmpty, "nothing of the previous selection shows while loading")
        XCTAssertTrue(model.dayGroups.isEmpty)
        XCTAssertTrue(model.history.isEmpty)
        XCTAssertFalse(model.hasMoreBookings)

        let expected = try expectedIDs()
        XCTAssertFalse(expected.isEmpty)
        try await awaitBookings(expected)
        XCTAssertFalse(model.isLoadingSelection)
        XCTAssertTrue(model.bookings.allSatisfy { $0.accountId == account.id })
        XCTAssertNil(model.errorMessage)
        try assertMatchesSynchronousLoad()
    }

    /// Default grace period: a fast load swaps old for new data in one step,
    /// without the empty list / chart / "–" tiles in between (no flicker).
    func testFastLoadKeepsPreviousDataUntilItPublishes() async throws {
        model.selectionPlaceholderDelay = .seconds(30)
        let before = model.bookings.map(\.id)
        let history = model.history.map(\.balanceCents)
        XCTAssertFalse(before.isEmpty)
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })

        model.interactiveSidebarSelection = .account(account.id)
        XCTAssertFalse(model.isLoadingSelection)
        XCTAssertEqual(model.bookings.map(\.id), before)
        XCTAssertEqual(model.history.map(\.balanceCents), history)
        XCTAssertFalse(model.hasMoreBookings, "no paging into the previous selection while loading")
        // #1396: the old data keeps its own title and header, not the new one over it
        XCTAssertEqual(model.shownSelection, .allAccounts)
        XCTAssertEqual(model.title, String(localized: "Alle Konten"))
        XCTAssertTrue(model.showsOverview)

        let expected = try expectedIDs()
        var sawEmpty = false, sawMixed = false
        for _ in 0..<300 where model.bookings.map(\.id) != expected {
            sawEmpty = sawEmpty || model.bookings.isEmpty || model.isLoadingSelection
            sawMixed = sawMixed || model.shownSelection != .allAccounts
            try await Task.sleep(for: .milliseconds(5))
        }
        XCTAssertEqual(model.bookings.map(\.id), expected)
        XCTAssertFalse(sawEmpty)
        XCTAssertFalse(sawMixed, "the title switched before the data")
        XCTAssertFalse(model.isLoadingSelection)
        XCTAssertEqual(model.shownSelection, .account(account.id))
        XCTAssertEqual(model.title, account.name)
        XCTAssertFalse(model.showsOverview)
        await model.selectionLoadTask?.value
        try assertMatchesSynchronousLoad()
    }

    /// Runs `look` once the running load has published its list, before the figures that follow.
    private func whenListIsIn(_ look: @escaping @MainActor () -> Void) async {
        let done = expectation(description: "the list was published")
        withObservationTracking { _ = model.selectionLoadStamp } onChange: {
            // behind the publish that is running now, which ends at its second query
            Task { @MainActor in
                look()
                done.fulfill()
            }
        }
        await fulfillment(of: [done], timeout: 5)
    }

    /// The list does not wait for the recurring series and the category sums; until they are in,
    /// nothing of the previous selection stands in for them.
    func testListChartAndTilesShowBeforeTheSlowerFigures() async throws {
        model.selectionPlaceholderDelay = .seconds(30)
        XCTAssertNotNil(model.recurringMonth)
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.interactiveSidebarSelection = .account(account.id)
        let expected = try expectedIDs()
        let total = try XCTUnwrap(model.vault).listTransactions(filter: model.currentFilter).totalCount

        await whenListIsIn { [model] in
            guard let model else { return }
            XCTAssertNotNil(model.selectionLoadTask, "the slower figures are still on their way")
            XCTAssertEqual(model.bookings.map(\.id), expected)
            XCTAssertEqual(model.shownSelection, .account(account.id))
            XCTAssertTrue(model.selectionSettled)
            XCTAssertFalse(model.selectionFiguresMissing)
            XCTAssertFalse(model.history.isEmpty)
            XCTAssertFalse(model.isReloadingList, "⌘A works on the new list")
            XCTAssertEqual(model.hasMoreBookings, expected.count < Int(total), "paging works on the new list")
            XCTAssertNil(model.recurringMonth, "no open costs of the previous selection")
        }
        await model.selectionLoadTask?.value
        XCTAssertNil(model.selectionLoadTask)
        XCTAssertNotNil(model.recurringMonth)
        try assertMatchesSynchronousLoad()
    }

    /// An edit between the two steps reloads everything; the older second step publishes nothing.
    func testSynchronousReloadBetweenTheStepsBringsAllFigures() async throws {
        model.selectionPlaceholderDelay = .seconds(30)
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.interactiveSidebarSelection = .account(account.id)
        await whenListIsIn { [model] in
            model?.reloadBookings()
            XCTAssertNil(model?.selectionLoadTask)
            XCTAssertNotNil(model?.recurringMonth)
        }
        try await Task.sleep(for: .milliseconds(150))
        XCTAssertEqual(model.shownSelection, .account(account.id))
        try assertMatchesSynchronousLoad()
    }

    func testInteractivePeriodChangeLoadsInBackground() async throws {
        model.interactivePeriod = .sinceSalary
        await model.selectionLoadTask?.value
        XCTAssertEqual(model.bookings.map(\.id), try expectedIDs())
        XCTAssertNil(model.errorMessage)
        try assertMatchesSynchronousLoad()
    }

    /// #1413: the period menu and the tile subtitles name the old period until the new data is in.
    func testPeriodHeaderSwitchesWithTheData() async throws {
        model.selectionPlaceholderDelay = .seconds(30)
        let before = model.bookings.map(\.id)
        let year = Period.previousYear()
        model.interactivePeriod = year
        XCTAssertEqual(model.period, year)
        XCTAssertEqual(model.shownPeriod.period, .all)
        XCTAssertEqual(model.periodSubtitle, Period.all.title)
        XCTAssertEqual(model.bookings.map(\.id), before)

        let expected = try expectedIDs()
        XCTAssertNotEqual(expected, before)
        var sawMixed = false
        try await awaitBookings(expected) { sawMixed = sawMixed || model.shownPeriod.period != .all }
        XCTAssertFalse(sawMixed, "the header switched before the data")
        XCTAssertEqual(model.shownPeriod.period, year)
        XCTAssertEqual(model.periodSubtitle, year.title)
    }

    /// A synchronous period change (also new custom dates) shows its period at once.
    func testSynchronousPeriodChangeShowsItsPeriod() {
        model.period = .days(30)
        XCTAssertEqual(model.shownPeriod, model.requestedPeriod)
        // the dates as `applyCustomPeriod` sets them, without writing them to the defaults
        model.customPeriodFrom = "2025-03-15"
        model.customPeriodTo = "2025-06-30"
        model.period = .custom
        XCTAssertEqual(model.shownPeriod, model.requestedPeriod)
        XCTAssertEqual(model.shownPeriod.customTo, "2025-06-30")
        model.customPeriodTo = "2025-03-15"
        model.periodDidChange()
        XCTAssertEqual(model.shownPeriod, model.requestedPeriod, "new dates of `.custom`")
    }

    /// #1413: a period change that fails before the placeholder shows nothing of the old period.
    func testFailedPeriodChangeShowsNoPreviousData() throws {
        model.selectionPlaceholderDelay = .seconds(30)
        XCTAssertFalse(model.bookings.isEmpty)
        model.interactivePeriod = .days(30)
        XCTAssertEqual(model.shownPeriod.period, .all)

        model.failSelectionLoad(LoadFailure())
        XCTAssertEqual(model.shownSelection, .allAccounts)
        XCTAssertEqual(model.shownPeriod.period, .days(30))
        XCTAssertTrue(model.bookings.isEmpty)
        XCTAssertTrue(model.history.isEmpty)
        XCTAssertTrue(model.selectionFiguresMissing)
        XCTAssertNotNil(model.errorMessage)
    }

    /// „Seit Gehalt“ for all accounts, then a background switch to an account whose pay cycle differs,
    /// stopped where its load has set that cycle and still runs its other queries.
    private func switchToAccountWithOtherPayCycle(placeholderDelay: Duration = .seconds(30)) throws
        -> (shown: SalaryCycle, account: Account, accountCycle: SalaryCycle?) {
        model.period = .sinceSalary
        let vault = try XCTUnwrap(model.vault)
        let shown = try XCTUnwrap(model.salaryCycle)
        let account = try XCTUnwrap(model.allAccounts.first {
            $0.kind != .loan && (try? vault.salaryCycle(accountIds: [$0.id]))?.lastDate != shown.lastDate
        })
        let accountCycle = try vault.salaryCycle(accountIds: [account.id])
        model.selectionPlaceholderDelay = placeholderDelay
        model.interactiveSidebarSelection = .account(account.id)
        model.salaryCycle = accountCycle
        return (shown, account, accountCycle)
    }

    /// #1413: the tile subtitle names the pay cycle of the data shown, not that of a selection still loading.
    func testPayCycleSubtitleSwitchesWithTheData() async throws {
        model.period = .sinceSalary
        let subtitle = model.periodSubtitle
        let (shownCycle, account, accountCycle) = try switchToAccountWithOtherPayCycle()
        XCTAssertEqual(model.shownSalaryCycle?.lastDate, shownCycle.lastDate)
        XCTAssertEqual(model.periodSubtitle, subtitle)

        try await awaitBookings(try expectedIDs())
        XCTAssertEqual(model.shownSelection, .account(account.id))
        XCTAssertEqual(model.shownSalaryCycle?.lastDate, accountCycle?.lastDate)
        XCTAssertNotEqual(model.periodSubtitle, subtitle)
    }

    /// #1413: a superseded load left its pay cycle behind; a failed load of the selection shown
    /// keeps that selection's cycle for the period, print and export.
    func testFailedRefreshRestoresThePayCycleOfTheShownData() throws {
        model.period = .sinceSalary
        let bookings = model.bookings.map(\.id)
        let (shownCycle, _, _) = try switchToAccountWithOtherPayCycle()
        model.interactiveSidebarSelection = .allAccounts
        model.failSelectionLoad(LoadFailure())
        XCTAssertEqual(model.bookings.map(\.id), bookings)
        XCTAssertEqual(model.salaryCycle?.lastDate, shownCycle.lastDate)
        XCTAssertEqual(model.periodRange.0, shownCycle.lastDate)
    }

    /// #1413: behind the placeholder the new selection shows, with its pay cycle once loaded,
    /// which a failed load then keeps.
    func testPlaceholderShowsThePayCycleOfItsSelection() throws {
        let (_, _, accountCycle) = try switchToAccountWithOtherPayCycle(placeholderDelay: .zero)
        XCTAssertTrue(model.isLoadingSelection)
        XCTAssertEqual(model.shownSalaryCycle?.lastDate, accountCycle?.lastDate)

        model.failSelectionLoad(LoadFailure())
        XCTAssertEqual(model.salaryCycle?.lastDate, accountCycle?.lastDate)
        XCTAssertEqual(model.shownSalaryCycle?.lastDate, accountCycle?.lastDate)
    }

    /// #1413: the header's expense pie queries the accounts of the selection shown, not one still loading.
    func testHeaderPieFollowsTheShownSelection() async throws {
        model.selectionPlaceholderDelay = .seconds(30)
        let before = model.headerChartAccountIDs
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.interactiveSidebarSelection = .account(account.id)
        XCTAssertEqual(model.headerChartAccountIDs, before)
        try await awaitBookings(try expectedIDs())
        XCTAssertEqual(model.headerChartAccountIDs, [account.id])
    }

    /// A failed refresh that already read its pay cycle (a sync brought a new salary) keeps it.
    func testFailedRefreshKeepsTheCycleItLoaded() throws {
        model.period = .sinceSalary
        let vault = try XCTUnwrap(model.vault)
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        let fresh = try vault.salaryCycle(accountIds: [account.id])
        model.startSelectionLoad(keepingShown: true)
        model.salaryCycle = fresh
        model.failSelectionLoad(LoadFailure(), cycleLoaded: true)
        XCTAssertEqual(model.salaryCycle?.lastDate, fresh?.lastDate)
    }

    func testRapidSwitchesKeepTheLatestSelection() async throws {
        let accounts = model.allAccounts.prefix(3)
        for a in accounts {
            model.interactiveSidebarSelection = .account(a.id)
            await Task.yield()
        }
        let expected = try expectedIDs()
        try await awaitBookings(expected)
        try await Task.sleep(for: .milliseconds(150))
        XCTAssertEqual(model.bookings.map(\.id), expected)
        XCTAssertEqual(model.page?.transactions.map(\.id), expected)
    }

    func testSynchronousReloadSupersedesPendingLoad() async throws {
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.interactiveSidebarSelection = .account(account.id)
        // e.g. an edit right after the click: the data must be current on return
        model.reloadBookings()
        let expected = try expectedIDs()
        XCTAssertEqual(model.bookings.map(\.id), expected)
        XCTAssertFalse(model.isLoadingSelection)
        XCTAssertEqual(model.shownSelection, .account(account.id))
        try await Task.sleep(for: .milliseconds(150))
        XCTAssertEqual(model.bookings.map(\.id), expected)
        try assertMatchesSynchronousLoad()
    }

    func testScopeChangeDuringPendingLoadIsPickedUp() async throws {
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.interactiveSidebarSelection = .account(account.id)
        model.scope = .everyday
        let expected = try expectedIDs()
        try await awaitBookings(expected)
        try await Task.sleep(for: .milliseconds(150))
        XCTAssertEqual(model.bookings.map(\.id), expected)
    }

    /// A chosen category ends when the booking filter changes: the new filter lists all its
    /// bookings instead of "Keine Buchungen" for the category nobody guessed.
    func testSwitchingScopeEndsTheCategorySelection() async throws {
        let category = try XCTUnwrap(model.categoryTree.first)
        for scope in [BookingScope.investments, .everyday, .all] {
            model.interactiveSidebarSelection = .category(category.id)
            model.selectScope(scope)
            XCTAssertEqual(model.sidebarSelection, .allAccounts, "\(scope)")
            XCTAssertEqual(model.scope, scope)
        }
        model.interactiveSidebarSelection = .uncategorized
        model.selectScope(.everyday)
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
    }

    /// With a booking filter on, the sidebar lists only the categories that hold its bookings
    /// (and their parents); "Alle Buchungen" lists every category again.
    func testScopeLimitsTheSidebarCategories() async throws {
        model.selectScope(.investments)
        for _ in 0..<1500 where model.scopeCategoryIDs == nil { try await Task.sleep(for: .milliseconds(2)) }
        let ids = try XCTUnwrap(model.scopeCategoryIDs)
        XCTAssertFalse(ids.isEmpty)
        model.selectScope(.all)
        XCTAssertNil(model.scopeCategoryIDs)
    }

    /// `limited(to:)` keeps exactly the matching leaf and its parent: not its sibling, not another root.
    func testLimitedTreeKeepsExactlyTheMatchesAndTheirParents() throws {
        let leaf = try XCTUnwrap(model.categories.first { c in
            guard let p = c.parentId else { return false }
            return model.categories.contains { $0.id == p && $0.parentId == nil }
                && model.categories.contains { $0.parentId == p && $0.id != c.id }
        })
        let parent = try XCTUnwrap(model.categories.first { $0.id == leaf.parentId })
        let sibling = try XCTUnwrap(model.categories.first { $0.parentId == parent.id && $0.id != leaf.id })
        let otherRoot = try XCTUnwrap(model.categories.first { $0.parentId == nil && $0.id != parent.id })
        let tree = AppModel.buildTree([parent, leaf, sibling, otherRoot])

        func ids(_ nodes: [CategoryNode]) -> Set<Int64> {
            nodes.reduce(into: Set<Int64>()) { out, n in
                out.insert(n.category.id)
                out.formUnion(ids(n.children ?? []))
            }
        }
        XCTAssertEqual(ids(tree.limited(to: [leaf.id])), [parent.id, leaf.id])
    }

    /// The core lists a category for a scope exactly when the filter finds bookings of the scope in
    /// it (split bookings by their parts only, like the list), so no listed category shows "Keine Buchungen".
    func testScopeCategoriesAreExactlyThoseWithBookingsOfTheScope() throws {
        let vault = try XCTUnwrap(model.vault)
        for scope in [BookingScope.investments, .everyday] {
            let listed = Set(try vault.categoriesInScope(scope: scope))
            var f = model.currentFilter
            f.scope = scope
            f.dateFrom = nil
            f.dateTo = nil
            f.accountIds = []
            f.includeSubcategories = false
            f.respectInTotal = false
            f.limit = 1
            for c in model.categories {
                f.categoryId = c.id
                let count = try vault.countTransactions(filter: f)
                XCTAssertEqual(listed.contains(c.id), count > 0, "\(scope): category \(c.id)")
            }
        }
    }

    /// A background reload (sync, iCloud merge) refreshes the filter's categories too.
    func testBackgroundReloadRefreshesScopeCategories() async throws {
        model.selectScope(.investments)
        for _ in 0..<1500 where model.scopeCategoryIDs == nil { try await Task.sleep(for: .milliseconds(2)) }
        let expected = try XCTUnwrap(model.scopeCategoryIDs)
        XCTAssertFalse(expected.isEmpty)
        // a stale set, as before a merge filled further categories
        model.scopeCategoryIDs = []
        model.reloadAllInBackground()
        for _ in 0..<1500 where model.scopeCategoryIDs != expected { try await Task.sleep(for: .milliseconds(2)) }
        XCTAssertEqual(model.scopeCategoryIDs, expected)
    }

    /// ⌘1–3 change the scope like the pickers: a chosen category ends.
    func testScopeShortcutEndsTheCategorySelection() throws {
        let category = try XCTUnwrap(model.categoryTree.first)
        model.interactiveSidebarSelection = .category(category.id)
        model.applyScopeShortcut(index: 1, scope: .investments)
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
        XCTAssertEqual(model.scope, .investments)
    }

    /// An account or group stays selected: only categories are reset.
    func testSwitchingScopeKeepsAnAccountSelection() async throws {
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.interactiveSidebarSelection = .account(account.id)
        model.selectScope(.everyday)
        XCTAssertEqual(model.sidebarSelection, .account(account.id))
        XCTAssertEqual(model.scope, .everyday)
    }

    /// Geplant shows no booking list: it loads none, and the list of the account before stays.
    /// Back to an account, the column keeps Geplant until that account's data is in (#1396).
    func testNonBookingColumnLoadsNoBookingsAndSwitchesBackWithItsData() async throws {
        model.selectionPlaceholderDelay = .seconds(30)
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.sidebarSelection = .account(account.id)
        let accountBookings = model.bookings.map(\.id)

        model.interactiveSidebarSelection = .planned
        XCTAssertNil(model.selectionLoadTask)
        XCTAssertEqual(model.mainColumn, .planned)
        XCTAssertEqual(model.shownSelection, .planned)
        XCTAssertEqual(model.bookings.map(\.id), accountBookings)

        model.interactiveSidebarSelection = .account(account.id)
        XCTAssertEqual(model.mainColumn, .planned, "no booking column before its data")
        XCTAssertEqual(model.shownSelection, .planned)
        for _ in 0..<300 where model.shownSelection != .account(account.id) {
            try await Task.sleep(for: .milliseconds(5))
        }
        XCTAssertEqual(model.mainColumn, .bookings)
        XCTAssertEqual(model.bookings.map(\.id), try expectedIDs())
    }

    /// A click on Geplant drops a booking load still running for the selection before it.
    func testNonBookingColumnCancelsPendingLoad() async throws {
        model.selectionPlaceholderDelay = .seconds(30)
        let before = model.bookings.map(\.id)
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.interactiveSidebarSelection = .account(account.id)
        XCTAssertNotNil(model.selectionLoadTask)
        model.interactiveSidebarSelection = .directDebits
        XCTAssertNil(model.selectionLoadTask)
        XCTAssertEqual(model.mainColumn, .directDebits)
        try await Task.sleep(for: .milliseconds(150))
        XCTAssertEqual(model.bookings.map(\.id), before)
    }

    /// The account filter of a category view narrows the sidebar sums only there: on Geplant,
    /// which loads no bookings, the sums still drop it (#406).
    func testNonBookingColumnDropsCategoryAccountFilterFromSums() throws {
        let category = try XCTUnwrap(model.categories.first)
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.sidebarSelection = .category(category.id)
        model.categoryAccountFilter = [account.id]
        XCTAssertNotNil(model.categorySumNote)
        let filtered = model.categories.map(\.totalCents)

        model.interactiveSidebarSelection = .planned
        XCTAssertNil(model.categorySumNote)
        let shown = model.categories.map(\.totalCents)
        XCTAssertNotEqual(shown, filtered, "the demo vault has bookings outside the filtered account")
        model.reloadCategories()
        XCTAssertEqual(model.categories.map(\.totalCents), shown)
    }

    /// Category view with an account filter → account (still loading) → Geplant: the cancelled
    /// account load would have dropped the filter from the sums, so Geplant does it.
    func testNonBookingColumnDropsFilterOfCategoryStillShown() throws {
        try assertGeplantDropsFilterAfterAccountClick(placeholderDelay: .seconds(30))
    }

    /// The same once the placeholder is up: the column already shows the account, the sums
    /// are still the category's.
    func testNonBookingColumnDropsFilterBehindThePlaceholder() throws {
        try assertGeplantDropsFilterAfterAccountClick(placeholderDelay: .zero)
    }

    private func assertGeplantDropsFilterAfterAccountClick(placeholderDelay: Duration) throws {
        model.selectionPlaceholderDelay = placeholderDelay
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        // a category the account filter narrows: its own row is the only one that counts by it (#1469)
        let vault = try XCTUnwrap(model.vault)
        var category: GiroCrabCore.Category?
        for c in model.categories {
            model.sidebarSelection = .category(c.id)
            let accounts = Set(try vault.listTransactions(filter: model.currentFilter).transactions.map(\.accountId))
            if accounts.contains(account.id), accounts.count > 1 { category = c; break }
        }
        let chosen = try XCTUnwrap(category, "the demo vault has no category with bookings of several accounts")
        model.sidebarSelection = .category(chosen.id)
        model.categoryAccountFilter = [account.id]
        let filtered = model.categories.map(\.totalCents)

        model.interactiveSidebarSelection = .account(account.id)
        XCTAssertNotNil(model.selectionLoadTask)
        model.interactiveSidebarSelection = .planned
        let shown = model.categories.map(\.totalCents)
        XCTAssertNotEqual(shown, filtered)
        model.reloadCategories()
        XCTAssertEqual(model.categories.map(\.totalCents), shown)
    }

    /// „Neue Umsätze“ orders the stream by account card; leaving it regroups the same
    /// bookings by day even when the list itself is reloaded before the column switches.
    func testLeavingNewBookingsRegroupsTheStreamByDay() {
        model.sidebarSelection = .newBookings
        model.sidebarSelection = .allAccounts
        XCTAssertEqual(model.dayGroups.flatMap(\.bookings).map(\.id), model.bookings.map(\.id))
        XCTAssertEqual(Set(model.dayGroups.map(\.date)).count, model.dayGroups.count, "one header per day")
    }

    private struct LoadFailure: Error {}

    /// A switch that fails before the placeholder: the new title over an empty list and
    /// „–“ tiles, never the previous selection's figures.
    func testFailedSwitchBeforePlaceholderShowsNoPreviousData() throws {
        model.selectionPlaceholderDelay = .seconds(30)
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.interactiveSidebarSelection = .account(account.id)
        XCTAssertEqual(model.shownSelection, .allAccounts)
        XCTAssertFalse(model.selectionFiguresMissing)

        model.failSelectionLoad(LoadFailure())
        XCTAssertEqual(model.shownSelection, .account(account.id))
        XCTAssertTrue(model.bookings.isEmpty)
        XCTAssertTrue(model.history.isEmpty)
        XCTAssertTrue(model.selectionFiguresMissing, "the tiles show „–“")
        XCTAssertFalse(model.isLoadingSelection)
        XCTAssertNotNil(model.errorMessage)
    }

    /// The same after the placeholder took over: it stays empty, without the loading state.
    func testFailedSwitchBehindPlaceholderShowsNoPreviousData() throws {
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.interactiveSidebarSelection = .account(account.id)
        XCTAssertTrue(model.isLoadingSelection)

        model.failSelectionLoad(LoadFailure())
        XCTAssertEqual(model.shownSelection, .account(account.id))
        XCTAssertTrue(model.bookings.isEmpty)
        XCTAssertTrue(model.selectionFiguresMissing)
        XCTAssertFalse(model.isLoadingSelection)
        XCTAssertNotNil(model.errorMessage)
    }

    /// A failed refresh of the selection shown (sync, merge) keeps list, chart and tiles.
    func testFailedRefreshKeepsShownData() throws {
        let bookings = model.bookings.map(\.id), history = model.history.map(\.balanceCents)
        XCTAssertFalse(bookings.isEmpty)
        model.startSelectionLoad(keepingShown: true)
        XCTAssertNotNil(model.selectionLoadTask)

        model.failSelectionLoad(LoadFailure())
        XCTAssertEqual(model.shownSelection, .allAccounts)
        XCTAssertEqual(model.bookings.map(\.id), bookings)
        XCTAssertEqual(model.history.map(\.balanceCents), history)
        XCTAssertFalse(model.selectionFiguresMissing)
        XCTAssertNotNil(model.errorMessage)
    }

    /// Geplant loads no bookings, but the recurring data and salary cycle are those of all accounts.
    func testNonBookingColumnRecomputesRecurringForAllAccounts() throws {
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.sidebarSelection = .allAccounts
        let allSeries = model.recurring.map(\.lastBookingId)
        let allCycle = model.salaryCycle?.lastDate
        let allOpen = model.recurringMonth?.openExpenseCents

        model.sidebarSelection = .account(account.id)
        model.sidebarSelection = .planned
        XCTAssertEqual(model.recurring.map(\.lastBookingId), allSeries)
        XCTAssertEqual(model.salaryCycle?.lastDate, allCycle)
        XCTAssertEqual(model.recurringMonth?.openExpenseCents, allOpen)
    }

    /// #2710: after a write through `runCore` the inspector shows the booking as the core has it,
    /// before any list load; the list row follows with the next load. A read through `runCore`
    /// does not read the booking again.
    func testInspectorShowsAWriteByTheBookingsIDAfterAReadOffTheMainThread() async throws {
        let vault = try XCTUnwrap(model.vault)
        model.reloadBookings()
        let b = try XCTUnwrap(model.bookings.first)
        model.selectedBookingID = b.id
        let generation = model.heldReadGeneration
        model.runCore { _ = try vault.listTags() }
        XCTAssertEqual(model.heldReadGeneration, generation, "a read is not a write")

        model.runCore { try vault.updateTransactionNote(transactionId: b.id, note: "neu") }
        // Nothing yielded the main actor since the write: a read on it would have shown already.
        XCTAssertNotEqual(model.selectedBooking?.note, "neu", "the read runs off the main thread")
        XCTAssertEqual(model.bookings.first { $0.id == b.id }?.note, b.note, "the row waits for the list")
        await model.heldReadTask?.value
        XCTAssertEqual(model.selectedBooking?.note, "neu")
        XCTAssertEqual(model.bookings.first { $0.id == b.id }?.note, b.note, "the row waits for the list")
        model.reloadBookings()
        XCTAssertEqual(model.bookings.first { $0.id == b.id }?.note, "neu")
        XCTAssertEqual(model.selectedBooking?.note, "neu")
    }

    /// #2710: a read of the held bookings that a later write's read superseded, or that a vault
    /// left meanwhile, is dropped: the inspector keeps the newer state and never the old vault's.
    func testStaleReadOfTheHeldBookingIsDropped() async throws {
        let vault = try XCTUnwrap(model.vault)
        model.reloadBookings()
        let b = try XCTUnwrap(model.bookings.first)
        model.selectedBookingID = b.id
        let older = AppModel.readHeld(model.heldReadRequest, in: vault)

        model.runCore { try vault.updateTransactionNote(transactionId: b.id, note: "neu") }
        await model.heldReadTask?.value
        XCTAssertEqual(model.selectedBooking?.note, "neu")
        model.publishHeldRead(older)
        XCTAssertEqual(model.selectedBooking?.note, "neu", "an older generation does not put its read back")

        model.runCore { try vault.updateTransactionNote(transactionId: b.id, note: "noch neuer") }
        model.releaseVaultState()
        await model.heldReadTask?.value
        XCTAssertTrue(model.heldBookings.isEmpty, "a read of the vault left meanwhile shows nothing")
        XCTAssertNil(model.selectedBooking)
    }

    /// #2710: a booking kept in the inspector after it left the list follows writes by its id, also
    /// when the copy it was kept with is out of date; once it is gone, it is no longer kept.
    func testKeptBookingFollowsWritesUntilItIsGone() async throws {
        let vault = try XCTUnwrap(model.vault)
        let account = try vault.createOfflineAccount(name: "Bar", kind: .cash, currency: "EUR", openingCents: 0)
        let id = try vault.saveManualBooking(accountId: account, bookingId: nil, setup: ManualBookingSetup(
            bookingDate: "2026-01-15", amountCents: -500, counterparty: "Bäckerei", purpose: "", categoryId: nil, note: ""))
        var copy = try XCTUnwrap(vault.listBookingsByIds(ids: [id]).first)
        model.selectedBookingID = id
        copy.bookingDate = "1999-01-01"
        model.keepSticky(copy)
        model.runCore { try vault.updateTransactionNote(transactionId: id, note: "neu") }
        await model.heldReadTask?.value
        XCTAssertEqual(model.selectedBooking?.note, "neu")
        XCTAssertEqual(model.selectedBooking?.bookingDate, "2026-01-15")
        XCTAssertEqual(model.stickyBookingID, id)

        model.runCore { try vault.deleteManualBooking(bookingId: id) }
        await model.heldReadTask?.value
        XCTAssertNil(model.stickyBookingID)
        XCTAssertNil(model.selectedBooking)
    }

    /// #2710: locking drops the held bookings; a vault opened next with a booking of the same id
    /// shows its own booking in the inspector, never the copy read from the previous vault.
    func testHeldBookingDoesNotOutliveItsVault() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: folder) }
        let other = try Vault.open(path: folder.appendingPathComponent("other.girocrab").path,
                                   key: Data(repeating: 0x54, count: 32))
        _ = try other.seedDemoData()
        model.reloadBookings()
        let b = try XCTUnwrap(model.bookings.first { (try? other.listBookingsByIds(ids: [$0.id]))?.isEmpty == false })
        model.selectedBookingID = b.id
        model.keepSticky(b)
        XCTAssertNotNil(model.heldBookings[b.id])

        model.releaseVaultState()
        XCTAssertTrue(model.heldBookings.isEmpty)
        XCTAssertNil(model.stickyBookingID)
        XCTAssertNil(model.selectedBooking)

        try other.updateTransactionNote(transactionId: b.id, note: "anderer Tresor")
        defer { model.releaseVaultState() }
        model.useVault(other, demo: true)
        model.reloadBookings()
        model.selectedBookingID = b.id
        XCTAssertEqual(model.selectedBooking?.note, "anderer Tresor")
    }

    /// #2710: a list load that started before a write does not put its older read of the
    /// selected booking back.
    func testOlderListLoadKeepsTheNewerReadOfTheSelectedBooking() async throws {
        let vault = try XCTUnwrap(model.vault)
        model.reloadBookings()
        let b = try XCTUnwrap(model.bookings.first)
        model.selectedBookingID = b.id
        let filter = model.listFilter
        let older = AppModel.readHeld(model.heldReadRequest, in: vault)
        let page = try vault.listTransactions(filter: filter)
        model.runCore { try vault.updateTransactionNote(transactionId: b.id, note: "neu") }
        model.publish(page, filter: filter, held: older)
        await model.heldReadTask?.value
        XCTAssertEqual(model.selectedBooking?.note, "neu")
    }

    /// #2710: „Geprüft“ for a multiple selection writes off the main thread. The rows and the
    /// inspector's booking (the state the Buchung menu's „Geprüft“ shows) change at once, not only
    /// when the write ended; the read after the write shows the stored state.
    func testInspectorShowsAnOptimisticPatchWhileItsWriteRuns() async throws {
        model.reloadBookings()
        let list = Array(model.bookings.prefix(3))
        XCTAssertEqual(list.count, 3)
        for b in list where b.checked { model.setChecked(false, for: b) }
        let ids = list.map(\.id)
        model.selectedBookingIDs = Set(ids)
        model.selectedBookingID = list[0].id
        model.reloadBookings()
        XCTAssertNotNil(model.heldBookings[list[0].id], "the list load read the selected booking")
        XCTAssertEqual(model.selectedBooking?.checked, false)

        model.setChecked(true, for: list[1])
        XCTAssertTrue(model.isMultiSelection, "the write runs off the main thread")
        XCTAssertEqual(model.booking(withID: list[0].id)?.checked, true, "the row changes at once")
        XCTAssertEqual(model.selectedBooking?.checked, true, "and the inspector's booking with it")

        await model.checkedWriteTask?.value
        await model.heldReadTask?.value
        let stored = try XCTUnwrap(model.vault).listBookingsByIds(ids: ids)
        XCTAssertEqual(stored.count, 3)
        XCTAssertTrue(stored.allSatisfy(\.checked))
        XCTAssertEqual(model.selectedBooking?.checked, true)
    }

    /// #2710: the held copy stands in for a row or for a booking kept in the inspector
    /// (`keepSticky`). While a new selection loads, the list is empty: nothing of the previous
    /// selection shows, so its selected booking is not shown either.
    func testHeldBookingIsNotShownWhileTheNewSelectionLoads() throws {
        model.reloadBookings()
        let b = try XCTUnwrap(model.bookings.first)
        model.selectedBookingID = b.id
        model.reloadBookings()
        XCTAssertNotNil(model.heldBookings[b.id], "the list load read the selected booking")
        XCTAssertEqual(model.selectedBooking?.id, b.id)
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })

        model.interactiveSidebarSelection = .account(account.id)
        XCTAssertTrue(model.isLoadingSelection)
        XCTAssertTrue(model.bookings.isEmpty)
        XCTAssertEqual(model.selectedBookingID, b.id, "the load decides over the selection")
        XCTAssertNil(model.selectedBooking, "nothing of the previous selection shows while loading")
    }

    /// #2710: the same after a failed period change: the list shows nothing of the previous
    /// period, and the inspector not its selected booking.
    func testFailedPeriodChangeShowsNoHeldBooking() throws {
        model.reloadBookings()
        let b = try XCTUnwrap(model.bookings.first)
        model.selectedBookingID = b.id
        model.reloadBookings()
        XCTAssertNotNil(model.heldBookings[b.id], "the list load read the selected booking")

        model.interactivePeriod = .days(30)
        model.failSelectionLoad(LoadFailure())
        XCTAssertTrue(model.bookings.isEmpty)
        XCTAssertEqual(model.selectedBookingID, b.id, "a period change keeps the id")
        XCTAssertNil(model.selectedBooking)
    }

    /// #2710: a window holds its booking by its id next to the selection: a write shows in the window
    /// at once, the booking stays held when the selection moves and is let go when the window closes.
    func testWindowHoldsItsBookingByItsID() async throws {
        let vault = try XCTUnwrap(model.vault)
        model.reloadBookings()
        let rows = model.bookings.filter { !$0.isPending }
        let selected = try XCTUnwrap(rows.first), other = try XCTUnwrap(rows.dropFirst().first)
        model.selectedBookingID = selected.id
        model.openSplit(other)
        XCTAssertEqual(Set(model.heldBookingIDs), [selected.id, other.id])

        model.runCore { try vault.updateTransactionNote(transactionId: other.id, note: "neu") }
        await model.heldReadTask?.value
        XCTAssertEqual(model.splitBooking?.note, "neu")
        XCTAssertEqual(model.bookings.first { $0.id == other.id }?.note, other.note, "the row waits for the list")

        model.selectedBookingID = try XCTUnwrap(rows.dropFirst(2).first).id
        XCTAssertNotNil(model.heldBookings[other.id])
        XCTAssertNil(model.heldBookings[selected.id])
        model.splitBooking = nil
        XCTAssertNil(model.heldBookings[other.id])
    }

    /// #2710: when a window's booking is deleted while the window is open, the window stays open with
    /// its last read and the booking is marked gone; closing it drops the mark.
    func testWindowKeepsAGoneBookingAndMarksIt() async throws {
        let vault = try XCTUnwrap(model.vault)
        let account = try vault.createOfflineAccount(name: "Bar", kind: .cash, currency: "EUR", openingCents: 0)
        let id = try vault.saveManualBooking(accountId: account, bookingId: nil, setup: ManualBookingSetup(
            bookingDate: "2026-01-15", amountCents: -500, counterparty: "Bäckerei", purpose: "", categoryId: nil, note: ""))
        model.customRecurringBooking = try XCTUnwrap(vault.listBookingsByIds(ids: [id]).first)
        model.runCore { try vault.deleteManualBooking(bookingId: id) }
        await model.heldReadTask?.value
        XCTAssertEqual(model.customRecurringBooking?.id, id)
        XCTAssertTrue(model.goneBookingIDs.contains(id))
        model.customRecurringBooking = nil
        XCTAssertTrue(model.goneBookingIDs.isEmpty)
        XCTAssertNil(model.heldBookings[id])
    }

    /// #2710: split and custom dates are scoped to their vault, including when a
    /// new vault reuses the id of a booking deleted while the sheets were open.
    func testBookingWindowsClearOnVaultSwitchAndRelease() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: folder) }

        func makeVault(_ file: String, note: String) throws -> (Vault, Booking) {
            let vault = try Vault.open(path: folder.appendingPathComponent(file).path,
                                       key: Data(repeating: 0x54, count: 32))
            let account = try vault.createOfflineAccount(name: "Bar", kind: .cash, currency: "EUR", openingCents: 0)
            let id = try vault.saveManualBooking(accountId: account, bookingId: nil, setup: ManualBookingSetup(
                bookingDate: "2026-01-15", amountCents: -500, counterparty: "Bäckerei", purpose: "", categoryId: nil, note: note))
            return (vault, try XCTUnwrap(vault.listBookingsByIds(ids: [id]).first))
        }

        func openWindowsAndDelete(_ booking: Booking, in vault: Vault) async {
            model.splitBooking = booking
            model.customRecurringBooking = booking
            XCTAssertEqual(model.splitBooking?.note, booking.note)
            XCTAssertEqual(model.customRecurringBooking?.note, booking.note)
            model.runCore { try vault.deleteManualBooking(bookingId: booking.id) }
            await model.heldReadTask?.value
            XCTAssertEqual(model.heldBookings[booking.id]?.note, booking.note)
            XCTAssertEqual(model.goneBookingIDs, [booking.id])
        }

        func assertWindowsCleared(file: StaticString = #filePath, line: UInt = #line) {
            XCTAssertNil(model.splitBookingID, file: file, line: line)
            XCTAssertNil(model.customRecurringBookingID, file: file, line: line)
            XCTAssertNil(model.splitBooking, file: file, line: line)
            XCTAssertNil(model.customRecurringBooking, file: file, line: line)
            XCTAssertTrue(model.heldBookings.isEmpty, file: file, line: line)
            XCTAssertTrue(model.goneBookingIDs.isEmpty, file: file, line: line)
        }

        let (first, original) = try makeVault("first.girocrab", note: "Erster Tresor")
        let (second, replacement) = try makeVault("second.girocrab", note: "Zweiter Tresor")
        XCTAssertEqual(original.id, replacement.id)
        defer { model.releaseVaultState() }

        model.useVault(first, demo: true)
        await openWindowsAndDelete(original, in: first)

        model.useVault(second, demo: true)
        assertWindowsCleared()
        await openWindowsAndDelete(replacement, in: second)

        model.releaseVaultState()
        assertWindowsCleared()
    }
}
