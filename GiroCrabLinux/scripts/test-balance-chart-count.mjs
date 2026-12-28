// Balance chart of the Linux app: when the new points are fewer than before, QML re-evaluates
// bindings while `count` still holds the old number. Nothing may then read past the list.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const chart = readFileSync(new URL("../qml/BalanceChart.qml", import.meta.url), "utf8");
function bodyAfter(marker) {
    assert.ok(chart.includes(marker), marker);
    const start = chart.indexOf("{", chart.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < chart.length; end++) {
        if (chart[end] === "{") depth++;
        if (chart[end] === "}") depth--;
    }
    assert.equal(depth, 0);
    return chart.slice(start + 1, end - 1);
}
const functions = ["size()", "valueAt(i)", "dateAt(i)", "xAt(i)", "centerX(i)", "title(i)", "axisStride(units, labelWidth, steps)"];
const bindings = { stats: "readonly property var stats:", followed: "readonly property int followed:",
                   selectedIndex: "readonly property int selectedIndex:", axisMarks: "readonly property var axisMarks:" };

/// The chart while `count` is still the old 400 and the lists already are the new ones.
function staleChart(isBars, days) {
    const points = days.map(date => ({ date, balance_cents: 100 }));
    const s = vm.createContext({
        isBars, points, bars: isBars ? points.map(p => ({ start: p.date, last: p.date, average: 100 })) : [],
        count: 400, unit: "day", plotWidth: 600, slot: 10, follows: true, selectedDate: "2026-12-02",
        StreamFollow: { scrollFocusDay: "2026-12-02" }, Theme: { textScale: 1 }, Locale: {},
        Qt: { locale: () => ({ monthName: m => String(m) }) },
        Fmt: { date: d => new Date(d + "T12:00:00"), shortDay: d => String(d.getDate()), pattern: p => p, locale: "de-DE" },
    });
    vm.runInContext(functions.map(f => `function ${f} {${bodyAfter(`function ${f}`)}}`).join("\n"), s);
    for (const [name, marker] of Object.entries(bindings)) vm.runInContext(`function _${name}() {${bodyAfter(marker)}}`, s);
    return s;
}

for (const isBars of [false, true]) {
    test(`${isBars ? "bars" : "line"}: fewer points than count do not read past the list`, () => {
        const s = staleChart(isBars, ["2026-12-01", "2026-12-02", "2026-12-03"]);
        assert.deepEqual(Array.from(vm.runInContext("_axisMarks()", s), m => m.text), ["1"]);
        assert.ok(Number.isFinite(vm.runInContext("_stats().hi", s)));
        assert.equal(vm.runInContext("_followed()", s), 1);
        assert.equal(vm.runInContext("_selectedIndex()", s), 1);
        assert.equal(vm.runInContext("title(399)", s), "");
    });
    test(`${isBars ? "bars" : "line"}: no points at all`, () => {
        const s = staleChart(isBars, []);
        assert.equal(vm.runInContext("_axisMarks().length", s), 0);
        assert.equal(vm.runInContext("_followed()", s), -1);
        assert.equal(vm.runInContext("_selectedIndex()", s), -1);
        assert.ok(Number.isFinite(vm.runInContext("_stats().hi", s)));
        assert.equal(vm.runInContext("title(0)", s), "");
    });
}
