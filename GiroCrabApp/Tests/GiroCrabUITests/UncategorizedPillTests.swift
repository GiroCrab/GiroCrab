// test: serial-defaults
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The „Ohne Kategorie“ pill of an account view counts and opens only that account's bookings (#2681).
@MainActor
final class UncategorizedPillTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws {
        model = nil
    }

    /// Takes the category off one booking of each of two accounts, so both hold uncategorized bookings.
    private func twoAccountsWithUncategorized() throws -> (Int64, Int64) {
        let vault = try XCTUnwrap(model.vault)
        let accounts = model.allAccounts.filter { $0.kind != .loan && !$0.isArchived }
        var touched: [Int64] = []
        for account in accounts where touched.count < 2 {
            var filter = model.currentFilter
            filter.accountIds = [account.id]
            filter.dateFrom = nil
            filter.dateTo = nil
            guard let booking = try vault.listTransactions(filter: filter).transactions.first(where: { $0.categoryId != nil })
            else { continue }
            try vault.setTransactionCategory(transactionId: booking.id, categoryId: nil)
            touched.append(account.id)
        }
        XCTAssertEqual(touched.count, 2, "the demo vault has two accounts with bookings")
        return (touched[0], touched[1])
    }

    private func uncategorizedCount(in accounts: [Int64]) throws -> Int {
        var filter = try XCTUnwrap(model.uncategorizedPillFilter ?? model.uncategorizedCountFilter(model.categorySumsRequest))
        filter.accountIds = accounts
        return Int(try XCTUnwrap(model.vault).countTransactions(filter: filter))
    }

    func testPillCountsAndOpensOnlyTheSelectedAccount() throws {
        let (account, other) = try twoAccountsWithUncategorized()
        // a plain selection change keeps the sums: the pill is counted on its own
        model.sidebarSelection = .account(account)

        let own = try uncategorizedCount(in: [account])
        XCTAssertGreaterThan(own, 0)
        XCTAssertEqual(model.uncategorizedPillCount, own)
        XCTAssertGreaterThan(try uncategorizedCount(in: [other]), 0)
        XCTAssertLessThan(own, model.uncategorizedCount, "the sidebar badge still counts every account")

        model.toggleUncategorizedPill()
        XCTAssertEqual(model.sidebarSelection, .uncategorized)
        XCTAssertEqual(model.currentFilter.accountIds, [account])
        let listed = try XCTUnwrap(model.vault).listTransactions(filter: model.currentFilter)
        XCTAssertEqual(Int(listed.totalCount), own)
        XCTAssertTrue(listed.transactions.allSatisfy { $0.accountId == account })

        // back in the account view the other categories no longer carry the account
        model.toggleUncategorizedPill()
        XCTAssertEqual(model.sidebarSelection, .account(account))
        XCTAssertTrue(model.globalCategoryFilters.accounts.isEmpty)
    }

    func testAllAccountsWithoutChoiceKeepsTheBadgeCount() throws {
        _ = try twoAccountsWithUncategorized()
        model.sidebarSelection = .allAccounts
        model.reloadCategories()
        XCTAssertNil(model.uncategorizedPillFilter)
        XCTAssertEqual(model.uncategorizedPillCount, model.uncategorizedCount)
    }

    /// „Ohne Kategorie“ pinned with filters of its own: the pill leaves them alone.
    func testPinnedUncategorizedKeepsItsOwnFilters() throws {
        let (account, _) = try twoAccountsWithUncategorized()
        model.pinnedCategoryKeys.insert("u")
        defer { model.pinnedCategoryKeys.remove("u") }
        model.sidebarSelection = .account(account)
        XCTAssertNil(model.uncategorizedPillAccounts)
        model.toggleUncategorizedPill()
        XCTAssertNotEqual(model.currentFilter.accountIds, [account])
    }
}
