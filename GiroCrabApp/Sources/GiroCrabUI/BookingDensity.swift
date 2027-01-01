import SwiftUI
import GiroCrabCore

/// Local presentation preference; never changes the vault or the booking filter.
enum BookingDensity: String, CaseIterable, Identifiable {
    case compact, standard, spacious

    static let defaultsKey = "bookingDensity"
    var id: String { rawValue }

    var title: String {
        switch self {
        case .compact: String(localized: "Kompakt")
        case .standard: String(localized: "Standard")
        case .spacious: String(localized: "Großzügig")
        }
    }

    /// Compact streams show their dates in the rows instead.
    var showsDatedDayHeaders: Bool { self != .compact }

    /// „Standard“ is tighter on the iPhone (#3062); the padded rows stay above the 44 pt touch target.
    func verticalPadding(phone: Bool) -> CGFloat {
        switch self {
        case .compact: 3
        case .standard: phone ? 2 : 4
        case .spacious: 7
        }
    }

    /// Spacious always shows the inline details; compact expands the selected row in
    /// place (#1748). Standard keeps its two lines: the inspector shows the details
    /// (optional while hidden on the Mac: `rowDensity`).
    /// `besideInspector`: the inspector already shows them (`AppModel.inspectorReplacesRowDetails`).
    func showsDetails(isActive: Bool, besideInspector: Bool = false) -> Bool {
        self == .spacious || (self == .compact && isActive && !besideInspector)
    }

    /// Mac, Standard with the inspector hidden and the setting on: the clicked row takes the Spacious layout.
    func rowDensity(isActive: Bool, inspectorShown: Bool, detailOnSelection: Bool) -> BookingDensity {
        self == .standard && detailOnSelection && isActive && !inspectorShown ? .spacious : self
    }

    /// Prefer the already cleaned text, avoiding a duplicate of the row title.
    func purpose(for booking: Booking) -> String {
        ListPurpose.text(for: booking) ?? ""
    }
}

extension EnvironmentValues {
    /// Set once above the booking list: the selected compact row stays on one line.
    @Entry var inspectorReplacesRowDetails = false
}
