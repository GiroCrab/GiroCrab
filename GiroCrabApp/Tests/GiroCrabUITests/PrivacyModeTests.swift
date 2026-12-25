import SwiftUI
import XCTest
@testable import GiroCrabUI

/// Privacy mode (Ansicht › Privatmodus ⇧⌘H, GitHub #530): hides amounts
/// (or all personal data) on screen.
final class PrivacyModeTests: XCTestCase {
    func testPersonalRedactionImpliesAmounts() {
        XCTAssertEqual(ReportRedaction.amounts.effective, .amounts)
        XCTAssertEqual(ReportRedaction.personal.effective, [.personal, .amounts])
        XCTAssertEqual(
            ReportRedaction([.personal, .labels]).effective,
            [.personal, .amounts, .labels]
        )
    }

    /// Tag names may name people (#228): hidden by default, without „Kategorien ausblenden“.
    func testTagNamesAreHiddenByDefault() {
        XCTAssertTrue(BugReport.Options().redaction(demo: false).contains(.tagNames))
        XCTAssertTrue(PrivacyMode.redaction(enabled: true, scope: PrivacyMode.defaultScope).contains(.tagNames))
        XCTAssertFalse(ReportRedaction.labels.contains(.tagNames))
    }

    func testPrivacyModeRedaction() {
        XCTAssertEqual(PrivacyMode.redaction(enabled: false, scope: .amounts), [])
        XCTAssertEqual(PrivacyMode.redaction(enabled: false, scope: .personal), [])
        XCTAssertEqual(PrivacyMode.redaction(enabled: true, scope: .amounts), .amounts)
        XCTAssertEqual(PrivacyMode.redaction(enabled: true, scope: .personal), [.personal, .amounts])
    }

    func testAmountsOnlyPrivacyAllowsVisibleTextButBlocksWholeBookingCopy() {
        let disabled = PrivacyMode.redaction(enabled: false, scope: .amounts)
        XCTAssertTrue(disabled.allowsBookingTextCopy)
        XCTAssertTrue(disabled.allowsWholeBookingCopy)

        let amounts = PrivacyMode.redaction(enabled: true, scope: .amounts)
        XCTAssertTrue(amounts.allowsBookingTextCopy)
        XCTAssertFalse(amounts.allowsWholeBookingCopy)
    }

    func testPersonalRedactionBlocksBothKindsOfBookingCopy() {
        let personal = PrivacyMode.redaction(enabled: true, scope: .personal)
        XCTAssertFalse(personal.allowsBookingTextCopy)
        XCTAssertFalse(personal.allowsWholeBookingCopy)
        XCTAssertFalse(ReportRedaction.labels.allowsWholeBookingCopy)
    }

    /// #1007: switching privacy mode on without picking a scope hides names and purposes too.
    func testDefaultScopeHidesPersonalData() {
        XCTAssertEqual(PrivacyMode.defaultScope, .personal)
        let redaction = PrivacyMode.redaction(enabled: true, scope: PrivacyMode.defaultScope)
        XCTAssertTrue(redaction.contains(.personal))
        XCTAssertTrue(redaction.contains(.amounts))
    }

    func testLaunchOptionsPrivacyFlags() {
        XCTAssertTrue(LaunchOptions(arguments: ["app"]).redaction.isEmpty)

        let amountsOnly = LaunchOptions(arguments: ["app", "--privacy"])
        XCTAssertEqual(amountsOnly.redaction, .amounts)

        let allPersonal = LaunchOptions(arguments: ["app", "--privacy=all"])
        XCTAssertEqual(allPersonal.redaction, [.personal, .amounts])
    }

    @MainActor
    func testOpaqueMonochromeContentIsDistinguishableFromTheMask() throws {
        let marker = Color.black.frame(width: 40, height: 20).sensitive(.labels)
        XCTAssertTrue(try drawsColor(marker, .opaqueInk))
        try assertMasked(marker.environment(\.reportRedaction, .labels))
    }

    @MainActor
    func testFaintGrayInkIsDetectedUnderTheMask() throws {
        let marker = Color.gray.opacity(0.03).frame(width: 40, height: 20)
        XCTAssertTrue(try drawsColor(marker, .nontransparent))
        try assertMasked(marker.sensitive(.amounts).environment(\.reportRedaction, .amounts))
    }

    /// Hidden content is not drawn at all, neither its text nor its colours. The tests of the views rely on it.
    @MainActor
    func testSensitiveContentIsNotDrawnWhileHidden() throws {
        func drawsContent(_ kind: ReportRedaction, _ redaction: ReportRedaction) throws -> (text: Bool, color: Bool) {
            let view = Text(verbatim: "Geheim").padding().background(MarkerColor.red)
                .sensitive(kind).environment(\.reportRedaction, redaction)
            if !redaction.effective.isDisjoint(with: kind) {
                try assertMasked(view, secrets: ["Geheim"])
            }
            return (try DrawnContent(view).contains("Geheim"), try drawsColor(view))
        }
        for kind: ReportRedaction in [.personal, .amounts, .labels] {
            XCTAssertTrue(try drawsContent(kind, []) == (text: true, color: true))
            XCTAssertTrue(try drawsContent(kind, kind) == (text: false, color: false))
        }
        XCTAssertTrue(try drawsContent(.amounts, .personal) == (text: false, color: false), "hiding names hides amounts too")
        XCTAssertTrue(try drawsContent(.amounts, .labels) == (text: true, color: true))
    }
}
