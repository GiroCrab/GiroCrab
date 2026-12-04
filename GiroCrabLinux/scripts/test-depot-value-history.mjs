// Depot value history (#578, #761): the pure QML functions of DepotValueHistory.qml and the
// merged positions of DepotMetrics.qml, run in node.
// Run: node --test GiroCrabLinux/scripts/test-depot-value-history.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

/// The functions `names` of a QML singleton as plain JavaScript in one context.
function load(file, names) {
    const source = readFileSync(new URL(`../qml/${file}`, import.meta.url), "utf8");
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
    const context = { qsTr: (s) => s };
    vm.runInNewContext(names.map(body).join("\n") + `\nthis.f = { ${names.join(", ")} }`, context);
    return context.f;
}

const history = load("DepotValueHistory.qml", ["drawn", "segments"]);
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
