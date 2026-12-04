// test: serial-defaults (shares UserDefaults.standard across xctest processes)
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// "•••" in a Mac booking row and the Buchung menu (Golden Gate, #1866): when "IBAN kopieren" and
/// "Umsatz aufteilen …" are available.
@MainActor
final class RowActionsMenuTests: XCTestCase {
    private var model: AppModel!
    private var previousPrivacy: Any?

    override func setUp() async throws {
        previousPrivacy = AppDefaults.store.object(forKey: PrivacyMode.enabledKey)
        AppDefaults.store.removeObject(forKey: PrivacyMode.enabledKey)
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws {
        if let previousPrivacy {
            AppDefaults.store.set(previousPrivacy, forKey: PrivacyMode.enabledKey)
        } else {
            AppDefaults.store.removeObject(forKey: PrivacyMode.enabledKey)
        }
        model = nil
    }

    private func booking(iban: String) throws -> Booking {
        var b = try XCTUnwrap(model.bookings.first)
        b.counterpartyIban = iban
        return b
    }

    func testCopiesTheCounterpartyIBANWithoutSpaces() throws {
        XCTAssertEqual(model.counterpartyIBANToCopy(for: try booking(iban: "DE89 3704 0044 0532 0130 00")),
                       "DE89370400440532013000")
    }

    func testNothingToCopyWithoutIBANOrBooking() throws {
        XCTAssertNil(model.counterpartyIBANToCopy(for: try booking(iban: "")))
        XCTAssertNil(model.counterpartyIBANToCopy(for: try booking(iban: "  ")))
        XCTAssertNil(model.counterpartyIBANToCopy(for: nil), "no selection: the menu command is off")
    }

    func testPrivacyModeKeepsTheIBANOffThePasteboard() throws {
        let b = try booking(iban: "DE89370400440532013000")
        AppDefaults.store.set(true, forKey: PrivacyMode.enabledKey)
        XCTAssertNil(model.counterpartyIBANToCopy(for: b))
    }

    func testPendingBookingCannotBeSplit() throws {
        var b = try XCTUnwrap(model.bookings.first { !$0.isPending })
        XCTAssertNil(model.splitBlockReason(for: b))
        b.isPending = true
        XCTAssertNotNil(model.splitBlockReason(for: b), "„Umsatz aufteilen …“ is off")
    }
}
