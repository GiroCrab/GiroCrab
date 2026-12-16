import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Ausschüttungen (DistributionMetrics.swift, #3070): the pure functions of DistributionMetrics.qml.
const source = readFileSync(new URL("../qml/DistributionMetrics.qml", import.meta.url), "utf8");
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
const pad = n => String(n).padStart(2, "0");
const ctx = { qsTr: s => s, maxShown: 5,
              Qt: { formatDate: (d, f) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}` } };
vm.createContext(ctx);
vm.runInContext(`String.prototype.arg = function (v) { return this.replace(/%\\d/, String(v)) };
${names.map(body).join("\n")}
this.f = { ${names.join(", ")} }`, ctx);
const M = ctx.f;
const amounts = net => ({ net_cents: net, gross_cents: net, taxes_cents: 0, fees_cents: 0, count: 1 });
const all = [
    { currency: "EUR", months: [{ month: "2024-05", amounts: amounts(900) }, { month: "2026-02", amounts: amounts(5764) }, { month: "2026-05", amounts: amounts(9914) }] },
    { currency: "USD", months: [{ month: "2025-11", amounts: amounts(239) }, { month: "2026-11", amounts: amounts(400) }] }];

test("the figures are in euro, years and sums come from every currency apart", () => {
    assert.equal(M.currency(all), "EUR");
    assert.deepEqual([...M.years(all)], [2024, 2025, 2026]);
    const byMonth = M.netByMonth(all, "EUR");
    assert.equal(M.netOfYear(byMonth, 2026), 15678);
    assert.equal(M.netOfYear(byMonth, 2025), 0, "the USD payment is no euro");
    const other = M.otherCurrencyYears(all, "EUR");
    assert.equal(other.length, 1);
    assert.equal(other[0].currency, "USD");
    assert.equal(other[0].byYear["2026"], 400);
});

test("a year ends today; every year starts open for the core", () => {
    const today = new Date(2026, 11, 15);
    assert.deepEqual({ ...M.bounds(2025, today) }, { from: "2025-01-01", to: "2025-12-31" });
    assert.deepEqual({ ...M.bounds(2026, today) }, { from: "2026-01-01", to: "2026-12-15" });
    assert.deepEqual({ ...M.bounds(null, today) }, { from: "", to: "2026-12-15" });
});

test("the running year is compared with the same days a year before, a closed one with the whole year", () => {
    const running = M.growthSpans(2026, new Date(2026, 11, 15));
    assert.equal(running.toDate, true);
    assert.deepEqual({ ...running.now }, { from: "2026-01-01", to: "2026-12-15" });
    assert.deepEqual({ ...running.before }, { from: "2025-01-01", to: "2025-12-15" });
    const leap = M.growthSpans(2028, new Date(2028, 1, 29));
    assert.equal(leap.before.to, "2027-02-28", "29 February: the 28th a year before");
    const closed = M.growthSpans(2025, new Date(2026, 11, 15));
    assert.equal(closed.toDate, false);
    assert.deepEqual({ ...closed.before }, { from: "2024-01-01", to: "2024-12-31" });
    assert.ok(Math.abs(M.growth(15678, 10076) - 55.6) < 0.1);
    assert.equal(M.growth(500, 0), null, "no badge without a payment before");
});

test("Ø per month counts the begun months of the period", () => {
    const today = new Date(2026, 4, 20);
    assert.equal(M.monthsCovered(2026, 2024, today), 5);
    assert.equal(M.monthsCovered(2025, 2024, today), 12);
    assert.equal(M.monthsCovered(null, 2024, today), 12 + 12 + 5);
    assert.equal(M.monthsCovered(null, null, today), 0);
    assert.equal(M.monthsCovered(2027, 2024, today), 0);
});

test("the chips offer the newest five years and a chosen older one", () => {
    const many = [{ currency: "EUR", months: [2018, 2019, 2020, 2021, 2022, 2023, 2024].map(y => ({ month: `${y}-03`, amounts: amounts(1) })) }];
    assert.deepEqual([...M.chipYears(many, null)], [2020, 2021, 2022, 2023, 2024]);
    assert.deepEqual([...M.chipYears(many, 2018)], [2018, 2020, 2021, 2022, 2023, 2024]);
    assert.deepEqual([...M.chipYears(many, 2015)], [2020, 2021, 2022, 2023, 2024], "a year without payments is no chip");
});

test("payments line: count, „Bisher“ while the period runs, rhythm in brackets", () => {
    assert.equal(M.paymentsLine(3, "Quarterly", true), "Bisher 3 Zahlungen (quartalsweise)");
    assert.equal(M.paymentsLine(1, "Unknown", false), "1 Zahlung");
    assert.equal(M.paymentsLine(2, "Annual", false), "2 Zahlungen (jährlich)");
});

test("the newest payment of a security and its amount per share", () => {
    const t = [{ direction: "Dividend", currency: "EUR", isin: "DE1", wkn: "", name: "A", booking_date: "2026-05-11", quantity: 10, value_cents: 2500, price_cents: 0 },
               { direction: "Dividend", currency: "EUR", isin: "DE1", wkn: "", name: "A", booking_date: "2025-05-11", quantity: 10, value_cents: 2000, price_cents: 0 },
               { direction: "Buy", currency: "EUR", isin: "DE1", wkn: "", name: "A", booking_date: "2026-06-01", quantity: 1, value_cents: 9000, price_cents: 9000 },
               { direction: "Dividend", currency: "EUR", isin: "DE1", wkn: "", name: "A", booking_date: "2026-12-20", quantity: 10, value_cents: 2600, price_cents: 0 }];
    const newest = M.newestPayment(t, "DE1", "EUR", "2026-12-16");
    assert.equal(newest.booking_date, "2026-05-11");
    assert.equal(M.perShare(newest), 250);
    assert.equal(M.perShare({ quantity: 0, value_cents: 100, price_cents: 0 }), null);
    assert.equal(M.newestPayment(t, "DE1", "USD", "2026-12-16"), null);
    assert.equal(M.newestPayment(t, "DE1", "EUR", "2026-12-20").booking_date, "2026-12-20");
});
