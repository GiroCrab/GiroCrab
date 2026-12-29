import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Scripts in the bank pages (WebLoginSheet.qml, AdvanziaWebLoginFlow.qml, #3856): results are plain
// JS values, the browser view outlives its outstanding scripts, and a page that loads again during
// the card discovery does not end the fetch.
const read = f => readFileSync(new URL(`../qml/${f}`, import.meta.url), "utf8");
function bodyAfter(source, marker) {
    assert.ok(source.includes(marker), marker);
    const start = source.indexOf("{", source.indexOf(marker) + marker.length - 1);
    let depth = 1, end = start + 1;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    assert.equal(depth, 0);
    return source.slice(start + 1, end - 1);
}
const sheet = read("WebLoginSheet.qml"), flow = read("AdvanziaWebLoginFlow.qml");

/// The sheet's script and view functions with a view that records its calls.
function browser() {
    const ctx = { calls: [], later: [], destroyed: 0, view: null, viewWanted: true, pendingScripts: 0, jobs: {}, jobSeq: 0,
                  jobTimer: { start() {}, stop() {} }, viewTimeout: { running: false, start() { this.running = true }, stop() { this.running = false } } };
    ctx.Qt = { callLater: f => ctx.later.push(f) };
    let active = false;
    ctx.newView = () => ({ runJavaScript: (src, world, done) => ctx.calls.push({ src, done }) });
    ctx.viewLoader = { get active() { return active; }, set active(on) {
        if (on === active) return;
        active = on;
        if (on) ctx.view = ctx.newView(); else ctx.destroyed++;
    } };
    vm.createContext(ctx);
    const define = (name, args) => vm.runInContext(`function ${name}(${args}) {${bodyAfter(sheet, `function ${name}(${args}) {`)}}`, ctx);
    define("evaluate", "script, world, done"); define("runScript", "script, world, done"); define("plain", "value");
    define("runAsync", "body, args, world"); define("pollJobs", ""); define("rejectJobs", ""); define("updateView", "");
    vm.runInContext(`function wantedChanged() {${bodyAfter(sheet, "onViewWantedChanged: {")}}`, ctx);
    ctx.settle = () => { while (ctx.later.length) ctx.later.shift()(); };
    ctx.want = on => { ctx.viewWanted = on; ctx.wantedChanged(); };
    ctx.updateView();
    return ctx;
}
/// Qt's list of a script result: indexes and `length`, but no JS array.
const sequence = (...items) => Object.assign(Object.create({ toJSON() { return items; } }), items, { length: items.length });

test("a list from the page reaches the flow as an array", async () => {
    const b = browser();
    assert.equal(Array.isArray(sequence("a")), false);
    const result = b.runAsync("return ['a']", {}, 0);
    b.calls.shift().done(true);
    b.pollJobs();
    b.calls.shift().done({ done: true, ok: sequence("a") });
    const list = await result;
    assert.equal(vm.runInContext("Array.isArray", b)(list), true);
    assert.deepEqual([...list], ["a"]);
    assert.equal(b.plain(undefined), undefined);
    assert.equal(b.plain(null), null);
    assert.equal(b.plain(false), false);
});

test("closing keeps the view until its last script answered", () => {
    const b = browser();
    b.evaluate("cancel()", 0);
    b.want(false);
    b.settle();
    assert.equal(b.destroyed, 0);
    assert.equal(b.viewTimeout.running, true);
    b.calls.shift().done(undefined);
    assert.equal(b.destroyed, 0, "not inside the answer itself");
    b.settle();
    assert.equal(b.destroyed, 1);
    assert.equal(b.viewTimeout.running, false);
});

test("a login opened again gets a fresh view, never the old page", () => {
    const b = browser(), old = b.view;
    let answered = false;
    b.evaluate("cancel()", 0, () => { answered = true; });
    b.want(false);
    b.want(true);
    assert.equal(b.view, null);
    b.calls.shift().done("late");
    b.settle();
    assert.equal(b.destroyed, 1);
    assert.ok(b.view && b.view !== old);
    assert.equal(answered, false, "the answer of the closed login is dropped");
});

test("without outstanding scripts the view goes at once", () => {
    const b = browser();
    b.want(false);
    assert.equal(b.destroyed, 1);
});

test("a page load during the card discovery is retried, a real error is not", () => {
    const failed = reason => {
        const ctx = { gen: 1, generation: 1, interrupted: 0, stablePortalTicks: 3, failures: 0, reason,
                      fail() { ctx.failures++; }, errorMessage: c => c, done() {} };
        vm.createContext(ctx);
        vm.runInContext(`function rejected(reason) {${bodyAfter(flow, "}, reason => {")}}`, ctx);
        ctx.rejected(reason);
        return ctx;
    };
    const cut = failed(null);
    assert.equal(cut.failures, 0);
    assert.equal(cut.stablePortalTicks, 0);
    for (let i = 0; i < 9; i++) cut.rejected(null);
    assert.equal(cut.failures, 1, "not for ever");
    assert.equal(failed("TypeError").failures, 1);
});

test("a page that did not load names the connection, and retrying loads it again", () => {
    const ctx = { phase: "signingIn", generation: 4, ticking: true, reloadOnRetry: false, profile: {}, startURL: "https://portal.example/",
                  shown: "", loads: [], qsTr: t => t, loadProfile() {}, fail(m) { ctx.phase = "failed"; ctx.shown = m; } };
    ctx.browser = { load: u => ctx.loads.push(u) };
    vm.createContext(ctx);
    for (const name of ["pageFailed", "retry"]) vm.runInContext(`function ${name}() {${bodyAfter(flow, `function ${name}() {`)}}`, ctx);
    ctx.pageFailed();
    assert.match(ctx.shown, /Internetverbindung/);
    assert.equal(ctx.ticking, false);
    ctx.retry();
    assert.equal(ctx.phase, "signingIn");
    assert.deepEqual([...ctx.loads], ["https://portal.example/"]);
    ctx.retry();
    assert.equal(ctx.loads.length, 1, "a page that works stays");
    ctx.phase = "importing";
    ctx.pageFailed();
    assert.equal(ctx.phase, "importing", "a running import reports its own error");
});
