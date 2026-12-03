// Depot value history (#578, #761): the pure QML functions of DepotValueHistory.qml and the
// merged positions of DepotMetrics.qml, run in node.
// Run: node --test GiroCrabLinux/scripts/test-depot-value-history.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

/// The functions `names` of a QML singleton as plain JavaScript in one context.
const qml = (file) => readFileSync(new URL(`../qml/${file}`, import.meta.url), "utf8");

function load(file, names) {
    const source = qml(file);
    const body = (name) => {
        const marker = `function ${name}(`;
        assert.ok(source.includes(marker), marker);
        const start = source.indexOf("{", source.indexOf(marker));
        let depth = 1, end = start + 1;
        for (; depth && end < source.length; end++) {
            if (source[end] === "{") depth++;
            if (source[end] === "}") depth--;
        }
        return source.slice(source.indexOf(marker), end);
    };
    const context = {};
    vm.runInNewContext(`String.prototype.arg = function (value) {
        return this.replace(/%[1-9]/, value);
    }; this.qsTr = (s) => s;`, context);
    vm.runInNewContext(names.map(body).join("\n") + `\nthis.f = { ${names.join(", ")} }`, context);
    return context.f;
}

const history = load("DepotValueHistory.qml", ["drawn", "segments", "inPeriod", "assetPoints", "coverageNote"]);
/// Dates of points from the other context, as an array of this one.
const dates = (points) => Array.from(points, p => p.date);
const point = (date, value, covered, total = 2) => ({ date, value_cents: value, covered_depots: covered, total_depots: total });

test("an unchanged partial stretch keeps its last day before full coverage starts", () => {
    const january = Array.from({ length: 31 }, (_, i) => point(`2026-01-${String(i + 1).padStart(2, "0")}`, 1000, 1));
    const february = [point("2026-02-01", 2500, 2), point("2026-02-02", 2600, 2)];
    const segments = history.segments(history.drawn([...january, ...february]));
    assert.equal(segments.length, 2);
    assert.deepEqual(dates(segments[0]), ["2026-01-01", "2026-01-31"], "the dashed stretch spans January");
    assert.deepEqual(dates(segments[1]), ["2026-02-01", "2026-02-02"]);
});

test("equal values collapse, the last day stays", () => {
    const points = [point("2026-03-01", 5, 2), point("2026-03-02", 5, 2), point("2026-03-03", 5, 2)];
    assert.deepEqual(dates(history.drawn(points)), ["2026-03-01", "2026-03-03"]);
});

test("thinning keeps both ends of every coverage run", () => {
    const points = [];
    for (let i = 0; i < 400; i++) points.push(point(`d${String(i).padStart(4, "0")}`, i, i < 201 ? 1 : 2));
    const thinned = history.drawn(points, 50);
    assert.ok(thinned.length < 120, `thinned to ${thinned.length}`);
    for (const date of ["d0000", "d0200", "d0201", "d0399"])
        assert.ok(thinned.some(p => p.date === date), date);
});

// Run the chart bindings against the same singleton methods they use in Qt.
const chart = qml("AssetValueChart.qml");
const period = chart.match(/^        period: ([\s\S]*?)\n        Sensitive/m)[1];
const coverage = chart.match(/readonly property string coverageNote: (.+)/)[1];
const tangible = qml("TangibleAccountDetailView.qml").match(/chartContent: (\{[\s\S]*?\n        \})/)[1];

test("the chart keeps an upper bound without a lower bound", () => {
    const points = [point("2026-03-01", 5, 2), point("2026-03-02", 5, 2)];
    const content = { kind: "depot", from: null, to: "2026-03-31" };
    const context = { vc: { content, points }, Fmt: { date: (iso) => new Date(iso) }, Date };
    assert.deepEqual(Array.from(vm.runInNewContext(period, context)), [
        new Date("2026-03-01"), new Date("2026-03-31"),
    ]);
    content.from = "2026-02-01";
    content.to = null;
    const before = Date.now();
    const [start, end] = vm.runInNewContext(period, context);
    assert.deepEqual(start, new Date("2026-02-01"));
    assert.ok(end.getTime() >= before && end.getTime() <= Date.now());
    content.from = null;
    assert.equal(vm.runInNewContext(period, context), null);
    content.to = "2026-03-31";
    context.vc.points = [];
    assert.equal(vm.runInNewContext(period, context), null);
});

test("a single partial valuation still shows the coverage note", () => {
    const context = { drawsChart: false, points: [point("2026-03-01", 5, 1)], DepotValueHistory: history };
    assert.equal(vm.runInNewContext(coverage, context), "Teilsumme · 1 von 2 Depots");
    context.points = [];
    assert.equal(vm.runInNewContext(coverage, context), "");
});

test("a selected tangible asset keeps post-sale zeros and drops pre-acquisition zeros", () => {
    const AppModel = {
        selectedAssetHistory: [0, 500, 0, 0].map((balance_cents, i) => ({ date: `2026-03-0${i + 1}`, balance_cents })),
        periodRange: () => ["2026-03-03", null],
    };
    const context = { AppModel, tv: { item: {} }, DepotValueHistory: history };
    const evaluate = () => vm.runInNewContext(`(() => ${tangible})()`, context).points;
    assert.deepEqual(dates(evaluate()), ["2026-03-03", "2026-03-04"]);
    assert.ok(evaluate().every(p => p.value_cents === 0));
    AppModel.periodRange = () => [null, "2026-03-02"];
    assert.deepEqual(dates(evaluate()), ["2026-03-02"]);
});

const metrics = load("DepotMetrics.qml", ["has", "makeGain", "displayName", "compositionKey", "mergedPositions"]);
const position = (value, native, currency) => {
    const holding = { isin: "US0378331005", wkn: "", name: "Apple", currency, quantity: 1, value_cents: value,
                      native_value_cents: native, native_price_cents: native };
    return { holding, asset: { holding, classification: {}, asset_item_id: null }, basis: null, gain: null, share: null, hidesPrice: false };
};

test("the same USD security in two depots adds up its USD values", () => {
    const [merged] = metrics.mergedPositions([position(9000, 10000, "USD"), position(18000, 20000, "USD")]);
    assert.equal(merged.holding.value_cents, 27000);
    assert.equal(merged.holding.native_value_cents, 30000);
});

test("without a trading-currency value in every depot only the depot-currency sum shows", () => {
    const [merged] = metrics.mergedPositions([position(9000, 10000, "USD"), position(18000, null, "USD")]);
    assert.equal(merged.holding.value_cents, 27000);
    assert.equal(merged.holding.native_value_cents, null);
    assert.equal(merged.holding.native_price_cents, null);
});

test("trading values in different currencies are never added", () => {
    const [merged] = metrics.mergedPositions([position(9000, 10000, "USD"), position(18000, 20000, "CHF")]);
    assert.equal(merged.holding.native_value_cents, null);
});
