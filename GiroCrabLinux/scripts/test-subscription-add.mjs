// „Abo hinzufügen …“ in the Linux app (#1787, SubscriptionAddSheet.swift): a subscription created by hand keeps
// its sign, rhythm, currency and the contract fields that were filled in; a failed write keeps the sheet open
// with what was typed; marking a detected series makes it a subscription.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const sheetSource = readFileSync(new URL("../qml/SubscriptionAddSheet.qml", import.meta.url), "utf8");
const modelSource = readFileSync(new URL("../qml/Subscriptions.qml", import.meta.url), "utf8");
/// The whole `function name(…) { … }` from a QML file.
function fn(source, name) {
    const at = source.indexOf(`    function ${name}(`);
    assert.ok(at >= 0, name);
    const start = source.indexOf("{", source.indexOf(")", at));
    let depth = 1, end = start + 1;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    assert.equal(depth, 0, name);
    return source.slice(at, end);
}

/// Subscriptions.qml with its storage replaced: `failStore` makes the next write fail like a refused `set_setting`.
function subscriptions() {
    const s = {
        AppModel: { recurring: [] }, data: { entries: {}, manual: [] }, loaded: true, failStore: false, showAdd: true,
        groups: ["monthly", "quarterly", "halfYearly", "yearly", "custom"], reloaded: [],
        store(v) { if (s.failStore) return false; s.data = v; return true },
        load() {}, reloadBookings(ids) { s.reloaded.push(ids) }, uuid: () => "ID",
        remember() {}, // the identity fields of a mark are covered by test-subscription-keys.mjs where they exist
    };
    vm.createContext(s);
    vm.runInContext(["details", "copy", "addManual", "setMarked"].map(n => fn(modelSource, n)).join("\n"), s);
    return s;
}
/// The sheet with a filled-in form; `create()` and `resetForm()` as written in SubscriptionAddSheet.qml.
function sheet(subs, form) {
    const s = Object.assign({
        Subscriptions: subs, Fmt: { iso: d => d.toISOString().slice(0, 10) },
        name: "Zeitung", income: false, cents: 1299, valid: true, group: "monthly", currency: "EUR",
        date: new Date("2026-03-01T12:00:00Z"), symbol: "", noticeText: "", noticeUnit: "months", renewalText: "",
        hasEnd: false, end: new Date("2027-01-31T12:00:00Z"), hasTrial: false, trialEnd: new Date("2026-04-01T12:00:00Z"),
    }, form);
    vm.createContext(s);
    vm.runInContext(fn(sheetSource, "create"), s);
    return s;
}

test("an expense created by hand is stored negative with its rhythm, currency and day", () => {
    const subs = subscriptions();
    vm.runInContext("create()", sheet(subs, { name: "  Zeitung  ", group: "quarterly", currency: "CHF", symbol: "newspaper" }));
    const m = subs.data.manual[0];
    assert.equal(m.name, "Zeitung");
    assert.equal(m.amountCents, -1299);
    assert.equal(subs.groups[m.group], "quarterly");
    assert.equal(m.currency, "CHF");
    assert.equal(m.startDate, "2026-03-01");
    assert.equal(m.symbol, "newspaper");
    assert.equal(subs.showAdd, false, "the sheet closes");
});

test("an income keeps its positive amount and no symbol is stored as none", () => {
    const subs = subscriptions();
    vm.runInContext("create()", sheet(subs, { income: true }));
    assert.equal(subs.data.manual[0].amountCents, 1299);
    assert.equal(subs.data.manual[0].symbol, null);
});

test("only the contract fields that were filled in are stored", () => {
    const subs = subscriptions();
    vm.runInContext("create()", sheet(subs, { noticeText: "3", noticeUnit: "weeks", renewalText: "12", hasEnd: true }));
    const d = subs.data.manual[0].details;
    assert.equal(d.noticeValue, 3);
    assert.equal(d.noticeUnit, "weeks");
    assert.equal(d.renewalMonths, 12);
    assert.equal(d.contractEnd, "2027-01-31");
    assert.equal(d.trialEnd, null, "no trial without the switch");

    const plain = subscriptions();
    vm.runInContext("create()", sheet(plain, { noticeText: "0", renewalText: "", noticeUnit: "days" }));
    assert.equal(plain.data.manual[0].details.noticeValue, null);
    assert.equal(plain.data.manual[0].details.noticeUnit, "months", "a unit without a period is not taken");
    assert.equal(plain.data.manual[0].details.renewalMonths, null);
});

test("a failed write keeps the sheet open with what was typed", () => {
    const subs = subscriptions();
    subs.failStore = true;
    const s = sheet(subs, { name: "Verein" });
    vm.runInContext("create()", s);
    assert.equal(subs.data.manual.length, 0);
    assert.equal(subs.showAdd, true);
    assert.equal(s.name, "Verein");
});

test("an invalid form creates nothing", () => {
    const subs = subscriptions();
    vm.runInContext("create()", sheet(subs, { valid: false }));
    assert.equal(subs.data.manual.length, 0);
    assert.equal(subs.showAdd, true);
});

test("adding a detected series marks it and loads its bookings", () => {
    const subs = subscriptions();
    subs.x = { series_key: "netflix#1299", base_key: "netflix", amount_cents: -1299, account_id: 4 };
    vm.runInContext("setMarked(x, true)", subs);
    assert.ok(subs.data.entries["netflix#1299"]);
    assert.deepEqual(subs.reloaded.map(a => [...a]), [[4]]);
});
