// Booking export options, sidebar scope, archived accounts and privacy guard (#2400).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const bookingExportQml = readFileSync(new URL("../qml/BookingExport.qml", import.meta.url), "utf8");
const exportSheetQml = readFileSync(new URL("../qml/ExportSheet.qml", import.meta.url), "utf8");
const pickerQml = readFileSync(new URL("../qml/ExportAccountPicker.qml", import.meta.url), "utf8");
const sensitiveQml = readFileSync(new URL("../qml/Sensitive.qml", import.meta.url), "utf8");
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
        function asPrintOptions(o) {${bodyAfter("function asPrintOptions(o)", bookingExportQml)}}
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

test("period balances are shown for legacy preferences and hidden independently of daily balances", () => {
    const { ctx } = makeBookingExport(JSON.stringify({ format: "pdf" }));
    const options = ctx.load();
    assert.equal(options.showPeriodBalances, true);
    assert.equal(ctx.asPrintOptions(options).hide_period_balances, false);
    options.showPeriodBalances = false;
    options.showDailyBalance = true;
    assert.equal(ctx.hasNonDefaultContent(options), true);
    assert.equal(ctx.asPrintOptions(options).hide_period_balances, true);
    assert.equal(ctx.asPrintOptions(options).show_daily_balance, true);
    ctx.Fmt = { reportFormat: () => ({}), iso: () => "2026-12-20" };
    ctx.Qt = { locale: () => "de-DE" };
    vm.runInContext(`function printRequest(filter, bookingIds, options, title, periodLabel, notes, logoUrl) {${bodyAfter("function printRequest(", appModelQml)}}`, ctx);
    const request = ctx.printRequest({}, [1], ctx.asPrintOptions(options), "Giro", "", [], null);
    assert.equal(request.options.hide_period_balances, true);
    assert.equal(request.options.show_daily_balance, true);
    const restored = makeBookingExport(JSON.stringify(options)).ctx.load();
    assert.equal(restored.showPeriodBalances, false);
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

    // Archived rows in ExportAccountPicker keep dimming and attach Sensitive {} to name and subtitle.
    assert.match(pickerQml, /opacity:\s*!usable\s*\?\s*0\.5\s*:\s*\(archived\s*\?\s*0\.55\s*:\s*1\)/);
    assert.match(pickerQml, /row\.modelData\.name[\s\S]*?Sensitive\s*\{\}/);
    assert.match(pickerQml, /row\.caption[\s\S]*?Sensitive\s*\{\}/);

    // Evaluate Sensitive.qml's actual `visible:` expression for default `Sensitive {}` on an archived row.
    const visMatch = sensitiveQml.match(/visible:\s*([^\n]+(?:\n\s+&&[^\n]+)*)/);
    assert.ok(visMatch, "Sensitive.qml visible binding");
    const mask = sensitiveQml.match(/property int mask: ([\s\S]*?)\n    \/\/\//)[1];
    const evalSensitive = (effectiveRedaction) => {
        const context = {
            when: true,
            labels: false,
            amounts: false,
            tagName: false,
            categoryName: false,
            groupName: false,
            securityName: false,
            parent: { paintedWidth: 80 },
            AppModel: { effectiveRedaction, redactPersonal: 1, redactAmounts: 2, redactLabels: 4 },
        };
        context.root = { mask: vm.runInNewContext(mask, context) };
        return vm.runInNewContext(visMatch[1], context);
    };
    assert.equal(evalSensitive(0), false);
    assert.equal(evalSensitive(1), true);
    assert.equal(evalSensitive(1 | 2), true);
});

test("privacy mode and vault lock block opening the sheet AND prevent file writes mid-dialog", () => {
    const allowedMatch = appModelQml.match(/readonly property bool exportAllowed:\s*([^\n]+)/);
    assert.ok(allowedMatch, "AppModel.exportAllowed binding");
    const PrivacyMode = { enabled: false };
    const coreCalls = [];
    const remembered = [];
    const AppModel = {
        isUnlocked: true,
        exportBookingIDs: [99],
        exportPreferSelection: true,
        exportAccountScope: null,
        showExportSheet: false,
        exportSaveRequest: null,
        exportFolderRequest: null,
        errorTitle: "",
        errorMessage: "",
        get exportAllowed() {
            return vm.runInContext(`(${allowedMatch[1]})`, vm.createContext({
                PrivacyMode,
                isUnlocked: AppModel.isUnlocked,
            }));
        },
        core(method, args) {
            coreCalls.push({ method, args: Object.assign({}, args) });
            return args.path || `${args.dir}/${args.filename}`;
        },
    };
    const ctx = vm.createContext({
        AppModel,
        PrivacyMode,
        qsTr: s => s,
        remember: p => remembered.push(p),
        get exportAllowed() { return AppModel.exportAllowed; },
        get exportBookingIDs() { return AppModel.exportBookingIDs; },
        set exportBookingIDs(v) { AppModel.exportBookingIDs = v; },
        get exportPreferSelection() { return AppModel.exportPreferSelection; },
        set exportPreferSelection(v) { AppModel.exportPreferSelection = v; },
        get exportAccountScope() { return AppModel.exportAccountScope; },
        set exportAccountScope(v) { AppModel.exportAccountScope = v; },
        get showExportSheet() { return AppModel.showExportSheet; },
        set showExportSheet(v) { AppModel.showExportSheet = v; },
    });
    vm.runInContext(`
        function openBookingExportForAccounts(ids) {${bodyAfter("function openBookingExportForAccounts(ids)", appModelQml)}}
        function discard(files) {${bodyAfter("function discard(files)", bookingExportQml)}}
        function presentExportFile(file) {${bodyAfter("function presentExportFile(file)", bookingExportQml)}}
        function saveExportRequest(path) {${bodyAfter("function saveExportRequest(path)", bookingExportQml)}}
        function presentExportFiles(files) {${bodyAfter("function presentExportFiles(files)", bookingExportQml)}}
        function saveExportFiles(dir) {${bodyAfter("function saveExportFiles(dir)", bookingExportQml)}}
    `, ctx);

    // 1. Privacy mode blocks opening the sheet.
    PrivacyMode.enabled = true;
    ctx.openBookingExportForAccounts([1, 2]);
    assert.equal(AppModel.showExportSheet, false);
    assert.equal(AppModel.exportAccountScope, null);

    // 2. Vault lock blocks opening the sheet.
    PrivacyMode.enabled = false;
    AppModel.isUnlocked = false;
    ctx.openBookingExportForAccounts([1, 2]);
    assert.equal(AppModel.showExportSheet, false);

    // 3. Unlocked + privacy off opens the sheet with exact scope.
    AppModel.isUnlocked = true;
    ctx.openBookingExportForAccounts([]);
    assert.equal(AppModel.showExportSheet, false);
    ctx.openBookingExportForAccounts([1, 2]);
    assert.equal(AppModel.showExportSheet, true);
    assert.equal(AppModel.exportBookingIDs, null);
    assert.equal(AppModel.exportPreferSelection, false);
    assert.deepEqual(Array.from(AppModel.exportAccountScope), [1, 2]);

    // 4. Privacy mode enabled while single-file save dialog is open prevents write & discards temp file.
    coreCalls.length = 0;
    remembered.length = 0;
    ctx.presentExportFile({ text: "Datum;Betrag\r\n", from_path: "/tmp/a.pdf", filename: "out.csv" });
    assert.ok(AppModel.exportSaveRequest !== null);
    PrivacyMode.enabled = true;
    ctx.saveExportRequest("/tmp/final.csv");
    assert.equal(AppModel.exportSaveRequest, null);
    assert.deepEqual(coreCalls, [{ method: "save_export_file", args: { from_path: "/tmp/a.pdf", discard: true } }]);
    assert.deepEqual(remembered, []);

    // 5. Vault locked while single-file save dialog is open prevents write.
    PrivacyMode.enabled = false;
    coreCalls.length = 0;
    ctx.presentExportFile({ text: "Datum;Betrag\r\n", from_path: null, filename: "out.csv" });
    AppModel.isUnlocked = false;
    ctx.saveExportRequest("/tmp/final.csv");
    assert.deepEqual(coreCalls, []);
    assert.deepEqual(remembered, []);

    // 6. Privacy mode or vault lock while per-account folder dialog is open prevents all writes.
    AppModel.isUnlocked = true;
    coreCalls.length = 0;
    ctx.presentExportFiles([
        { text: "a", from_path: "/tmp/1.pdf", filename: "1.pdf" },
        { text: "b", from_path: "/tmp/2.pdf", filename: "2.pdf" },
    ]);
    assert.equal(AppModel.exportFolderRequest.length, 2);
    PrivacyMode.enabled = true;
    ctx.saveExportFiles("/tmp/export-dir");
    assert.equal(AppModel.exportFolderRequest, null);
    assert.deepEqual(coreCalls, [
        { method: "save_export_file", args: { from_path: "/tmp/1.pdf", discard: true } },
        { method: "save_export_file", args: { from_path: "/tmp/2.pdf", discard: true } },
    ]);
    assert.deepEqual(remembered, []);

    PrivacyMode.enabled = false;
    coreCalls.length = 0;
    ctx.presentExportFiles([{ text: "a", from_path: null, filename: "1.csv" }]);
    AppModel.isUnlocked = false;
    ctx.saveExportFiles("/tmp/export-dir");
    assert.deepEqual(coreCalls, []);
    assert.deepEqual(remembered, []);

    // 7. Positive control: unlocked + privacy off writes the file and remembers the path.
    AppModel.isUnlocked = true;
    coreCalls.length = 0;
    ctx.presentExportFile({ text: "Datum;Betrag\r\n", from_path: null, filename: "out.csv" });
    ctx.saveExportRequest("/tmp/final.csv");
    assert.deepEqual(coreCalls, [{ method: "save_export_file", args: { text: "Datum;Betrag\r\n", from_path: null, path: "/tmp/final.csv" } }]);
    assert.deepEqual(remembered, ["/tmp/final.csv"]);
});
