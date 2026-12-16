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
const ctx = { qsTr: s => s, maxShown: 5, restKey: "\u0001rest",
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

test("the chart years: five from the first payment up to today, moved back for an older chosen year", () => {
    assert.deepEqual(Array.from(M.span([], 2026, null)), []);
    assert.deepEqual(Array.from(M.span([2024, 2026], 2026, null)), [2024, 2025, 2026]);
    assert.deepEqual(Array.from(M.span([2018, 2020, 2025], 2026, null)), [2022, 2023, 2024, 2025, 2026]);
    // the last payment long ago: the window ends there, not with empty years
    assert.deepEqual(Array.from(M.span([2012, 2015], 2026, null)), [2012, 2013, 2014, 2015]);
    assert.deepEqual(Array.from(M.span([2018, 2020, 2025], 2026, 2018)), [2018, 2019, 2020, 2021, 2022]);
    // an older year without payments does not move it
    assert.deepEqual(Array.from(M.span([2018, 2020, 2025], 2026, 2019)), [2022, 2023, 2024, 2025, 2026]);
});

test("the months chart shows the newest three years, a chosen one always, never none", () => {
    const span = [2022, 2023, 2024, 2025, 2026];
    assert.deepEqual(Array.from(M.shownYears(null, span, null)), [2024, 2025, 2026]);
    assert.deepEqual(Array.from(M.shownYears(null, span, 2022)), [2022, 2024, 2025, 2026]);
    assert.deepEqual(Array.from(M.shownYears([2019], span, null)), [2024, 2025, 2026]);
    assert.deepEqual(Array.from(M.toggledYears([2025, 2026], 2023)), [2023, 2025, 2026]);
    assert.deepEqual(Array.from(M.toggledYears([2025, 2026], 2025)), [2026]);
    assert.deepEqual(Array.from(M.toggledYears([2026], 2026)), [2026]);
    assert.equal(M.yearHue(2026, 2026, 6), 0);
    assert.equal(M.yearHue(2019, 2026, 6), 1);
});

test("a year bar stacks the five largest securities and folds the rest", () => {
    const cell = (month, key, net) => ({ month, security_key: key, amounts: amounts(net) });
    const cells = [cell("2025-03", "A", 500), cell("2025-06", "B", 400), cell("2026-01", "C", 300), cell("2026-02", "D", 200),
                   cell("2026-03", "E", 100), cell("2026-04", "F", 50), cell("2026-05", "A", 10), cell("2019-05", "Z", 9999)];
    const data = [{ currency: "EUR", months: [], cells }, { currency: "USD", months: [], cells: [cell("2026-01", "U", 7)] }];
    const r = M.yearBars(data, "EUR", [2025, 2026]);
    // outside the span (2019) and other currencies count nowhere
    assert.deepEqual(Array.from(r.named), ["A", "B", "C", "D", "E"]);
    assert.deepEqual(JSON.parse(JSON.stringify(r.bars.map(b => [b.id, b.total]))), [["2025", 900], ["2026", 660]]);
    assert.deepEqual(JSON.parse(JSON.stringify(r.bars[1].parts.map(p => [p.key, p.cents]))), [["A", 10], ["C", 300], ["D", 200], ["E", 100], ["\u0001rest", 50]]);
    assert.equal(M.yearBars(data, "CHF", [2026]).bars[0].parts.length, 0);
    // a security known only by a name like "constructor" still sums to a number
    const odd = M.yearBars([{ currency: "EUR", months: [], cells: [cell("2026-01", "constructor", 120), cell("2026-02", "constructor", 30)] }], "EUR", [2026]);
    assert.deepEqual(JSON.parse(JSON.stringify(odd.bars[0].parts)), [{ key: "constructor", cents: 150 }]);
    assert.equal(odd.bars[0].total, 150);
});

test("the value axis: round steps from 0 over the largest bar", () => {
    const axis = (max, min) => JSON.parse(JSON.stringify(M.axisTicks(max, min)));
    assert.deepEqual(axis(0), { top: 100, bottom: 0, ticks: [0] });
    assert.deepEqual(axis(15678), { top: 20000, bottom: 0, ticks: [0, 10000, 20000] });
    assert.deepEqual(axis(9914), { top: 10000, bottom: 0, ticks: [0, 5000, 10000] });
    // never a step below one whole unit: the labels show whole amounts
    assert.deepEqual(axis(150), { top: 200, bottom: 0, ticks: [0, 100, 200] });
    // a negative net takes the axis below zero in the same steps
    assert.deepEqual(axis(10000, -5000), { top: 10000, bottom: -5000, ticks: [-5000, 0, 5000, 10000] });
    assert.deepEqual(axis(0, -3000), { top: 0, bottom: -3000, ticks: [-3000, -2000, -1000, 0] });
});

const pay = (date, net, extra = {}) => ({ direction: "Dividend", booking_date: date, value_cents: net, taxes_cents: 0, fees_cents: 0,
                                          currency: "EUR", isin: "DE1", wkn: "", name: "Alpha", account_id: 1, quantity: 0, price_cents: 0, ...extra });

test("the payments of a year by month, largest first, every currency", () => {
    const list = [pay("2026-02-10", 100), pay("2026-02-20", 300, { name: "Beta", isin: "DE2" }), pay("2026-05-01", 50, { currency: "USD" }),
                  pay("2025-02-10", 999), { ...pay("2026-02-11", 7), direction: "Buy" }];
    const months = M.paymentsByMonth(2026, list);
    assert.equal(months.length, 12);
    assert.deepEqual(Array.from(months[1].map(t => t.value_cents)), [300, 100]);
    assert.deepEqual(Array.from(months[4].map(t => t.currency)), ["USD"]);
    assert.equal(months[0].length, 0);
    assert.deepEqual(JSON.parse(JSON.stringify(M.netByCurrency([pay("2026-02-10", 100, { currency: "USD" }), pay("2026-02-11", 200),
                                                                pay("2026-02-12", 50, { currency: "CHF" })], "EUR"))),
                     [{ currency: "EUR", cents: 200 }, { currency: "CHF", cents: 50 }, { currency: "USD", cents: 100 }]);
});

test("a payment compares its amount per share with the one about a year earlier", () => {
    const list = [pay("2025-05-12", 1000, { quantity: 10 }), pay("2026-05-11", 1100, { quantity: 10 }),
                  // a special payment of the same day adds up per share
                  pay("2026-05-11", 200, { quantity: 10 }),
                  pay("2026-05-20", 500, { name: "Beta", isin: "DE2" }),
                  // a second depot paid the same per share: not counted twice
                  pay("2026-05-11", 2200, { quantity: 20, account_id: 2 })];
    const r = M.monthPayments("2026-05", list);
    assert.deepEqual(Array.from(r.map(p => p.t.value_cents)), [2200, 1100, 500, 200]);
    assert.equal(r[0].perShare, 110);
    assert.ok(Math.abs(r[1].change - 30) < 1e-9, String(r[1].change));
    // no amount per share, or nothing a year before: no comparison
    assert.equal(r[2].change, null);
    assert.equal(r[2].perShare, null);
    // a leap day compares with 28 February
    const leap = M.monthPayments("2024-02", [pay("2023-02-28", 100, { quantity: 1 }), pay("2024-02-29", 150, { quantity: 1 })]);
    assert.ok(Math.abs(leap[0].change - 50) < 1e-9);
});

test("a month picked in the chart belongs to the chosen year, else the newest that paid then", () => {
    const byMonth = { "2025-05": 10, "2024-07": 5 };
    assert.equal(M.pickedInChart(5, 2024, [2024, 2025, 2026], byMonth), "2024-05");
    assert.equal(M.pickedInChart(5, null, [2024, 2025, 2026], byMonth), "2025-05");
    assert.equal(M.pickedInChart(5, 2019, [2024, 2025, 2026], byMonth), "2025-05");
    assert.equal(M.pickedInChart(3, null, [2024, 2025, 2026], byMonth), "2026-03");
    assert.equal(M.pickedInChart(3, null, [], byMonth), null);
});

test("the yields: gross of twelve months on value and on cost, the cost only when every position knows it", () => {
    assert.deepEqual(JSON.parse(JSON.stringify(M.lastTwelveMonths(new Date(2026, 11, 16)))), { from: "2025-12-17", to: "2026-12-16" });
    assert.deepEqual(JSON.parse(JSON.stringify(M.lastTwelveMonths(new Date(2028, 1, 29)))), { from: "2027-03-01", to: "2028-02-29" });
    const asset = (isin, value, cost) => ({ holding: { isin, wkn: "", name: isin, value_cents: value }, cost });
    const gain = a => a.cost === null ? null : { costCents: a.cost };
    const positions = M.yieldPositions([asset("A", 10000, 8000), asset("A", 5000, 4000), asset("B", 5000, null)], gain);
    assert.deepEqual(JSON.parse(JSON.stringify(positions)), { A: { value: 15000, cost: 12000 }, B: { value: 5000, cost: null } });
    const total = M.totalYield(400, positions);
    assert.equal(total.current, 2);
    assert.equal(total.onCost, null);
    const a = M.yieldOf(300, 15000, 12000);
    assert.equal(a.current, 2);
    assert.equal(a.onCost, 2.5);
    assert.deepEqual(JSON.parse(JSON.stringify(M.yieldOf(0, 15000, 12000))), { current: null, onCost: null });
});

test("the yields need positions for every depot whose payments count", () => {
    const depots = [{ id: 1, balance_cents: 5000 }, { id: 2, balance_cents: 0 }];
    const held = { 1: [{}] };
    const paid = [{ account_id: 2, direction: "Dividend", booking_date: "2026-03-01" }];
    assert.equal(M.positionsCover(depots, held, paid, "", {}), true);
    // a depot with a value but no positions
    assert.equal(M.positionsCover(depots, {}, paid, "", {}), false);
    // at a Stichtag an empty depot that paid in the twelve months before has an unknown value
    assert.equal(M.positionsCover(depots, held, paid, "2026-06-30", {}), false);
    assert.equal(M.positionsCover(depots, held, paid, "2027-06-30", {}), true);
    assert.equal(M.positionsCover(depots, held, [], "", { 1: true }), false);
});
