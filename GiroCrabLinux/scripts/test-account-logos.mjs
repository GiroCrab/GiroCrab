import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Bank logos in the sidebar (#2614, AppModel+Logos.swift › sidebarLogoDomain)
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
const ctx = { accountLogos: true, accountDomains: {}, asked,
              AppModel: { core: (m, a) => { asked.push(a); return a.connector === "TradeRepublic" ? "traderepublic.com" : null } } };
vm.createContext(ctx);
vm.runInContext(`function accountDomain(a) {${bodyAfter("function accountDomain(a)")}}
function sidebarLogoDomain(a, accountView) {${bodyAfter("function sidebarLogoDomain(a, accountView)")}}`, ctx);
const tr = { id: 1, connector: "TradeRepublic", kind: "Brokerage", iban: "", bank_name: "Trade Republic" };
const cash = { id: 2, kind: "Cash", iban: "", bank_name: "" };

test("an account of a known bank shows its logo, others keep the symbol", () => {
    assert.equal(ctx.sidebarLogoDomain(tr, "byGroup"), "traderepublic.com");
    assert.equal(ctx.sidebarLogoDomain(cash, "byKind"), null);
});

test("the bank is asked of the core once, also an unknown one", () => {
    asked.length = 0;
    ctx.accountDomains = {};
    ctx.accountDomain(tr); ctx.accountDomain(tr); ctx.accountDomain({ ...tr, id: 3 });
    ctx.accountDomain(cash); ctx.accountDomain(cash);
    assert.equal(asked.length, 2);
    assert.equal(asked[1].connector, null, "an account without a login names no connector");
});

test("no logo under „Nach Bank“ or with the switch or the provider off", () => {
    assert.equal(ctx.sidebarLogoDomain(tr, "byBank"), null);
    ctx.accountLogos = false;
    assert.equal(ctx.sidebarLogoDomain(tr, "byGroup"), null);
    ctx.accountLogos = true;
});
