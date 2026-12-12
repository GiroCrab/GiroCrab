// Booking export options, sidebar scope, archived accounts and privacy guard (#2400).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const bookingExportQml = readFileSync(new URL("../qml/BookingExport.qml", import.meta.url), "utf8");
const exportSheetQml = readFileSync(new URL("../qml/ExportSheet.qml", import.meta.url), "utf8");
const pickerQml = readFileSync(new URL("../qml/ExportAccountPicker.qml", import.meta.url), "utf8");
const appModelQml = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");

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

function makeBookingExport(savedJson = "") {
    const calls = [];
    const ctx = vm.createContext({
        qsTr: s => s,
        formats: [{ id: "pdf", camt: false }, { id: "csv", camt: false },
                  { id: "camt053v08", camt: true }, { id: "camt053v02", camt: true }],
        menuCases: ["current", "thisMonth", "lastMonth", "last3Months", "last12Months",
                    "thisQuarter", "thisYear", "lastYear", "sinceSalary", "all", "custom"],
        store: { options: savedJson },
        AppModel: {
            vaultGeneration: 1,
            coreAsync(method, args, done) { calls.push({ method, args }); done({ text: "", booking_count: 0 }); },
        },
        exportFilter: (ids) => ({ account_ids: ids || [] }),
    });
    vm.runInContext(`
        function defaults() {${bodyAfter("function defaults()", bookingExportQml)}}
        function load() {${bodyAfter("function load()", bookingExportQml)}}
        function hasNonDefaultContent(o) {${bodyAfter("function hasNonDefaultContent(o)", bookingExportQml)}}
        function loadCsv(accountIDs, preset, bookingIDs, o, done, failed, countOnly) {${bodyAfter("function loadCsv(", bookingExportQml)}}
    `, ctx);
    return { ctx, calls };
}

test("old saved options default showValueDate and showBank to false and ignore showNote in hasNonDefaultContent", () => {
    const legacy = JSON.stringify({ format: "csv", showCategory: true, showNote: true, showIban: false });
    const { ctx } = makeBookingExport(legacy);
    const loaded = ctx.load();
    assert.equal(loaded.showValueDate, false);
    assert.equal(loaded.showBank, false);
    assert.equal(loaded.showNote, true);
    assert.equal(ctx.hasNonDefaultContent(loaded), false);

    assert.equal(ctx.hasNonDefaultContent(Object.assign({}, ctx.defaults(), { showValueDate: true })), true);
    assert.equal(ctx.hasNonDefaultContent(Object.assign({}, ctx.defaults(), { showBank: true })), true);
});

test("loadCsv maps value_date and bank independently (catches swapped switches)", () => {
    const { ctx, calls } = makeBookingExport();
    const onlyValueDate = Object.assign({}, ctx.defaults(), { showValueDate: true, showBank: false, showNote: true });
    ctx.loadCsv([1], "current", null, onlyValueDate, () => {}, () => {}, false);
    assert.equal(calls.length, 1);
    assert.equal(calls[0].method, "export_booking_csv");
    assert.equal(calls[0].args.request.columns.value_date, true);
    assert.equal(calls[0].args.request.columns.bank, false);
    assert.equal(calls[0].args.request.columns.note, true);

    const onlyBank = Object.assign({}, ctx.defaults(), { showValueDate: false, showBank: true, showNote: false });
    ctx.loadCsv([1], "current", null, onlyBank, () => {}, () => {}, true);
    assert.equal(calls[1].method, "count_booking_csv");
    assert.equal(calls[1].args.request.columns.value_date, false);
    assert.equal(calls[1].args.request.columns.bank, true);
    assert.equal(calls[1].args.request.columns.note, false);
});

