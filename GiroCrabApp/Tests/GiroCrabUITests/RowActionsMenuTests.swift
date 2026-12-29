import SwiftUI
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

    #if os(macOS)
    /// Rows that only pass under the pointer while scrolling must not build the menu; a selected row has
    /// it at once (keyboard, VoiceOver).
    func testHoveredRowGetsTheMenuOnlyWhenThePointerRests() async throws {
        let hovered = try host(isSelected: false)
        XCTAssertFalse(hasMenu(hovered), "only the dots at first")
        for _ in 0..<200 where !hasMenu(hovered) { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(hasMenu(hovered))

        XCTAssertTrue(hasMenu(try host(isSelected: true)))
    }

    private func host(isSelected: Bool) throws -> NSWindow {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 100, height: 40), styleMask: .borderless,
                              backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0
        window.contentView = NSHostingView(rootView: BookingActions(
            booking: try XCTUnwrap(model.bookings.first), isSelected: isSelected, isHovered: .constant(!isSelected),
            tint: .gray).environment(model))
        window.orderFront(nil)
        window.layoutIfNeeded()
        addTeardownBlock { @MainActor in window.orderOut(nil) }
        return window
    }

    /// A control brings AppKit views of its own (focus ring, key view); the drawn dots bring none.
    private func hasMenu(_ window: NSWindow) -> Bool { window.contentView?.subviews.isEmpty == false }
    #endif
}
