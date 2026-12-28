import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Crypto holdings (#1836): what the position sheet saves (CryptoHoldingsUI.swift › CryptoPositionSheet)
// and the toast of "Kurse aktualisieren" (AppModel+Crypto.swift › refreshCryptoPrices).
function reader(file) {
    const source = readFileSync(new URL(`../qml/${file}`, import.meta.url), "utf8");
    return marker => {
        assert.ok(source.includes(marker), marker);
        const start = source.indexOf("{", source.indexOf(marker));
        let depth = 1, end = start + 1;
        for (; depth && end < source.length; end++) {
            if (source[end] === "{") depth++;
            if (source[end] === "}") depth--;
        }
        assert.equal(depth, 0);
        return source.slice(start + 1, end - 1);
    };
}
const crypto = reader("Crypto.qml"), numbers = reader("NumberText.qml");

function context(decimalPoint) {
    const ctx = { Fmt: { locale: { decimalPoint } }, qsTr: s => s };
    vm.createContext(ctx);
    vm.runInContext(`
String.prototype.arg = function (v) { return this.replace(/%\\d/, v) };
function parseNumber(input) {${numbers("function parseNumber(input)")}}
var NumberText = {
    parseNumber,
    price(input) {${numbers("function price(input)")}},
    formatPrice(value) {${numbers("function formatPrice(value)")}},
};
function ticker(text) {${crypto("function ticker(text)")}}
function quantity(text, prefilled, stored) {${crypto("function quantity(text, prefilled, stored)")}}
function purchase(text, storedText, storedPrice) {${crypto("function purchase(text, storedText, storedPrice)")}}
function refreshOutcome(r) {${crypto("function refreshOutcome(r)")}}`, ctx);
    return ctx;
}
const de = context(","), en = context(".");
const plain = v => JSON.parse(JSON.stringify(v));

test("the ticker is saved trimmed and in capitals", () => {
    assert.equal(de.ticker("  btc "), "BTC");
    assert.equal(de.ticker(""), "");
});

test("a quantity must be greater than 0; the prefilled one keeps the stored digits", () => {
    assert.equal(de.quantity("0,25", "", 0), 0.25);
    assert.equal(de.quantity("0", "", 0), null);
    assert.equal(de.quantity("-1", "", 0), null);
    assert.equal(de.quantity("abc", "", 0), null);
    // shown rounded to 8 decimals, saved unrounded while unchanged
    assert.equal(de.quantity("0,12345679", "0,12345679", 0.123456789123), 0.123456789123);
    assert.equal(de.quantity("0,5", "0,12345679", 0.123456789123), 0.5);
});

test("the purchase price is optional, grouped thousands and many decimals read back", () => {
    assert.deepEqual(plain(de.purchase("", null, null)), { ok: true, price: null });
    assert.deepEqual(plain(de.purchase("30.000", null, null)), { ok: true, price: 30000 });
    assert.deepEqual(plain(de.purchase("30.000,50", null, null)), { ok: true, price: 30000.5 });
    assert.deepEqual(plain(de.purchase("0,000012", null, null)), { ok: true, price: 0.000012 });
    assert.deepEqual(plain(en.purchase("30,000", null, null)), { ok: true, price: 30000 });
    assert.deepEqual(plain(de.purchase("-5", null, null)), { ok: false, price: null });
    assert.deepEqual(plain(de.purchase("zehn", null, null)), { ok: false, price: null });
});

test("an unchanged prefilled purchase price saves the stored one", () => {
    const stored = 30000.123456789;
    const text = de.NumberText.formatPrice(stored);
    assert.equal(text, "30000,123456789");
    assert.deepEqual(plain(de.purchase(text, text, stored)), { ok: true, price: stored });
    assert.equal(de.NumberText.formatPrice(0.0000001), "0,0000001");
    assert.equal(en.NumberText.formatPrice(1800), "1800");
});

test("the refresh toast names unknown tickers and a network problem together", () => {
    assert.equal(de.refreshOutcome({ updated: 2, unknown: [], error: null }), "Kurse aktualisiert");
    assert.equal(de.refreshOutcome({ updated: 1, unknown: ["FOO", "BAR"], error: "Zeitüberschreitung" }),
                 "Kein Euro-Kurs für FOO, BAR · Kurse konnten nicht geladen werden: Zeitüberschreitung");
});

test("one backfill at a time, also across closing and reopening the coverage sheet (#2888)", () => {
    const pending = [];
    const ctx = {
        qsTr: s => s, toasts: [],
        AppModel: { vaultGeneration: 1, set toast(t) { ctx.toasts.push(t) }, parseCoreError: e => ({ message: String(e) }),
                    coreAsync(method, args, ok, err) { pending.push({ method, args, ok, err }) } },
    };
    vm.createContext(ctx);
    vm.runInContext(`String.prototype.arg = function (v) { return this.replace(/%\\d/, v) };
        var backfilling = null, revision = 0;
        function pricesLogged() {}
        function changed() { revision++ }
        function backfill(accountId, done) {${crypto("function backfill(accountId, done)")}}`, ctx);
    const done = [];
    ctx.backfill(7, () => done.push("first"));
    ctx.backfill(7, () => done.push("second"));
    assert.equal(pending.length, 1);
    assert.equal(ctx.backfilling, 7);
    pending[0].ok({ filled_days: 3, remaining_days: 0, unknown: [], error: null });
    assert.equal(ctx.backfilling, null);
    assert.deepEqual(done, ["first"]);
    assert.equal(ctx.revision, 1);
    ctx.backfill(7, null);
    pending[1].err("Netz weg");
    assert.equal(ctx.backfilling, null);
    assert.equal(ctx.toasts.at(-1), "Netz weg");
});
