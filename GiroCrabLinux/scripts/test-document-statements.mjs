import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// „Kontoauszüge abrufen“ in „Belege & Postbox“ (#3137, DocumentStatementsButton.qml;
// DocumentsUI.swift › DocumentImportButtons, AppModel+Documents.swift › documentStatementAccounts).
const source = readFileSync(new URL("../qml/DocumentStatementsButton.qml", import.meta.url), "utf8");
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
const ctx = { AppModel: { statementsAccountID: null }, busy: false, postboxURLs: {} };
vm.createContext(ctx);
ctx.AppModel.accountLabel = a => a.name;
for (const f of ["statementAccounts", "postboxOf", "canStart", "menuTitle"]) vm.runInContext(extract(f), ctx);

const giro = { id: 1, name: "Girokonto", connection_id: 10, connector: "FinTsGeneric", archived_unix: null };
const tagesgeld = { id: 2, name: "Tagesgeld", connection_id: 10, connector: "FinTsGeneric", archived_unix: null };
const card = { id: 3, name: "Kreditkarte", connection_id: 20, connector: "Advanzia", archived_unix: null };
const archived = { id: 4, connection_id: 10, connector: "FinTsGeneric", archived_unix: 1700000000 };
const imported = { id: 5, connection_id: null, connector: null, archived_unix: null };
const orphan = { id: 6, connection_id: 99, connector: "FinTsGeneric", archived_unix: null };
const depot = { id: 7, connection_id: 30, connector: "TradeRepublic", archived_unix: null };
const sections = [{ accounts: [giro, tagesgeld, archived, imported] }, { accounts: [card, orphan, depot] }];
const logins = [10, 20, 30];
const canFetch = a => a.connector === "FinTsGeneric" || a.connector === "Advanzia";
const ids = (scope, connection, account) => Array.from(ctx.statementAccounts(sections, logins, scope, connection, account, canFetch), a => a.id);

test("without a filter: every live account of an existing login that can fetch, in menu order", () => {
    assert.deepEqual(ids("all", null, null), [1, 2, 3]);
    assert.deepEqual(ids("postbox", null, null), [1, 2, 3]);
});

test("receipts never offer a fetch", () => {
    assert.deepEqual(ids("receipts", null, null), []);
});

test("the login and account filter narrow the list; „Ohne Konto“ matches none", () => {
    assert.deepEqual(ids("all", 10, null), [1, 2]);
    assert.deepEqual(ids("all", null, 3), [3]);
    assert.deepEqual(ids("all", -1, null), []);
    assert.deepEqual(ids("all", null, -1), []);
});

test("an archived or unsupported account in the filter never falls back to another account", () => {
    assert.deepEqual(ids("all", null, 4), []);
    assert.deepEqual(ids("all", null, 7), []);
    assert.deepEqual(ids("all", null, 5), []);
});

test("an account whose fetch runs waits; the Postfach and Advanzia ask again; a running sync blocks all", () => {
    ctx.AppModel.statementsAccountID = 1;
    assert.equal(ctx.canStart(giro), false);
    assert.equal(ctx.canStart(tagesgeld), true);
    assert.equal(ctx.canStart(card), true);
    ctx.postboxURLs = { 10: "https://meine.example.de/" };
    assert.equal(ctx.canStart(giro), true);
    assert.equal(ctx.postboxOf(giro), "https://meine.example.de/");
    assert.equal(ctx.postboxOf(card), "");
    ctx.busy = true;
    assert.equal(ctx.canStart(tagesgeld), false);
    ctx.busy = false;
    ctx.postboxURLs = {};
    ctx.AppModel.statementsAccountID = null;
});

test("menu entries name the bank login only when the menu spans several logins", () => {
    const login = id => ({ 10: "Musterbank", 20: "Kartenbank" })[id] || "";
    assert.equal(ctx.menuTitle(giro, [giro, tagesgeld, card], login), "Girokonto · Musterbank");
    assert.equal(ctx.menuTitle(card, [giro, card], login), "Kreditkarte · Kartenbank");
    assert.equal(ctx.menuTitle(giro, [giro, tagesgeld], login), "Girokonto");
    assert.equal(ctx.menuTitle(giro, [giro, card], () => ""), "Girokonto");
});
