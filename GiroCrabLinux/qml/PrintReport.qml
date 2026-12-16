pragma Singleton
import QtQuick

// PrintReport.swift: what the print dialog (PrintSheet.qml) and the export labels need on
// plain row objects (GitHub #53). The report itself comes from the core
// (`print_booking_report`, #3066, AppModel.printReport); WebPrinter.qml (QtWebEngine) lays
// it out like WebKit does on the Mac.
//
// row: { id, account_id, account_name, date, amount_cents, shown_cents, currency, counterparty, purpose, category,
//        note, income_cents, expense_cents }
QtObject {
    readonly property var directions: [
        { id: "all", title: qsTr("Einnahmen und Ausgaben") },
        { id: "income", title: qsTr("Nur Einnahmen") },
        { id: "expenses", title: qsTr("Nur Ausgaben") }
    ]
    readonly property var logos: [
        { id: "off", title: qsTr("Kein Logo") },
        { id: "header", title: qsTr("In der Kopfzeile") },
        { id: "watermark", title: qsTr("Als Wasserzeichen") }
    ]
    function directionTitle(d) { const x = directions.find(o => o.id === d); return x ? x.title : "" }
    function includes(direction, cents) { return direction === "income" ? cents > 0 : direction === "expenses" ? cents < 0 : true }

    /// PrintRow.init(_ b: Booking). `b.kpi`: the booking's `BookingKpiShare` from the core
    /// (ADR 0003) – what it adds to the income and expense tiles; the printout never splits a
    /// booking by the sign of its amount.
    function rowFromBooking(b) {
        const name = b.merchant && b.merchant.name ? b.merchant.name : b.counterparty
        return { id: b.id, account_id: b.account_id, account_name: b.account_name, date: b.booking_date,
                 amount_cents: b.amount_cents, shown_cents: b.shown_cents ?? null, currency: b.currency, counterparty: name,
                 purpose: b.clean_purpose !== "" ? b.clean_purpose : b.purpose,
                 category: b.category_path, note: b.note,
                 // CSV only (#831): counterparty IBAN and tag names
                 counterparty_iban: b.counterparty_iban || "", tag_names: (b.tags || []).map(t => t.name),
                 income_cents: b.kpi ? b.kpi.income_cents : 0, expense_cents: b.kpi ? b.kpi.expense_cents : 0 }
    }

    /// Amount counted and printed: the filtered share of a split booking (#1662), else the whole amount.
    function displayCents(r) { return r.shown_cents ?? r.amount_cents }

    /// Rows after the direction filter, in print order.
    function rows(list, options) {
        return list.filter(r => includes(options.direction, displayCents(r))).sort((a, b) => {
            if (a.date !== b.date) return options.newest_first ? (a.date > b.date ? -1 : 1) : (a.date < b.date ? -1 : 1)
            return options.newest_first ? b.id - a.id : a.id - b.id
        })
    }

    /// Linux addition: about how many A4 pages `n` rows fill (measured: 44,474 demo bookings
    /// with the default options gave 1,729 pages, about 26 rows a page). For the hint in the
    /// print dialog and while the report is laid out, which takes about a minute at that size.
    /// PrintReport.initialSelection (#3157): the rows checked when the dialog opens. A single focused
    /// booking is not a multi-selection; deciding before intersecting keeps marked bookings that are
    /// not in the list from broadening a multi-selection to the whole list (#3146).
    function initialSelection(list, marked) {
        const multiple = Object.keys(marked).length > 1
        const s = {}
        for (const r of list) if (!multiple || marked[r.id]) s[r.id] = true
        return s
    }
    function pageEstimate(n) { return Math.max(1, Math.ceil(n / 26)) }

    /// Currency of the totals, as in the printout (#3098): EUR when a row is in EUR, else the
    /// first code alphabetically; never the first row's, which changes with the sort order.
    function totalsCurrency(list) {
        const codes = list.map(r => r.currency || "EUR")
        return codes.length === 0 || codes.includes("EUR") ? "EUR" : codes.sort()[0]
    }

    /// Income and expenses of `list` in `currency` only (#569); "Summe" stays the movement of the account.
    function totals(list, currency) {
        let income = 0, expense = 0, net = 0
        for (const r of list) {
            if ((r.currency || "EUR") !== (currency || "EUR")) continue
            income += r.income_cents || 0; expense += r.expense_cents || 0; net += displayCents(r)
        }
        return { income: income, expense: expense, net: net }
    }

    /// Fixed German day for export period labels (independent of the UI language).
    function statementDate(iso) {
        const d = Fmt.date(iso)
        return d ? d.toLocaleDateString(Qt.locale("de_DE"), "dd.MM.yyyy") : iso
    }
    /// The currencies of `list` other than `primary` (#569), by code: [{ currency, net }] with the
    /// sum of their amounts (like the „Summe“ line); a currency summing to zero is left out.
    function extraCurrencies(list, primary) {
        const nets = {}
        for (const r of list) {
            const c = r.currency || "EUR"
            if (c !== (primary || "EUR")) nets[c] = (nets[c] || 0) + displayCents(r)
        }
        return Object.keys(nets).filter(c => nets[c] !== 0).sort().map(c => ({ currency: c, net: nets[c] }))
    }
}
