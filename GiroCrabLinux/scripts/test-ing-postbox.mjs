import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// ING Post-Box (#1465): „Kontoauszüge abrufen“ uses it when switched on, and the toast names it.
const source = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
function fn(name) {
    const at = source.indexOf(`    function ${name}(`);
    assert.ok(at >= 0, name);
    let depth = 0, end = source.indexOf(") {", at) + 2;
    do { if (source[end] === "{") depth++; if (source[end] === "}") depth--; end++ } while (depth);
    return source.slice(at, end);
}
const ing = { id: 1, connector: "FinTsGeneric", bank_code: "50010517" };
const other = { id: 2, connector: "FinTsGeneric", bank_code: "76030080" };
function model(postbox) {
    const ctx = vm.createContext({ syncingConnectionID: null, connections: [ing, other], statementsAccountID: null, statementsCountBefore: 0,
        postboxConnectionID: null, synced: [], accountDocuments: () => [], comdirectPostbox: () => postbox, requestSync: c => ctx.synced.push(c.id), qsTr: s => s });
    vm.runInContext('String.prototype.arg = function (v) { return this.replace("%1", v) };'
        + ["isIngFinTS", "fetchStatements", "fetchComdirectPostbox", "postboxNote"].map(fn).join("\n"), ctx);
    return ctx;
}

test("with the Post-Box on, statements come from there", () => {
    const m = model(true);
    m.fetchStatements({ id: 10, connection_id: 1 });
    assert.equal(m.postboxConnectionID, 1);
    assert.equal(m.statementsAccountID, null, "no FinTS statement order, which ING does not offer");
    assert.deepEqual(m.synced, [1]);
});

test("switched off, or at another bank, the fetch stays as it was", () => {
    for (const [postbox, connection] of [[false, 1], [true, 2]]) {
        const m = model(postbox);
        m.fetchStatements({ id: 10, connection_id: connection });
        assert.equal(m.postboxConnectionID, null);
        assert.equal(m.statementsAccountID, 10);
        assert.deepEqual(m.synced, [connection]);
    }
});

test("a running sync is left alone", () => {
    const m = model(true);
    m.syncingConnectionID = 2;
    m.fetchStatements({ id: 10, connection_id: 1 });
    assert.deepEqual(m.synced, []);
});

test("the toast names the Post-Box and the ING app", () => {
    const m = model(true);
    assert.match(m.postboxNote({ postbox_documents: null }, ing), /ING App/);
    assert.equal(m.postboxNote({ postbox_documents: 0 }, ing), "keine neuen Dokumente aus der Post-Box");
    assert.equal(m.postboxNote({ postbox_documents: 4 }, ing), "4 neue Dokumente aus der Post-Box");
    assert.match(m.postboxNote({ postbox_documents: 4 }, other), /Online-Archiv/);
});
