import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Kontokopf (#1143, #2626): "Verfügbar X von Y" of a card (BalanceHeaderView.swift › balanceSummary)
const source = readFileSync(new URL("../qml/StreamHeaderCard.qml", import.meta.url), "utf8");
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
const ctx = { qsTr: s => s, Fmt: { money: (c, cur) => `${c} ${cur}` } };
vm.createContext(ctx);
vm.runInContext(`String.prototype.arg = function (v) { return this.replace(/%\\d/, v) };
function creditLine(a) {${bodyAfter("function creditLine(a)")}}`, ctx);
const card = (o = {}) => ({ balance_cents: -12000, currency: "EUR", credit_limit_cents: null, available_credit_cents: null, ...o });

test("without a credit line or an available figure nothing is shown", () => {
    assert.equal(ctx.creditLine(null), "");
    assert.equal(ctx.creditLine(card()), "");
    assert.equal(ctx.creditLine({ balance_cents: 0, currency: "EUR" }), "");
});

test("the available amount is the credit line less what is owed", () => {
    assert.equal(ctx.creditLine(card({ credit_limit_cents: 500000 })), "Verfügbar 488000 EUR von 500000 EUR");
});

test("a debt beyond the credit line leaves nothing available, never a negative amount", () => {
    assert.equal(ctx.creditLine(card({ credit_limit_cents: 10000 })), "Verfügbar 0 EUR von 10000 EUR");
});

test("the bank's own available figure wins, with or without a known credit line", () => {
    assert.equal(ctx.creditLine(card({ credit_limit_cents: 500000, available_credit_cents: 470000 })), "Verfügbar 470000 EUR von 500000 EUR");
    assert.equal(ctx.creditLine(card({ available_credit_cents: 470000 })), "Verfügbar 470000 EUR");
});

test("a reported 0 is a figure, not a missing one", () => {
    assert.equal(ctx.creditLine(card({ credit_limit_cents: 500000, available_credit_cents: 0 })), "Verfügbar 0 EUR von 500000 EUR");
});
