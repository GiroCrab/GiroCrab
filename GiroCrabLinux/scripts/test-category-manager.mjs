import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// „Kategorien bearbeiten …“ (#2596, CategoryManager.swift): the search of the list and the parent picker.
const source = readFileSync(new URL("../qml/CategoryManagerSheet.qml", import.meta.url), "utf8");
const app = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
function fn(text, name) {
    const at = text.indexOf(`    function ${name}(`);
    assert.ok(at >= 0, name);
    const start = text.indexOf("{", text.indexOf(")", at));
    let depth = 1, end = start + 1;
    for (; depth && end < text.length; end++) {
        if (text[end] === "{") depth++;
        if (text[end] === "}") depth--;
    }
    return text.slice(at, end).trim();
}
const plain = x => JSON.parse(JSON.stringify(x));
const cats = [
    { id: 1, parent_id: null, name: "Wohnen", depth: 0 },
    { id: 2, parent_id: 1, name: "Energie", depth: 1 },
    { id: 3, parent_id: 2, name: "Strom", depth: 2 },
    { id: 4, parent_id: null, name: "Mobilität", depth: 0 },
    { id: 5, parent_id: 4, name: "Tanken", depth: 1 },
];
const ctx = { qsTr: s => s, AppModel: { categories: cats, sidebarTextMatches: (t, q) => t.toLowerCase().includes(q.trim().toLowerCase()) } };
vm.createContext(ctx);
vm.runInContext([fn(source, "listedRows"), fn(source, "parentOptions"), fn(app, "categoryMoveTargets")].join("\n")
    + "\nAppModel.categoryMoveTargets = categoryMoveTargets", ctx);
vm.runInContext("var categories = AppModel.categories", ctx);

test("without a search every category is listed in tree order", () => {
    assert.deepEqual(plain(ctx.listedRows(cats, "  ").map(c => c.id)), [1, 2, 3, 4, 5]);
});
test("a hit deep in a branch keeps the categories above it", () => {
    assert.deepEqual(plain(ctx.listedRows(cats, "strom").map(c => c.id)), [1, 2, 3]);
    assert.deepEqual(plain(ctx.listedRows(cats, "tank").map(c => c.id)), [4, 5]);
    assert.deepEqual(plain(ctx.listedRows(cats, "xyz")), []);
});
test("the parent picker offers the top level and never the category itself or its sub-categories", () => {
    const options = plain(ctx.parentOptions(cats[1]));
    assert.equal(options[0].id, null);
    assert.deepEqual(options.map(o => o.id), [null, 1, 4, 5]);
    assert.equal(options[3].text, " Tanken", "indented by depth");
    assert.deepEqual(plain(ctx.parentOptions(null)), []);
});
