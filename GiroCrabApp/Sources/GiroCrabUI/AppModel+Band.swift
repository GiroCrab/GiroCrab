import Foundation
import GiroCrabCore

extension AppModel {
    var bookingBandTitle: String {
        if showsOverview, scope != .all { return scope.title }
        return title
    }

    /// What the band says for the shown selection; nil while there is no figure to show.
    var bookingBandFigure: BandFigure? {
        if shownSelection == .newBookings {
            guard selectionSettled, let page else { return nil }
            return BandFigure(value: "\(page.totalCount)", caption: String(localized: "neue Umsätze"), extra: newBookingsFlowText)
        }
        if shownSelection == .uncategorized {
            return BandFigure(value: "\(uncategorizedCount)", caption: String(localized: "ohne Kategorie"))
        }
        if showsInvestmentDashboard {
            guard let dashboard else { return nil }
            let active = dashboard.plans.filter(\.active).count
            return BandFigure(value: Money.format(dashboard.totalMonthlyCents), caption: String(localized: "Monatlich investiert"),
                              extra: String(localized: "\(active) aktive Sparpläne"))
        }
        if let balance = headerBalance {
            return BandFigure(value: Money.format(balance.cents, currency: balanceCurrency), caption: balance.label)
        }
        return filteredAccountsBandFigure
    }

    /// A group, „Alle Konten“ or a category narrowed to single accounts (#357, #406): the total of
    /// exactly those, in the primary currency only (#569).
    private var filteredAccountsBandFigure: BandFigure? {
        let chosen = Set(categoryAccountIDs)
        guard !chosen.isEmpty else { return nil }
        let cents: Int64
        switch shownSelection {
        case .category(let id):
            // The category sums count splits and neutral bookings. They are independent of
            // text search and always include the subcategories.
            guard selectionSettled,
                  coreSearchText.isEmpty, merchantFocus == nil, includeSubcategories, scope == .all,
                  let category = categories.first(where: { $0.id == id }) else { return nil }
            let filter = categorySumFilter
            let (from, to) = sumsRange(filter)
            let query = CategorySumQuery(from: from, to: to, filter: filter)
            guard categoriesRequest?.perCategory[id] == query else { return nil }
            cents = category.totalCents
        case .group, .bank, .userGroup, .allAccounts:
            cents = allAccounts.filter { chosen.contains($0.id) && $0.currency == balanceCurrency }
                .reduce(0) { $0 + $1.balanceCents }
        default: return nil
        }
        return BandFigure(value: Money.format(cents, currency: balanceCurrency), caption: String(localized: "Summe ausgewählter Konten"))
    }

    /// „Eingänge … · Ausgänge …“ of the new bookings (euro only, #569); nil until all of them are loaded.
    private var newBookingsFlowText: String? {
        guard !hasMoreBookings else { return nil }
        let lingeringID = lingeringRowOutsideFilterID
        let amounts = bookings.filter { $0.currency == "EUR" && $0.id != lingeringID }.map(\.amountCents)
        guard !amounts.isEmpty else { return nil }
        let income = amounts.filter { $0 > 0 }.reduce(0, +)
        let expense = amounts.filter { $0 < 0 }.reduce(0, +)
        return String(localized: "Eingänge \(Money.signed(income)) · Ausgänge \(Money.signed(expense))")
    }
}
