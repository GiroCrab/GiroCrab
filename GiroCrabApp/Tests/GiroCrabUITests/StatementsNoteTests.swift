import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// #2413: banks fetched from their online banking (Opel Direktbank, Ford Money, …) are no
/// FinTS logins, so the statements texts must not tell their users about FinTS.
@MainActor
final class StatementsNoteTests: XCTestCase {
    func testNoStatementsFromWebLoginDoesNotMentionFinTS() {
        let note = AppModel.statementsNote("Opel Direktbank", added: 0, hints: [], finTS: false)
        XCTAssertFalse(note.contains("FinTS"), note)
        XCTAssertTrue(note.contains("keine neuen Kontoauszüge"), note)
    }

    func testNoStatementsFromFinTSKeepsTheCaveat() {
        let note = AppModel.statementsNote("Musterbank", added: 0, hints: [], finTS: true)
        XCTAssertTrue(note.contains("per FinTS"), note)
    }

    /// #2280: what the core says about the account wins over the general caveat.
    func testCoreHintReplacesTheCaveat() {
        let hint = "Die Bank bietet für dieses Konto keine elektronischen Kontoauszüge per FinTS an."
        XCTAssertEqual(AppModel.statementsNote("Musterbank", added: 0, hints: [hint], finTS: true), "Musterbank: " + hint)
    }

    func testNewStatementsAreCounted() {
        XCTAssertEqual(AppModel.statementsNote("Ford Money", added: 5, hints: [], finTS: false), "Ford Money: 5 neue Kontoauszüge")
    }

    func testEmptyListNamesNoFinTSForWebLogins() {
        for connector in [ConnectorKind.opelDirektbank, .fordMoney, .hanseaticBank, .ffb, .finTsGeneric] {
            let hint = AccountDocumentsSheet.emptyHint(connector, canFetch: true)
            XCTAssertFalse(hint.contains("FinTS"), "\(connector): \(hint)")
            XCTAssertTrue(hint.contains("Kontoauszüge abrufen"), "\(connector): \(hint)")
        }
    }

    func testEmptyListExplainsPSD2() {
        XCTAssertTrue(AccountDocumentsSheet.emptyHint(.enableBanking, canFetch: false).contains("PSD2"))
        XCTAssertFalse(AccountDocumentsSheet.emptyHint(.americanExpress, canFetch: false).contains("PSD2"))
    }
}
