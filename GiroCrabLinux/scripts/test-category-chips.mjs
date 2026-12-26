import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Einstellungen › Allgemein › Kategorie in Buchungen anzeigen (#3387), together with the
// switch in an account's menu (#604): CategoryChipVisibilityTests.swift
const read = name => readFileSync(new URL(`../qml/${name}`, import.meta.url), "utf8");
const source = read("BookingPrefs.qml");

function prefs(store) {
    const line = name => {
        const found = source.split("\n").find(l => l.trim().startsWith(`function ${name}(`));
        assert.ok(found, name);
        return found;
    };
    const start = source.indexOf("{", source.indexOf("hiddenCategoryChipIDs:"));
    const ids = source.slice(start, source.indexOf("\n    }", start) + 6);
    const setter = source.slice(source.indexOf("function setShowsCategoryChip("));
    const ctx = vm.createContext({ store });
    vm.runInContext(`
        Object.defineProperty(globalThis, "hiddenCategoryChipIDs", { get() ${ids} });
        Object.defineProperty(globalThis, "categoryChips", { get() { return store.showCategoryChips } });
        ${line("setCategoryChips")}
        ${line("accountShowsCategoryChip")}
        ${line("showsCategoryChip")}
        ${setter.slice(0, setter.indexOf("\n    }") + 6)}`, ctx);
    return ctx;
}
const fresh = (o = {}) => ({ showCategoryChips: true, hiddenCategoryChipAccounts: "", ...o });

test("the chip shows by default", () => {
    assert.match(source, /property bool showCategoryChips: true/);
    assert.equal(prefs(fresh()).showsCategoryChip(1), true);
});

test("the setting hides the chip in every account", () => {
    const p = prefs(fresh({ hiddenCategoryChipAccounts: "2" }));
    p.setCategoryChips(false);
    assert.equal(p.showsCategoryChip(1), false);
    assert.equal(p.showsCategoryChip(2), false);
});

test("an account's switch hides only that account", () => {
    const p = prefs(fresh({ hiddenCategoryChipAccounts: "2,5" }));
    assert.equal(p.showsCategoryChip(2), false);
    assert.equal(p.showsCategoryChip(3), true);
});

test("the account menu shows and keeps its own value while the setting is off", () => {
    const store = fresh({ showCategoryChips: false, hiddenCategoryChipAccounts: "2" });
    const p = prefs(store);
    assert.equal(p.accountShowsCategoryChip(1), true);
    assert.equal(p.accountShowsCategoryChip(2), false);
    p.setShowsCategoryChip(false, 1);
    assert.equal(store.hiddenCategoryChipAccounts, "1,2");
    assert.match(read("CategoryChipToggle.qml"), /BookingPrefs\.accountShowsCategoryChip\(account\.id\)/);
});

test("the booking rows behind a cashflow bar follow the setting too", () => {
    const sheet = readFileSync(new URL("../qml/CashflowDetailSheet.qml", import.meta.url), "utf8");
    assert.match(sheet, /visible: modelData\.booking\.category_name !== "" && BookingPrefs\.showsCategoryChip\(modelData\.booking\.account_id\)/);
});
