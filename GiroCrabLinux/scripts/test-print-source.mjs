// The print sheet of the Linux app (#931): `AppModel.printSource` hands the bookings it
// loaded, with their KPI shares, to `printReportOf`; the totals block names the other
// currencies (#569); the export preview count loads no shares.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const model = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
const exportQml = readFileSync(new URL("../qml/BookingExport.qml", import.meta.url), "utf8");
const reportQml = readFileSync(new URL("../qml/PrintReport.qml", import.meta.url), "utf8");
function bodyAfter(marker, text) {
    assert.ok(text.includes(marker), marker);
    const start = text.indexOf("{", text.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < text.length; end++) {
        if (text[end] === "{") depth++;
        if (text[end] === "}") depth--;
    }
    assert.equal(depth, 0);
    return text.slice(start + 1, end - 1);
}

const qsTr = t => ({ arg: x => t.replace("%1", x) });
const booking = (id, cents, currency = "EUR") => ({
    id, account_id: 10, account_name: "Giro", booking_date: "2026-11-0" + id, amount_cents: cents, currency,
    counterparty: "Shop", clean_purpose: "", purpose: "Kauf", category_path: "Lebensmittel", tags: [],
});
const share = (id, currency, income, expense) => ({ booking_id: id, currency, income_cents: income, expense_cents: expense });
const shares = [share(1, "EUR", 0, -1200), share(2, "EUR", 0, 300), share(3, "USD", 0, -500)];

/// PrintReport.qml as a plain object: the functions the totals block needs.
function reportObject() {
    const s = vm.createContext({ qsTr, esc: x => String(x), Fmt: { money: (c, cur) => `${c / 100} ${cur}` } });
    // `extraCurrencies` is absent before #569: a test then fails on what it checks
    const extra = reportQml.includes("function extraCurrencies(")
        ? `extraCurrencies(list, primary) {${bodyAfter("function extraCurrencies(list, primary)", reportQml)}},` : "";
    vm.runInContext(`var PrintReport = {
        rowFromBooking(b) {${bodyAfter("function rowFromBooking(b)", reportQml)}},
        totals(list, currency) {${bodyAfter("function totals(list, currency)", reportQml)}},
        ${extra}
        totalsBlock(t, currency, label, rows) {${bodyAfter("function totalsBlock(", reportQml)}},
    }`, s);
    return s.PrintReport;
}

function appModel() {
    const calls = [];
    const s = vm.createContext({
        isUnlocked: true, vaultGeneration: 3, directionFilter: "All", title: "Konto", periodTitle: "November 2026",
        currentFilter: () => ({ limit: 200 }), allAccounts: [], qsTr, TagFilter: { noteFor: () => "" },
        PrintReport: reportObject(), errorTitle: "", errorMessage: "",
        coreAsync(method, args, apply) {
            calls.push(method);
            if (method === "list_transactions") apply({ transactions: [booking(1, -1200), booking(2, 300), booking(3, -500, "USD")] });
            else if (method === "booking_kpi_shares") apply(shares);
            else assert.fail(method);
        },
        parseCoreError: e => ({ message: String(e) }),
    });
    vm.runInContext(`function printSource(done) {${bodyAfter("function printSource(done)", model)}}
        function withKpi(bookings, gen, done, failed) {${bodyAfter("function withKpi(bookings, gen, done, failed)", model)}}
        function printReportOf(page, filter) {${bodyAfter("function printReportOf(page, filter)", model)}}`, s);
    return { s, calls };
}

test("the print sheet gets the bookings with the KPI share of each (ADR 0003)", () => {
    const { s, calls } = appModel();
    s.got = null;
    vm.runInContext("printSource(r => { got = r })", s);
    assert.deepEqual(s.got.rows.map(r => [r.id, r.currency, r.income_cents, r.expense_cents]),
                    [[1, "EUR", 0, -1200], [2, "EUR", 0, 300], [3, "USD", 0, -500]]);
    assert.equal(s.got.period_label, "November 2026");
});

test("the totals block names every other currency in its own line (#569)", () => {
    const P = reportObject();
    const rows = [booking(1, -1200), booking(2, 300), booking(3, -500, "USD")]
        .map(b => P.rowFromBooking(Object.assign(b, { kpi: shares.find(x => x.booking_id === b.id) })));
    const h = P.totalsBlock(P.totals(rows, "EUR"), "EUR", "Summe", rows);
    assert.match(h, /Zusätzlich: USD<\/td><td class="amount">-5 USD/);
    assert.doesNotMatch(h, /Zusätzlich: EUR/);
    assert.match(h, /Zusätzlich: USD<\/td><td class="amount">-5 USD/);
    // before the "Summe" row; a currency adding nothing is not named
    assert.ok(h.indexOf("Zusätzlich: USD") < h.indexOf("Summe"));
    const even = [booking(1, -500, "USD"), booking(2, 500, "USD")].map(P.rowFromBooking);
    assert.doesNotMatch(P.totalsBlock(P.totals(even, "EUR"), "EUR", "Summe", even), /Zusätzlich/);
});

test("the export preview count loads no KPI shares", () => {
    const { s, calls } = appModel();
    vm.runInContext(`function loadExportBookings(accountIDs, preset, bookingIDs, o, ignoreListFilters, done, failed, withBalances, withKpi) {${bodyAfter("    function loadExportBookings(", exportQml)}}
        function exportFilter() { return {} }`, s);
    s.AppModel = { vaultGeneration: 3, coreAsync: s.coreAsync, withKpi: () => assert.fail("no shares for a count") };
    s.got = null;
    vm.runInContext("loadExportBookings(null, 'current', null, {}, false, b => { got = b }, () => {}, false, false)", s);
    assert.equal(s.got.length, 3);
    assert.deepEqual(calls, ["list_transactions"]);
});
