import Foundation
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

final class CardAvailabilityTests: XCTestCase {
    func testIssuerAmountTakesPrecedenceIncludingZeroAndNegativeValues() {
        let reportedAmounts: [Int64] = [240_000, 0, -500]
        for available in reportedAmounts {
            let credit = CardAvailability(available: available, limit: 500_000, balance: -210_000)
            XCTAssertEqual(credit?.available, available)
            XCTAssertEqual(credit?.limit, 500_000)
            XCTAssertEqual(credit?.isEstimated, false)
        }
        XCTAssertEqual(CardAvailability(available: 0, limit: nil, balance: -100)?.available, 0)
    }

    func testEstimatedAndMissingAmounts() {
        let credit = CardAvailability(available: nil, limit: 250_000, balance: -35_000)
        XCTAssertEqual(credit?.available, 215_000)
        XCTAssertEqual(credit?.isEstimated, true)
        XCTAssertEqual(CardAvailability(available: nil, limit: 100, balance: -200)?.available, 0)
        XCTAssertNil(CardAvailability(available: nil, limit: nil, balance: 0))
    }
    func testUsedCreditDisplayIsOptInForAmazonVisaAndAdvanzia() {
        XCTAssertNil(CardAvailability.usedForDisplay(enabled: false, connector: .amazonVisa,
                                                      available: 480_000, limit: 500_000))
        XCTAssertEqual(CardAvailability.usedForDisplay(enabled: true, connector: .amazonVisa,
                                                        available: 480_000, limit: 500_000), 20_000)
        XCTAssertEqual(CardAvailability.usedForDisplay(enabled: true, connector: .advanzia,
                                                        available: 181_500, limit: 200_000), 18_500)
        XCTAssertNil(CardAvailability.usedForDisplay(enabled: true, connector: .americanExpress,
                                                      available: 480_000, limit: 500_000))
        XCTAssertNil(CardAvailability.usedForDisplay(enabled: true, connector: nil,
                                                      available: 480_000, limit: 500_000))
        XCTAssertEqual(CardAvailability.usedForDisplay(enabled: true, connector: .amazonVisa,
                                                        available: 500_000, limit: 500_000), 0)
        XCTAssertNil(CardAvailability.usedForDisplay(enabled: true, connector: .amazonVisa,
                                                      available: nil, limit: 500_000))
        XCTAssertNil(CardAvailability.usedForDisplay(enabled: true, connector: .amazonVisa,
                                                      available: 480_000, limit: nil))
    }

