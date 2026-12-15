pragma Singleton
import QtQuick

// PlanningUI.swift › CashflowBookingDetailSheet (#2272): the bookings behind one cashflow bar with their
// net contribution (`cashflow_bookings`, the same rules as the bars), filtered by category and sorted.
// Read only: it never changes the period, scope or filters of the booking list (CashflowDetailSheet.qml).
QtObject {
    id: detail

    /// CashflowBarSelection: { granularity, key, label, income, expectedCents }; null = closed.
    property var selection: null
    property var rows: []
    property bool loading: false
    property bool failed: false
    property int request: 0
    /// "all" | "none" (ohne Kategorie) | a category id
    property var categoryFilter: "all"
    /// "alphabetical" | "amount" | "count"
    property string categorySort: "alphabetical"
    /// "newest" | "oldest" | "largest" | "smallest"
    property string bookingSort: "newest"

    /// `.onChange(of: model.vaultRevision)`: nothing of the previous vault stays.
    property Connections vaultWatch: Connections {
        target: AppModel
        function onVaultGenerationChanged() { detail.close() }
    }

    function open(sel) {
        selection = sel
        rows = []
        failed = false
        loading = true
        categoryFilter = "all"
        const number = ++request, gen = AppModel.vaultGeneration
        AppModel.coreAsync("cashflow_bookings", { granularity: sel.granularity, period_key: sel.key, income: sel.income, account_ids: null }, r => {
            if (number !== request || gen !== AppModel.vaultGeneration) return
            rows = r
            loading = false
        }, () => {
            if (number !== request || gen !== AppModel.vaultGeneration) return
            failed = true
            loading = false
        })
    }

    function close() {
        request++
        selection = null
        rows = []
        loading = false
        failed = false
    }

    function categoryKey(row) { return row.booking.category_id === null ? "none" : row.booking.category_id }

    /// Category key → its rows.
    function groups(list) {
        const out = {}
        for (const r of list) {
            const k = String(categoryKey(r))
            if (!out[k]) out[k] = []
            out[k].push(r)
        }
        return out
    }

    /// categoryNames: a name two categories share is shown with its path.
    function names(g) {
        const counts = {}
        for (const k in g) { const b = g[k][0].booking; if (b.category_id !== null) counts[b.category_name] = (counts[b.category_name] || 0) + 1 }
        const out = {}
        for (const k in g) {
            const b = g[k][0].booking
            out[k] = b.category_id === null ? qsTr("Ohne Kategorie") : (counts[b.category_name] > 1 ? b.category_path : b.category_name)
        }
        return out
    }

    function sum(list) { return list.reduce((t, r) => t + r.contribution_cents, 0) }

    /// formattedTotal: one sum per currency (never added across currencies, #569).
    function formattedTotal(list) {
        const byCurrency = {}
        for (const r of list) byCurrency[r.booking.currency] = (byCurrency[r.booking.currency] || 0) + r.contribution_cents
        const currencies = Object.keys(byCurrency).sort()
        if (!currencies.length) {
            const all = [...new Set(rows.map(r => r.booking.currency))]
            return all.length === 1 ? Fmt.money(0, all[0]) : "—"
        }
        return currencies.map(c => Fmt.money(byCurrency[c], c)).join(" · ")
    }

    /// sortedCategories: keys in the chosen order; ties by name, „Ohne Kategorie“ first.
    function sortedCategories(g, n) {
        return Object.keys(g).sort((a, b) => {
            if (categorySort === "alphabetical") {
                if ((a === "none") !== (b === "none")) return a === "none" ? -1 : 1
            } else if (categorySort === "amount") {
                const d = sum(g[b]) - sum(g[a])
                if (d !== 0) return d
            } else if (g[a].length !== g[b].length) return g[b].length - g[a].length
            const o = n[a].localeCompare(n[b], undefined, { numeric: true, sensitivity: "base" })
            if (o !== 0) return o
            if (a === "none") return b === "none" ? 0 : -1
            if (b === "none") return 1
            return Number(a) - Number(b)
        })
    }

    /// visibleRows: the category filter, then the booking order; ties by id.
    function visibleRows(list) {
        const f = String(categoryFilter)
        return list.filter(r => f === "all" || String(categoryKey(r)) === f).sort((a, b) => {
            if (bookingSort === "newest" || bookingSort === "oldest") {
                if (a.booking.booking_date !== b.booking.booking_date)
                    return (a.booking.booking_date < b.booking.booking_date ? -1 : 1) * (bookingSort === "newest" ? -1 : 1)
            } else if (a.contribution_cents !== b.contribution_cents)
                return (a.contribution_cents - b.contribution_cents) * (bookingSort === "largest" ? -1 : 1)
            return a.booking.id - b.booking.id
        })
    }

    /// headerTotal: the bar's figure in its currency; with several currencies the sums per currency.
    function headerTotal() {
        const currencies = [...new Set(rows.map(r => r.booking.currency))]
        if (selection && currencies.length === 1) return Fmt.money(selection.expectedCents, currencies[0])
        return rows.length ? formattedTotal(rows) : "—"
    }

    /// The row's title: counterparty, else the merchant, else the booking text.
    function title(b) { return b.counterparty !== "" ? b.counterparty : (b.merchant_name !== "" ? b.merchant_name : b.booking_text) }
}
