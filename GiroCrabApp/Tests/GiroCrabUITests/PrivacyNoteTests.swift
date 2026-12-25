import Foundation
import XCTest
@testable import GiroCrabUI

/// Settings › Sicherheit › Datenschutz must not promise that PINs are never kept:
/// the PIN prompt offers to store them in the vault.
@MainActor
final class PrivacyNoteTests: XCTestCase {
    private let toggle = "PIN im Tresor speichern"

    func testNoteNamesTheStoredPin() {
        let note = SecuritySettings.privacyNote
        XCTAssertTrue(note.contains("„\(toggle)“"), note)
        XCTAssertFalse(note.contains("PINs und TANs liegen nur für einen Abruf"), note)
    }

    /// The English note quotes the switch the way the English app labels it.
    func testEnglishNoteNamesTheSameSwitch() throws {
        let package = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
        let data = try Data(contentsOf: package.appendingPathComponent("Xcode/App/Localizable.xcstrings"))
        let catalog = try JSONDecoder().decode(Catalog.self, from: data)
        let label = try XCTUnwrap(catalog.strings[toggle]?.english)
        let note = try XCTUnwrap(catalog.strings[SecuritySettings.privacyNote]?.english)
        XCTAssertTrue(note.contains("“\(label)”"), note)
    }

    private struct Catalog: Decodable {
        struct Entry: Decodable {
            struct Localization: Decodable {
                struct Unit: Decodable { let value: String }
                let stringUnit: Unit?
            }
            let localizations: [String: Localization]?
            var english: String? { localizations?["en"]?.stringUnit?.value }
        }
        let strings: [String: Entry]
    }
}
