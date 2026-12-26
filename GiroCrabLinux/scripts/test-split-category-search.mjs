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
