import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Depot › Sparpläne (DepotPlansHeader.swift, #3019): the pure functions of DepotPlans.qml, as in DepotPlansTests.
const source = readFileSync(new URL("../qml/DepotPlans.qml", import.meta.url), "utf8");
const names = [...source.matchAll(/^    function (\w+)\(/gm)].map(m => m[1]);
const body = name => {
    const marker = `function ${name}(`;
    const start = source.indexOf("{", source.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    return source.slice(source.indexOf(marker), end);
};
const ctx = { qsTr: s => s };
vm.createContext(ctx);
vm.runInContext(`String.prototype.arg = function (v) { return this.replace(/%\\d/, String(v)) };
${names.map(body).join("\n")}
this.f = { ${names.join(", ")} }`, ctx);
const P = ctx.f;
const plain = v => JSON.parse(JSON.stringify(v));
const now = new Date(2026, 11, 11);

test("the window follows the period", () => {
    // since the start of the year: January to December, ending this month
    assert.deepEqual(plain(P.window("2026-01-01", "2026-12-31", null, now)), { months: 12, endOffset: 0 });
    // a past year ends twelve months back
    assert.deepEqual(plain(P.window("2025-01-01", "2025-12-31", null, now)), { months: 12, endOffset: 12 });
    // the whole period starts at the first activity
    assert.deepEqual(plain(P.window(null, null, "2024-03-08", now)), { months: 34, endOffset: 0 });
    // without any activity: this month only; a very long period is capped
    assert.deepEqual(plain(P.window(null, null, null, now)), { months: 1, endOffset: 0 });
    assert.deepEqual(plain(P.window("1990-01-01", null, null, now, 120)), { months: 120, endOffset: 0 });
    // a future end stops at this month
    assert.deepEqual(plain(P.window("2026-07-01", "2027-06-30", null, now)), { months: 6, endOffset: 0 });
    assert.equal(P.earliest([{ booking_date: "2025-02-03" }, { booking_date: "2024-03-08" }, { booking_date: "" }]), "2024-03-08");
    assert.notEqual(P.key(["2026-01-01", null]), P.key([null, "2026-01-01"]));
});

test("the grid pages within the period, newest first", () => {
    const months = Array.from({ length: 12 }, (_, i) => `2026-${String(i + 1).padStart(2, "0")}`);
    const newest = P.page(months, 6, 0);
    assert.deepEqual(plain(newest.shown), months.slice(6));
    assert.ok(newest.earlier && !newest.later);
    const older = P.page(months, 6, 6);
    assert.deepEqual(plain(older.shown), months.slice(0, 6));
    assert.ok(!older.earlier && older.later);
    // paging past the start stops at the first full page; a period shorter than a page shows it whole
    assert.deepEqual(plain(P.page(months, 9, 9).shown), months.slice(0, 9));
    assert.equal(P.page(months, 9, 9).back, 3);
    const short = P.page(months.slice(0, 3), 6, 0);
    assert.equal(short.shown.length, 3);
    assert.ok(!short.earlier && !short.later);
});

const plan = (name, isin, monthly, active, amounts, months) => ({
    merchant: { name, isin, wkn: "" }, monthly_cents: monthly, active,
    executions: months.map((m, i) => ({ month: m, amount_cents: amounts[i] })) });
const months6 = ["2026-07", "2026-08", "2026-09", "2026-10", "2026-11", "2026-12"];

test("the search keeps the matching plans and their total", () => {
    const d = { months: months6, total_monthly_cents: 150,
                plans: [plan("Vanguard FTSE All-World", "IE00B3RBWM25", 100, true, [0, 0, 0, 0, 0, 0], months6),
                        plan("iShares Core MSCI World", "IE00B4L5Y983", 50, true, [0, 0, 0, 0, 0, 0], months6)] };
    assert.equal(P.matching(d, "").plans.length, 2);
    const one = P.matching(d, "vanguard");
    assert.equal(one.plans.length, 1);
    assert.equal(one.total_monthly_cents, 100);
    assert.equal(P.matching(d, "ie00b4l5").plans[0].merchant.name, "iShares Core MSCI World");
    assert.equal(P.matching(d, "gibt es nicht").plans.length, 0);
});

test("the figures count paused months only between runs", () => {
    // plan 1 starts in month 3 (no pause before it) and skips month 5
    const d = { months: months6, total_monthly_cents: 150,
                plans: [plan("A", "A1", 100, true, [0, 0, 100, 100, 0, 100], months6),
                        plan("B", "B1", 50, false, [50, 50, 50, 50, 50, 50], months6)] };
    const f = P.figures(d);
    assert.equal(f.investedCents, 300 + 6 * 50);
    // calendar months with a run, not plans × months
    assert.equal(f.executedMonths, 6);
    assert.equal(f.pausedMonths, 1);
    assert.equal(f.months, 6);
    assert.equal(f.averageCents, 100);
    assert.equal(f.activePlans, 1);
    assert.equal(f.monthlyCents, 150);
    assert.equal(P.detail(f, c => `${c}`), "150 monatlich · Ø 100 je Monat im Zeitraum · 6 von 6 Monaten mit Ausführung · 1× ausgesetzt · 1 aktive Pläne");
});

test("the average is rounded to the nearest cent", () => {
    // 7.250,00 € in 12 months is 604,1666… €: 604,17 €, not cut to 604,16 €
    assert.equal(P.average(725000, 12), 60417);
    assert.equal(P.average(1, 2), 1);   // half a cent rounds up
    assert.equal(P.average(1, 3), 0);   // a third stays down
    assert.equal(P.average(1200, 2), 600);
    assert.equal(P.average(-1, 2), -1);
    assert.equal(P.average(500, 0), 0);
});

test("the header chart stacks each month by plan and its scale shows whole amounts", () => {
    const m3 = ["2026-10", "2026-11", "2026-12"];
    const d = { months: m3, total_monthly_cents: 150,
                plans: [plan("A", "A1", 100, true, [100, 0, 100], m3), plan("B", "B1", 50, true, [50, 50, 0], m3)] };
    assert.deepEqual(plain(P.monthBars(d)), [
        { month: "2026-10", parts: [{ plan: 0, cents: 100 }, { plan: 1, cents: 50 }], total: 150 },
        { month: "2026-11", parts: [{ plan: 1, cents: 50 }], total: 50 },
        // a month without any run keeps its place
        { month: "2026-12", parts: [{ plan: 0, cents: 100 }], total: 100 }]);
    assert.deepEqual(plain(P.axis(150)), { top: 200, ticks: [0, 100, 200] });
    assert.deepEqual(plain(P.axis(50000)), { top: 60000, ticks: [0, 20000, 40000, 60000] });
});

test("the share card splits the rate of the active plans", () => {
    const d = { months: months6, total_monthly_cents: 400,
                plans: [plan("A", "A1", 300, true, [0, 0, 0, 0, 0, 0], months6), plan("Old", "O1", 999, false, [0, 0, 0, 0, 0, 0], months6),
                        plan("B", "B1", 100, true, [0, 0, 0, 0, 0, 0], months6)] };
    // inactive plans are left out; a plan keeps its index (its colour)
    assert.deepEqual(plain(P.shares(d)), [{ plan: 0, name: "A", cents: 300, percent: 75 }, { plan: 2, name: "B", cents: 100, percent: 25 }]);
});
