import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Belege & Postbox › Mehrfachauswahl (#1968, DocumentsUI.swift / AppModel+Documents.swift)
function reader(file) {
    const source = readFileSync(new URL(`../qml/${file}`, import.meta.url), "utf8");
    return marker => {
        assert.ok(source.includes(marker), marker);
        const start = source.indexOf("{", source.indexOf(marker));
        let depth = 1, end = start + 1;
        for (; depth && end < source.length; end++) {
            if (source[end] === "{") depth++;
            if (source[end] === "}") depth--;
        }
        assert.equal(depth, 0);
        return source.slice(start + 1, end - 1);
    };
}
const view = reader("DocumentsView.qml"), model = reader("AppModel.qml");
const ctx = { calls: [], reloads: 0, errorMessage: "" };
vm.createContext(ctx);
vm.runInContext(`
function clickSelection(listed, current, anchor, id, ctrl, shift) {${view("function clickSelection(listed, current, anchor, id, ctrl, shift)")}}
function menuTargets(d, chosenDocs) {${view("function menuTargets(d, chosenDocs)")}}
function documentsChanged() { reloads++ }
function parseCoreError(err) { return { message: String(err) } }
function changeDocuments(ids, change) {${model("function changeDocuments(ids, change)")}}`, ctx);
const plain = v => JSON.parse(JSON.stringify(v));
const listed = [11, 12, 13, 14, 15];

test("a plain click chooses one document and sets the anchor", () => {
    assert.deepEqual(plain(ctx.clickSelection(listed, [11, 12], 11, 14, false, false)), { ids: [14], anchor: 14 });
});

test("Ctrl adds a document and removes a chosen one", () => {
    assert.deepEqual(plain(ctx.clickSelection(listed, [11], 11, 13, true, false)), { ids: [11, 13], anchor: 13 });
    assert.deepEqual(plain(ctx.clickSelection(listed, [11, 13], 13, 11, true, false)), { ids: [13], anchor: 11 });
});

test("Shift takes the documents from the anchor to the click in list order, both ways", () => {
    assert.deepEqual(plain(ctx.clickSelection(listed, [12], 12, 14, false, true)), { ids: [12, 13, 14], anchor: 12 });
    assert.deepEqual(plain(ctx.clickSelection(listed, [14], 14, 11, false, true)), { ids: [11, 12, 13, 14], anchor: 14 });
});

test("Shift without an anchor in the list acts like a plain click", () => {
    assert.deepEqual(plain(ctx.clickSelection(listed, [], null, 13, false, true)), { ids: [13], anchor: 13 });
    assert.deepEqual(plain(ctx.clickSelection(listed, [99], 99, 13, false, true)), { ids: [13], anchor: 13 });
});

test("the menu takes the whole selection only when the click is inside it", () => {
    const a = { id: 1 }, b = { id: 2 }, c = { id: 3 };
    assert.deepEqual(plain(ctx.menuTargets(b, [a, b])), [a, b]);
    assert.deepEqual(plain(ctx.menuTargets(c, [a, b])), [c]);
    assert.deepEqual(plain(ctx.menuTargets(a, [a])), [a]);
});

test("a batch tries every document, reloads once and shows the first error", () => {
    ctx.reloads = 0; ctx.errorMessage = "";
    const tried = [];
    const ok = ctx.changeDocuments([1, 2, 3], id => { tried.push(id); if (id !== 1) throw new Error(`kaputt ${id}`) });
    assert.equal(ok, false);
    assert.deepEqual(tried, [1, 2, 3]);
    assert.equal(ctx.reloads, 1);
    assert.equal(ctx.errorMessage, "kaputt 2");
    assert.equal(ctx.changeDocuments([1], () => {}), true);
    assert.equal(ctx.changeDocuments([], () => {}), false);
    assert.equal(ctx.reloads, 2);
});
