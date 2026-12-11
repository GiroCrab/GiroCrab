import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Monatsbudgets › a budget row shows the bookings the budget counts (#2500, PlanningUI.swift › showBudgetBookings).
const source = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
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
const now = new Date();
const thisMonth = "month:" + now.getFullYear() + ":" + (now.getMonth() + 1);

/// The AppModel properties involved, with their change handlers as in QML (a handler runs on a real change only).
function model({ selection = "all", period = "all", include = true, saved = {} } = {}) {
    const ctx = {
        loads: [], selectionNeeds: {}, listLimit: 0, defaultListLimit: 200, periodOnCategorySelection: "",
        MerchantFocus: { sidebarChanged() {} }, dropMultiSelection() {},
        categoryPeriod: id => saved[id] ?? null,
        reloadSelection(p) { ctx.loads.push(p ? "period" : "selection") },
        reloadAfterFilterChange() { ctx.loads.push("filters") },
        ListFilters: { suspendsReloads: false, _inc: include,
            get includeSubcategories() { return this._inc },
            set includeSubcategories(v) { if (v === this._inc) return; this._inc = v; if (!this.suspendsReloads && ctx.sidebarSelection.startsWith("category:")) ctx.loads.push("filters") } },
    };
    vm.createContext(ctx);
    vm.runInContext(`
        let _sel = ${JSON.stringify(selection)}, _period = ${JSON.stringify(period)};
        Object.defineProperty(this, "sidebarSelection", { get: () => _sel, set: v => { if (v === _sel) return; _sel = v; onSidebarSelectionChanged() } });
        Object.defineProperty(this, "period", { get: () => _period, set: v => { if (v === _period) return; _period = v; reloadSelection(true) } });
        function onSidebarSelectionChanged() {${bodyAfter("onSidebarSelectionChanged:")}}
        function showBudgetBookings(categoryID) {${bodyAfter("function showBudgetBookings(categoryID)")}}`, ctx);
    return ctx;
}

test("the row selects the category in the budget month, with subcategories, in one load", () => {
    const m = model({ include: false, saved: { 7: "year:2025" } });
    m.showBudgetBookings(7);
    assert.equal(m.sidebarSelection, "category:7");
    assert.equal(m.period, thisMonth, "the budget month, not the category's own period");
    assert.equal(m.ListFilters.includeSubcategories, true);
    assert.deepEqual(m.loads, ["period"]);
    assert.equal(m.periodOnCategorySelection, "", "used once");
});

test("a later category click uses the category's own period again", () => {
    const m = model({ saved: { 9: "year:2025" } });
    m.showBudgetBookings(7);
    m.sidebarSelection = "category:9";
    assert.equal(m.period, "year:2025");
});

test("already in the budget month: only the selection loads", () => {
    const m = model({ period: thisMonth });
    m.showBudgetBookings(7);
    assert.deepEqual(m.loads, ["selection"]);
});

test("the category already shown: the month or the subcategories reload it once", () => {
    let m = model({ selection: "category:7", period: "all" });
    m.showBudgetBookings(7);
    assert.equal(m.period, thisMonth);
    assert.deepEqual(m.loads, ["period"]);
    m = model({ selection: "category:7", period: thisMonth, include: false });
    m.showBudgetBookings(7);
    assert.equal(m.ListFilters.includeSubcategories, true);
    assert.deepEqual(m.loads, ["filters"]);
    m = model({ selection: "category:7", period: thisMonth });
    m.showBudgetBookings(7);
    assert.deepEqual(m.loads, [], "nothing changed, nothing loads");
});
