import XCTest
@testable import GiroCrabUI

/// Einstellungen › Darstellung › Kategorie in Buchungen anzeigen, together with the
/// per-account switch in the sidebar (GitHub #604).
final class CategoryChipVisibilityTests: XCTestCase {
    func testChipShowsWhenSwitchedOnAndAccountNotHidden() {
        XCTAssertTrue(ViewLayout.showsCategoryChip(enabled: true, hiddenAccounts: [], accountID: 1))
    }

    func testSettingOffHidesChipInEveryAccount() {
        XCTAssertFalse(ViewLayout.showsCategoryChip(enabled: false, hiddenAccounts: [], accountID: 1))
        XCTAssertFalse(ViewLayout.showsCategoryChip(enabled: false, hiddenAccounts: [2], accountID: 1))
    }

    func testAccountSwitchStillHidesOnlyItsAccount() {
        let hidden = ViewLayout.hiddenCategoryChipAccounts(raw: "2,5")
        XCTAssertFalse(ViewLayout.showsCategoryChip(enabled: true, hiddenAccounts: hidden, accountID: 2))
        XCTAssertTrue(ViewLayout.showsCategoryChip(enabled: true, hiddenAccounts: hidden, accountID: 3))
    }
}
