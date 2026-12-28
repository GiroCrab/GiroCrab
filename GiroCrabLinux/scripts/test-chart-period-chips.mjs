import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Zeitraum-Chips über dem Wertverlauf (ChartPeriodChips.swift, #2908): which chip names the app's
// period, and the period title of the "3J" chip.
const read = name => readFileSync(new URL(`../qml/${name}`, import.meta.url), "utf8");
function fn(source, signature) {
    const marker = `function ${signature}`;
    assert.ok(source.includes(marker), marker);
    const start = source.indexOf("{", source.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    return `function ${signature} {${source.slice(start + 1, end - 1)}}`;
}
const chips = read("ChartPeriodChips.qml"), model = read("AppModel.qml");
const ctx = { qsTr: s => s, Fmt: { locale: "de" } };
vm.createContext(ctx);
vm.runInContext(`String.prototype.arg = function (v) { return this.replace(/%\\d/, String(v)) };
${fn(chips, "chips(now)")}
${fn(chips, "selected(period, forDepot, now)")}
${fn(model, "periodTitleOf(p)")}`, ctx);
const now = new Date(2026, 11, 15);

test("the chips are the rolling windows, this year and the whole period", () => {
    assert.deepEqual([...ctx.chips(now)].map(c => c.id), ["days:30", "days:90", "year:2026", "months12", "days:1095", "all"]);
    assert.deepEqual([...ctx.chips(now)].map(c => c.title), ["1M", "3M", "YTD", "1J", "3J", "Max"]);
});

test("a chip is marked only while it names the period; the calendar names the rest", () => {
    assert.equal(ctx.selected("days:90", false, now), "days:90");
    assert.equal(ctx.selected("year:2026", false, now), "year:2026");
    // last year, a month or a custom range: no chip, the calendar shows its title
    assert.equal(ctx.selected("year:2025", false, now), "");
    assert.equal(ctx.selected("month:2026:11", false, now), "");
    assert.equal(ctx.selected("custom", false, now), "");
});

test("a depot shows „since last salary“ as the whole period, other assets do not", () => {
    assert.equal(ctx.selected("sinceSalary", true, now), "all");
    assert.equal(ctx.selected("sinceSalary", false, now), "");
});

test("the 3J chip's period is titled in years, other day windows in days", () => {
    assert.equal(ctx.periodTitleOf("days:1095"), "3 Jahre");
    assert.equal(ctx.periodTitleOf("days:730"), "2 Jahre");
    assert.equal(ctx.periodTitleOf("days:90"), "90 Tage");
    assert.equal(ctx.periodTitleOf("days:400"), "400 Tage");
});
