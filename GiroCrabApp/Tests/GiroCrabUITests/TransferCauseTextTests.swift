import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// #2211: den Grund einer Umbuchung nennt der Kern. Die Oberfläche übersetzt ihn nur noch — vorher
/// leitete sie ihn aus eigener IBAN, Kategorie und Buchungstext ab und erklärte dieselbe Buchung
/// damit anders als Android und Windows.
final class TransferCauseTextTests: XCTestCase {
    /// Alle Gründe des Kerns (`girocrab_core::TransferReason`).
    private let causes: [TransferReason] = [
        .neutralCategory, .ownAccount, .cardSettlement, .paymentServicePair, .loanOutsideView, .textHint,
    ]

    func testEveryCauseGetsItsOwnSentence() {
        let sentences = causes.map { transferCauseText($0, ownAccountName: nil) }
        XCTAssertFalse(sentences.contains { $0.isEmpty }, "kein Grund bleibt ohne Satz")
        XCTAssertEqual(
            Set(sentences).count, causes.count,
            "jeder Grund hat einen eigenen Satz — sonst wären zwei Mechanismen nicht zu unterscheiden",
        )
    }

    /// Der Grund `OwnAccount` nennt das Konto, wenn die App es kennt; ohne Namen bleibt der
    /// allgemeine Satz stehen (die Gegenkonto-IBAN könnte zu einem ausgeblendeten Konto gehören).
    func testTheOwnAccountSentenceNamesTheAccount() {
        XCTAssertEqual(
            transferCauseText(.ownAccount, ownAccountName: "Girokonto"),
            "Gegenkonto „Girokonto“ gehört zu Ihren eigenen Konten.",
        )
        XCTAssertEqual(
            transferCauseText(.ownAccount, ownAccountName: "   "),
            "Umbuchung erkannt: Die Gegenkonto-IBAN gehört zu einem eigenen Konto.",
        )
        XCTAssertEqual(
            transferCauseText(.ownAccount, ownAccountName: nil),
            "Umbuchung erkannt: Die Gegenkonto-IBAN gehört zu einem eigenen Konto.",
        )
    }

    /// Kartenabrechnung, Zahlungsdienst und ausgeblendetes Darlehen kannte die App vorher nicht: sie
    /// standen im Text-Fallback. Sie dürfen deshalb nicht denselben Satz wie der Text-Hinweis tragen.
    func testTheNewCausesDoNotFallBackToTheTextHint() {
        let fromText = transferCauseText(.textHint, ownAccountName: nil)
        for cause in [TransferReason.cardSettlement, .paymentServicePair, .loanOutsideView] {
            XCTAssertNotEqual(transferCauseText(cause, ownAccountName: nil), fromText, "\(cause)")
        }
    }
}
