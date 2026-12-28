import XCTest
@testable import GiroCrabUI

/// A secret (vault key, local-API token, suggested backup password) may reach
/// the clipboard only while it may also be shown: not in privacy mode, not with
/// the vault locked (.coderabbit.yaml: GiroCrabApp privacy rule).
@MainActor
final class SecretClipboardTests: XCTestCase {
    func testCopiesOnlyWhenShownAndUnlocked() {
        var copied: [String] = []
        let sink: (String) -> Void = { copied.append($0) }

        XCTAssertTrue(
            SecretClipboard.copy("s", privacyEnabled: false, isUnlocked: true, using: sink),
            "a visible secret in an unlocked vault is copied")
        XCTAssertFalse(
            SecretClipboard.copy("s", privacyEnabled: true, isUnlocked: true, using: sink),
            "privacy mode blocks the copy")
        XCTAssertFalse(
            SecretClipboard.copy("s", privacyEnabled: false, isUnlocked: false, using: sink),
            "a locked vault blocks the copy")
        XCTAssertFalse(
            SecretClipboard.copy("s", privacyEnabled: true, isUnlocked: false, using: sink),
            "both together block the copy")

        XCTAssertEqual(copied, ["s"], "the secret reached the clipboard exactly once")
    }

    func testActionsBlockedTruthTable() {
        XCTAssertFalse(SecretClipboard.actionsBlocked(privacyEnabled: false, isUnlocked: true))
        XCTAssertTrue(SecretClipboard.actionsBlocked(privacyEnabled: true, isUnlocked: true))
        XCTAssertTrue(SecretClipboard.actionsBlocked(privacyEnabled: false, isUnlocked: false))
        XCTAssertTrue(SecretClipboard.actionsBlocked(privacyEnabled: true, isUnlocked: false))
    }
}
