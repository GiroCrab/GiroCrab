import XCTest
@testable import GiroCrabUI
import GiroCrabCore

/// Logos of the bank connections in "Nach Bank": when a group shows one and when it keeps its symbol.
/// Which domain an institute has is tested in the core (`institutions.rs`).
@MainActor
final class InstitutionLogoTests: XCTestCase {
    func testDemoGroupsShowALogoOnlyWhereTheInstituteIsClear() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let groups = Dictionary(uniqueKeysWithValues: model.bankGroups.map { ($0.name, $0.logoDomain) })
        XCTAssertEqual(groups["PayPal"] ?? nil, "paypal.com")
        XCTAssertEqual(groups["Amazon"] ?? nil, "amazon.de")
        XCTAssertNil(groups["Musterbank"] ?? nil, "mixed institutes: the symbol stays")
        XCTAssertNil(groups["Ohne Bank"] ?? nil)
    }

    func testNothingIsLoadedWhileOnlineLogosAreOff() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertFalse(model.onlineLogos)
        let image = await model.institutionLogo(domain: "paypal.com")
        XCTAssertNil(image, "no request while off")
        XCTAssertNil(model.cachedInstitutionLogo(domain: "paypal.com"))
    }
}
