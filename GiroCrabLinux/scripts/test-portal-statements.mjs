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
vm.runInContext(`${body("amexPdf")}\n${body("amexWanted")}\n${body("amexUndated")}\n${body("listForShownCard")}\n${body("visaWanted")}\nthis.amexWanted = amexWanted; this.amexUndated = amexUndated; this.listForShownCard = listForShownCard; this.visaWanted = visaWanted`, ctx);
const plain = v => JSON.parse(JSON.stringify(v));
const wanted = (...a) => plain(ctx.amexWanted(...a));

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

// Amazon Visa (#1925): the entries of the captured list or the page's PDF links
test("Visa: dated, new and recent entries, newest first, at most `limit`", () => {
    const e = (date, path) => ({ date, path, ref: null });
    const entries = [e("2026-09-15", "/a.pdf"), e("", "/undated.pdf"), e("2026-11-15", "/b.pdf"),
                     e("2026-10-15", "/c.pdf"), e("2024-01-15", "/old.pdf")];
    assert.deepEqual(plain(ctx.visaWanted(entries, ["2026-10-15"], "2024-12-17", 24)).map(x => x.path), ["/b.pdf", "/a.pdf"]);
    assert.deepEqual(plain(ctx.visaWanted(entries, [], "", 1)).map(x => x.path), ["/b.pdf"]);
});

// visaPdfLinksJS runs in the portal page: here against a stand-in document
const script = (() => {
    const start = source.indexOf("visaPdfLinksJS: `") + "visaPdfLinksJS: `".length;
    return source.slice(start, source.indexOf("`", start)).replace(/\\\\/g, "\\");
})();
const links = rows => {
    const anchors = rows.map(r => {
        const row = r.row === undefined ? null : { innerText: r.row };
        return { href: r.href, innerText: r.text || "", getBoundingClientRect: () => ({ width: r.hidden ? 0 : 10, height: 10 }),
                 closest: () => row };
    });
    const page = { document: { querySelectorAll: () => anchors } };
    vm.createContext(page);
    return JSON.parse(vm.runInContext(script, page));
};

test("Visa: PDF links take the closing date of their row", () => {
    assert.deepEqual(links([
        { href: "https://p.example/s/1.pdf", row: "Abrechnung vom 25.10.2026 · PDF" },
        { href: "https://p.example/s/2.pdf?v=1", row: "01.09.2026 – 30.09.2026" },
        { href: "https://p.example/s/3.pdf", row: "01.09.2026 und 30.09.2026" },
        { href: "https://p.example/s/4.pdf", text: "2026-08-31" },
        { href: "https://p.example/s/5.pdf", row: "29.02.2025" },
        { href: "https://p.example/s/6.html", row: "25.10.2026" },
        { href: "https://p.example/s/7.pdf", row: "25.10.2026", hidden: true },
        { href: "https://p.example/s/8.pdf", row: "01.09.2026 – 30.09.2026; 01.10.2026 – 31.10.2026" },
        { href: "https://p.example/s/9.pdf", row: "01.09.2026 – 30.09.2026 (Zeitraum 01.09.2026 – 30.09.2026)" }]),
    [{ href: "https://p.example/s/1.pdf", date: "2026-10-25" },
     { href: "https://p.example/s/2.pdf?v=1", date: "2026-09-30" },
     { href: "https://p.example/s/3.pdf", date: "" },
     { href: "https://p.example/s/4.pdf", date: "2026-08-31" },
     { href: "https://p.example/s/5.pdf", date: "" },
     { href: "https://p.example/s/8.pdf", date: "" },
     { href: "https://p.example/s/9.pdf", date: "2026-09-30" }]);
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
