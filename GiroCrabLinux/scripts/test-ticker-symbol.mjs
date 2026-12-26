import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Ticker symbol per security (#3694): SecuritySymbols.qml and the field of AssetClassificationSheet.qml
const read = name => readFileSync(new URL(`../qml/${name}`, import.meta.url), "utf8");
function fn(source, name) {
    const at = source.indexOf(`    function ${name}(`);
    assert.ok(at >= 0, name);
    let depth = 0, end = source.indexOf(") {", at) + 2;
    do { if (source[end] === "{") depth++; if (source[end] === "}") depth--; end++ } while (depth);
    return source.slice(at, end);
}
const store = read("SecuritySymbols.qml"), sheet = read("AssetClassificationSheet.qml");

test("the symbol is found however the bank wrote the ISIN", () => {
    const ctx = vm.createContext({ symbols: { IE00B4L5Y983: "EUNL.DE" } });
    vm.runInContext(fn(store, "ticker"), ctx);
    assert.equal(ctx.ticker(" ie00b4l5y983 "), "EUNL.DE");
    for (const none of ["", null, undefined, "US0378331005", "toString", "constructor"]) assert.equal(ctx.ticker(none), "", String(none));
});

test("only a security with an ISIN has a symbol", () => {
    const ctx = vm.createContext({});
    vm.runInContext(fn(store, "isinOf"), ctx);
    assert.equal(ctx.isinOf({ security_key: "isin:IE00B4L5Y983", asset_class: "equity", instrument: "etf" }), "IE00B4L5Y983");
    assert.equal(ctx.isinOf({ security_key: "isin:XF000BTC0017", asset_class: "crypto", instrument: "direct" }), "");
    assert.equal(ctx.isinOf({ security_key: "asset:4", asset_class: "commodity", instrument: "direct" }), "");
    assert.equal(ctx.isinOf(null), "");
});

function saved(o, saveTicker = () => {}) {
    const calls = [];
    const ctx = vm.createContext({ current: { security_key: "isin:IE00B4L5Y983" }, asset: "", instrument: "", initialAsset: "", initialInstrument: "",
        ticker: "", loadedTicker: "", tickerIsin: "IE00B4L5Y983", saved: false, error: "", hasNext: false, index: 0, load() {}, close() { calls.push(["close"]) },
        AssetClassification: { version: 0 }, SecuritySymbols: { save(i, s) { calls.push(["ticker", i, s]); saveTicker() } },
        AppModel: { isUnlocked: true, core: (m, a) => calls.push([m, a.value]), parseCoreError: m => ({ message: m }) }, ...o });
    vm.runInContext(fn(sheet, "save") + "\nsave(false)", ctx);
    return { calls, error: ctx.error };
}

test("only the user's own edit is written", () => {
    assert.deepEqual(saved({ ticker: " EUNL.DE ", loadedTicker: "EUNL.DE" }).calls, [["close"]]);
    assert.deepEqual(saved({ ticker: "4I1.DE" }).calls, [["ticker", "IE00B4L5Y983", "4I1.DE"], ["close"]]);
    assert.deepEqual(saved({ ticker: "", loadedTicker: "4I1.DE" }).calls, [["ticker", "IE00B4L5Y983", ""], ["close"]]);
    assert.deepEqual(saved({ ticker: "x", tickerIsin: "" }).calls, [["close"]]);
});

test("a rejected symbol saves nothing and keeps the dialog open", () => {
    const r = saved({ ticker: "a/b", asset: "equity" }, () => { throw new Error("nur Buchstaben") });
    assert.deepEqual(r.calls, [["ticker", "IE00B4L5Y983", "a/b"]]);
    assert.equal(r.error, "nur Buchstaben");
});
