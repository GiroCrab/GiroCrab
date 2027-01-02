import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Several accounts picked in the sidebar (#3884): AccountPicking.qml, as in AccountMultiSelectionTests.
const source = readFileSync(new URL("../qml/AccountPicking.qml", import.meta.url), "utf8");
function picking() {
    const ctx = vm.createContext({ anchor: "", lead: "" });
    const functions = [...source.matchAll(/^    function (\w+)\([^)]*\) \{/gm)].map(m => {
        let depth = 1, end = m.index + m[0].length;
        for (; depth && end < source.length; end++) {
            if (source[end] === "{") depth++;
            if (source[end] === "}") depth--;
        }
        return source.slice(m.index, end);
    });
    vm.runInContext(functions.join("\n"), ctx);
    return ctx;
}
const keys = ["all", "userGroup:a", "account:7", "account:3", "", "userGroup:b", "account:12", "account:5", "category:1"];
/// The sidebar: clicks change the selection it holds.
function sidebar(start) {
    const p = picking(), s = { sel: start || "all" };
    s.click = (key, m) => { s.sel = p.clicked(s.sel, key, keys, m === "ctrl", m === "shift"); return s.sel; };
    s.arrow = d => { const n = p.extended(s.sel, keys, d); if (n !== null) s.sel = n; return s.sel; };
    return s;
}

test("Strg+click adds and removes accounts, sorted; the last one stays", () => {
    const s = sidebar();
    assert.equal(s.click("account:7", "ctrl"), "account:7", "from another row: this account alone");
    assert.equal(s.click("account:3", "ctrl"), "accounts:3,7");
    assert.equal(s.click("account:12", "ctrl"), "accounts:3,7,12");
    assert.equal(s.click("account:7", "ctrl"), "accounts:3,12");
    assert.equal(s.click("account:12", "ctrl"), "account:3");
    assert.equal(s.click("account:3", "ctrl"), "account:3");
});

test("a plain click and any other row replace the picked accounts", () => {
    for (const [key, m] of [["account:5"], ["userGroup:b"], ["userGroup:b", "ctrl"], ["category:1", "shift"], ["all", "ctrl"]]) {
        const s = sidebar("accounts:3,7");
        assert.equal(s.click(key, m), key);
    }
});

test("Umschalt+click takes the accounts between, across group rows, and moves with the next one", () => {
    const s = sidebar();
    s.click("account:3");
    assert.equal(s.click("account:5", "shift"), "accounts:3,5,12");
    assert.equal(s.click("account:12", "shift"), "accounts:3,12");
    assert.equal(s.click("account:7", "shift"), "accounts:3,7");
    assert.equal(sidebar().click("account:5", "shift"), "account:5", "nothing to start from");
});

test("a selection made elsewhere starts the range, not an old click", () => {
    const s = sidebar();
    s.click("account:7");
    s.sel = "account:12";
    assert.equal(s.click("account:5", "shift"), "accounts:5,12");
});

test("Umschalt+arrows extend and shrink", () => {
    const s = sidebar();
    s.click("account:3");
    assert.equal(s.arrow(1), "accounts:3,12");
    assert.equal(s.arrow(1), "accounts:3,5,12");
    assert.equal(s.arrow(1), "accounts:3,5,12", "the last account");
    assert.equal(s.arrow(-1), "accounts:3,12");
    assert.equal(s.arrow(-1), "account:3");
    assert.equal(s.arrow(-1), "accounts:3,7");
    assert.equal(sidebar("category:1").arrow(1), "category:1");
});

test("one or several accounts are told apart from other selections", () => {
    const p = picking();
    assert.deepEqual([...p.ids("accounts:3,7")], [3, 7]);
    assert.deepEqual([...p.ids("account:3")], [3]);
    assert.deepEqual([...p.ids("bank:1")], []);
    assert.equal(p.selection([7, 3, 7]), "accounts:3,7");
});

test("↑/↓ go on from a picked row, also after the last clicked one was taken away", () => {
    const p = picking();
    p.clicked("all", "account:7", keys, false, false);
    let sel = p.clicked("account:7", "account:3", keys, true, false);
    sel = p.clicked(sel, "account:12", keys, true, false);
    assert.equal(p.startRow(sel, keys, p.lead), "account:12", "the row last clicked");
    sel = p.clicked(sel, "account:12", keys, true, false);
    assert.equal(sel, "accounts:3,7");
    assert.equal(p.startRow(sel, keys, p.lead), "account:7", "the first picked row");
    const view = readFileSync(new URL("../qml/SidebarView.qml", import.meta.url), "utf8");
    assert.match(view, /AccountPicking\.startRow\(sel, all\.map\(rowKey\), AccountPicking\.lead\)/);
});

test("↑/↓ with none of the picked accounts on screen starts at the ends, not at a caption", () => {
    const view = readFileSync(new URL("../qml/SidebarView.qml", import.meta.url), "utf8");
    const at = view.indexOf("    function moveSelection(delta) {"), body = view.slice(at, view.indexOf("\n    }\n", at) + 6);
    const move = (sel, delta) => {
        const row = key => ({ key });
        const w = vm.createContext({ AppModel: { sidebarSelection: sel, selectFromSidebar: k => { w.selected = k; } }, AccountPicking: picking(), rowKey: r => r.key,
            topRows: [row("newBookings"), row("assets")], rows: [row("all"), row(""), row("planned"), row(""), row("category:1")],
            list: { topMargin: 0, contentY: 0, positionViewAtIndex() {} }, ListView: { Contain: 0 } });
        vm.runInContext(body, w);
        w.moveSelection(delta);
        return w.selected;
    };
    assert.equal(move("accounts:3,7", 1), "newBookings");
    assert.equal(move("accounts:3,7", -1), "category:1");
    assert.equal(move("account:3", 1), "newBookings", "as with a single account");
    assert.equal(move("all", 1), "planned");
});
