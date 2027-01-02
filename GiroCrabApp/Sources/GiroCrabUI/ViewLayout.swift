import SwiftUI

/// Persisted view-layout switches shared by the View menu, the toolbar and
/// the settings (GitHub #233, #234).
extension UserDefaults {
    /// `ViewLayout.runningBalanceKey` for KVO: the model reloads when it changes (#577).
    @objc dynamic var showRunningBalance: Bool { bool(forKey: ViewLayout.runningBalanceKey) }
}

enum ViewLayout {
    /// The iPhone list is spaced tighter than the iPad's and the Mac's (#3062). The idiom, not the
    /// size class: a narrow iPad window keeps the iPad spacing.
    @MainActor static var isPhone: Bool {
        #if os(iOS)
        UIDevice.current.userInterfaceIdiom == .phone
        #else
        false
        #endif
    }

    /// The lists of the main column take the keyboard focus for ↑/↓ etc. Not on an iPhone: there a
    /// focused list brought up the on-screen keyboard as soon as the ⋯ menu opened.
    @MainActor static var listsTakeFocus: Bool { !isPhone }

    /// Booking rows stand name above amount on an iPhone at accessibility text sizes (#4082).
    static func stacksBookingRow(phone: Bool, typeSize: DynamicTypeSize) -> Bool {
        phone && typeSize.isAccessibilitySize
    }

    /// Top and bottom padding of a day header in the booking list.
    static func dayHeaderPadding(_ density: BookingDensity, phone: Bool) -> CGFloat {
        phone || density == .compact ? 3 : 6
    }

    /// KPI row and cashflow card above the booking list. The header chart has
    /// its own switch, budgets have theirs (GitHub #1760).
    static let statisticsKey = "showStatistics"
    /// Right-hand inspector column.
    static let inspectorKey = "showInspector"
    /// Monthly budgets: the card above the list and „Monatsbudget festlegen …“.
    static let budgetsKey = "showBudgets"
    /// Balance after each booking and at the end of each day in the list (#577).
    static let runningBalanceKey = "showRunningBalance"
    /// More space above and below each booking row, with the same content (`BookingRow.extraPadding`).
    static let roomyRowsKey = "roomyBookingRows"
    /// Hide the header diagram and its chart controls on Mac, iPhone and iPad (toolbar „Diagramm“).
    static let compactHeaderKey = "compactHeader"
    /// Height of the header band (`ViewBand`) at standard text size.
    #if os(macOS)
    /// Room for the figure, its label and one more line.
    static let bandHeight: CGFloat = 68
    #else
    static let bandHeight: CGFloat = 84
    #endif
    /// Cashflow / monthly budget cards folded to a one-line header (GitHub #603).
    static let cashflowCollapsedKey = "cashflowCollapsed"
    static let budgetsCollapsedKey = "budgetsCollapsed"
    /// „Zusammensetzung“ folded or not: depot, Sachwerte account and the tabs of „Vermögen“.
    static let depotCompositionKey = "depotAnalysisExpanded"
    static let tangibleCompositionKey = "tangibleAnalysisExpanded"
    static let wealthSecuritiesCompositionKey = "wealthSecuritiesCompositionExpanded"
    static let wealthTangiblesCompositionKey = "wealthTangiblesCompositionExpanded"
    /// „Nach Wertpapier aufteilen“ over the months of a year in the distributions; off by default.
    static let distributionsBySecurityKey = "distributionsBySecurity"
    static func wealthCompositionKey(_ scope: WealthScope) -> String { "wealth.\(scope)CompositionExpanded" }
    /// „Abrufzeit“ in the head of accounts, depots and groups and in the menu bar window; on by default (#815).
    static let lastFetchKey = "showLastFetch"
    static let legacyAmazonVisaUsedCreditKey = "amazonVisaUsedCredit"
    // Keep the existing per-card selection when upgrading from Advanzia-only builds.
    static let usedCreditAccountsKey = "advanziaUsedCreditAccountIDs"
    static let headerBankNameKey = "booking.header.showBankName"
    static let headerAccountIdentifierKey = "booking.header.showAccountIdentifier"
    static let headerAccountHolderKey = "booking.header.showAccountHolder"
    static let headerAccountNoteKey = "booking.header.showAccountNote"
    static let headerCardAvailabilityKey = "booking.header.showCardAvailability"
    static let headerCardAvailabilityPlacementKey = "booking.header.cardAvailabilityPlacement"
    /// Header chart folded to its title row; balance, KPIs and filters stay (#634).
    /// Independent of the statistics switch (GitHub #1760).
    static let headerChartCollapsedKey = "headerChartCollapsed"
    /// Opaque fills instead of translucent materials, on top of the system setting.
    static let reduceTransparencyKey = "reduceTransparency"
    /// Flat sections of the main columns: tighter than the old cards, but with
    /// enough air for labels and controls. The card constants stay for the
    /// unrelated screens that still use `.card()`.
    #if os(macOS)
    /// One content edge for header, analyses, booking rows and inspector (#932).
    static let sectionInset: CGFloat = 16
    #else
    static let sectionInset: CGFloat = 12
    #endif
    static let sectionPadding: CGFloat = 8
    static let sectionSpacing: CGFloat = 4
    /// Row names and their amounts, and the sidebar's navigation entries: the Mac knows two weights only.
    #if os(macOS)
    static let rowTitleWeight: Font.Weight = .semibold
    static let navigationWeight: Font.Weight = .regular
    #else
    static let rowTitleWeight: Font.Weight = .medium
    static let navigationWeight: Font.Weight = .medium
    #endif
    #if os(macOS)
    static let controlInset: CGFloat = sectionInset
    /// Payment lists under a band (planned, mandates, subscriptions) run from edge to edge like the booking list:
    /// rows and headings pad their own content, so it sits on the edges of the band title and amount.
    static let listInset: CGFloat = 0
    static let listRowPadding: CGFloat = sectionInset
    static let listHeadingPadding: CGFloat = sectionInset
    #else
    static let controlInset: CGFloat = 20
    static let listInset: CGFloat = 20
    static let listRowPadding: CGFloat = 14
    static let listHeadingPadding: CGFloat = 16
    #endif
    /// Shared card spacing so the three cards above the list line up (GitHub #603).
    static let cardPadding: CGFloat = 12
    static let cardSpacing: CGFloat = 8
    /// Outer gap between the stacked cards above the booking list (demo banner, header, cashflow, budgets, first day).
    static let cardGap: CGFloat = 4
    /// Gap between the blocks of an asset account view (header, metrics, analysis, content).
    static let assetBlockSpacing: CGFloat = 14
    /// Side inset of the blocks of a holdings page (depot, Sachwerte).
    static let assetBlockInset: CGFloat = 20
    /// Bottom padding for the demo banner inside a stack with `stackSpacing`, so the
    /// banner sits `cardGap` above the next card in every view (#1538).
    static func demoBannerBottomPadding(stackSpacing: CGFloat) -> CGFloat { cardGap - stackSpacing }
    /// Top/bottom inset of a folded card: one compact row.
    static let collapsedCardVerticalPadding: CGFloat = 4
    static func cardVerticalPadding(collapsed: Bool) -> CGFloat { collapsed ? collapsedCardVerticalPadding : cardPadding }

