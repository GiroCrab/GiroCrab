// „Abos & Verträge“ in the Linux app (#1787): an entry follows its series when a price change gives it a new
// key (AppModel+Subscriptions.swift › reconcileSubscriptionKeys), and a save keeps the fields the Mac writes
// (identity of the series, own name). Cases after SubscriptionsTests.swift.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const source = readFileSync(new URL("../qml/Subscriptions.qml", import.meta.url), "utf8");
/// The whole `function name(…) { … }` from Subscriptions.qml.
function fn(name) {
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

const names = ["displayName", "details", "encodeDetails", "decode", "encode", "copy", "remember", "baseKeyOf", "amountOf", "renamedSiblings",
               "reconcile", "currentKey", "setMarked", "setDetails"];
function model(recurring) {
    const s = {
        AppModel: { recurring }, data: { entries: {}, manual: [] }, loaded: true, movedKeys: {}, selectedID: null,
        stores: 0, failStore: false,
        store(v) { if (s.failStore) return false; s.stores++; s.data = v; return true },
        load() {}, reloadBookings() {},
    };
    vm.createContext(s);
    vm.runInContext(names.map(fn).join("\n"), s);
    return s;
}
const series = (base, cents, account = 1) => ({ series_key: `${base}#${Math.abs(cents)}`, base_key: base, amount_cents: cents, account_id: account });
const run = (s, code) => vm.runInContext(code, s);
const mark = (s, x) => { s.x = x; run(s, "setMarked(x, true)") };
const setRecurring = (s, list) => { s.AppModel.recurring = list };
const entry = (s, x) => s.data.entries[x.series_key];
const reconcile = s => run(s, "reconcile()");

test("an entry follows its series when the price changes the key", () => {
    const old = series("netflix", -1299), other = series("strom", -8000);
    const s = model([old, other]);
    mark(s, old);
    s.item = { series: old };
    s.d = Object.assign(run(s, "details(data.entries[item.series.series_key])"), { note: "Preis erhöht", noticeValue: 2 });
    run(s, "setDetails(item, d)");
    const risen = series("netflix", -1499);
    setRecurring(s, [risen, other]);
    reconcile(s);
    assert.equal(entry(s, old), undefined, "the old key must not stay behind");
    assert.equal(entry(s, risen).note, "Preis erhöht");
    assert.equal(entry(s, risen).noticeValue, 2);
    assert.equal(entry(s, risen).lastAmountCents, -1499);
});

test("an ended contract does not pass its fields to another contract of the payee", () => {
    const old = series("verein", -1000);
    const s = model([old]);
    mark(s, old);
    const cheaper = series("verein", -200);
    setRecurring(s, [cheaper]);
    reconcile(s);
    assert.equal(entry(s, cheaper), undefined, "an unmarked contract must not become a subscription");
    assert.ok(entry(s, old));
    // a price rise of about 15 % is still the same contract
    const risen = series("verein", -1150);
    setRecurring(s, [risen]);
    reconcile(s);
    assert.ok(entry(s, risen));
});

test("a series that already existed next to the entry is never its successor", () => {
    const a = series("versicherung", -1000), sibling = series("versicherung", -1200);
    const s = model([a, sibling]);
    mark(s, a);
    setRecurring(s, [sibling]);
    reconcile(s);
    assert.equal(entry(s, sibling), undefined, "the other contract stays unmarked");
    assert.ok(entry(s, a));
});

test("a sibling stays excluded after its own price change", () => {
    const a = series("telefon", -1000), b = series("telefon", -1300);
    const s = model([a, b]);
    mark(s, a);
    const b2 = series("telefon", -1400);
    setRecurring(s, [a, b2]);
    reconcile(s);
    setRecurring(s, [b2]);
    reconcile(s);
    assert.ok(entry(s, a), "kept for when it is back");
    assert.equal(entry(s, b2), undefined);
});

test("an absent sibling stays excluded after the entry moved", () => {
    const a = series("telefon", -1000), b = series("telefon", -1300);
    const s = model([a, b]);
    mark(s, a);
    const risen = series("telefon", -1100);
    setRecurring(s, [risen]);
    reconcile(s);
    assert.ok(entry(s, risen));
    setRecurring(s, [b]);
    reconcile(s);
    assert.ok(entry(s, risen), "kept for when it is back");
    assert.equal(entry(s, b), undefined);
});

test("a target claimed by two entries goes to neither", () => {
    const a = series("gym", -1000), b = series("gym", -1400);
    const s = model([a, b]);
    mark(s, a);
    mark(s, b);
    // no sibling history: both entries would take the series on their own, only the shared claim stops them
    for (const k in s.data.entries) s.data.entries[k].siblingKeys = [];
    const c = series("gym", -1200);
    setRecurring(s, [c]);
    reconcile(s);
    assert.ok(entry(s, a));
    assert.ok(entry(s, b));
    assert.equal(entry(s, c), undefined);
});

test("ambiguous series are not matched by guessing", () => {
    const old = series("cloud", -1000);
    const s = model([old]);
    mark(s, old);
    const x = series("cloud", -800), y = series("cloud", -1200);
    setRecurring(s, [x, y]);
    reconcile(s);
    assert.ok(entry(s, old), "kept for when it is back");
    assert.equal(entry(s, x), undefined);
    assert.equal(entry(s, y), undefined);
});

test("a marked series in the window keeps the orphaned entry where it is (#2219)", () => {
    const old = { series_key: "abo", base_key: "abo", amount_cents: -1299, account_id: 1 };
    const s = model([old]);
    mark(s, old);
    s.data.entries.abo = Object.assign({}, s.data.entries.abo, { note: "Kündigen zum Jahresende" });
    const successor = series("abo", -1299), second = series("abo", -999);
    setRecurring(s, [successor, second]);
    mark(s, successor);
    reconcile(s);
    assert.equal(entry(s, second), undefined, "the other contract was never marked");
    assert.equal(s.data.entries.abo.note, "Kündigen zum Jahresende", "kept as it is");
});

test("an orphan with a marked series in its window still counts as a claimant (#2219)", () => {
    const a = series("bahn", -1000), b = series("bahn", -2000);
    const s = model([a, b]);
    mark(s, a);
    mark(s, b);
    for (const k in s.data.entries) s.data.entries[k].siblingKeys = [];
    const marked = series("bahn", -600), shared = series("bahn", -1400);
    setRecurring(s, [marked, shared]);
    mark(s, marked);
    reconcile(s);
    assert.equal(entry(s, shared), undefined, "claimed by two orphans: goes to neither");
    assert.ok(entry(s, a));
    assert.ok(entry(s, b));
});

test("a pending inspector edit follows the moved entry and keeps its identity (#2219)", () => {
    const old = series("musik", -999);
    const s = model([old]);
    mark(s, old);
    s.selectedID = old.series_key;
    s.item = { series: old };
    s.draft = Object.assign(run(s, "details(data.entries[item.series.series_key])"), { note: "gerade getippt" });
    const risen = series("musik", -1099);
    setRecurring(s, [risen]);
    reconcile(s);
    assert.equal(s.selectedID, risen.series_key);
    // the inspector of the old key saves when it disappears
    run(s, "setDetails(item, draft)");
    assert.equal(entry(s, risen).note, "gerade getippt");
    assert.equal(entry(s, risen).lastAmountCents, -1099, "the draft must not bring back the old amount");
    assert.equal(entry(s, old), undefined, "nothing is stored under the old key again");
});

test("a failed write keeps the old key and the selection", () => {
    const old = series("zeitung", -1000);
    const s = model([old]);
    mark(s, old);
    s.selectedID = old.series_key;
    s.failStore = true;
    setRecurring(s, [series("zeitung", -1100)]);
    reconcile(s);
    assert.ok(entry(s, old));
    assert.equal(s.selectedID, old.series_key);
});

test("nothing is written when the entries are already current", () => {
    const a = series("strom", -8000);
    const s = model([a]);
    mark(s, a);
    const before = s.stores;
    reconcile(s);
    reconcile(s);
    assert.equal(s.stores, before);
});

test("a save keeps the fields the Mac writes (identity, own name)", () => {
    const s = model([]);
    const stored = JSON.stringify({ entries: { "abo#1299": { accountId: 4, baseKey: "abo", cancelled: false, lastAmountCents: -1299,
        name: "Mein Abo", note: "x", noticeUnit: "months", siblingKeys: ["abo#999"] } }, manual: [] });
    s.stored = stored;
    run(s, "data = decode(stored, null)");
    assert.equal(run(s, "encode(data)"), stored, "decoded and encoded again: the same text as the Mac's");
    s.item = { series: { series_key: "abo#1299" } };
    run(s, "setDetails(item, Object.assign(details(data.entries['abo#1299']), { note: 'neu' }))");
    const e = s.data.entries["abo#1299"];
    assert.equal(e.note, "neu");
    assert.equal(e.name, "Mein Abo");
    assert.equal(e.baseKey, "abo");
    assert.equal(e.accountId, 4);
    assert.deepEqual([...e.siblingKeys], ["abo#999"]);
});

test("a detected series can be renamed; an empty name is the detected one (#2026)", () => {
    const a = series("netflix", -1299);
    const s = model([a]);
    mark(s, a);
    s.item = { series: a };
    run(s, "setDetails(item, Object.assign(details(data.entries[item.series.series_key]), { name: '  Streaming  ' }))");
    assert.equal(run(s, "displayName(data.entries['netflix#1299'], 'NETFLIX.COM')"), "Streaming");
    // the name survives a price change
    const risen = series("netflix", -1499);
    setRecurring(s, [risen]);
    reconcile(s);
    assert.equal(entry(s, risen).name, "  Streaming  ");
    s.item = { series: risen };
    run(s, "setDetails(item, Object.assign(details(data.entries[item.series.series_key]), { name: null }))");
    assert.equal(run(s, "displayName(data.entries['netflix#1499'], 'NETFLIX.COM')"), "NETFLIX.COM");
    assert.equal(run(s, "displayName(details({ name: '   ' }), 'NETFLIX.COM')"), "NETFLIX.COM");
});

// SubscriptionsView.qml › shown: the search finds a renamed series by its own and its detected name (#2026).
const view = readFileSync(new URL("../qml/SubscriptionsView.qml", import.meta.url), "utf8");
function shown(items, search) {
    const at = view.indexOf("readonly property var shown: {");
    assert.ok(at >= 0);
    const start = view.indexOf("{", at);
    let depth = 1, end = start + 1;
    for (; depth && end < view.length; end++) {
        if (view[end] === "{") depth++;
        if (view[end] === "}") depth--;
    }
    const ctx = { search, statusFilter: "all", kindFilter: "all", rhythmFilter: "", prefs: { hideEnded: false },
                  Subscriptions: { items, statusMatches: () => true, kindMatches: () => true } };
    vm.createContext(ctx);
    return vm.runInContext(`(() => {${view.slice(start + 1, end - 1)}})()`, ctx);
}
test("a renamed subscription is found by its own and by its detected name", () => {
    const renamed = { name: "Familien-Streaming", details: { note: "" }, series: { name: "Netflix" } };
    const manual = { name: "Fitnessstudio", details: { note: "Vertrag bis 2027" }, series: null };
    const items = [renamed, manual];
    assert.deepEqual(shown(items, "familien"), [renamed]);
    assert.deepEqual(shown(items, " NETFLIX "), [renamed]);
    assert.deepEqual(shown(items, "2027"), [manual]);
    assert.deepEqual(shown(items, "zeitung"), []);
    assert.equal(shown(items, "").length, 2);
});

// „Problem melden“ (#301): the own name and the detected name as placeholder are personal.
test("the name field of a detected series is marked sensitive", () => {
    const inspector = readFileSync(new URL("../qml/SubscriptionInspector.qml", import.meta.url), "utf8");
    const at = inspector.indexOf("placeholderText: detail.item && detail.item.series ? detail.item.series.name");
    assert.ok(at >= 0);
    const start = inspector.lastIndexOf("TextField {", at);
    let depth = 0, end = start;
    for (; end < inspector.length; end++) {
        if (inspector[end] === "{") depth++;
        if (inspector[end] === "}" && --depth === 0) break;
    }
    const field = inspector.slice(start, end + 1);
    assert.match(field, /text: detail\.draft\.name/);
    assert.match(field, /Sensitive \{\s*\}/);
});
