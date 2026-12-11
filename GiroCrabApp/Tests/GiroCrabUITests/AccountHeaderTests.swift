import XCTest
import GiroCrabCore
@testable import GiroCrabUI

@MainActor
final class AccountHeaderTests: XCTestCase {
    func testHolderLineShowsTrimmedOwnerAndHidesEmpty() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var account = try XCTUnwrap(model.allAccounts.first)
        account.owner = "  Mia Beispiel \n"
        XCTAssertEqual(accountHolderLine(account), "Mia Beispiel")
        account.owner = "   "
        XCTAssertNil(accountHolderLine(account))
        account.owner = ""
        XCTAssertNil(accountHolderLine(account))
    }

    #if os(macOS)
    func testAccountCopyMenuRequiresAnUnlockedAndUnredactedAccount() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let account = try XCTUnwrap(model.allAccounts.first)
        XCTAssertEqual(BookingHeaderCopyAccess.accountForMenu(account, unlocked: true, redaction: [])?.id, account.id)
        XCTAssertNil(BookingHeaderCopyAccess.accountForMenu(nil, unlocked: true, redaction: []))
        XCTAssertNil(BookingHeaderCopyAccess.accountForMenu(account, unlocked: false, redaction: []))
        XCTAssertNil(BookingHeaderCopyAccess.accountForMenu(account, unlocked: true, redaction: .personal))
        XCTAssertNil(BookingHeaderCopyAccess.accountForMenu(account, unlocked: true, redaction: .amounts))
        XCTAssertNil(BookingHeaderCopyAccess.accountForMenu(account, unlocked: true, redaction: .labels))
    }
    #endif
}
