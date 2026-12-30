import SwiftUI

/// Display settings of the booking rows, read from the defaults once per window
/// (`.listSettingsEnvironment()` at the main window's root) and handed down the environment.
///
/// Row views must not hold an `@AppStorage` of their own: SwiftUI never finds such a view
/// equal to its previous value, so every visible row re-ran its body whenever the list
/// above it did (a click in the sidebar rebuilt all of them before the new selection had
/// even loaded), and every row that scrolled in set up its own defaults observers.
extension EnvironmentValues {
    @Entry var bookingDensity: BookingDensity = .standard
    /// More space above and below each row (`ViewLayout.roomyRowsKey`).
    @Entry var roomyBookingRows = false
    @Entry var showsInspectorColumn = true
    @Entry var showsDetailOnSelection = false
    @Entry var negativeAmountStyle: NegativeAmountStyle = .neutral
    /// Accounts whose booking rows hide the category chip (GitHub #336).
    @Entry var hiddenCategoryChipAccounts: Set<Int64> = []
    /// Booking rows show category chips at all (`ViewLayout.categoryChipsKey`).
    @Entry var showsCategoryChips = true
    /// The view sits on a dark header band and needs a white chart.
    @Entry var onHeaderBand = false
    /// Colour scheme around the header band; sheets and popovers opened from the band go back to it
    /// (`ReportDialogContent`), since their own background is not the band's.
    @Entry var schemeOutsideHeaderBand: ColorScheme? = nil
    /// Inside the header band: whether it is dark (light text) or light (dark text); nil elsewhere.
    /// `BandText` picks its text colours by it.
    @Entry var headerBandTone: HeaderBandTone? = nil
    /// Resolved band colour for chart overlays that need to blend into the band.
    @Entry var headerBandFill: Color? = nil
    /// The view is part of a booking row that sits on the solid selection colour (macOS, #2594).
    /// `RowText` resolves against the selection of the current colour style.
    @Entry var onSelectedBookingRow = false
}

extension View {
    /// Scene root of every window that shows booking rows.
    func listSettingsEnvironment() -> some View {
        modifier(ListSettingsEnvironment())
    }
}

private struct ListSettingsEnvironment: ViewModifier {
    @AppStorage(BookingDensity.defaultsKey) private var density: BookingDensity = .standard
    @AppStorage(ViewLayout.roomyRowsKey) private var roomyRows = false
    @AppStorage(NegativeAmountStyle.defaultsKey) private var negativeStyle: NegativeAmountStyle = .neutral
    @AppStorage(ViewLayout.hiddenCategoryChipAccountsKey) private var hiddenCategoryChipAccounts = ""
    @AppStorage(ViewLayout.categoryChipsKey) private var showsCategoryChips = true
    @AppStorage(ViewLayout.inspectorKey) private var showsInspector = true
    @AppStorage(ViewLayout.detailOnSelectionKey) private var showsDetailOnSelection = false

    func body(content: Content) -> some View {
        content
            .environment(\.bookingDensity, density)
            .environment(\.roomyBookingRows, roomyRows)
            .environment(\.showsInspectorColumn, showsInspector)
            .environment(\.showsDetailOnSelection, showsDetailOnSelection)
            .environment(\.negativeAmountStyle, negativeStyle)
            .environment(\.hiddenCategoryChipAccounts, ViewLayout.hiddenCategoryChipAccounts(raw: hiddenCategoryChipAccounts))
            .environment(\.showsCategoryChips, showsCategoryChips)
    }
}