    @MainActor
    func testAdvanziaDisplayPreferenceAppliesToOneFreshCard() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var card = try XCTUnwrap(model.allAccounts.first { $0.kind == .creditCard && $0.currency == "EUR" })
        card.connector = .advanzia
        card.balanceCents = -15_000
        card.creditLimitCents = 200_000
        card.availableCreditCents = 181_500
        card.balanceDate = DateText.iso(Date())
        XCTAssertNil(card.usedCreditForDisplay(enabled: [card.id + 1]))
        XCTAssertEqual(card.usedCreditForDisplay(enabled: [card.id]), 18_500)
        XCTAssertEqual(UsedCreditDisplay.adjust(130_000, accounts: [card], enabled: [card.id]), 126_500)
        card.balanceDate = "2000-01-01"
        XCTAssertNil(card.usedCreditForDisplay(enabled: [card.id]))
    }

    @MainActor
    func testVisaMigrationPreservesAdvanziaAndOnlySelectsExistingVisaCardsOnce() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var card = try XCTUnwrap(model.allAccounts.first { $0.kind == .creditCard })
        card.connector = .amazonVisa
        card.id = 1
        var second = card
        second.id = 2
        var other = card
        other.id = 3
        other.connector = .americanExpress
        var checking = card
        checking.id = 4
        checking.kind = .checking
        var newCard = card
        newCard.id = 5
        let defaults = InMemoryDefaults()
        let key = ViewLayout.usedCreditAccountsKey
        let legacy = ViewLayout.legacyAmazonVisaUsedCreditKey
        defaults.set("9", forKey: key)
        defaults.set(true, forKey: legacy)
        let accounts = [card, second, other, checking]
        UsedCreditDisplay.migrateAmazonVisa(accounts: accounts, defaults: defaults)
        XCTAssertEqual(defaults.string(forKey: key), "1,2,9")
        XCTAssertNil(defaults.object(forKey: legacy))
        defaults.set("2,9", forKey: key)
        UsedCreditDisplay.migrateAmazonVisa(accounts: accounts + [newCard], defaults: defaults)
        XCTAssertEqual(defaults.string(forKey: key), "2,9")

        defaults.set(false, forKey: legacy)
        UsedCreditDisplay.migrateAmazonVisa(accounts: accounts, defaults: defaults)
        XCTAssertNil(defaults.object(forKey: legacy))
        XCTAssertEqual(defaults.string(forKey: key), "2,9")
        defaults.set(true, forKey: legacy)
        UsedCreditDisplay.migrateAmazonVisa(accounts: [], defaults: defaults)
        UsedCreditDisplay.migrateAmazonVisa(accounts: [newCard], defaults: defaults)
        XCTAssertEqual(defaults.string(forKey: key), "2,9")
    }

    func testVaultReplacementClearsCardPreferencesBeforeCopyAndRestoresOnlyOnRejection() throws {
        let defaults = InMemoryDefaults()
        let key = ViewLayout.usedCreditAccountsKey
        let legacy = ViewLayout.legacyAmazonVisaUsedCreditKey
        defaults.set("1,2", forKey: key)
        defaults.set(true, forKey: legacy)
        func assertCleared() {
            XCTAssertNil(defaults.object(forKey: key))
            XCTAssertNil(defaults.object(forKey: legacy))
        }
        XCTAssertThrowsError(try UsedCreditDisplay.withVaultReplacement(defaults: defaults) {
            assertCleared()
            throw CoreError.InvalidInput(message: "wrong password")
        })
        XCTAssertEqual(defaults.string(forKey: key), "1,2")
        XCTAssertTrue(defaults.bool(forKey: legacy))
        XCTAssertThrowsError(try UsedCreditDisplay.withVaultReplacement(defaults: defaults) {
            assertCleared()
            throw CoreError.Database(message: "unknown copy state")
        })
        assertCleared()
        defaults.set("3", forKey: key)
        // nothing was replaced (the data had changed): the account IDs still fit
        XCTAssertFalse(try UsedCreditDisplay.withVaultReplacement(defaults: defaults) { assertCleared(); return false })
        XCTAssertEqual(defaults.string(forKey: key), "3")
        XCTAssertTrue(try UsedCreditDisplay.withVaultReplacement(defaults: defaults) { assertCleared(); return true })
        assertCleared()
    }

    func testUsedCreditAdjustmentKeepsDebtSignedInTotals() {
        XCTAssertEqual(UsedCreditDisplay.adjustment(used: 75_000, booked: -70_000), -5_000)
        XCTAssertEqual(UsedCreditDisplay.adjustment(used: 0, booked: -70_000), 70_000)
        XCTAssertEqual(UsedCreditDisplay.adjustment(used: -5_000, booked: 2_000), 3_000)
        XCTAssertNil(UsedCreditDisplay.adjustment(used: Int64.min, booked: 0))
        XCTAssertNil(UsedCreditDisplay.adjustment(used: Int64.max, booked: 2))
    }

    @MainActor
    func testBookingBandSwitchUsesIssuedCreditWithoutChangingTheBookedBalance() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var card = try XCTUnwrap(model.allAccounts.first { $0.kind == .creditCard && $0.currency == "EUR" })
        model.sidebarSelection = .account(card.id)
        await model.selectionLoadTask?.value
        // A fictional issuer snapshot in the in-memory view model, never a bank request.
        card.connector = .amazonVisa
        card.balanceCents = -70_000
        card.creditLimitCents = 500_000
        card.availableCreditCents = 425_000
        let group = try XCTUnwrap(model.groups.firstIndex { $0.accounts.contains { $0.id == card.id } })
        let index = try XCTUnwrap(model.groups[group].accounts.firstIndex { $0.id == card.id })
        model.groups[group].accounts[index] = card
        model.accountsByID[card.id] = card
        XCTAssertEqual(model.bookingBandFigure?.value, Money.format(-70_000, currency: "EUR"))
        XCTAssertEqual(model.bookingBandFigure(showUsedCredit: [card.id])?.value, Money.format(75_000, currency: "EUR"))
        XCTAssertEqual(model.bookingBandFigure(showUsedCredit: [card.id])?.caption, String(localized: "Verbraucht"))
        XCTAssertEqual(model.account(for: card.id)?.balanceCents, -70_000)
        XCTAssertEqual(UsedCreditDisplay.adjust(130_000, accounts: [card], enabled: [card.id]), 125_000)
        XCTAssertEqual(UsedCreditDisplay.adjust(130_000, accounts: [card], enabled: []), 130_000)

        // Reclassifying the account must preserve the booked balance everywhere.
        card.kind = .checking
        model.groups[group].accounts[index] = card
        model.accountsByID[card.id] = card
        XCTAssertNil(card.usedCreditForDisplay(enabled: [card.id]))
        XCTAssertEqual(card.sidebarBalanceCents(showUsedCredit: [card.id]), -70_000)
        XCTAssertEqual(model.bookingBandFigure(showUsedCredit: [card.id])?.value, Money.format(-70_000, currency: "EUR"))
        XCTAssertEqual(UsedCreditDisplay.adjust(130_000, accounts: [card], enabled: [card.id]), 130_000)
    }

    @MainActor
    func testUserGroupDisplayUsesTheAccountsFromItsOwnSnapshot() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var card = try XCTUnwrap(model.allAccounts.first { $0.kind == .creditCard && $0.currency == "EUR" })
        let bankIndex = try XCTUnwrap(model.groups.firstIndex { $0.accounts.contains { $0.id == card.id } })
        let cardIndex = try XCTUnwrap(model.groups[bankIndex].accounts.firstIndex { $0.id == card.id })
        card.connector = .amazonVisa
        card.archivedUnix = nil
        card.includeInTotal = true
        card.inTotal = true
        card.balanceCents = -70_000
        card.creditLimitCents = 500_000
        card.availableCreditCents = 425_000

        // Two separate reads straddle a fictional bank update.
        model.groups[bankIndex].accounts[cardIndex] = card
        model.accountsByID[card.id] = card
        var latest = card
        latest.balanceCents = -80_000
        latest.availableCreditCents = 410_000
        var group = try XCTUnwrap(model.userGroups.first)
        group.depth = 0
        group.includeInTotal = true
        group.inTotal = true
        group.accounts = [latest]
        group.balanceCents = -80_000
        group.balances = [CurrencyAmount(currency: "EUR", cents: -80_000)]
        model.sidebarSelection = .userGroup(group.uuid)
        await model.selectionLoadTask?.value
        model.userGroups = [group]
        // Keep the older global account read even after the selection has loaded.
        model.groups[bankIndex].accounts[cardIndex] = card
        model.accountsByID[card.id] = card
        XCTAssertEqual(model.displayUserGroupBalances(group, enabled: []).first?.cents, -80_000)
        XCTAssertEqual(model.displayUserGroupBalances(group, enabled: [card.id]).first?.cents, -90_000)
        XCTAssertEqual(model.displayHeaderBalance(showUsedCredit: [])?.cents, -80_000)
        XCTAssertEqual(model.displayHeaderBalance(showUsedCredit: [card.id])?.cents, -90_000)
    }

    @MainActor
    func testHistoryAdjustmentUsesOnlyMatchingPublishedAccountData() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var card = try XCTUnwrap(model.allAccounts.first { $0.kind == .creditCard && $0.currency == "EUR" })
        model.sidebarSelection = .account(card.id)
        await model.selectionLoadTask?.value
        let group = try XCTUnwrap(model.groups.firstIndex { $0.accounts.contains { $0.id == card.id } })
        let index = try XCTUnwrap(model.groups[group].accounts.firstIndex { $0.id == card.id })
        let today = DateText.iso(Date())
        let yesterday = DateText.iso(try XCTUnwrap(Calendar.current.date(byAdding: .day, value: -1, to: Date())))
        card.connector = .amazonVisa
        card.balanceCents = -70_000
        card.creditLimitCents = 500_000
        card.availableCreditCents = 425_000
        card.balanceDate = today
        card.balanceDerived = false
        model.groups[group].accounts[index] = card
        model.accountsByID[card.id] = card

        let points = [DailyBalance(date: yesterday, balanceCents: -60_000),
                      DailyBalance(date: today, balanceCents: -70_000)]
        func core(_ points: [DailyBalance], _ active: [Int64], _ booked: Int64 = -70_000,
                  _ used: Int64 = 75_000, contribution: Int64? = nil) -> BalanceHistoryWithVisa {
            BalanceHistoryWithVisa(points: points, activeAccountIds: active, contributions: [
                VisaHistoryContribution(accountId: card.id, bookedCents: booked,
                                        contributionCents: contribution ?? booked, usedCents: used)
            ])
        }

        let original = model.historyRequest
        let originalCredit = model.historyCreditContext(for: original.ids)
        model.publishHistory(core(points, [card.id]), accounts: original.ids, from: nil, to: nil, credit: originalCredit)
        XCTAssertEqual(model.displayHistory(showUsedCredit: [card.id]).map(\.balanceCents), [-60_000, -75_000])
        XCTAssertEqual(model.displayHistory(showUsedCredit: []).map(\.balanceCents), [-60_000, -70_000])
        XCTAssertEqual(model.history.map(\.balanceCents), [-60_000, -70_000])

        // Accounts reload first; the retained history still has the old booked contribution.
        card.balanceCents = -80_000
        card.availableCreditCents = 415_000
        model.groups[group].accounts[index] = card
        model.accountsByID[card.id] = card
        XCTAssertEqual(model.displayHistory(showUsedCredit: [card.id]).last?.balanceCents, -70_000)

        // Even a delayed reply for the old request must not be used with the newer accounts.
        model.publishHistory(core(points, [card.id]), accounts: original.ids, from: nil, to: nil, credit: originalCredit)
        XCTAssertEqual(model.displayHistory(showUsedCredit: [card.id]).last?.balanceCents, -70_000)
        let updated = model.historyRequest
        let updatedCredit = model.historyCreditContext(for: updated.ids)
        let newPoints = [points[0], DailyBalance(date: today, balanceCents: -80_000)]
        model.publishHistory(core(newPoints, [card.id], -80_000, 85_000), accounts: updated.ids, from: nil, to: nil, credit: updatedCredit)
        XCTAssertEqual(model.displayHistory(showUsedCredit: [card.id]).last?.balanceCents, -85_000)

        typealias Snapshot = UsedCreditDisplay.HistorySnapshot
        var checking = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking && $0.currency == "EUR" })
        checking.archivedUnix = nil
        checking.balanceCents = 200_000
        let groupIDs = [card.id, checking.id]
        let captured = Snapshot(ids: groupIDs, currency: "EUR", date: today, accounts: [card, checking])
        let groupPoints = [DailyBalance(date: today, balanceCents: 120_000)]
        let active = [card.id, checking.id]
        let groupCore = core(groupPoints, active, -80_000, 85_000)
        XCTAssertEqual(captured.display(groupPoints, current: captured, enabled: [card.id], core: groupCore).last?.balanceCents, 115_000)
        // The offline account's listed balance includes a future debit, but the Core point
        // does not. The card's contribution is still correct and must be projected.
        let futurePoints = [DailyBalance(date: today, balanceCents: 130_000)]
        let futureCore = core(futurePoints, active, -80_000, 85_000)
        XCTAssertEqual(captured.display(futurePoints, current: captured, enabled: [card.id], core: futureCore).last?.balanceCents, 125_000)
        let staleCore = core(groupPoints, active, -70_000, 75_000)
        XCTAssertEqual(captured.display(groupPoints, current: captured, enabled: [card.id], core: staleCore).last?.balanceCents, 120_000)
        let actualCore = core(groupPoints, active, -80_000, 85_000, contribution: -82_000)
        XCTAssertEqual(captured.display(groupPoints, current: captured, enabled: [card.id], core: actualCore).last?.balanceCents, 117_000)
        checking.balanceCents += 10_000
        let changedTotal = Snapshot(ids: groupIDs, currency: "EUR", date: today, accounts: [card, checking])
        XCTAssertEqual(captured.display(groupPoints, current: changedTotal, enabled: [card.id], core: groupCore).last?.balanceCents, 115_000)
        let incomplete = Snapshot(ids: groupIDs, currency: "EUR", date: today, accounts: [card])
        XCTAssertEqual(incomplete.display(groupPoints, current: incomplete, enabled: [card.id], core: groupCore).last?.balanceCents, 120_000)
        let changedMembership = core(groupPoints, [card.id], -80_000, 85_000)
        XCTAssertEqual(captured.display(groupPoints, current: captured, enabled: [card.id], core: changedMembership).last?.balanceCents, 120_000)

        // Archived accounts contribute to past points, never today's aggregate.
        checking.balanceCents = 200_000
        var archived = card
        archived.id = -999
        archived.archivedUnix = 1
        archived.balanceCents = -10_000
        let archiveIDs = [card.id, checking.id, archived.id]
        let archiveAccounts = [card, checking, archived]
        let withArchive = Snapshot(ids: archiveIDs, currency: "EUR", date: today, accounts: archiveAccounts)
        let archivePoints = [DailyBalance(date: yesterday, balanceCents: 130_000), groupPoints[0]]
        let archiveCore = core(archivePoints, active, -80_000, 85_000)
        XCTAssertEqual(withArchive.display(archivePoints, current: withArchive, enabled: [card.id], core: archiveCore).map(\.balanceCents),
                       [130_000, 115_000])
        XCTAssertEqual(withArchive.display(archivePoints, current: withArchive, enabled: [], core: archiveCore).map(\.balanceCents),
                       [130_000, 120_000])
        let missingArchive = Snapshot(ids: archiveIDs, currency: "EUR", date: today, accounts: [card, checking])
        XCTAssertEqual(missingArchive.display(groupPoints, current: missingArchive, enabled: [card.id], core: groupCore).last?.balanceCents, 120_000)
        let duplicateArchive = Snapshot(ids: archiveIDs, currency: "EUR", date: today, accounts: archiveAccounts + [archived])
        XCTAssertEqual(duplicateArchive.display(groupPoints, current: duplicateArchive, enabled: [card.id], core: groupCore).last?.balanceCents, 120_000)
        let archivedOnly = Snapshot(ids: [archived.id], currency: "EUR", date: today, accounts: [archived])
        let raw = [DailyBalance(date: today, balanceCents: -10_000)]
        let rawCore = BalanceHistoryWithVisa(points: raw, activeAccountIds: [], contributions: [])
        XCTAssertEqual(archivedOnly.display(raw, current: archivedOnly, enabled: [archived.id], core: rawCore).last?.balanceCents, -10_000)

        // Changing archive state or membership invalidates the old projection.
        checking.balanceCents = 0
        let zeroActive = Snapshot(ids: groupIDs, currency: "EUR", date: today, accounts: [card, checking])
        checking.archivedUnix = 1
        let zeroArchived = Snapshot(ids: groupIDs, currency: "EUR", date: today, accounts: [card, checking])
        let zeroCore = core(newPoints, [card.id], -80_000, 85_000)
        XCTAssertEqual(zeroActive.display(newPoints, current: zeroArchived, enabled: [card.id], core: zeroCore).last?.balanceCents, -80_000)
        XCTAssertEqual(zeroArchived.display(newPoints, current: zeroArchived, enabled: [card.id], core: zeroCore).last?.balanceCents, -85_000)
        checking.archivedUnix = nil

        checking.balanceCents = 200_000
        let sum = Snapshot(ids: groupIDs, currency: "EUR", date: today, accounts: [card, checking])
        let changed = Snapshot(ids: [card.id], currency: "EUR", date: today, accounts: [card])
        XCTAssertEqual(sum.display(groupPoints, current: changed, enabled: [card.id], core: groupCore).last?.balanceCents, 120_000)
        card.balanceDate = yesterday
        let stale = Snapshot(ids: groupIDs, currency: "EUR", date: today, accounts: [card, checking])
        let noIssuer = BalanceHistoryWithVisa(points: groupPoints, activeAccountIds: active, contributions: [])
        XCTAssertEqual(stale.display(groupPoints, current: stale, enabled: [card.id], core: noIssuer).last?.balanceCents, 120_000)
        // An additive listed balance can include tomorrow's Visa debit. Core supplies
        // the booked day contribution separately, so only that amount is replaced.
        card.balanceDate = DateText.iso(try XCTUnwrap(Calendar.current.date(byAdding: .day, value: 1, to: Date())))
        card.balanceDerived = true
        let derived = Snapshot(ids: groupIDs, currency: "EUR", date: today, accounts: [card, checking])
        let derivedCore = core(futurePoints, active, -80_000, 85_000, contribution: -70_000)
        XCTAssertEqual(derived.display(futurePoints, current: derived, enabled: [card.id], core: derivedCore).last?.balanceCents, 115_000)
        XCTAssertEqual(derived.display(futurePoints, current: derived, enabled: [], core: derivedCore).last?.balanceCents, 130_000)
        XCTAssertEqual(derived.display(groupPoints, current: derived, enabled: [card.id], core: noIssuer).last?.balanceCents, 120_000)

        // Core can confirm one card and omit another whose local observation is stale.
        var staleCard = card
        staleCard.id = -1000
        let mixedIDs = [card.id, staleCard.id]
        let mixed = Snapshot(ids: mixedIDs, currency: "EUR", date: today, accounts: [card, staleCard])
        let mixedPoints = [DailyBalance(date: today, balanceCents: -150_000)]
        let mixedCore = core(mixedPoints, mixedIDs, -80_000, 85_000, contribution: -70_000)
        XCTAssertEqual(mixed.display(mixedPoints, current: mixed, enabled: [card.id], core: mixedCore).last?.balanceCents,
                       -165_000)
        let both = BalanceHistoryWithVisa(points: mixedPoints, activeAccountIds: mixedIDs,
            contributions: mixedCore.contributions + [
                VisaHistoryContribution(accountId: staleCard.id, bookedCents: -80_000,
                                        contributionCents: -80_000, usedCents: 85_000)
            ])
        let selected = UsedCreditDisplay.ids(String(staleCard.id))
        XCTAssertEqual(mixed.display(mixedPoints, current: mixed, enabled: selected, core: both).last?.balanceCents, -155_000)
        XCTAssertEqual(UsedCreditDisplay.adjust(-160_000, accounts: [card, staleCard], enabled: selected), -165_000)
        XCTAssertEqual(card.sidebarBalanceCents(showUsedCredit: selected), -80_000)
        XCTAssertEqual(staleCard.sidebarBalanceCents(showUsedCredit: selected), 85_000)
        var refreshed = card
        refreshed.balanceCents -= 1_000
        refreshed.availableCreditCents = 410_000
        let updatedMixed = Snapshot(ids: mixedIDs, currency: "EUR", date: today, accounts: [refreshed, staleCard])
        XCTAssertTrue(mixed.matchesSelection(updatedMixed))
        XCTAssertEqual(mixed.display(mixedPoints, current: updatedMixed, enabled: Set(mixedIDs), core: both).last?.balanceCents, -155_000)
        XCTAssertEqual(mixed.display(mixedPoints, current: updatedMixed, enabled: selected, core: both).last?.balanceCents, -155_000)
        XCTAssertEqual(mixed.display(mixedPoints, current: updatedMixed, enabled: [card.id], core: both), mixedPoints)
        XCTAssertEqual(updatedMixed.display(mixedPoints, current: updatedMixed, enabled: selected, core: both).last?.balanceCents, -155_000)
        let duplicate = BalanceHistoryWithVisa(points: mixedPoints, activeAccountIds: mixedIDs,
                                               contributions: mixedCore.contributions + mixedCore.contributions)
        XCTAssertEqual(mixed.display(mixedPoints, current: mixed, enabled: [card.id], core: duplicate).last?.balanceCents,
                       -150_000)
    }

    @MainActor
    func testHistoryAdjustmentIncludesSelectedAdvanziaCards() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var visa = try XCTUnwrap(model.allAccounts.first { $0.kind == .creditCard && $0.currency == "EUR" })
        visa.id = 101
        visa.connector = .amazonVisa
        visa.balanceCents = -70_000
        visa.creditLimitCents = 500_000
        visa.availableCreditCents = 425_000
        let today = DateText.iso(Date())
        let yesterday = DateText.iso(try XCTUnwrap(Calendar.current.date(byAdding: .day, value: -1, to: Date())))
        visa.balanceDate = today
        visa.balanceDerived = false
        visa.archivedUnix = nil

        var advanzia = visa
        advanzia.id = 202
        advanzia.connector = .advanzia
        advanzia.balanceCents = -40_000
        advanzia.availableCreditCents = 440_000

        typealias Snapshot = UsedCreditDisplay.HistorySnapshot
        let advanziaIDs = [advanzia.id]
        let advanziaSnapshot = Snapshot(ids: advanziaIDs, currency: "EUR", date: today, accounts: [advanzia])
        let advanziaPoints = [DailyBalance(date: today, balanceCents: -40_000)]
        let noVisaCore = BalanceHistoryWithVisa(points: advanziaPoints, activeAccountIds: advanziaIDs, contributions: [])
        XCTAssertEqual(advanziaSnapshot.display(advanziaPoints, current: advanziaSnapshot,
                                                enabled: [advanzia.id], core: noVisaCore).last?.balanceCents,
                       -60_000)
        XCTAssertEqual(advanziaSnapshot.display(advanziaPoints, current: advanziaSnapshot,
                                                enabled: [], core: noVisaCore).last?.balanceCents,
                       -40_000)
        // A stale Advanzia balance date must not adjust the point.
        var stale = advanzia
        stale.balanceDate = yesterday
        let staleSnapshot = Snapshot(ids: advanziaIDs, currency: "EUR", date: today, accounts: [stale])
        XCTAssertEqual(staleSnapshot.display(advanziaPoints, current: staleSnapshot,
                                             enabled: [advanzia.id], core: noVisaCore).last?.balanceCents,
                       -40_000)
        // A changed current snapshot invalidates the captured projection.
        XCTAssertEqual(advanziaSnapshot.display(advanziaPoints, current: staleSnapshot,
                                                enabled: [advanzia.id], core: noVisaCore).last?.balanceCents,
                       -40_000)

        var refreshed = advanzia
        refreshed.availableCreditCents = 430_000
        let changedAvailability = Snapshot(ids: advanziaIDs, currency: "EUR", date: today, accounts: [refreshed])
        XCTAssertEqual(advanziaSnapshot.display(advanziaPoints, current: changedAvailability,
                                                enabled: [advanzia.id], core: noVisaCore), advanziaPoints)
        refreshed = advanzia
        refreshed.balanceCents = -41_000
        let changedBalance = Snapshot(ids: advanziaIDs, currency: "EUR", date: today, accounts: [refreshed])
        XCTAssertEqual(advanziaSnapshot.display(advanziaPoints, current: changedBalance,
                                                enabled: [advanzia.id], core: noVisaCore), advanziaPoints)

        // Mixed selection: Core confirms Visa, Swift supplies Advanzia.
        let mixedIDs = [visa.id, advanzia.id]
        let mixedSnapshot = Snapshot(ids: mixedIDs, currency: "EUR", date: today, accounts: [visa, advanzia])
        let mixedPoints = [DailyBalance(date: today, balanceCents: -110_000)]
        let mixedCore = BalanceHistoryWithVisa(points: mixedPoints, activeAccountIds: mixedIDs, contributions: [
            VisaHistoryContribution(accountId: visa.id, bookedCents: -70_000,
                                    contributionCents: -70_000, usedCents: 75_000)
        ])
        // A Visa refresh must not suppress the unchanged Advanzia adjustment.
        var refreshedVisa = visa
        refreshedVisa.availableCreditCents = 420_000
        let updatedVisa = Snapshot(ids: mixedIDs, currency: "EUR", date: today, accounts: [refreshedVisa, advanzia])
        XCTAssertEqual(mixedSnapshot.display(mixedPoints, current: updatedVisa,
                                             enabled: [visa.id, advanzia.id], core: mixedCore).last?.balanceCents,
                       -130_000)
        XCTAssertEqual(mixedSnapshot.display(mixedPoints, current: updatedVisa,
                                             enabled: [visa.id], core: mixedCore), mixedPoints)
        let updatedMixed = Snapshot(ids: mixedIDs, currency: "EUR", date: today, accounts: [visa, refreshed])
        XCTAssertEqual(mixedSnapshot.display(mixedPoints, current: updatedMixed,
                                             enabled: [visa.id, advanzia.id], core: mixedCore).last?.balanceCents,
                       -115_000)
        XCTAssertEqual(mixedSnapshot.display(mixedPoints, current: mixedSnapshot,
                                             enabled: [visa.id, advanzia.id], core: mixedCore).last?.balanceCents,
                       -135_000)
        XCTAssertEqual(mixedSnapshot.display(mixedPoints, current: mixedSnapshot,
                                             enabled: [visa.id], core: mixedCore).last?.balanceCents,
                       -115_000)
        XCTAssertEqual(mixedSnapshot.display(mixedPoints, current: mixedSnapshot,
                                             enabled: [advanzia.id], core: mixedCore).last?.balanceCents,
                       -130_000)
    }

    func testUsedCreditRequiresAnIssuerAmountAndLimit() {
        XCTAssertEqual(CardAvailability(available: 480_000, limit: 500_000, balance: -15_000)?.used, 20_000)
        XCTAssertEqual(CardAvailability(available: 0, limit: 500_000, balance: -500_000)?.used, 500_000)
        XCTAssertEqual(CardAvailability(available: -500, limit: 500_000, balance: -500_000)?.used, 500_500)
        XCTAssertNil(CardAvailability(available: nil, limit: 500_000, balance: -15_000)?.used)
        XCTAssertNil(CardAvailability(available: 100, limit: nil, balance: -15_000)?.used)
        XCTAssertNil(CardAvailability(available: Int64.min, limit: 1, balance: 0)?.used)
    }

}
