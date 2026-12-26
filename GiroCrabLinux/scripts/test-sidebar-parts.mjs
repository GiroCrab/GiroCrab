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
