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
const ctx = { AppModel: { isTangible: () => false }, DepotMetrics: { has: v => v !== null && v !== undefined },
              Fmt: { hasUnknown: accounts => accounts.some(a => !!a.balance_unknown) } };
vm.createContext(ctx);
for (const name of ["buildSnapshotViewData", "mayHoldCredit", "makeSummary", "summarize", "bucket", "accountsFingerprint",
                    "ownerName", "makeOwnerOptions", "isForeignDepot", "archivedDepotIds",
                    "withArchived", "transactionsKnown", "transactionsOf"])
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

test("a value known on the day stays one while the live balance is not read", () => {
    const unread = live.map(a => Object.assign({}, a, { balance_unknown: a.id === 1 || a.id === 4 }));
    const data = ctx.buildSnapshotViewData(snap, unread);
    assert.equal(ctx.makeSummary(data.accounts).unknownGross, false);
    assert.equal(data.accounts.find(a => a.id === 1).balance_unknown, false);
    assert.equal(data.missingAccounts[0].balance_unknown, true);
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

test("an owner with only archived accounts can be chosen on the Stichtag, not today", () => {
    const owned = live.map(a => Object.assign({}, a, { owner: a.id === 4 ? "Bob" : "Alice" }));
    const data = ctx.buildSnapshotViewData(snap, owned);
    const options = accounts => Array.from(ctx.makeOwnerOptions(accounts, false));
    assert.deepEqual(options(data.accounts.concat(data.missingAccounts)), ["all", "owner:Alice", "owner:Bob"]);
    assert.deepEqual(options(owned), []);
});

test("the transactions of a depot archived since are loaded for the Stichtag", () => {
    const depots = [account(1, "Brokerage", false), account(2, "Brokerage", true), account(3, "Brokerage", true)];
    const day = { date: "2025-06-01", accounts: [row(1, 100), row(2, 0, false)] };
    assert.deepEqual(Array.from(ctx.archivedDepotIds(ctx.buildSnapshotViewData(day, depots), depots)), [2]);
    assert.deepEqual(Array.from(ctx.archivedDepotIds(null, depots)), []);
});

test("transactions not read yet are unknown, and one owner's never show under another", () => {
    const today = [{ id: 1, account_id: 7 }], byDepot = { 4: [{ id: 2, account_id: 4 }] };
    const ids = list => Array.from(list, t => t.id);
    assert.equal(ctx.transactionsKnown([4, 7], [4], {}), false);
    assert.equal(ctx.transactionsKnown([7], [4], {}), true);
    assert.equal(ctx.transactionsKnown([4, 7], [4], { 4: [] }), true);
    const all = ctx.withArchived(today, [4], byDepot);
    assert.deepEqual(ids(all), [1, 2]);
    assert.deepEqual(ids(ctx.transactionsOf([7], all)), [1]);
    assert.deepEqual(ids(ctx.withArchived(today, [], byDepot)), [1]);
    // archived a moment ago, today's rows not reloaded yet: counted once
    assert.deepEqual(ids(ctx.withArchived(today.concat(byDepot[4]), [4], byDepot)), [1, 2]);
});

test("a changed history switch reloads a pinned snapshot", () => {
    const off = Object.assign({}, live[1], { in_history: false });
    assert.notEqual(ctx.accountsFingerprint([off]), ctx.accountsFingerprint([live[1]]));
});
