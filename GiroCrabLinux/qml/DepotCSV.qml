pragma Singleton
import QtQuick

// DepotCSV.swift: CSV of a depot's positions or activities, as shown (search, period and filter
// applied). Same dialect as the booking export: UTF-8 with BOM, semicolon, decimal comma, CRLF, and
// a guard against spreadsheet formulas (`=`, `+`, `-`, `@` at the start of a text).
QtObject {
    function field(value, text) {
        value = String(value === null || value === undefined ? "" : value)
        let s = value.replace(/[\r\n]/g, " ")
        if (text !== false && value !== "" && "=+-@\t\r".indexOf(value[0]) >= 0) s = "'" + s
        if (s.indexOf(";") >= 0 || s.indexOf("\"") >= 0) return "\"" + s.replace(/"/g, "\"\"") + "\""
        return s
    }

    /// Default file name: account, what is exported, the year filter if one is set, and the day
    /// ("Welt-Depot-ETF_Aktivitaeten_2026_2026-12-17"). Spaces and characters a file name cannot carry
    /// become hyphens, also `#`, `%` and `?`: the name goes into the save dialog as part of a URL,
    /// where they would end or change it.
    function filename(account, kind, year, date) {
        const cleaned = String(account || "").split(/[\/\\:\n\r\t #%?]/).filter(x => x !== "").join("-")
        const d = date || new Date()
        const day = [d.getFullYear(), String(d.getMonth() + 1).padStart(2, "0"), String(d.getDate()).padStart(2, "0")].join("-")
        return [cleaned === "" ? "Depot" : cleaned, kind].concat(year !== null && year !== undefined ? [String(year)] : []).concat([day]).join("_")
    }

    /// `-1234,56`: German decimal comma, no grouping.
    function amount(cents) {
        const a = Math.abs(cents)
        return (cents < 0 ? "-" : "") + Math.floor(a / 100) + "," + String(a % 100).padStart(2, "0")
    }

    /// Quantities keep up to six decimals (savings plans buy fractions), without trailing zeros.
    function quantity(q) { return q.toFixed(6).replace(/0+$/, "").replace(/\.$/, "").replace(".", ",") }

    function percent(p) { return p.toFixed(2).replace(".", ",") }

    function documentOf(header, rows) {
        const head = header.map(h => field(h, false)).join(";")
        return "﻿" + [head].concat(rows.map(r => r.join(";"))).join("\r\n") + "\r\n"
    }

    function activities(items, currency) {
        const header = [qsTr("Datum"), qsTr("Wertpapier"), "ISIN", "WKN", qsTr("Art"), qsTr("Menge"), qsTr("Kurs"),
                        qsTr("Bruttobetrag"), qsTr("Gebühren"), qsTr("Steuern"), qsTr("Währung"), qsTr("Buchungstext")]
        return documentOf(header, items.map(t => [
            field(t.booking_date, false), field(t.name), field(t.isin), field(t.wkn),
            field(DepotMetrics.kindTitle(t), false), quantity(t.quantity), amount(t.price_cents),
            amount(t.value_cents), amount(DepotMetrics.feeCents(t)), amount(DepotMetrics.taxCents(t)),
            field(t.currency !== "" ? t.currency : currency), field(t.booking_text)
        ]))
    }

    /// Price and quantity as the table shows them: a bond quotes a percentage of its nominal amount
    /// (98,50 is 98,50 %, not 98,50 €), so the unit of the quantity and of the price go along.
    function positions(items, currency) {
        const header = [qsTr("Wertpapier"), "ISIN", "WKN", qsTr("Menge"), qsTr("Mengeneinheit"), qsTr("Einstandskurs"), qsTr("Kurs"),
                        qsTr("Kurseinheit"), qsTr("Wert"), qsTr("Gewinn/Verlust"), qsTr("Gewinn/Verlust %"), qsTr("Anlageklasse"),
                        qsTr("Instrument"), qsTr("Währung")]
        return documentOf(header, items.map(p => {
            const h = p.holding, price = priceColumns(p, currency), c = p.asset.classification
            return [field(p.displayName), field(h.isin), field(h.wkn), quantity(h.quantity),
                    field(p.basis === "percentOfNominal" ? qsTr("Nominal") : qsTr("Stück"), false),
                    price.purchase, price.current, field(price.unit),
                    p.hidesValue ? "" : amount(h.value_cents), p.gain ? amount(p.gain.cents) : "",
                    p.gain && p.gain.percent !== null ? percent(p.gain.percent) : "",
                    field(AssetClassification.classTitle(c.asset_class), false),
                    field(AssetClassification.instrumentTitle(c.instrument), false), field(currency)]
        }))
    }

    /// Purchase and current price with their unit: "%" for a bond, the position's own currency where
    /// the table shows it, else the account currency; nothing where the table shows no price.
    function priceColumns(p, accountCurrency) {
        const h = p.holding
        if (p.hidesPrice || DepotMetrics.subcent(p, h)) return { purchase: "", current: "", unit: "" }
        if (p.basis === "percentOfNominal")
            return { purchase: h.purchase_price_cents > 0 ? percent(h.purchase_price_cents / 100) : "",
                     current: percent(h.current_price_cents / 100), unit: "%" }
        const trade = DepotMetrics.nativeCurrency(h, accountCurrency)
        if (trade !== null && DepotMetrics.has(h.native_price_cents))
            return { purchase: DepotMetrics.has(h.native_purchase_price_cents) ? amount(h.native_purchase_price_cents) : "",
                     current: amount(h.native_price_cents), unit: trade }
        return { purchase: h.purchase_price_cents > 0 ? amount(h.purchase_price_cents) : "",
                 current: amount(h.current_price_cents), unit: accountCurrency }
    }
}
