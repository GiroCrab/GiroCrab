import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Konten › „Mögliche Doppel …“ (#1497): what the sheet says moves on merge (DuplicatesUI.swift › marks)
const source = readFileSync(new URL("../qml/Duplicates.qml", import.meta.url), "utf8");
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
vm.runInContext(`function rank(s) {${bodyAfter("function rank(s)")}}
function marks(s, kept, partner) {${bodyAfter("function marks(s, kept, partner)")}}
function key(pair) {${bodyAfter("function key(pair)")}}`, ctx);
const side = (o = {}) => ({ booking_id: 1, category_name: "", category_by_hand: false, note: "", tags: [], ...o });

test("a category by hand on the removed entry replaces the kept one's rule category", () => {
    const rule = side({ category_name: "Lebensmittel" });
    const hand = side({ category_name: "Bäcker", category_by_hand: true });
    assert.equal(ctx.marks(rule, true, hand).categoryReplaced, true);
    assert.equal(ctx.marks(hand, false, rule).categoryCarried, true);
    assert.equal(ctx.marks(rule, false, hand).categoryCarried, false);
    assert.equal(ctx.marks(hand, true, rule).categoryReplaced, false);
});

test("an empty kept category is filled, not replaced", () => {
    const hand = side({ category_name: "Bäcker", category_by_hand: true });
    assert.equal(ctx.marks(side(), true, hand).categoryReplaced, false);
    assert.equal(ctx.marks(hand, false, side()).categoryCarried, true);
});

test("a different note and missing tags of the removed entry come along", () => {
    const kept = side({ note: "Frühstück", tags: ["Urlaub"] });
    assert.equal(ctx.marks(side({ note: " Frühstück " }), false, kept).noteCarried, false);
    assert.equal(ctx.marks(side({ note: "Sonntag" }), false, kept).noteCarried, true);
    assert.equal(ctx.marks(side({ note: "  " }), false, kept).noteCarried, false);
    assert.equal(ctx.marks(side({ tags: ["Urlaub"] }), false, kept).tagsCarried, false);
    assert.equal(ctx.marks(side({ tags: ["Urlaub", "Familie"] }), false, kept).tagsCarried, true);
    // the kept entry itself carries nothing
    const m = ctx.marks(side({ note: "x", tags: ["y"] }), true, side());
    assert.equal(m.noteCarried || m.tagsCarried || m.categoryCarried, false);
});

test("each pair has its own key for the chosen entry", () => {
    assert.equal(ctx.key({ bank: { booking_id: 4 }, imported: { booking_id: 9 } }), "4-9");
    assert.notEqual(ctx.key({ bank: { booking_id: 4 }, imported: { booking_id: 9 } }),
                    ctx.key({ bank: { booking_id: 9 }, imported: { booking_id: 4 } }));
});
