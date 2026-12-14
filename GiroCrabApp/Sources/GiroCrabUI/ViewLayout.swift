import SwiftUI

/// Persisted view-layout switches shared by the View menu, the toolbar and
/// the settings (GitHub #233, #234).
extension UserDefaults {
    /// `ViewLayout.runningBalanceKey` for KVO: the model reloads when it changes (#577).
    @objc dynamic var showRunningBalance: Bool { bool(forKey: ViewLayout.runningBalanceKey) }
}

enum ViewLayout {
    /// KPI row and cashflow card above the booking list. The header chart has
    /// its own switch, budgets have theirs (GitHub #1760).
    static let statisticsKey = "showStatistics"
    /// Right-hand inspector column.
    static let inspectorKey = "showInspector"
    /// Monthly budgets: the card above the list and „Monatsbudget festlegen …“.
    static let budgetsKey = "showBudgets"
    /// Balance after each booking and at the end of each day in the list (#577).
    static let runningBalanceKey = "showRunningBalance"
    /// Mac: the diagram under the header band is hidden (toolbar „Diagramm“, one setting for every view).
    /// iOS: header card reduced to title, balance and the filter row (GitHub #358).
    static let compactHeaderKey = "compactHeader"
    /// Height of the header band (`ViewBand`) at standard text size.
    static let bandHeight: CGFloat = 84
    /// Cashflow / monthly budget cards folded to a one-line header (GitHub #603).
    static let cashflowCollapsedKey = "cashflowCollapsed"
    static let budgetsCollapsedKey = "budgetsCollapsed"
    /// „Abgerufen vor …“ under the balance of a single account; off by default (#815).
    static let lastFetchKey = "showLastFetch"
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
    /// Shared card spacing so the three cards above the list line up (GitHub #603).
    static let cardPadding: CGFloat = 12
    static let cardSpacing: CGFloat = 8
    /// Outer gap between the stacked cards above the booking list (demo banner, header, cashflow, budgets, first day).
    static let cardGap: CGFloat = 4
    /// Gap between the blocks of an asset account view (header, metrics, analysis, content).
    static let assetBlockSpacing: CGFloat = 14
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

    /// Budgets show until switched off (Ansicht › Budgets anzeigen).
    static func showsBudgets(_ defaults: UserDefaults = AppDefaults.store) -> Bool {
        defaults.object(forKey: budgetsKey) as? Bool ?? true
    }

    /// Which cards go above the list where analyses show (overview, or an
    /// account with „Auswertungen“ opened): cashflow follows the statistics
    /// switch, budgets their own (GitHub #1760).
    static func cards(statistics: Bool, budgets: Bool) -> (cashflow: Bool, budgets: Bool, any: Bool) {
        (statistics, budgets, statistics || budgets)
    }

    /// The Mac had a fold button on the chart itself; „Diagramm“ replaced it, so a folded chart
    /// stays hidden after the update.
    static func migrateDiagramSwitch(_ defaults: UserDefaults = AppDefaults.store) {
        guard defaults.object(forKey: headerChartCollapsedKey) != nil else { return }
        if defaults.bool(forKey: headerChartCollapsedKey) { defaults.set(true, forKey: compactHeaderKey) }
        defaults.removeObject(forKey: headerChartCollapsedKey)
    }

    /// The header shows in full until minimised (iOS; on the Mac: the diagram shows until switched off).
    static func compactHeader(_ defaults: UserDefaults = AppDefaults.store) -> Bool {
        defaults.bool(forKey: compactHeaderKey)
    }

    /// Accounts that hide the category chip in booking rows (GitHub #336).
    static let hiddenCategoryChipAccountsKey = "hiddenCategoryChipAccounts"

    /// Parses the stored value: account ids, comma-separated.
    static func hiddenCategoryChipAccounts(raw: String) -> Set<Int64> {
        Set(raw.split(separator: ",").compactMap { Int64($0) })
    }
}
