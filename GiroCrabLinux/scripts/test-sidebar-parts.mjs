import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Parts of the sidebar that can be switched off (#3933): SidebarPartsTests.swift
const read = name => readFileSync(new URL(`../qml/${name}`, import.meta.url), "utf8");
const model = read("SidebarModel.qml"), view = read("SidebarView.qml"), palette = read("CommandPaletteSheet.qml");

function block(source, marker) {
    const at = source.indexOf(marker);
    assert.ok(at >= 0, marker);
    const start = source.indexOf("{", at + marker.length - 1);
    let depth = 1, end = start + 1;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    assert.equal(depth, 0);
    return source.slice(start + 1, end - 1);
}
const parts = JSON.parse(model.match(/readonly property var parts: (\[[^\]]*\])/)[1]);

function sidebar(stored = {}) {
    const saved = { hiddenParts: JSON.stringify(Object.keys(stored)) };
    const ctx = vm.createContext({ parts, saved, AppModel: { sidebarAccountSearch: "Depot", sidebarSelection: "planned", searchText: "Miete" },
                                   store: { setValue: (k, v) => { saved[k] = v } } });
    vm.runInContext(`function knownParts(stored) {${block(model, "function knownParts(stored) {")}}
        function shows(part) {${block(model, "function shows(part) {")}}
        function setShown(part, shown) {${block(model, "function setShown(part, shown) {")}}
        var hiddenParts = knownParts(${JSON.stringify(stored)})`, ctx);
    return ctx;
}

test("everything shows by default", () => {
    const s = sidebar();
    assert.equal(parts.length, 6);
    for (const p of parts) assert.equal(s.shows(p), true);
});

test("each part switches alone and is stored", () => {
    for (const p of parts) {
        const s = sidebar();
        s.setShown(p, false);
        for (const other of parts) assert.equal(s.shows(other), other !== p);
        assert.deepEqual(JSON.parse(s.saved.hiddenParts), [p]);
        s.setShown(p, true);
        assert.deepEqual(JSON.parse(s.saved.hiddenParts), []);
    }
});

test("an unknown stored part is ignored", () => {
    const s = sidebar({ payments: true, later: true });
    assert.deepEqual(Object.keys(s.hiddenParts), ["payments"]);
});

test("hiding the search field clears the search, other parts and the selection stay", () => {
    const s = sidebar();
    s.setShown("categories", false);
    assert.equal(s.AppModel.sidebarAccountSearch, "Depot");
    s.setShown("accountTools", false);
    assert.equal(s.AppModel.sidebarAccountSearch, "");
    assert.equal(s.AppModel.sidebarSelection, "planned");
    assert.equal(s.AppModel.searchText, "Miete");
});

test("the menu offers every part", () => {
    const menu = read("SidebarOptionsMenu.qml");
    const offered = [...menu.matchAll(/PartItem \{ part: "(\w+)"/g)].map(m => m[1]);
    assert.deepEqual(offered, parts);
});

test("a right click opens the sidebar's menu only where a row has none", () => {
    const ctx = vm.createContext({});
    vm.runInContext(`function hasOwnMenu(r) {${block(view, "function hasOwnMenu(r) {")}}`, ctx);
    for (const key of ["newBookings", "documents", "uncategorized"]) assert.equal(ctx.hasOwnMenu({ type: "nav", key }), true, key);
    for (const key of ["wealth", "planned", "directDebits", "subscriptions"]) assert.equal(ctx.hasOwnMenu({ type: "nav", key }), false, key);
    for (const type of ["allAccounts", "userGroup", "kindGroup", "account", "connection", "category"]) assert.equal(ctx.hasOwnMenu({ type }), true, type);
    for (const type of ["caption", "section", "hint", "sumNote"]) assert.equal(ctx.hasOwnMenu({ type }), false, type);
});

test("every page whose row can be hidden is in the command palette", () => {
    for (const key of ["newBookings", "wealth", "planned", "directDebits", "subscriptions", "documents", "uncategorized"])
        assert.ok(palette.includes(`m.sidebarSelection = "${key}"`), key);
    assert.match(palette, /m\.scope = "All"; m\.sidebarSelection = "uncategorized"/);
});

test("the palette finds the direct debits page by its former name", () => {
    const entry = palette.match(/add\((qsTr\("Lastschrifteinzug"\).*)\)\n/)[1], filter = palette.match(/return (out\.filter\(.*\))\.slice/)[1];
    const add = palette.match(/const add = (.*\n.*)\n/)[1];
    const find = q => vm.runInNewContext(`const out = [], add = ${add}; add(${entry}); add("Geplant", "Konten", "", null); ${filter}.map(i => i.title).join()`,
                                         { q, qsTr: s => s, m: {} });
    assert.equal(find("lastschriften"), "Lastschrifteinzug");
    assert.equal(find("geplant"), "Geplant");
});

test("beside a row's content the sidebar's menu opens, on it the row's own", () => {
    const row = vm.createContext({ area: { x: 8, y: 10, width: 184, height: 30 } });
    vm.runInContext(read("SidebarRow.qml").match(/function onContent\(x, y\) \{.*\}/)[0], row);
    const group = { x: 0, y: 100, onContent: row.onContent }, login = { x: 0, y: 140 };
    const items = [group, login], ctx = vm.createContext({
        rows: [{ type: "userGroup" }, { type: "connection" }],
        accountsHeader: { y: -500, height: 100 },
        list: { contentY: 0, indexAt: (x, y) => y < 100 || y >= 180 ? -1 : y < 140 ? 0 : 1, itemAtIndex: i => items[i] }
    });
    for (const f of ["hasOwnMenu(r)", "opensOptionsAt(x, y)"]) vm.runInContext(`function ${f} {${block(view, `function ${f} {`)}}`, ctx);
    assert.equal(ctx.opensOptionsAt(100, 120), false, "content");
    for (const [x, y, where] of [[3, 120, "left margin"], [195, 120, "right margin"], [100, 104, "gap above a group"], [100, 50, "free area"]])
        assert.equal(ctx.opensOptionsAt(x, y), true, where);
    assert.equal(ctx.opensOptionsAt(3, 150), false, "a login's menu opens on its whole row");
});

test("a stored choice is there after a restart", () => {
    const first = sidebar();
    first.setShown("wealth", false);
    // SidebarModel.store.loadSet: the stored list of names as { name: true }
    const stored = {};
    for (const p of JSON.parse(first.saved.hiddenParts)) stored[p] = true;
    assert.match(model, /property var hiddenParts: knownParts\(store\.loadSet\("hiddenParts"\)\)/);
    const again = sidebar(stored);
    assert.equal(again.shows("wealth"), false);
    assert.equal(again.shows("documents"), true);
});
