import XCTest
#if os(macOS)
import SwiftUI
#endif
@testable import GiroCrabUI

/// Account rows of the sidebar: spacious (bank below the name) or compact (one line, #884).
final class SidebarDensityTests: XCTestCase {
    func testDefaultDependsOnPlatform() {
        #if os(macOS)
        XCTAssertEqual(SidebarDensity.defaultValue, .compact)
        #else
        XCTAssertEqual(SidebarDensity.defaultValue, .spacious)
        #endif
        XCTAssertEqual(SidebarDensity.defaultsKey, "sidebarDensity")
    }

    func testStoredValuesStayReadable() {
        XCTAssertEqual(SidebarDensity(rawValue: "spacious"), .spacious)
        XCTAssertEqual(SidebarDensity(rawValue: "compact"), .compact)
    }

    func testCompactDropsOnlyThePlainBankLine() {
        XCTAssertTrue(SidebarDensity.spacious.showsSubtitle("Musterbank", bank: "Musterbank"))
        XCTAssertFalse(SidebarDensity.compact.showsSubtitle("Musterbank", bank: "Musterbank"))
        // namesake distinction, owner / IBAN hit while searching: still shown
        XCTAssertTrue(SidebarDensity.compact.showsSubtitle("Musterbank · Erika", bank: "Musterbank"))
        XCTAssertTrue(SidebarDensity.compact.showsSubtitle("Erika Mustermann", bank: "Musterbank"))
        XCTAssertFalse(SidebarDensity.compact.showsSubtitle("", bank: ""))
        // a namesake without owner or number: the bank is all that tells the accounts apart
        XCTAssertTrue(SidebarDensity.compact.showsSubtitle("Musterbank", bank: "Musterbank", hasNamesake: true))
        XCTAssertFalse(SidebarDensity.spacious.showsSubtitle("", bank: "Musterbank"))
    }

    func testCompactHasNoRepaymentOrArchiveLine() {
        XCTAssertTrue(SidebarDensity.spacious.showsStatusLine)
        XCTAssertFalse(SidebarDensity.compact.showsStatusLine)
    }

    func testInitialsOnlyWithSeveralOwners() {
        XCTAssertFalse(SidebarDensity.hasSeveralOwners([]))
        XCTAssertFalse(SidebarDensity.hasSeveralOwners(["Erika Mustermann", "erika mustermann ", ""]))
        XCTAssertTrue(SidebarDensity.hasSeveralOwners(["Erika Mustermann", "Anna Maria Mustermann"]))
    }

    func testOwnerInitials() {
        XCTAssertEqual(SidebarDensity.initials(of: "Erika Mustermann"), "EM")
        XCTAssertEqual(SidebarDensity.initials(of: "anna maria mustermann"), "AM")
        XCTAssertEqual(SidebarDensity.initials(of: "Dr. Erika Mustermann"), "EM")
        XCTAssertEqual(SidebarDensity.initials(of: "Mustermann, Erika"), "EM")
        XCTAssertEqual(SidebarDensity.initials(of: "Erika und Max Mustermann"), "EM")
        XCTAssertEqual(SidebarDensity.initials(of: "Muster GmbH & Co. KG"), "MK")
        XCTAssertEqual(SidebarDensity.initials(of: "Erika"), "E")
        XCTAssertEqual(SidebarDensity.initials(of: ""), "")
        XCTAssertEqual(SidebarDensity.initials(of: "Erika Mustermann, Max Mustermann"), "EM")
        XCTAssertEqual(SidebarDensity.initials(of: "Muster GmbH, Berlin"), "MB")
    }
}


#if os(macOS)
@MainActor
final class SidebarValueColumnsTests: XCTestCase {
    func testWidthRatherThanTextSizeDeterminesRowArrangement() {
        for scale: CGFloat in [1, 1.15, 1.3] {
            XCTAssertTrue(SidebarValueColumns(sidebarWidth: 240 * scale, valueWidth: 95 * scale,
                                              textScale: scale).stacked)
            XCTAssertFalse(SidebarValueColumns(sidebarWidth: 480 * scale, valueWidth: 95 * scale,
                                               textScale: scale).stacked)
        }
    }

    /// Compact is one line per account: the name truncates, the amount never moves below it (#3502).
    func testCompactSidebarKeepsOneLineAtAnyWidth() {
        for scale: CGFloat in [1, 1.15, 1.3] {
            XCTAssertFalse(SidebarValueColumns(sidebarWidth: 240 * scale, valueWidth: 140 * scale,
                                               textScale: scale, density: .compact).stacked)
        }
        XCTAssertEqual(SidebarDensity.compact.nameLineLimit, 1)
        XCTAssertEqual(SidebarDensity.spacious.nameLineLimit, 2)
    }

    func testOnlyTheBadgeBesideAnAmountCountsTowardsItsWidth() {
        let scale = AppTextSize.larger.scale
        let wide = SidebarValueColumns.accountValueWidth(110, newCount: 0, textScale: scale)
        let short = SidebarValueColumns.accountValueWidth(76, newCount: 12, textScale: scale)
        XCTAssertEqual(wide, 110)
        XCTAssertFalse(SidebarValueColumns(sidebarWidth: 405, valueWidth: max(wide, short), textScale: scale).stacked)

        let withBadge = SidebarValueColumns.accountValueWidth(110, newCount: 12, textScale: scale)
        XCTAssertTrue(SidebarValueColumns(sidebarWidth: 405, valueWidth: withBadge, textScale: scale).stacked)
        XCTAssertGreaterThan(SidebarValueColumns.accountValueWidth(110, newCount: 1000, textScale: scale), withBadge)
    }

    func testWiderValuesTriggerStackingAtSameWidth() {
        XCTAssertFalse(SidebarValueColumns(sidebarWidth: 360, valueWidth: 140, textScale: 1).stacked)
        XCTAssertTrue(SidebarValueColumns(sidebarWidth: 360, valueWidth: 160, textScale: 1).stacked)
    }

    func testDifferentBaselinesDoNotIncreaseTheHeightOfAnInlineRow() {
        let row = SidebarValueRow(hasAmount: true, hasCount: true) {
            Color.primary.frame(width: 80, height: 20)
                .alignmentGuide(.firstTextBaseline) { _ in 0 }
        } amount: {
            Color.primary.frame(width: 60, height: 16)
                .alignmentGuide(.firstTextBaseline) { $0.height }
        } count: {
            Color.primary.frame(width: 24, height: 18)
                .alignmentGuide(.firstTextBaseline) { _ in 0 }
        }
        .environment(\.sidebarValueColumns, SidebarValueColumns(sidebarWidth: 405, valueWidth: 88, textScale: 1.3))
        .frame(width: 310)
        XCTAssertEqual(NSHostingView(rootView: row).fittingSize.height, 20, accuracy: 0.5)
    }
}
#endif
