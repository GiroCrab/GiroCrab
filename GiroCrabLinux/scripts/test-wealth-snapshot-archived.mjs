import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Archivierte Konten am Stichtag (#3835): WealthView.qml › buildSnapshotViewData, makeSummary
// (WealthSnapshotSupport.swift › WealthSnapshotViewData, WealthView.swift › WealthSummary).
const source = readFileSync(new URL("../qml/WealthView.qml", import.meta.url), "utf8");
function extract(name) {
    const start = source.indexOf(`function ${name}(`);
    assert.ok(start >= 0, name);
    let depth = 0;
    for (let i = source.indexOf("{", start); i < source.length; i++) {
        if (source[i] === "{") depth++;
        else if (source[i] === "}" && --depth === 0) return source.slice(start, i + 1);
    }
    throw new Error(name);
}
const ctx = { AppModel: { isTangible: () => false }, DepotMetrics: { has: v => v !== null && v !== undefined } };
vm.createContext(ctx);
for (const name of ["buildSnapshotViewData", "makeSummary", "summarize", "bucket", "accountsFingerprint"])
    vm.runInContext(extract(name), ctx);

const account = (id, kind, archived) => ({ id, kind, currency: "EUR", balance_cents: 1, balance_date: "2025-12-01", owner: "", name: "K" + id,
                                           archived_unix: archived ? 1750000000 : null, in_total: !archived, in_history: true });
const row = (id, cents, known = true) => ({ account_id: id, balance_cents: cents, has_data: known, valuation_date: known ? "2025-06-01" : "" });
const live = [account(1, "Checking", false), account(2, "Checking", true), account(3, "Loan", true),
              account(4, "Loan", true), account(5, "Checking", true)];
// account 5 was archived before the Stichtag: the core leaves it out
const snap = { date: "2025-06-01", accounts: [row(1, 100000), row(2, 20000), row(3, -500000), row(4, 0, false)] };

test("an archived account the core lists counts on the Stichtag", () => {
    const data = ctx.buildSnapshotViewData(snap, live);
    const s = ctx.makeSummary(data.accounts);
    assert.equal(s.cashCents, 120000);
    assert.equal(s.liabilitiesCents, -500000);
    assert.ok(!data.accounts.some(a => a.id === 5));
});

test("one without data on the day is named as missing, not dropped", () => {
    const missing = ctx.buildSnapshotViewData(snap, live).missingAccounts;
    assert.deepEqual(Array.from(missing, a => [a.id, a.archived_unix, a.in_total]), [[4, null, true]]);
});

test("today's figures stay without archived accounts, the live list is untouched", () => {
    const s = ctx.makeSummary(live);
    assert.deepEqual(Array.from(s.cash, a => a.id), [1]);
    assert.equal(s.liabilities.length, 0);
    assert.equal(live[1].archived_unix, 1750000000);
});

test("a changed history switch reloads a pinned snapshot", () => {
    const off = Object.assign({}, live[1], { in_history: false });
    assert.notEqual(ctx.accountsFingerprint([off]), ctx.accountsFingerprint([live[1]]));
});
