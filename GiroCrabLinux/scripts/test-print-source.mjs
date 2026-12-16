// The print sheet of the Linux app (#931): `AppModel.printSource` hands the bookings it
// loaded, with their KPI shares, to `printReportOf`; the export preview count loads no shares;
// print and PDF export share one `printJob` slot; the sheet offers and adds up the rows in the
// currency and with the filtered share of split bookings that the printout uses (#3098).
// The printout itself, with its totals block (#569), comes from the core (#3066,
// girocrab-core/src/export/print/tests.rs).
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

/// PrintReport.qml as a plain object: the functions the print sheet needs.
function reportObject() {
    const s = vm.createContext({ qsTr });
    const names = ["rowFromBooking(b)", "includes(direction, cents)", "displayCents(r)", "rows(list, options)",
                   "totalsCurrency(list)", "totals(list, currency)", "extraCurrencies(list, primary)",
                   "initialSelection(list, marked)"];
    vm.runInContext(names.map(n => `function ${n} {${bodyAfter("function " + n, reportQml)}}`).join("\n")
        + `\nvar PrintReport = { ${names.map(n => n.split("(")[0]).join(", ")} }`, s);
    return s.PrintReport;
}

function appModel() {
    const calls = [], kpiArgs = [];
    const s = vm.createContext({
        isUnlocked: true, vaultGeneration: 3, directionFilter: "All", title: "Konto", periodTitle: "November 2026",
        currentFilter: () => ({ limit: 200 }), allAccounts: [], qsTr, TagFilter: { noteFor: () => "" },
        PrintReport: reportObject(), errorTitle: "", errorMessage: "",
        coreAsync(method, args, apply) {
            calls.push(method);
            if (method.startsWith("booking_kpi_shares")) kpiArgs.push(args);
            if (method === "list_transactions") apply({ transactions: [booking(1, -1200), booking(2, 300), booking(3, -500, "USD")] });
            else if (method === "booking_kpi_shares_for_filter") apply(shares);
            else assert.fail(method);
        },
        parseCoreError: e => ({ message: String(e) }),
    });
    vm.runInContext(`function printSource(done) {${bodyAfter("function printSource(done)", model)}}
        function withKpi(bookings, filter, gen, done, failed) {${bodyAfter("function withKpi(bookings, filter, gen, done, failed)", model)}}
        function printReportOf(page, filter) {${bodyAfter("function printReportOf(page, filter)", model)}}`, s);
    return { s, calls, kpiArgs };
}

test("the print sheet gets the bookings with the KPI share of each (ADR 0003)", () => {
    const { s, kpiArgs } = appModel();
    s.got = null;
    vm.runInContext("printSource(r => { got = r })", s);
    assert.deepEqual(s.got.rows.map(r => [r.id, r.currency, r.income_cents, r.expense_cents]),
                    [[1, "EUR", 0, -1200], [2, "EUR", 0, 300], [3, "USD", 0, -500]]);
    assert.equal(s.got.period_label, "November 2026");
    // split bookings narrowed by the filter of the list, as in the printout (#1662)
    assert.deepEqual(JSON.parse(JSON.stringify(kpiArgs)), [{ ids: [1, 2, 3], filter: s.got.filter }]);
});

test("the totals are in EUR when a row is, whatever the sort order (#569, #3098)", () => {
    const report = reportObject();
    const rows = [booking(1, -1200), booking(2, 300), booking(3, -500, "USD")].map(report.rowFromBooking);
    for (const newest_first of [true, false])
        assert.equal(report.totalsCurrency(report.rows(rows, { direction: "all", newest_first })), "EUR");
    const row = currency => report.rowFromBooking(booking(1, -100, currency));
    assert.equal(report.totalsCurrency([row("USD"), row("CHF")]), "CHF");
    assert.equal(report.totalsCurrency([row("USD"), row("")]), "EUR");
    assert.equal(report.totalsCurrency([]), "EUR");
});

test("a split booking counts with its filtered share (#1662, #3098)", () => {
    const report = reportObject();
    // paid 50.00, the category filter leaves a refund part of 12.00
    const split = report.rowFromBooking({ ...booking(1, -5000), shown_cents: 1200 });
    const usd = report.rowFromBooking({ ...booking(2, -900, "USD"), shown_cents: -400 });
    const whole = report.rowFromBooking(booking(3, -700));
    const rows = [split, usd, whole];
    assert.equal(report.totals(rows, "EUR").net, 500);
    assert.equal(JSON.stringify(report.extraCurrencies(rows, "EUR")), '[{"currency":"USD","net":-400}]');
    // the direction filter follows the share, as in the core: else the sheet offers other rows than it prints
    const ids = direction => report.rows(rows, { direction, newest_first: false }).map(r => r.id);
    assert.deepEqual(ids("income"), [1]);
    assert.deepEqual(ids("expenses"), [2, 3]);
    // a share of 0 is a share, not a missing one
    assert.equal(report.displayCents(report.rowFromBooking({ ...booking(4, -700), shown_cents: 0 })), 0);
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

test("print and PDF export share one slot: a second job is refused with a message", () => {
    const calls = [];
    const s = vm.createContext({
        exportAllowed: true, vaultGeneration: 3, printRequests: 0, errorTitle: "", errorMessage: "",
        qsTr, PrintReport: { pageEstimate: n => n },
        printJob: { pages: 1, done: () => {} },   // a PDF export holds the slot
        printPdfSupported: () => true,
        printRequest: () => ({}),
        coreAsync: m => calls.push(m),
        printBusyMessage: () => "busy",
    });
    vm.runInContext(`function printReport(report, options) {${bodyAfter("function printReport(report, options)", model)}}`, s);
    vm.runInContext("printReport({ rows: [{ id: 1 }], filter: {} }, {})", s);
    assert.equal(s.errorMessage, "busy");
    assert.deepEqual(calls, [], "no core call for a refused print");
    assert.ok(s.printJob.done, "the export keeps its slot");

    // the PDF export's report arrives while a print holds the slot: it ends with the message
    const held = { pages: 2, token: 1 };
    const e = vm.createContext({ AppModel: { printJob: held, printBusyMessage: () => "busy" }, qsTr });
    vm.runInContext(`function renderPdf(report, done, failed) {${bodyAfter("function renderPdf(report, done, failed)", exportQml)}}`, e);
    e.failed = null;
    vm.runInContext("renderPdf({ html: 'x', booking_count: 1 }, () => { failed = 'done' }, m => { failed = m })", e);
    assert.equal(e.failed, "busy");
    assert.equal(e.AppModel.printJob, held, "the print keeps its slot");
});

test("the dialog checks a multi-selection only, a single booking checks every row (#3157)", () => {
    const report = reportObject();
    const rows = [1, 2, 3].map(id => ({ id }));
    const checked = marked => Object.keys(report.initialSelection(rows, marked)).map(Number);
    assert.deepEqual(checked({}), [1, 2, 3]);
    assert.deepEqual(checked({ 2: true }), [1, 2, 3]);
    assert.deepEqual(checked({ 2: true, 99: true }), [2]);
    assert.deepEqual(checked({ 98: true, 99: true }), []);
});
