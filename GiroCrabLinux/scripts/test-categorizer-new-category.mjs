import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Kategorisieren-Dialog (#3053, CategorizerSheet.qml): the search text offers
// "Neue Kategorie „…“ anlegen" unless a category already has that name or path
// (CategorizerSheet.newCategoryName(for:among:) in CommandPalette.swift).
const source = readFileSync(new URL("../qml/CategorizerSheet.qml", import.meta.url), "utf8");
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
const ctx = {};
vm.createContext(ctx);
vm.runInContext(`function newCategoryName(text, categories) {${bodyAfter("function newCategoryName(text, categories)")}}`, ctx);
const categories = [
    { edit_name: "Lebensmittel", path: "Lebensmittel" },
    { edit_name: "Lieferdienste", path: "Restaurant › Lieferdienste" },
];
const name = q => ctx.newCategoryName(q, categories);

test("a new name is offered trimmed", () => {
    assert.equal(name("  Haustier "), "Haustier");
});

test("nothing for an empty search", () => {
    assert.equal(name(""), "");
    assert.equal(name("   "), "");
});

test("nothing when a category has that name or path, ignoring case", () => {
    assert.equal(name("lebensmittel"), "");
    assert.equal(name("LIEFERDIENSTE"), "");
    assert.equal(name("restaurant › lieferdienste"), "");
});

test("a part of a name is still new", () => {
    assert.equal(name("Liefer"), "Liefer");
});
