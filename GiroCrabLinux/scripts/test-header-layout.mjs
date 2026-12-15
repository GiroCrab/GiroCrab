import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Kopfleiste (BookingHeaderLayout.swift, #2876): order, visibility and separators of the filter row
const source = readFileSync(new URL("../qml/BookingHeaderLayout.qml", import.meta.url), "utf8");
function bodyAfter(marker) {
    assert.ok(source.includes(marker), marker);
    const start = source.indexOf("{", source.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    assert.equal(depth, 0);
    return source.slice(start + 1, end - 1);
}
function fn(signature) { return `function ${signature} {${bodyAfter(`function ${signature}`)}}`; }
const itemIDs = [...source.matchAll(/\{ id: "(\w+)", title:/g)].map(m => m[1]);
const store = { headerLayout: "" };
const infoToggles = [...source.matchAll(/\{ key: "(\w+)", title:/g)].map(m => ({ key: m[1] }));
const LastFetch = { shown: false, setShown(on) { this.shown = on; } };
const ctx = { store, itemIDs, infoToggles, LastFetch, separatorPrefix: "separator:" };
vm.createContext(ctx);
vm.runInContext(`${["isSeparator(id)", "isRow(id)", "rowsOf(l)", "parse(value)", "save(order, hidden)", "isShown(id)", "setShown(id, shown)",
   "addSeparator()", "removeSeparator(id)", "canMove(id, step)", "move(id, step)", "reset()", "infoShown(key)", "setInfo(key, on)", "restoreDefaults()"].map(fn).join("\n")}
Object.defineProperty(globalThis, "current", { get: () => parse(store.headerLayout) });
Object.defineProperty(globalThis, "rows", { get: () => rowsOf(current) });`, ctx);
// arrays of the vm context have its prototypes: copy them for deepEqual
const rows = () => [...ctx.rows], hidden = () => [...ctx.current.hidden];
const visible = () => rows().filter(id => !hidden().includes(id));

test("the standard order is the row as it was, without a separator", () => {
    ctx.reset();
    assert.deepEqual(itemIDs, ["period", "filters", "tags", "accounts", "amount", "reset", "documents", "analytics", "refreshAccount"]);
    assert.deepEqual(rows(), itemIDs);
    assert.deepEqual(visible(), itemIDs);
});

test("a broken or foreign value is read as the standard layout", () => {
    for (const value of ["{", "[]", '{"order":"period"}', "null", '{"order":["period"]}']) {
        store.headerLayout = value;
        assert.deepEqual(rows(), itemIDs, value);
    }
});

test("unknown rows are dropped, duplicates once, missing controls appended", () => {
    store.headerLayout = JSON.stringify({ order: ["amount", "categorySums", "amount", "separator:a", "separator:", "period"], hidden: ["uncategorized"] });
    assert.deepEqual(rows(), ["amount", "separator:a", "period", "filters", "tags", "accounts", "reset", "documents", "analytics", "refreshAccount"]);
    assert.deepEqual(hidden(), []);
});

test("a hidden control keeps its place and comes back there", () => {
    ctx.reset();
    ctx.setShown("tags", false);
    assert.equal(ctx.isShown("tags"), false);
    assert.deepEqual(rows(), itemIDs);
    assert.ok(!visible().includes("tags"));
    ctx.setShown("tags", true);
    assert.deepEqual(visible(), itemIDs);
    assert.equal(store.headerLayout, "", "back to the standard: stored empty");
});

test("moving swaps neighbours and stops at both ends", () => {
    ctx.reset();
    assert.equal(ctx.canMove("period", -1), false);
    assert.equal(ctx.canMove("refreshAccount", 1), false);
    ctx.move("filters", -1);
    assert.deepEqual(rows().slice(0, 3), ["filters", "period", "tags"]);
    ctx.move("period", -1);
    assert.equal(store.headerLayout, "", "moved back: the standard again");
    ctx.move("filters", -1);
    ctx.move("refreshAccount", 1);
    assert.equal(rows().at(-1), "refreshAccount");
    assert.equal(ctx.canMove("nothing", 1), false);
});

test("separators: added at the front, moved like controls, removed by id", () => {
    ctx.reset();
    ctx.addSeparator();
    ctx.addSeparator();
    const [first, second] = rows();
    assert.ok(ctx.isSeparator(first) && ctx.isSeparator(second) && first !== second);
    ctx.move(second, 1);
    assert.deepEqual(rows().slice(0, 3), [first, "period", second]);
    ctx.removeSeparator(first);
    ctx.removeSeparator("period");
    assert.deepEqual(rows(), ["period", second].concat(itemIDs.slice(1)));
});

test("Standard wiederherstellen: the layout and every account detail, the fetch time off", () => {
    // the Mac's order: Bankname, IBAN / Kontonummer, Kontoinhaber, Abrufzeit, Kontonotiz
    assert.deepEqual(infoToggles.map(t => t.key), ["headerShowBankName", "headerShowAccountIdentifier", "headerShowAccountHolder", "lastFetch", "headerShowAccountNote"]);
    ctx.setShown("amount", false);
    for (const t of infoToggles) ctx.setInfo(t.key, t.key === "lastFetch");
    assert.equal(LastFetch.shown, true);
    assert.equal(ctx.infoShown("headerShowBankName"), false);
    ctx.restoreDefaults();
    assert.equal(store.headerLayout, "");
    for (const t of infoToggles) assert.equal(ctx.infoShown(t.key), t.key !== "lastFetch", t.key);
});

test("a layout saved before „Aktualisieren“ (#3116) gets it at the end, shown", () => {
    const before = ["analytics", "documents", "reset", "amount", "accounts", "tags", "filters", "period"];
    store.headerLayout = JSON.stringify({ order: before, hidden: ["tags"] });
    assert.deepEqual(rows(), before.concat(["refreshAccount"]));
    assert.equal(ctx.isShown("refreshAccount"), true);
    assert.equal(ctx.isShown("tags"), false);
});