    /// Visibility of the header's chart, its controls and the KPI row (GitHub #1760).
    /// The chart follows only `headerChartCollapsedKey`; the KPIs follow
    /// „Auswertungen anzeigen“. Folding the chart keeps its controls so it can
    /// be shown again. A minimised header hides all three.
    static func headerAnalysis(statistics: Bool, chartCollapsed: Bool, compact: Bool) -> (chart: Bool, controls: Bool, kpis: Bool) {
        (!compact && !chartCollapsed, !compact, statistics && !compact)
    }

    /// Budgets show until switched off („Budgets anzeigen“).
    static func showsBudgets(_ defaults: UserDefaults = AppDefaults.store) -> Bool {
        defaults.object(forKey: budgetsKey) as? Bool ?? true
    }

    /// Which cards go above the list where analyses show (overview, or an
    /// account with „Auswertungen“ opened): cashflow follows the statistics
    /// switch, budgets their own (GitHub #1760).
    static func cards(statistics: Bool, budgets: Bool) -> (cashflow: Bool, budgets: Bool, `any`: Bool) {
        (statistics, budgets, statistics || budgets)
    }

    /// The Mac had a fold button on the chart itself; „Diagramm“ replaced it, so a folded chart
    /// stays hidden after the update.
    static func migrateDiagramSwitch(_ defaults: UserDefaults = AppDefaults.store) {
        guard defaults.object(forKey: headerChartCollapsedKey) != nil else { return }
        if defaults.bool(forKey: headerChartCollapsedKey) { defaults.set(true, forKey: compactHeaderKey) }
        defaults.removeObject(forKey: headerChartCollapsedKey)
    }

    /// The header diagram is visible until switched off.
    static func compactHeader(_ defaults: UserDefaults = AppDefaults.store) -> Bool {
        defaults.bool(forKey: compactHeaderKey)
    }

    /// Accounts that hide the category chip in booking rows (GitHub #336).
    static let hiddenCategoryChipAccountsKey = "hiddenCategoryChipAccounts"

    /// Parses the stored value: account ids, comma-separated.
    static func hiddenCategoryChipAccounts(raw: String) -> Set<Int64> {
        Set(raw.split(separator: ",").compactMap { Int64($0) })
    }

    /// „Ansicht anpassen“ › „Kategorie in Buchungen“: off hides the category chip
    /// in every booking row; the booking's details still show the category.
    static let categoryChipsKey = "showCategoryChips"
    /// Mac: the selected Standard row shows its details while the inspector is hidden.
    static let detailOnSelectionKey = "showDetailOnBookingSelection"

    /// A booking row shows its category chip unless the setting is off or its account hides it.
    static func showsCategoryChip(enabled: Bool, hiddenAccounts: Set<Int64>, accountID: Int64) -> Bool {
        enabled && !hiddenAccounts.contains(accountID)
    }
}

extension Text {
    /// Semibold on the Mac, like the names and amounts of booking rows; iOS keeps its plain list style.
    func macRowTitle() -> Text {
        #if os(macOS)
        fontWeight(.semibold)
        #else
        self
        #endif
    }
}
