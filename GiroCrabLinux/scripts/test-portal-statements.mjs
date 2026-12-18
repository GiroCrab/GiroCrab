import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Kontoauszüge aus dem Kartenportal (PortalUI.swift › amexStatements, #1925): which entries of
// the Amex statement list PortalWebLoginFlow.qml downloads.
const source = readFileSync(new URL("../qml/PortalWebLoginFlow.qml", import.meta.url), "utf8");
const body = name => {
    const marker = `function ${name}(`;
    const start = source.indexOf("{", source.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    return source.slice(source.indexOf(marker), end);
};
const ctx = {};
vm.createContext(ctx);
vm.runInContext(`${body("amexPdf")}\n${body("amexWanted")}\n${body("amexUndated")}\n${body("listForShownCard")}\nthis.amexWanted = amexWanted; this.amexUndated = amexUndated; this.listForShownCard = listForShownCard`, ctx);
const wanted = (...a) => JSON.parse(JSON.stringify(ctx.amexWanted(...a)));

// synthetic list in the shape of `documents/info/statements`
const entry = (date, extra = {}) => ({ end_date: date, available: true, archived: false,
    available_formats: [{ format: "CSV", url: `/st/${date}.csv` }, { format: "pdf", url: `/st/${date}.pdf` }], ...extra });

test("new statements with a PDF come newest first", () => {
    const items = [entry("2026-09-25"), entry("2026-11-25"), entry("2026-10-25")];
    assert.deepEqual(wanted(items, [], "", 24), [
        { date: "2026-11-25", path: "/st/2026-11-25.pdf" },
        { date: "2026-10-25", path: "/st/2026-10-25.pdf" },
        { date: "2026-09-25", path: "/st/2026-09-25.pdf" }]);
});

test("known, older, archived, unavailable and PDF-less entries are left out", () => {
    const items = [
        entry("2026-11-25"),
        entry("2026-10-25"),                                   // the card has it
        entry("2024-10-25"),                                   // before `since`
        entry("2026-09-25", { archived: true }),
        entry("2026-08-25", { available: false }),
        entry("2026-07-25", { available_formats: [{ format: "CSV", url: "/x.csv" }] }),
        entry("2026-06", {}),                                  // no full date
        { end_date: "2026-05-25" },                            // no formats at all
        null];
    assert.deepEqual(wanted(items, ["2026-10-25"], "2024-12-17", 24).map(w => w.date), ["2026-11-25"]);
});

test("at most `limit`, the newest", () => {
    const items = ["2026-01-25", "2026-02-25", "2026-03-25", "2026-04-25"].map(d => entry(d));
    assert.deepEqual(wanted(items, [], "", 2).map(w => w.date), ["2026-04-25", "2026-03-25"]);
});

test("available statements with a PDF but no usable closing date count as not fetched", () => {
    const items = [entry("2026-11-25"), entry(""), entry("2026-10"), entry(undefined),
                   entry("", { archived: true }), entry("", { available: false }), entry("", { available_formats: [] })];
    assert.equal(ctx.amexUndated(items), 3);
    assert.equal(ctx.amexUndated([entry("2026-11-25")]), 0);
});

test("only the shown card's list is taken; a late list of another card is not", () => {
    ctx.statementList = null; ctx.listCard = "B";
    assert.equal(ctx.listForShownCard(), false);
    ctx.statementList = { card: "A" };
    assert.equal(ctx.listForShownCard(), false);
    ctx.statementList = { card: "B" };
    assert.equal(ctx.listForShownCard(), true);
    ctx.listCard = "";
    ctx.statementList = { card: "A" };
    assert.equal(ctx.listForShownCard(), true);
});
