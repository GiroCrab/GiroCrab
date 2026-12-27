import Foundation
import GiroCrabCore

extension AppModel {
    var bookingBandTitle: String {
        if showsOverview, scope != .all { return scope.title }
        return title
    }

    /// What the band says for the shown selection; nil while there is no figure to show.
    var bookingBandFigure: BandFigure? { bookingBandFigure(showUsedCredit: []) }

    func bookingBandFigure(showUsedCredit: Set<Int64>) -> BandFigure? {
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
        if case .account(let id) = shownSelection, account(for: id)?.balanceUnknown == true {
            return BandFigure(value: "—", caption: String(localized: "Saldo unbekannt"))
        }
        if hasUnknownBalanceInScopedSelection {
            return BandFigure(value: "—", caption: String(localized: "Saldo unbekannt"))
        }
        if let balance = displayHeaderBalance(showUsedCredit: showUsedCredit) {
            if case .account(let id) = shownSelection,
               let a = account(for: id),
               let used = a.usedCreditForDisplay(enabled: showUsedCredit) {
                return BandFigure(value: Money.format(used, currency: a.currency), caption: String(localized: "Verbraucht"))
            }
            let currency = isOrderSelection ? orderSelectionCurrency ?? balanceCurrency : balanceCurrency
            return BandFigure(value: Money.format(balance.cents, currency: currency), caption: balance.label)
        }
        return filteredAccountsBandFigure(showUsedCredit: showUsedCredit)
    }

    /// Whether the accounts summed in the current scope include a balance that was never reported.
    private var hasUnknownBalanceInScopedSelection: Bool {
        switch shownSelection {
        case .group, .bank, .userGroup, .accounts, .allAccounts: break
        default: return false
        }
        let chosen = Set(categoryAccountIDs)
        // An empty filter means all accounts of the selection (not none): the header
        // sum then covers exactly the same accounts as the unfiltered header total.
        let accounts: [Account]
        if chosen.isEmpty {
            if case .userGroup(let uuid) = shownSelection {
                accounts = userGroupBalanceAccounts(uuid)
            } else {
                accounts = headerTotalAccounts ?? []
            }
        } else {
            accounts = allAccounts.filter { chosen.contains($0.id) }
        }
        let currency = balanceCurrency
        return accounts.contains { account in
            account.balanceUnknown
                && (account.currency.uppercased() == currency
                    || (account.currency.isEmpty && currency == "EUR"))
        }
    }

    /// A group, „Alle Konten“ or a category narrowed to single accounts (#357, #406): the total of
    /// exactly those, in the primary currency only (#569).
    private func filteredAccountsBandFigure(showUsedCredit: Set<Int64>) -> BandFigure? {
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
        case .group, .bank, .userGroup, .accounts, .allAccounts:
            let accounts = allAccounts.filter { chosen.contains($0.id) && $0.currency == balanceCurrency }
            guard !accounts.contains(where: { $0.balanceUnknown }) else {
                return BandFigure(value: "—", caption: String(localized: "Saldo unbekannt"))
            }
            let booked = accounts.reduce(Int64(0)) { $0 + $1.balanceCents }
            cents = UsedCreditDisplay.adjust(booked, currency: balanceCurrency, accounts: accounts, enabled: showUsedCredit)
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
