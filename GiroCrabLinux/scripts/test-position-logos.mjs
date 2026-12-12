import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Depot logos (#2231, PositionLogoIcon.swift): when a position asks for its logo, and the tile symbol without one
const source = readFileSync(new URL("../qml/MerchantLogos.qml", import.meta.url), "utf8");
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
const asked = [];
const ctx = { positionLogos: true, positionDomains: {}, asked,
              AppModel: { core: (m, a) => { asked.push(a); return a.isin === "IE00B4L5Y983" ? "ishares.com" : null } } };
vm.createContext(ctx);
vm.runInContext(`function positionDomain(p) {${bodyAfter("function positionDomain(p)")}}
function positionSymbol(c) {${bodyAfter("function positionSymbol(c)")}}`, ctx);
const position = (o = {}) => ({ isOwnItem: false, holding: { isin: "IE00B4L5Y983", wkn: "", name: "iShares Core MSCI World", ...o } });

test("the core is asked once per position, also when it knows no domain", () => {
    asked.length = 0;
    assert.equal(ctx.positionDomain(position()), "ishares.com");
    assert.equal(ctx.positionDomain(position()), "ishares.com");
    assert.equal(ctx.positionDomain(position({ isin: "DE0000000001", name: "Unbekannt" })), null);
    assert.equal(ctx.positionDomain(position({ isin: "DE0000000001", name: "Unbekannt" })), null);
    assert.equal(asked.length, 2);
});

test("nothing is asked with logos off or for an item the user named himself", () => {
    asked.length = 0;
    ctx.positionLogos = false;
    assert.equal(ctx.positionDomain(position({ isin: "IE00B4L5Y984" })), null);
    ctx.positionLogos = true;
    assert.equal(ctx.positionDomain({ ...position({ isin: "IE00B4L5Y985" }), isOwnItem: true }), null);
    assert.equal(asked.length, 0);
});

test("without a logo the tile shows the symbol of the class", () => {
    assert.equal(ctx.positionSymbol({ instrument: "etf", asset_class: "equity" }), "chart.line.uptrend.xyaxis");
    assert.equal(ctx.positionSymbol({ instrument: "fund", asset_class: "bond" }), "chart.line.uptrend.xyaxis");
    assert.equal(ctx.positionSymbol({ instrument: "single", asset_class: "crypto" }), "bitcoinsign.circle");
    assert.equal(ctx.positionSymbol({ instrument: "single", asset_class: "bond" }), "percent");
    assert.equal(ctx.positionSymbol({ instrument: "single", asset_class: "equity" }), "chart.bar.fill");
    assert.equal(ctx.positionSymbol({ security_key: "asset:12", instrument: "etf", asset_class: "equity" }), "cube.fill");
    assert.equal(ctx.positionSymbol({ instrument: "unclassified", asset_class: "unclassified" }), "chart.pie.fill");
    assert.equal(ctx.positionSymbol(null), "chart.pie.fill");
});
