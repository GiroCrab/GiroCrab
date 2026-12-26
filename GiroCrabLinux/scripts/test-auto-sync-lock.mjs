import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Automatischer Abruf bei gesperrtem Bildschirm (#3641, AutoSync.qml): nothing starts while the
// screen is locked, a missed fetch is caught up once after the unlock.
const source = readFileSync(new URL("../qml/AutoSync.qml", import.meta.url), "utf8");
function body(marker) {
    const at = source.indexOf(marker);
    assert.ok(at >= 0, marker);
    let depth = 1, end = at + marker.length;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    return source.slice(at + marker.length, end - 1);
}
function schedule() {
    const s = { questions: [], started: 0, isIdle: true, active: true, timer: { interval: 0, running: true, restart() { this.running = true; } } };
    s.AppModel = { vaultGeneration: 1, coreAsync: (method, args, done, failed) => s.questions.push({ method, done, failed }) };
    s.idle = () => s.isIdle;
    s.startDue = () => { s.started++; };
    s.auto = s;
    vm.createContext(s);
    s.catchingUp = false;
    s.schedule = () => 4;
    s.attemptKey = id => "attempt." + id;
    s.store = { setValue() {} };
    for (const f of ["tick()", "askAgainSoon()", "whenUnlocked(generation, then)", "run(due, generation, nowUnix)"])
        vm.runInContext(`function ${f} {${body(`function ${f} {`)}}`, s);
    // Timer.onTriggered
    vm.runInContext(`function trigger() { with (timer) {${body("onTriggered: {")}} }`, s);
    s.answer = locked => { const q = s.questions.shift(); assert.equal(q.method, "screen_locked"); q.done(locked); };
    return s;
}
const minute = 60 * 1000;

test("unlocked: the schedule runs, every quarter of an hour", () => {
    const s = schedule();
    s.trigger();
    assert.equal(s.started, 0, "not before the answer");
    s.answer(false);
    assert.equal(s.started, 1);
    assert.equal(s.timer.interval, 15 * minute);
});

test("locked: nothing starts, asked again every minute, caught up once after the unlock", () => {
    const s = schedule();
    for (let i = 0; i < 5; i++) {
        s.trigger();
        s.answer(true);
        assert.equal(s.started, 0);
        assert.equal(s.timer.interval, minute);
        assert.equal(s.timer.running, true);
    }
    s.trigger();
    s.answer(false);
    assert.equal(s.started, 1);
    assert.equal(s.timer.interval, 15 * minute);
});

test("an answer after a vault change or a stopped schedule does nothing", () => {
    for (const change of [s => { s.AppModel.vaultGeneration++; }, s => { s.active = false; }]) for (const locked of [true, false]) {
        const s = schedule();
        s.trigger();
        change(s);
        s.timer.running = false;
        s.answer(locked);
        assert.equal(s.started, 0);
        assert.equal(s.timer.running, false);
    }
});

test("no question while something else is going on; without an answer the schedule goes on", () => {
    const s = schedule();
    s.isIdle = false;
    s.trigger();
    assert.equal(s.questions.length, 0);
    s.isIdle = true;
    s.trigger();
    s.questions.shift().failed("no bus");
    assert.equal(s.started, 1);
});

test("busy after a lock: asked again in a minute until a tick gets through", () => {
    const s = schedule();
    s.trigger();
    s.answer(true);
    s.isIdle = false;
    s.trigger();
    assert.equal(s.questions.length, 0);
    assert.equal(s.timer.interval, minute);
    s.isIdle = true;
    s.trigger();
    s.answer(false);
    assert.equal(s.started, 1);
    s.isIdle = false;
    s.trigger();
    assert.equal(s.timer.interval, 15 * minute, "nothing was missed");
});

test("locked while the fetch is prepared: not started, asked again in a minute", () => {
    for (const locked of [true, false]) {
        const s = schedule(), fetched = [];
        Object.assign(s.AppModel, { connections: [{ id: 7 }], bankingGate: () => null, withFreshBankingPolicy: then => then(), startSync: c => fetched.push(c.id) });
        s.run({ id: 7 }, 1, 0);
        assert.deepEqual(fetched, [], "not before the answer");
        s.answer(locked);
        assert.deepEqual(fetched, locked ? [] : [7]);
        if (locked) assert.equal(s.timer.interval, minute);
    }
});
