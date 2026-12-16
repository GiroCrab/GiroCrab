import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Einstandskurs und Vortag in der Positionstabelle (#3096, DepotMetrics.qml): a row spanning
// several depots shows the previous-day change only when every depot knows it and a cost price
// only when all agree; "Vortag" sorts by percent.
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
const ctx = {};
vm.createContext(ctx);
for (const f of ["has", "makeGain", "dayChange", "dayPercent", "compositionKey", "displayName", "compareNames", "mergedPositions", "sortedPositions"])
    vm.runInContext(extract(f), ctx);

function position(name, isin, value, prev, cost) {
    const h = { name, isin, wkn: "", quantity: 1, value_cents: value, prev_day_value_cents: prev, profit_loss_prev_day_cents: null,
                purchase_price_cents: cost, native_purchase_price_cents: null, currency: "EUR" };
    return { holding: h, asset: { holding: h, classification: {}, asset_item_id: null }, basis: "perUnit", gain: null, share: null,
             hidesPrice: false, hidesQuantity: false, hidesValue: false, displayName: name, identifier: isin, day: ctx.dayChange(h) };
}

test("a merged row adds up the previous day when every depot knows it", () => {
    const [row] = ctx.mergedPositions([position("A", "DE1", 11000, 10000, 500), position("A", "DE1", 5500, 5000, 500)]);
    assert.deepEqual({ ...row.day }, { cents: 1500, previousValueCents: 15000 });
    assert.equal(ctx.dayPercent(row.day), 10);
    assert.equal(row.holding.purchase_price_cents, 500);
});

test("a merged row drops the previous day and the cost price where depots differ", () => {
    const [row] = ctx.mergedPositions([position("A", "DE1", 11000, 10000, 500), position("A", "DE1", 5500, null, 600)]);
    assert.equal(row.day, null);
    assert.equal(row.holding.purchase_price_cents, 0);
});

test("Vortag sorts by percent, unknown last", () => {
    const items = [position("A", "DE1", 10100, 10000, 0), position("B", "DE2", 1100, 1000, 0), position("C", "DE3", 900, null, 0),
                   position("D", "DE4", 950, 1000, 0)];
    const names = sort => ctx.sortedPositions(items, sort).map(p => p.displayName).join("");
    assert.equal(names({ key: "day", ascending: false }), "BADC");
    assert.equal(names({ key: "day", ascending: true }), "DABC");
});
