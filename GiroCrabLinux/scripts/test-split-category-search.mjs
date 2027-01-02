import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// The category search of the split dialog (#3807): SplitBookingTests.swift ›
// testSplitCategoryFilterMatchesFullPathContiguous
const read = name => readFileSync(new URL(`../qml/${name}`, import.meta.url), "utf8");
const source = read("SplitCategoryPicker.qml");
const fold = read("Fmt.qml").split("\n").find(l => l.trim().startsWith("function fold("));
function body(marker) {
    const at = source.indexOf(marker);
    assert.ok(at >= 0, marker);
    return source.slice(at, source.indexOf("\n    }", at) + 6);
}
const ctx = vm.createContext({
    AppModel: { categories: [
        { id: 1, path: "Lebensmittel › Ernährung", sf_symbol: "cart", color_hex: "#111111" },
        { id: 2, path: "Haushalt › Energie › Strom", sf_symbol: "bolt", color_hex: "#222222" }] },
    SidebarModel: { uncategorizedLabel: "Ohne Kategorie" },
    pop: { closed: 0, close() { this.closed++ } }, chosen: [], picked(id) { ctx.chosen.push(id) }, categoryID: 1
});
vm.runInContext(`${fold}\nvar Fmt = { fold };\n${body("function matches(")}\n${body("function hits(")}\n${body("function choose(")}`, ctx);
const ids = query => Array.from(ctx.hits(query), o => o.id);

test("a contiguous part of the full path matches, whatever case and umlauts", () => {
    const path = "Lebensmittel › Ernährung";
    for (const query of ["", "ern", "ERNÄHRUNG", "ernahrung", "  ern  "]) assert.equal(ctx.matches(path, query), true, query);
    assert.equal(ctx.matches("Haushalt › Energie › Strom", "halt › en"), true);
});

test("the search is never fuzzy", () => {
    assert.equal(ctx.matches("Reisen › Nebenkosten", "ern"), false);
    assert.equal(ctx.matches("Einzahlung › Reise › Nebenkosten", "ern"), false);
    assert.equal(ctx.matches("Lebensmittel › Ernährung", "e r n"), false);
});

test("„Ohne Kategorie“ comes first and is found by its name", () => {
    assert.deepEqual(ids(""), [null, 1, 2]);
    assert.deepEqual(ids("ohne"), [null]);
    assert.deepEqual(ids("strom"), [2]);
    assert.deepEqual(ids("xyz"), []);
});

test("picking closes the list and reports only a change", () => {
    ctx.choose(undefined);
    assert.equal(ctx.pop.closed, 0);
    ctx.choose({ id: 1 });
    ctx.choose({ id: null });
    assert.equal(ctx.pop.closed, 2);
    assert.deepEqual(ctx.chosen, [null]);
});

test("on opening, the arrow keys start at the chosen category", () => {
    const at = source.indexOf("onOpened: {");
    const opened = source.slice(at + "onOpened: ".length, source.indexOf("\n        }", at) + 10);
    const down = source.match(/Keys\.onDownPressed: (list\..+)/)[1];
    const run = categoryID => {
        const list = { currentIndex: -1, count: 3, shownAt: null, positionViewAtIndex(i) { this.shownAt = i } };
        const c = vm.createContext({ list, picker: { categoryID }, shown: [{ id: null }, { id: 1 }, { id: 2 }],
            pop: {}, ReportDialogs: { track() {} }, query: { forceActiveFocus() {} }, ListView: { Center: 1 } });
        vm.runInContext(opened, c);
        const start = list.currentIndex;
        vm.runInContext(down, c);
        return [start, list.shownAt, list.currentIndex];
    };
    assert.deepEqual(run(1), [1, 1, 2]);
    assert.deepEqual(run(null), [0, 0, 1]);
    assert.deepEqual(run(99), [-1, null, 0]);
});

test("category names are shown as plain text", () => {
    for (const text of ["picker.title", "entry.modelData.path"])
        assert.ok(source.includes(`text: ${text}; textFormat: Text.PlainText`), text);
});

test("categories loaded again while the list is open: a deleted one goes, the highlighted one stays", () => {
    const line = source.match(/function filter\(\) \{.+\}\n/)[0], at = source.indexOf("function refresh() {");
    const refresh = source.slice(at, source.indexOf("\n        }", at) + 10);
    const c = vm.createContext({ visible: true, all: [{ id: null }, { id: 1 }, { id: 2 }, { id: 3 }], shown: [], query: { text: "" }, list: { currentIndex: -1 }, picker: { hits: () => c.all } });
    vm.runInContext(line + refresh, c);
    const shown = () => Array.from(c.shown, o => o.id);
    c.filter();
    c.list.currentIndex = 3;
    c.all = c.all.filter(o => o.id !== 1);
    c.refresh();
    assert.deepEqual([shown(), c.list.currentIndex], [[null, 2, 3], 2]);
    c.all = c.all.filter(o => o.id !== 3);
    c.refresh();
    assert.deepEqual([shown(), c.list.currentIndex], [[null, 2], -1], "the highlighted one is gone");
    c.visible = false;
    c.all = [];
    c.refresh();
    assert.equal(c.shown.length, 2, "closed: nothing to do");
    assert.match(source, /target: AppModel\n\s+function onCategoriesChanged\(\) \{ pop\.refresh\(\) \}/);
});
