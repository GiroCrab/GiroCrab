import Foundation
import GiroCrabCore

extension AppModel {
    /// THE decision whether an account is a securities depot, a Sachwerte account or neither. Routing,
    /// toolbar, shortcuts and the wealth view all ask here (no name heuristics): both depot kinds are
    /// `brokerage` accounts, Sachwerte are the ones the asset store knows.
    func depotKind(of accountId: Int64) -> DepotKind? {
        guard let a = account(for: accountId), a.kind == .brokerage else { return nil }
        return isTangible(accountId) ? .tangible : .securities
    }

    /// Booking lists (including savings plans) and recurring-payment lists use the shared inspector.
    var showsBookingInspector: Bool {
        mainColumn.hasInspector && presentation == .bookings
    }

    /// How the shown selection is presented: bookings, a securities depot or a Sachwerte account.
    var presentation: AccountPresentation {
        guard case .account(let id)? = shownSelection else { return .bookings }
        switch depotKind(of: id) {
        case .securities: return .securities(id)
        case .tangible: return .tangible(id)
        case nil: return .bookings
        }
    }

    /// iOS: the detail sheet stays only while the column shows the same list it was opened from,
    /// never over a depot or Sachwerte view (both keep `mainColumn` at `.bookings`).
    static func keepsDetailSheet(from old: MainColumn, to new: MainColumn, presentation: AccountPresentation) -> Bool {
        old == new && presentation == .bookings
    }

    /// The selected securities depot (never a Sachwerte account).
    var selectedSecuritiesDepot: Account? {
        guard case .securities(let id) = presentation else { return nil }
        return account(for: id)
    }

    /// The selected Sachwerte account.
    var selectedTangibleAccount: Account? {
        guard case .tangible(let id) = presentation else { return nil }
        return account(for: id)
    }

    /// The depot view has no salary cycle: "since last salary" falls back to the whole period there
    /// instead of silently using a calendar month.
    var depotPeriodRange: (String?, String?) { period == .sinceSalary ? (nil, nil) : periodRange }
    var depotPeriodTitle: String { period == .sinceSalary ? Period.all.title : periodTitle }

    /// Opens the depot of `t` on its activities and shows the row there (`DepotDetailView.showRevealed`).
    func revealActivity(_ t: SecurityTransaction) {
        guard depotKind(of: t.accountId) == .securities else { return }
        activityReveal = RowReveal(id: t.id)
        // one visit: not the depot on its previous tab first
        isNavigatingHistory = true
        if sidebarSelection != .account(t.accountId) { interactiveSidebarSelection = .account(t.accountId) }
        depotTab = .activities
        isNavigatingHistory = false
        noteNavigation()
    }

    /// `revealBooking` for a view without a booking list: the last list is still loaded behind it, and a
    /// booking found there would be selected out of sight.
    func revealBookingFromHoldings(_ id: Int64) {
        if mainColumn != .bookings { sidebarSelection = .allAccounts }
        revealBooking(id)
    }

    /// The selection's list, chart and sums are those of the current selection (no load pending).
    var selectionSettled: Bool {
        _ = selectionLoadStamp // observed: the task is not, and a fast load never changes `isLoadingSelection`
        return selectionLoadTask == nil && !isLoadingSelection
    }

    /// ⌘1…⌘3 / palette: the booking scopes, the depot tabs while a securities depot is shown, and
    /// nothing for Sachwerte (the hidden booking scope must not change unnoticed).
    func applyScopeShortcut(index: Int, scope newScope: BookingScope) {
        switch presentation {
        case .securities: if let tab = DepotTab.allCases[safe: index] { depotTab = tab }
        case .tangible: break
        // like the pickers: a chosen category ends with the scope change
        case .bookings: selectScope(newScope)
        }
    }
}

private extension Array {
    subscript(safe i: Int) -> Element? { indices.contains(i) ? self[i] : nil }
}
