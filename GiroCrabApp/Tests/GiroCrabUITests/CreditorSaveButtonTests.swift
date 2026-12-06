import Testing
@testable import GiroCrabUI

struct CreditorSaveButtonTests {
    private let saved = "DE98ZZZ09999999999"

    @Test func disabledWhileSavedIDIsNotLoadedYet() {
        // Startwert "" gegen eine noch vom letzten Konto stehende ID: darf nicht aktiv sein.
        #expect(!DirectDebitsView.canSaveCreditor(text: "", saved: saved, loaded: false))
    }

    @Test func disabledWhenTextEqualsSavedID() {
        #expect(!DirectDebitsView.canSaveCreditor(text: saved, saved: saved, loaded: true))
        #expect(!DirectDebitsView.canSaveCreditor(text: " \(saved) ", saved: saved, loaded: true))
    }

    @Test func enabledOnceUserChangesText() {
        #expect(DirectDebitsView.canSaveCreditor(text: "DE98ZZZ00000000001", saved: saved, loaded: true))
        #expect(DirectDebitsView.canSaveCreditor(text: "", saved: saved, loaded: true))
    }

    @Test func disabledWithoutSavedIDAndEmptyField() {
        #expect(!DirectDebitsView.canSaveCreditor(text: "", saved: "", loaded: true))
    }
}
