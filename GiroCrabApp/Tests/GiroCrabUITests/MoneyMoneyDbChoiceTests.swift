import XCTest
import GiroCrabCore
@testable import GiroCrabUI

#if os(macOS)
/// The database import's account step: an account whose IBAN fits several accounts waits
/// for the user's choice instead of becoming a new account (#1993).
final class MoneyMoneyDbChoiceTests: XCTestCase {
    private typealias Choice = MoneyMoneyDatabaseImportView.Choice

    private func account(existing: Int64?, needsChoice: Bool, reused: Int64? = nil) -> MoneyMoneyDbAccount {
        MoneyMoneyDbAccount(mmId: 1, name: "Wallet", iban: "DE89370400440532013000", accountNumber: "", currency: "EUR",
                            bankCode: "", bankName: "", owner: "", groupName: "", mmBankId: nil, isPortfolio: false,
                            suggestedKind: .checking, existingAccountId: existing, existingAccountName: nil,
                            targetNeedsChoice: needsChoice, bookingCount: 4, pendingCount: 0, holdingCount: 0,
                            notesCount: 0, firstDate: nil, lastDate: nil, statementCount: 0, computedBalanceCents: 0,
                            balanceSource: "", closed: false, reusedAccountId: reused)
    }

    func testSuggestionTakesTheTargetOrWaitsForAChoice() {
        XCTAssertEqual(Choice.suggested(account(existing: 7, needsChoice: false)),
                       Choice(selected: true, kind: .checking, target: 7))
        let open = Choice.suggested(account(existing: nil, needsChoice: true))
        XCTAssertTrue(open.undecided)
        XCTAssertNil(open.target)
    }

    func testAnUndecidedAccountBlocksTheStepUntilChosenOrLeftOut() {
        let ready = Choice(selected: true, kind: .checking, target: 7)
        var open = Choice.suggested(account(existing: nil, needsChoice: true))
        XCTAssertFalse(Choice.ready([ready, open]))
        open.selected = false
        XCTAssertTrue(Choice.ready([ready, open]), "left out of the import")
        open.selected = true
        open.undecided = false // "Neues Konto" chosen
        XCTAssertTrue(Choice.ready([ready, open]))
        XCTAssertFalse(Choice.ready([Choice]()))
    }

    func testNewAccountChoiceStaysVisibleWhileAnExistingTargetIsRequired() {
        let source = account(existing: 7, needsChoice: false, reused: 7)
        var choice = Choice.suggested(source)
        XCTAssertEqual(choice.pickerTarget, .undecided)
        choice.select(.new, for: source)
        XCTAssertEqual(choice.pickerTarget, .new)
        XCTAssertFalse(Choice.ready([choice]))
        choice.select(.account(7), for: source)
        XCTAssertEqual(choice.pickerTarget, .account(7))
        XCTAssertTrue(Choice.ready([choice]))
    }

    func testReusedTargetPickerKeepsPersonalNamesClosedInPrivacyMode() {
        let source = account(existing: 7, needsChoice: false, reused: 7)
        let choice = Choice.suggested(source)
        XCTAssertEqual(choice.pickerTarget, .undecided)
        XCTAssertFalse(MoneyMoneyDatabaseImportView.allowsTargetSelection(redaction: .personal))
        XCTAssertTrue(MoneyMoneyDatabaseImportView.allowsTargetSelection(redaction: .amounts))
        XCTAssertTrue(MoneyMoneyDatabaseImportView.allowsTargetSelection(redaction: []))
    }

    func testNewAccountChoiceCanContinueWithoutAPreviousTarget() {
        let source = account(existing: nil, needsChoice: true)
        var choice = Choice.suggested(source)
        choice.select(.new, for: source)
        XCTAssertEqual(choice.pickerTarget, .new)
        XCTAssertTrue(Choice.ready([choice]))
    }

    func testAReloadedPreviewMovesOnlyTargetsNobodyPicked() {
        var auto = Choice.suggested(account(existing: nil, needsChoice: false))
        auto.kind = .savings
        let now = auto.refreshed(by: account(existing: nil, needsChoice: true))
        XCTAssertTrue(now.undecided)
        XCTAssertEqual(now.kind, .savings)
        var picked = auto
        picked.picked = true
        XCTAssertEqual(picked.refreshed(by: account(existing: nil, needsChoice: true)), picked)
    }

    func testThePickerOffersOnlyAccountsInTheSourcesCurrencyOrWithoutOne() {
        XCTAssertTrue(MoneyMoneyDatabaseImportView.currencyFits(" eur ", source: "EUR"))
        XCTAssertTrue(MoneyMoneyDatabaseImportView.currencyFits("", source: "USD"))
        XCTAssertFalse(MoneyMoneyDatabaseImportView.currencyFits("USD", source: "EUR"))
    }

    func testAGermanBankCodeIsMatchedOnlyAgainstGermanBanks() {
        func bank(_ country: String) -> Psd2Bank {
            Psd2Bank(name: "BAWAG", country: country, aspsp: "BAWAG", connector: nil, live: true, tested: "")
        }
        let live = [bank("AT"), bank("DE")]
        let countries = { (code: String) in
            MoneyMoneyDatabaseImportView.psd2Candidates(live, bankCode: code).map(\.country)
        }
        XCTAssertEqual(countries("201 306 00"), ["DE"])
        XCTAssertEqual(countries("14000"), ["AT", "DE"])
        XCTAssertEqual(countries(""), ["AT", "DE"])
    }
}
#endif
