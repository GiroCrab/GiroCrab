import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// ‹ › (NavigationHistory.swift, #3102): the pure history functions of Navigation.qml, as in NavigationHistoryTests.
const source = readFileSync(new URL("../qml/Navigation.qml", import.meta.url), "utf8");
const names = ["same", "visited", "canMove", "moved"];
const body = name => {
    const marker = `function ${name}(`;
    const start = source.indexOf("{", source.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    return source.slice(source.indexOf(marker), end);
};
const ctx = { limit: Number(source.match(/property int limit: (\d+)/)[1]) };
vm.createContext(ctx);
vm.runInContext(`${names.map(body).join("\n")}
this.f = { ${names.join(", ")} }`, ctx);
const N = ctx.f;
const view = (item, extra) => Object.assign({ item, depotTab: null, wealthScope: null, wealthDistributions: false }, extra || {});
const start = item => ({ current: view(item), back: [], forward: [] });
const any = () => true;
const item = r => r.target ? r.target.item : null;

test("back and forward between visited views", () => {
    let h = start("all");
    assert.equal(N.canMove(h, true, any), false);
    h = N.visited(h, view("planned"));
    h = N.visited(h, view("wealth"));
    let r = N.moved(h, true, any); assert.equal(item(r), "planned"); h = r.history;
    r = N.moved(h, true, any); assert.equal(item(r), "all"); h = r.history;
    r = N.moved(h, true, any); assert.equal(r.target, null);
    r = N.moved(h, false, any); assert.equal(item(r), "planned");
});

test("a new visit ends the forward stack; a repeat is not recorded", () => {
    let h = start("all");
    h = N.visited(h, view("planned"));
    h = N.visited(h, view("planned"));
    h = N.moved(h, true, any).history;
    assert.equal(N.moved(h, true, any).target, null);
    h = N.visited(h, view("subscriptions"));
    assert.equal(N.canMove(h, false, any), false);
});

test("tabs are views of their own", () => {
    let h = start("account:3");
    h = N.visited(h, view("account:3", { depotTab: "activities" }));
    h = N.visited(h, view("wealth", { wealthScope: "securities" }));
    h = N.visited(h, view("wealth", { wealthScope: "securities", wealthDistributions: true }));
    let r = N.moved(h, true, any);
    assert.deepEqual([r.target.item, r.target.wealthDistributions], ["wealth", false]);
    r = N.moved(r.history, true, any);
    assert.deepEqual([r.target.item, r.target.depotTab], ["account:3", "activities"]);
});

test("removed views are skipped", () => {
    let h = start("account:1");
    h = N.visited(h, view("account:2"));
    h = N.visited(h, view("account:1"));
    h = N.visited(h, view("wealth"));
    const exists = l => l.item !== "account:2";
    const r = N.moved(h, true, exists);
    assert.equal(item(r), "account:1");
    // the removed account left the same view twice in a row: one step, not two
    assert.equal(N.canMove(r.history, true, exists), false);
});

test("the history is limited", () => {
    let h = start("all");
    for (let id = 0; id < 500; id++) h = N.visited(h, view(`account:${id}`));
    assert.equal(h.back.length, 100);
});
