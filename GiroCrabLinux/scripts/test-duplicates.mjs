import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Konten › „Mögliche Duplikate …“ (#1497): what the sheet says moves on merge (DuplicatesUI.swift › marks)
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

// „Problem melden“ (#301): what each text of the sheet is marked as. A mark removed from a field fails here.
function textBlock(file, expr) {
    const text = readFileSync(new URL(`../qml/${file}`, import.meta.url), "utf8");
    const at = text.indexOf(`text: ${expr}`);
    assert.ok(at >= 0, `${file}: text: ${expr}`);
    const start = text.lastIndexOf("Text {", at);
    let depth = 0, end = start;
    for (; end < text.length; end++) {
        if (text[end] === "{") depth++;
        if (text[end] === "}" && --depth === 0) break;
    }
    return text.slice(start, end + 1);
}
test("personal texts, amounts and labels carry their bug report marks", () => {
    const personal = [
        ["DuplicatesSheet.qml", "row.modelData.account_name"],
        ["DuplicateChoice.qml", 'choice.side.counterparty === ""'],
        ["DuplicateChoice.qml", "choice.side.purpose"],
        ["DuplicateChoice.qml", "choice.side.note"],
    ];
    for (const [file, expr] of personal) assert.match(textBlock(file, expr), /Sensitive \{\s*\}/, expr);
    assert.match(textBlock("DuplicatesSheet.qml", "Fmt.money(row.modelData.amount_cents"), /Sensitive \{ amounts: true \}/);
    assert.match(textBlock("DuplicateChoice.qml", 'choice.side.category_name === ""'), /Sensitive \{ labels: true \}/);
    assert.match(textBlock("DuplicateChoice.qml", 'choice.side.tags.join(", ")'), /Sensitive \{ tagName: true \}/);
});
test("the dimmed entry is drawn as one layer, so no text shows through the marks", () => {
    const choice = readFileSync(new URL("../qml/DuplicateChoice.qml", import.meta.url), "utf8");
    assert.match(choice, /opacity: kept \? 1 : 0\.7/);
    assert.match(choice, /layer\.enabled: !kept/);
});
