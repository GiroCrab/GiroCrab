// Portals without a login page in the Linux app (#4195): the bank search and the database import do
// not offer them, a fetch of an existing login says so instead of opening an empty window, and the
// schedule leaves them out. That the list is complete is tested in src/web_login.rs.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const read = f => readFileSync(new URL(`../qml/${f}`, import.meta.url), "utf8");
const app = read("AppModel.qml"), sheet = read("AddBankSheet.qml"), auto = read("AutoSync.qml"), mm = read("MoneyMoneyDatabaseImportView.qml");
function block(source, marker) {
    const at = source.indexOf(marker);
    assert.ok(at >= 0, marker);
    let depth = 1, end = at + marker.length;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    return source.slice(at + marker.length, end - 1);
}
/// `function <signature> {…}` of `source`, defined in `ctx`.
const define = (ctx, source, signature) => vm.runInContext(`function ${signature} {${block(source, `function ${signature} {`)}}`, ctx);
/// The expression of `readonly property var <name>: …` (one line).
const expression = (source, name) => source.split(`readonly property var ${name}: `)[1].split("\n")[0];
const plain = v => JSON.parse(JSON.stringify(v));
const portals = ["AirPlus", "AxaShareplan", "BerghausCie", "CommerzbankCards", "Edenred", "Raisin", "Sharinbox"];

function model(isDemo = false) {
    const m = { isDemo, webLoginConnection: null, errorTitle: "", errorMessage: "", skipped: [], qsTr: t => t,
                bankingGate: () => null, settingEntry: () => null, connectionEnableBankingApp: () => null, skipPrompt: c => m.skipped.push(c.id) };
    m.model = m;
    vm.createContext(m);
    vm.runInContext(`String.prototype.arg = function(v) { return this.replace(/%\\d/, v) }
        var unsupportedPortals = ${expression(app, "unsupportedPortals")}`, m);
    for (const f of ["isUnsupportedPortal(kind)", "isMagicDemoLogin(login)", "enableBankingOptInKey(kind)", "cardUsesEnableBanking(optIn, hasApp, hasKey)",
                     "usesPortalLogin(c)", "usesPortal(c)", "usesFileImport(c)", "cancelWebLogin()"]) define(m, app, f);
    vm.runInContext(`function opened() {${block(app, "property Connections webLoginWatch: Connections {\n        target: model\n        function onWebLoginConnectionChanged() {")}}`, m);
    return m;
}
const login = (connector, login_name = "") => ({ id: 7, connector, login_name, display_name: "Mein Zugang" });

test("the bank search leaves the portals out and says why", () => {
    const m = model();
    const bank = (name, connector) => ({ id: name, name, connector, mode: "OwnApi" });
    const rows = (query, hits) => {
        const s = { AppModel: m, qsTr: t => t, query };
        m.core = (method, args) => { assert.equal(method, "search_banks"); return args.query === query ? hits : []; };
        vm.createContext(s);
        vm.runInContext("String.prototype.arg = function(v) { return this.replace(/%\\d/, v) }", s);
        define(s, sheet, "searchAll(q, limit)");
        define(s, sheet, "search(q, limit)");
        s.searching = query !== "";
        for (const name of ["found", "results", "unsupported"]) s[name] = vm.runInContext(expression(sheet, name), s);
        Object.assign(s, { popular: [], modeOrder: ["FinTs", "OwnApi", "Psd2"], groupTitle: x => x, groupHint: x => x, rah10Bank: { name: "" }, manualFinTs: { name: "" } });
        s.sheet = s;
        const all = plain(vm.runInContext(`(function() {${block(sheet, "ScrollBar.vertical: AppScrollBar {}\n                    model: {")}})()`, s));
        // popular banks and the other access modes go through `search`
        assert.deepEqual(plain(s.search(query)), plain(s.results));
        return all.slice(0, all.findIndex(r => r.header === "Nicht gefunden?")).map(r => r.footer || r.header || r.bank.name);
    };
    assert.deepEqual(rows("raisin", [bank("Raisin / WeltSparen", "Raisin")]), ["„Raisin / WeltSparen“ lässt sich unter Linux noch nicht abrufen."]);
    assert.deepEqual(rows("aktien", [bank("EquatePlus", "EquatePlus"), bank("Sharinbox", "Sharinbox")]),
                     ["OwnApi", "EquatePlus", "„Sharinbox“ lässt sich unter Linux noch nicht abrufen."]);
    assert.deepEqual(rows("xyz", []), ["Keine Ergebnisse für „xyz“"]);
    for (const p of portals) assert.equal(rows(p, [bank(p, p)]).length, 1, p);
});

test("a fetch of an existing login says why and opens no window", () => {
    for (const p of portals) {
        const m = model();
        assert.equal(m.usesPortalLogin(login(p)), true, p);
        m.webLoginConnection = login(p);
        m.opened();
        assert.equal(m.webLoginConnection, null, p);
        assert.deepEqual(m.skipped, [7]);
        assert.equal(m.errorTitle, "Abruf von „Mein Zugang“ fehlgeschlagen");
        assert.match(m.errorMessage, /unter Linux noch nicht abrufen.*bleiben erhalten/);
    }
    const m = model();
    m.webLoginConnection = login("Quirion");
    m.opened();
    assert.equal(m.webLoginConnection.connector, "Quirion");
    assert.equal(m.errorMessage, "");
});

test("neither the schedule nor „Alle abrufen“ takes the portals", () => {
    const supports = m => { const s = vm.createContext({ AppModel: m }); define(s, auto, "supports(c)"); return s.supports; };
    for (const p of portals) {
        assert.equal(supports(model())(login(p)), false, p);
        // demo data comes without a login page
        assert.equal(supports(model(true))(login(p)), true, p);
        assert.equal(supports(model())(login(p, "demo")), true, p);
    }
    assert.equal(supports(model())(login("Comdirect")), true);
});

test("the database import offers a portal only for a login that exists already", () => {
    const s = vm.createContext({ AppModel: model() });
    define(s, mm, "connectionOptions(b)");
    const options = [{ connector: "Raisin", key: "raisin" }, { connector: "EnableBanking", key: "enablebanking:DE:Test" }];
    const keys = existing => plain(s.connectionOptions({ existing_connection_id: existing, connection_options: options })).map(o => o.key);
    assert.deepEqual(keys(null), ["enablebanking:DE:Test"]);
    assert.deepEqual(keys(7), ["raisin", "enablebanking:DE:Test"]);
});
