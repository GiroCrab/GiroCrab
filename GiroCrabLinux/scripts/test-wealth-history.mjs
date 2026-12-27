// Vermögen › Alles › Gesamtverlauf (#3728): which series, line and label WealthView.historyPlan picks
// for „Nur Summe“ / „Aufgeteilt“ and the liabilities switch, run in node.
// Run: node --test GiroCrabLinux/scripts/test-wealth-history.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const source = readFileSync(new URL("../qml/WealthView.qml", import.meta.url), "utf8");
const start = source.indexOf("function historyPlan(");
let depth = 0, end = source.indexOf("{", start);
for (let i = end; i < source.length; i++) {
    if (source[i] === "{") depth++;
    if (source[i] === "}" && --depth === 0) { end = i + 1; break; }
}
const context = { qsTr: (s) => s };
vm.runInNewContext(source.slice(start, end) + "\nthis.historyPlan = historyPlan", context);
const plan = (...args) => context.historyPlan(...args);
const available = [{ id: "cash" }, { id: "liabilities" }];

test("only the sum: no series, the net line with the liabilities", () => {
    const p = plan(false, true, false, available);
    assert.equal(p.series.length, 0);
    assert.equal(p.lineKey, "net_cents");
    assert.equal(p.lineLabel, "Nettovermögen");
});

test("only the sum without the liabilities: gross line named „Vermögenswerte“", () => {
    const p = plan(false, false, false, available);
    assert.equal(p.series.length, 0);
    assert.equal(p.lineKey, "gross_cents");
    assert.equal(p.lineLabel, "Vermögenswerte");
});

test("split keeps the available series, the line follows the switch", () => {
    const p = plan(true, true, false, available);
    assert.deepEqual(Array.from(p.series, s => s.id), ["cash", "liabilities"]);
    assert.equal(p.lineKey, "net_cents");
    assert.equal(plan(true, false, false, available).lineKey, "gross_cents");
});

test("hidden direct property names the line „ohne Immobilien“", () => {
    assert.equal(plan(true, true, true, available).lineLabel, "Nettovermögen ohne Immobilien");
    assert.equal(plan(false, false, true, available).lineLabel, "Vermögenswerte ohne Immobilien");
});

// WealthHistoryChart.domain: the plot range holds every stack edge, also a negative cash day.
test("the split range reaches a negative cash edge", () => {
    const chart = readFileSync(new URL("../qml/WealthHistoryChart.qml", import.meta.url), "utf8");
    const at = chart.indexOf("readonly property var domain: {");
    let open = chart.indexOf("{", at), d = 0, close = open;
    for (let i = open; i < chart.length; i++) {
        if (chart[i] === "{") d++;
        if (chart[i] === "}" && --d === 0) { close = i; break; }
    }
    const shown = [{ key: "cash_cents" }, { key: "tangibles_cents" }];
    const ctx = { points: [{ cash_cents: -10_000, tangibles_cents: 20_000, gross_cents: 10_000, net_cents: 10_000 }],
                  shown, below: null, hasLine: true, lineKey: "net_cents", topOf: (p) => p.gross_cents };
    vm.runInNewContext("this.domain = (function(){" + chart.slice(open + 1, close) + "})()", ctx);
    assert.ok(ctx.domain.lo < -10_000, `lo ${ctx.domain.lo}`);
    assert.ok(ctx.domain.hi >= 10_000);
});