test("archived accounts are grouped under Archiviert, masked with Sensitive, and toggled by setArchivedIncluded", () => {
    const accounts = [
        { id: 1, name: "Giro", bank_name: "Hausbank", archived_unix: null, kind: "Checking" },
        { id: 2, name: "Kasse", bank_name: "", archived_unix: null, kind: "Cash" },
        { id: 3, name: "Alt-Konto", bank_name: "Hausbank", archived_unix: 1700000000, kind: "Checking" },
    ];
    const byName = (a, b) => a.name.localeCompare(b.name);
    const saved = [];
    const ctx = vm.createContext({
        qsTr: s => s,
        activeAccounts: accounts.filter(a => a.archived_unix === null),
        archivedAccounts: accounts.filter(a => a.archived_unix !== null),
        poolAccounts: accounts,
        AppModel: {
            allAccounts: accounts,
            exportAccountScope: [1, 3],
            bankGroupKey: a => a.bank_name,
            account: id => accounts.find(a => a.id === id) || null,
            selectionAccountIDs: () => [],
        },
        BookingExport: {
            byName,
            load: () => ({ format: "camt053v08", scope: "filtered", periodPreset: "current", selectedAccountIDs: [2] }),
            save: s => saved.push(s),
            isCamt: f => f.startsWith("camt"),
            hasNonDefaultContent: () => false,
        },
        isSelectionExport: false,
        accountIDsForSelectedBookings: [],
        camtSelectionOK: ids => ids.length === 1,
        firstCamtAccount: accounts[0],
        options: {},
        failure: "",
        savedAccountIDs: [],
        openedForSelection: false,
        openedWithExplicitScope: false,
        scopeArchivedIDs: [],
        scopeActiveIDs: [],
        selectedIDs: {},
        showDetails: false,
        previewTimer: { restart() {} },
        syncCustomDatesFromOptions() {},
    });
    const groups = vm.runInContext(`(function() {${bodyAfter("readonly property var accountsByBank:", exportSheetQml)}})()`, ctx);
    assert.deepEqual(Array.from(groups, g => g.bank), ["Hausbank", "Ohne Bank", "Archiviert"]);
    assert.deepEqual(Array.from(groups[2].accounts, a => a.id), [3]);

    vm.runInContext(`
        function isArchivedAccountID(id) {${bodyAfter("function isArchivedAccountID(id)", exportSheetQml)}}
        function setArchivedIncluded(on) {${bodyAfter("function setArchivedIncluded(on)", exportSheetQml)}}
        function bootstrap() {${bodyAfter("function bootstrap()", exportSheetQml)}}
        function persistOptions() {${bodyAfter("function persistOptions()", exportSheetQml)}}
    `, ctx);

    ctx.bootstrap();
    // Explicit sidebar scope pre-ticks exact IDs, falls back CAMT -> CSV, and preserves savedAccountIDs.
    assert.deepEqual(Object.keys(ctx.selectedIDs).map(Number).sort(), [1, 3]);
    assert.equal(ctx.options.format, "csv");
    assert.deepEqual(Array.from(ctx.scopeArchivedIDs), [3]);

    ctx.setArchivedIncluded(false);
    assert.deepEqual(Object.keys(ctx.selectedIDs).map(Number), [1]);
    ctx.setArchivedIncluded(true);
    assert.deepEqual(Object.keys(ctx.selectedIDs).map(Number).sort(), [1, 3]);

    ctx.selectedIDList = [1, 3];
    ctx.persistOptions();
    assert.deepEqual(Array.from(saved[0].selectedAccountIDs), [2]);

    // Archived rows in ExportAccountPicker keep dimming and Sensitive redaction on name and subtitle.
    assert.match(pickerQml, /opacity:\s*!usable\s*\?\s*0\.5\s*:\s*\(archived\s*\?\s*0\.55\s*:\s*1\)/);
    assert.match(pickerQml, /row\.modelData\.name[\s\S]*?Sensitive\s*\{\}/);
    assert.match(pickerQml, /row\.caption[\s\S]*?Sensitive\s*\{\}/);
});

test("openBookingExportForAccounts blocks export when privacy mode is on or vault is locked", () => {
    const ctx = vm.createContext({
        exportAllowed: false,
        exportBookingIDs: [99],
        exportPreferSelection: true,
        exportAccountScope: null,
        showExportSheet: false,
    });
    vm.runInContext(`function openBookingExportForAccounts(ids) {${bodyAfter("function openBookingExportForAccounts(ids)", appModelQml)}}`, ctx);

    ctx.openBookingExportForAccounts([1, 2]);
    assert.equal(ctx.showExportSheet, false);
    assert.equal(ctx.exportAccountScope, null);

    ctx.exportAllowed = true;
    ctx.openBookingExportForAccounts([]);
    assert.equal(ctx.showExportSheet, false);

    ctx.openBookingExportForAccounts([1, 2]);
    assert.equal(ctx.showExportSheet, true);
    assert.equal(ctx.exportBookingIDs, null);
    assert.equal(ctx.exportPreferSelection, false);
    assert.deepEqual(Array.from(ctx.exportAccountScope), [1, 2]);
});
