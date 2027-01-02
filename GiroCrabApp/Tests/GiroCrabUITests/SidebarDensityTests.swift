import XCTest
#if os(macOS)
import AppKit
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

    /// With bank logos on, compact rows have an icon and sit one step in, like the spacious ones (#4047).
    func testCompactRowsAreIndentedWhenLogosAreOn() {
        for density in SidebarDensity.allCases {
            XCTAssertTrue(density.showsAccountIcons(logos: true))
            XCTAssertEqual(density.accountInset(logos: true), DisclosureChevron.accountInset)
        }
        XCTAssertTrue(SidebarDensity.spacious.showsAccountIcons(logos: false))
        #if os(macOS)
        XCTAssertFalse(SidebarDensity.compact.showsAccountIcons(logos: false))
        XCTAssertEqual(SidebarDensity.compact.accountInset(logos: false), DisclosureChevron.iconInset)
        #endif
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
            XCTAssertFalse(SidebarValueColumns(compactMaxCount: 1_000, textScale: scale).stacked)
        }
        XCTAssertEqual(SidebarDensity.compact.nameLineLimit, 1)
        XCTAssertEqual(SidebarDensity.spacious.nameLineLimit, 2)
    }

    func testCompactCountSlotGrowsOnlyAt100And1000() throws {
        for size in AppTextSize.allCases {
            func width(_ count: Int) throws -> CGFloat {
                try XCTUnwrap(SidebarValueColumns(compactMaxCount: count, textScale: size.scale).countWidth)
            }
            let two = try width(99), three = try width(999), capped = try width(1_000)
            for count in [0, 1, 9, 10, 98] { XCTAssertEqual(try width(count), two) }
            XCTAssertEqual(try width(100), three)
            XCTAssertGreaterThan(three, two)
            XCTAssertGreaterThan(capped, three)
            XCTAssertEqual(try width(12_345), capped)
            for count in [99, 999, 1_000] {
                let columns = SidebarValueColumns(compactMaxCount: count, textScale: size.scale)
                let badge = NewCountBadge(count: count)
                    .environment(\.sidebarValueColumns, columns).appTextSize(size)
                XCTAssertEqual(try width(count), NSHostingView(rootView: badge).fittingSize.width, accuracy: 1)
            }
        }
    }

    func testCompactBalancesAlignWithAndWithoutBadgeAndLeaveCategoriesAlone() throws {
        // Where the amount ends must match even when the count changes.
        func amountFrame(_ row: some View, maxCount: Int, of text: String = "Betrag") throws -> CGRect {
            let columns = SidebarValueColumns(compactMaxCount: maxCount, textScale: 1)
            let drawn = try DrawnContent(row.environment(\.sidebarValueColumns, columns).frame(width: 240, height: 24))
            return try drawn.frame(of: text)
        }
        func check(_ actual: CGRect, _ expected: CGRect, line: UInt = #line) {
            XCTAssertEqual(actual.minX, expected.minX, accuracy: 0.5, line: line)
            XCTAssertEqual(actual.maxX, expected.maxX, accuracy: 0.5, line: line)
            XCTAssertEqual(actual.minY, expected.minY, accuracy: 0.5, line: line)
            XCTAssertEqual(actual.maxY, expected.maxY, accuracy: 0.5, line: line)
        }
        let amount = Text(verbatim: "Betrag").font(.caption).fixedSize().frame(width: 66, height: 12)
        let total = SidebarValueRow { Color.clear } amount: { amount }
        let category = SidebarSumRow(cents: 1_00, currency: "EUR", others: []) { Color.clear }
        try check(amountFrame(total, maxCount: 0), amountFrame(total, maxCount: 99))
        for largest in [0, 99, 100, 1_000] {
            let expected = try amountFrame(total, maxCount: largest)
            XCTAssertLessThan(expected.maxX, try amountFrame(category, maxCount: largest, of: Money.format(1_00)).maxX)
            for count in [0, 1, 13, 99, 100, 1_000] where count <= largest {
                let row = SidebarValueRow(hasAmount: true, hasCount: count > 0) {
                    Color.clear
                } amount: {
                    amount
                } count: {
                    NewCountBadge(count: count).hidden()
                }
                try check(amountFrame(row, maxCount: largest), expected)
            }
        }
    }

    func testCompactCountContrastOnBothSidebarStyles() {
        for style in AppSurfaceStyle.allCases {
            for scheme in [ColorScheme.light, .dark] {
                var environment = EnvironmentValues()
                environment.surfaceStyle = style
                environment.colorScheme = scheme
                for accent in [Theme.accent, .yellow, .white, .black, .blue] {
                    for contrast in [ColorSchemeContrast.standard, .increased] {
                        let colors = CompactCountStyle.colors(accent: accent, contrast: contrast, in: environment)
                        let a = TileInk.luminance(of: colors.ink, in: environment)
                        let b = TileInk.luminance(of: colors.fill, in: environment)
                        let ratio = (max(a, b) + 0.05) / (min(a, b) + 0.05)
                        XCTAssertGreaterThanOrEqual(ratio, contrast == .increased ? 7 : 4.5)
                        XCTAssertEqual(colors.fill.resolve(in: environment).opacity, 1, accuracy: 0.001)
                    }
                }
            }
        }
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
