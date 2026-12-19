import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Automatic interest for offline savings accounts (#1785): creating one through the
/// core, the app model's reload and the immediate booking of due credits.
@MainActor
final class SavingsInterestTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        XCTAssertNil(model.errorMessage)
    }

    override func tearDown() async throws { model = nil }

    private func startDate(daysAgo: Int) -> String {
        let date = Calendar.current.date(byAdding: .day, value: -daysAgo, to: Date()) ?? Date()
        return DateText.iso(date)
    }

    private func savingsAccount(ratePpm: Int64 = 30_000, openingCents: Int64 = 1_000_000,
                                interval: SavingsInterval = .yearly, daysAgo: Int = 400) throws -> Int64 {
        let vault = try XCTUnwrap(model.vault)
        return try vault.createSavingsAccount(
            name: "Rücklage", currency: "EUR", openingCents: openingCents,
            setup: SavingsSetup(ratePpm: ratePpm, interval: interval, startDate: startDate(daysAgo: daysAgo)))
    }

    /// The store's view of an account, after the off-main reload finished.
    private func info(_ id: Int64) async throws -> SavingsAccountInfo {
        await model.loadSavings()
        return try XCTUnwrap(model.savingsInfo(id))
    }

    func testCreatedAccountShowsItsTermsAndBookedCredits() async throws {
        let id = try savingsAccount()
        model.reloadAccounts()
        let info = try await info(id)
        XCTAssertEqual(info.setup.ratePpm, 30_000)
        XCTAssertGreaterThanOrEqual(info.status.creditedCount, 1)
        XCTAssertGreaterThan(info.status.creditedCents, 0)
        XCTAssertEqual(info.status.nextCreditDate.count, 10)

        let account = try XCTUnwrap(model.account(for: id))
        XCTAssertTrue(model.isOffline(id))
        XCTAssertTrue(model.canConfigureSavings(account))
        XCTAssertEqual(account.balanceCents, 1_000_000 + info.status.creditedCents)
    }

    func testSavingTermsChangesTheNextCreditButNotHistory() async throws {
        let id = try savingsAccount(ratePpm: 10_000)
        let before = try await info(id)

        let saved = try await model.saveSavingsSetup(id, setup: SavingsSetup(
            ratePpm: 35_000, interval: .yearly, startDate: startDate(daysAgo: 400)))
        XCTAssertTrue(saved)
        let after = try await info(id)
        XCTAssertEqual(after.setup.ratePpm, 35_000)
        XCTAssertEqual(after.setup.interval, .yearly)
        XCTAssertEqual(after.status.creditedCents, before.status.creditedCents)
        XCTAssertEqual(after.status.creditedCount, before.status.creditedCount)
    }

    func testBookingNowBooksDueCreditsAndIsIdempotent() async throws {
        // An empty account accrues nothing, so creating it books no credit. A
        // backdated deposit then leaves every passed month end due but unbooked.
        let id = try savingsAccount(openingCents: 0, interval: .monthly)
        let deposit = ManualBookingSetup(
            bookingDate: startDate(daysAgo: 70), amountCents: 1_000_000,
            counterparty: "Übertrag", purpose: "", categoryId: nil, note: "")
        _ = try model.saveManualBooking(accountId: id, bookingId: nil, setup: deposit)
        let before = try await info(id)
        XCTAssertEqual(before.status.creditedCount, 0)
        XCTAssertGreaterThan(before.status.accruedCents, 0)

        await model.bookSavingsInterestNow(id)
        let first = try await info(id)
        XCTAssertGreaterThan(first.status.creditedCount, 0)
        XCTAssertGreaterThan(first.status.creditedCents, 0)
        XCTAssertLessThan(first.status.accruedCents, before.status.accruedCents)
        XCTAssertEqual(first.status.balanceCents, 1_000_000 + first.status.creditedCents)

        await model.bookSavingsInterestNow(id)
        let second = try await info(id)
        XCTAssertEqual(second.status.creditedCents, first.status.creditedCents)
        XCTAssertEqual(second.status.creditedCount, first.status.creditedCount)
    }
}
