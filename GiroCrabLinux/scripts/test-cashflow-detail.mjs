import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Cashflow › the bookings behind a bar (#2272, PlanningUI.swift › CashflowBookingDetailSheet).
const source = readFileSync(new URL("../qml/CashflowDetail.qml", import.meta.url), "utf8");
function fn(name) {
    const at = source.indexOf(`    function ${name}(`);
    assert.ok(at >= 0, name);
    const start = source.indexOf("{", source.indexOf(")", at));
    let depth = 1, end = start + 1;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    return source.slice(at, end);
}
function model(rows, opts = {}) {
    const ctx = { rows, selection: { expectedCents: 0 }, categoryFilter: "all", categorySort: "alphabetical", bookingSort: "newest",
                  qsTr: s => s, Fmt: { money: (c, cur) => `${(c / 100).toFixed(2)} ${cur}` }, ...opts };
    vm.createContext(ctx);
    vm.runInContext(["categoryKey", "groups", "names", "sum", "formattedTotal", "sortedCategories", "visibleRows", "headerTotal", "title"].map(fn).join("\n"), ctx);
    return ctx;
}
/// Arrays from the vm context have another Array prototype.
const plain = x => JSON.parse(JSON.stringify(x));
let next = 1;
const row = (cents, cat, date = "2026-11-01", o = {}) => ({ contribution_cents: cents, booking: { id: next++, booking_date: date, currency: "EUR",
    category_id: cat ? cat[0] : null, category_name: cat ? cat[1] : "", category_path: cat ? cat[2] || cat[1] : "",
    counterparty: "", merchant_name: "", booking_text: "", ...o } });
const food = [1, "Lebensmittel"], fuel = [2, "Tanken"], foodHoliday = [3, "Lebensmittel", "Urlaub › Lebensmittel"];

test("categories group the rows, a shared name gets its path, „Ohne Kategorie“ comes first", () => {
    const rows = [row(500, food), row(300, foodHoliday), row(800, fuel), row(100, null), row(200, food)];
    const m = model(rows);
    const g = m.groups(rows), n = m.names(g);
    assert.equal(n["1"], "Lebensmittel");
    assert.equal(n["3"], "Urlaub › Lebensmittel");
    assert.equal(n.none, "Ohne Kategorie");
    assert.deepEqual(plain(m.sortedCategories(g, n)), ["none", "1", "2", "3"]);
    m.categorySort = "amount";
    assert.deepEqual(plain(m.sortedCategories(g, n)), ["2", "1", "3", "none"]);
    m.categorySort = "count";
    assert.equal(m.sortedCategories(g, n)[0], "1");
});

test("the category filter and the booking order", () => {
    const a = row(500, food, "2026-11-03"), b = row(900, food, "2026-11-01"), c = row(100, null, "2026-11-02"), d = row(500, food, "2026-11-03");
    const m = model([a, b, c, d]);
    assert.deepEqual(plain(m.visibleRows(m.rows).map(r => r.booking.id)), [a, d, c, b].map(r => r.booking.id));
    m.bookingSort = "oldest";
    assert.deepEqual(plain(m.visibleRows(m.rows).map(r => r.booking.id)), [b, c, a, d].map(r => r.booking.id));
    m.bookingSort = "largest";
    assert.deepEqual(plain(m.visibleRows(m.rows).map(r => r.booking.id)), [b, a, d, c].map(r => r.booking.id));
    m.bookingSort = "smallest";
    m.categoryFilter = 1;
    assert.deepEqual(plain(m.visibleRows(m.rows).map(r => r.booking.id)), [a, d, b].map(r => r.booking.id));
    m.categoryFilter = "none";
    assert.deepEqual(plain(m.visibleRows(m.rows)), [c]);
});

test("sums stay per currency (#569); a refund lowers the expense sum", () => {
    const m = model([row(1000, food), row(-250, food), row(400, fuel, "2026-11-01", { currency: "CHF" })]);
    assert.equal(m.formattedTotal(m.rows), "4.00 CHF · 7.50 EUR");
    assert.equal(m.formattedTotal(m.rows.slice(0, 2)), "7.50 EUR");
    assert.equal(m.formattedTotal([]), "—");
    const one = model([row(1000, food)], { selection: { expectedCents: 1234 } });
    assert.equal(one.headerTotal(), "12.34 EUR", "the bar's figure");
    assert.equal(one.formattedTotal([]), "0.00 EUR");
});

test("a row is titled by the counterparty, else the merchant, else the booking text", () => {
    const m = model([]);
    assert.equal(m.title({ counterparty: "Stadtwerke", merchant_name: "x", booking_text: "y" }), "Stadtwerke");
    assert.equal(m.title({ counterparty: "", merchant_name: "REWE", booking_text: "y" }), "REWE");
    assert.equal(m.title({ counterparty: "", merchant_name: "", booking_text: "Lastschrift" }), "Lastschrift");
});
