import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Sortierung der Depot-Aktivitäten (#3096, DepotMetrics.qml › sortedActivities, DepotActivities.sorted
// in DepotMetrics.swift): amounts of different currencies are never compared, rows without an
// amount come last, equal rows keep the store's order (newest first).
const source = readFileSync(new URL("../qml/DepotMetrics.qml", import.meta.url), "utf8");
function extract(name) {
    const start = source.indexOf(`function ${name}(`);
    assert.ok(start >= 0, name);
    let depth = 0;
    for (let i = source.indexOf("{", start); i < source.length; i++) {
        if (source[i] === "{") depth++;
        else if (source[i] === "}" && --depth === 0) return source.slice(start, i + 1);
    }
    throw new Error(name);
}
const ctx = { qsTr: s => s };
vm.createContext(ctx);
// like Qt 6.6: localeCompare reads only the other string, `numeric` and `sensitivity` are ignored
vm.runInContext(`{ const plain = String.prototype.localeCompare;
    String.prototype.localeCompare = function (other) { return plain.call(this, other, "de", { sensitivity: "variant" }); }; }`, ctx);
for (const f of ["kindTitle", "feeCents", "taxCents", "activityStartsAscending", "toggledActivitySort", "naturalCompare", "activityName", "sortedActivities", "inPeriod", "inYear", "activityYears"])
    vm.runInContext(extract(f), ctx);

let next = 0;
const tx = (name, date, direction, value, currency = "EUR", fees = 0, taxes = 0) =>
    ({ id: String(next++), name, isin: "", wkn: "", booking_date: date, direction, value_cents: value, currency, fees_cents: fees, taxes_cents: taxes });
const ids = (items, key, ascending) => ctx.sortedActivities(items, { key, ascending }).map(t => t.name).join(" ");

test("the gross amount keeps currencies apart, euro first, cost lines last", () => {
    const items = [tx("a", "2026-03-01", "Buy", 5000), tx("b", "2026-02-01", "Buy", 90000, "USD"), tx("c", "2026-01-01", "Fee", 300),
                   tx("d", "2026-01-15", "Sell", 20000), tx("e", "2026-01-10", "Buy", 100, "CHF")];
    assert.equal(ids(items, "value", false), "d a e b c");
    assert.equal(ids(items, "value", true), "a d e b c");
});

test("fees and taxes sort by their own figures, rows without them last", () => {
    const items = [tx("a", "2026-03-01", "Buy", 5000, "EUR", 100), tx("b", "2026-02-01", "Fee", 0, "EUR", 700), tx("c", "2026-01-01", "Buy", 1),
                   tx("d", "2026-01-02", "Tax", -250)];
    assert.equal(ids(items, "fees", false), "b a d c");
    assert.equal(ids(items, "taxes", false), "d a b c");
});

test("texts and dates, ties stay newest first", () => {
    const items = [tx("Beta", "2026-01-05", "Buy", 1), tx("alpha 10", "2026-01-04", "Sell", 1), tx("alpha 9", "2026-01-04", "Buy", 1),
                   tx("Beta", "2026-01-06", "Dividend", 1)];
    assert.equal(ids(items, "security", true), "alpha 9 alpha 10 Beta Beta");
    assert.equal(ctx.sortedActivities(items, { key: "security", ascending: true }).slice(2).map(t => t.booking_date).join(), "2026-01-06,2026-01-05");
    assert.equal(ids(items, "date", true), "alpha 10 alpha 9 Beta Beta");
    assert.equal(ids(items, "kind", true), "Beta Beta alpha 9 alpha 10");
});

test("numbers compare by value and case does not count", () => {
    assert.ok(ctx.naturalCompare("alpha 9", "alpha 10") < 0);
    assert.ok(ctx.naturalCompare("Fonds 2 B", "fonds 2 a") > 0);
    assert.equal(ctx.naturalCompare("Beta", "beta"), 0);
    assert.ok(ctx.naturalCompare("a", "a 1") < 0);
    const items = [tx("beta", "2026-01-05", "Buy", 1), tx("Beta", "2026-01-06", "Buy", 1)];
    assert.equal(ctx.sortedActivities(items, { key: "security", ascending: true }).map(t => t.booking_date).join(), "2026-01-06,2026-01-05");
});

test("a new column starts at A for texts, at the top for dates and amounts", () => {
    assert.deepEqual({ ...ctx.toggledActivitySort({ key: "date", ascending: false }, "security") }, { key: "security", ascending: true });
    assert.deepEqual({ ...ctx.toggledActivitySort({ key: "date", ascending: false }, "fees") }, { key: "fees", ascending: false });
    assert.deepEqual({ ...ctx.toggledActivitySort({ key: "fees", ascending: false }, "fees") }, { key: "fees", ascending: true });
});

test("year filter: calendar year of the booking date, years of the period newest first", () => {
    const items = [tx("a", "2026-03-01", "Buy", 1), tx("b", "2025-12-31", "Buy", 1), tx("c", "2024-01-02", "Sell", 1), tx("d", "", "Fee", 1)];
    for (const t of items) t.account_id = 7;
    const other = Object.assign(tx("e", "2023-05-05", "Buy", 1), { account_id: 8 });
    assert.equal(ctx.inYear(items, 2025).map(t => t.name).join(" "), "b");
    assert.equal(ctx.inYear(items, null).length, 4);
    assert.deepEqual([...ctx.activityYears(items.concat([other]), 7, null, null)], [2026, 2025, 2024]);
    assert.deepEqual([...ctx.activityYears(items, 7, "2025-01-01", null)], [2026, 2025]);
});
