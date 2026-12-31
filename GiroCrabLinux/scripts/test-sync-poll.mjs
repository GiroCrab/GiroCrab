// #3309: run the actual QML poll loop with a fake session, timer and clock.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import vm from "node:vm";

const source = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
const functions = ["handleStep", "schedulePoll", "pollSession", "settleForeignPoll", "syncLogNotes", "duplicatesText"]
    .map(name => source.match(new RegExp(`^    function ${name}\\([\\s\\S]*?^    \\}`, "m"))[0]).join("\n");

function session(expires = 300, interval = 2, kind = "DecoupledPush") {
    const connection = { id: 1 };
    const challenge = { kind, expires_in_seconds: expires, poll_interval_seconds: interval };
    const noop = () => {};
    const m = vm.createContext({
        activeSession: 42, activeTransfer: null, activeChallenge: null, sessionPollsInFlight: 0,
        quietSyncConnectionID: null, syncAccountID: null, statementsAccountID: null, postboxConnectionID: null,
        logSync(id, outcome, message) { m.logged = message }, syncLogSource: noop, setHistoryIncomplete: noop, syncNotice: () => "", historyNote: () => "",
        reloadAll: noop, checkPendingAccountSelection: noop, syncNextInQueue: noop,
        now: 0, Date: { now: () => m.now }, qsTr: text => text,
        pollTimer: { start() { this.running = true }, stop() { this.running = false } },
        calls: [],
        coreAsync(method, args, done, failed) {
            assert.equal(args.session, 42);
            m.calls.push(method);
            if (method === "session_poll") { m.answer = done; m.fail = failed }
            if (method === "session_cancel") m.closed = done
        },
        finishSync(error) { m.error = error; m.activeChallenge = null; m.activeSession = null },
        tick() {
            assert.ok(m.pollTimer.running);
            m.now += m.pollTimer.interval;
            m.pollTimer.stop();
            m.pollSession(connection);
        },
        waiting: { StillWaiting: { challenge } },
    });
    // QML's string `arg`
    vm.runInContext(`String.prototype.arg = function (v) { return this.replace("%1", v) }`, m);
    vm.runInContext(functions, m);
    m.handleStep({ NeedsChallenge: { challenge } }, connection);
    return m;
}

test("The log of a bank other than Trade Republic names skipped duplicates before the warnings (#4111)", () => {
    const m = session();
    m.tick();
    m.answer({ Finished: { summary: { warnings: ["W"], hints: ["H"], documents_duplicate: 2 } } });
    assert.equal(m.logged, "2 Dubletten übersprungen / W / H");
    const n = session();
    n.tick();
    n.answer({ Finished: { summary: { warnings: ["W"], hints: [], documents_duplicate: 0 } } });
    assert.equal(n.logged, "W");
});

test("Network during login keeps the same session and interval, then waiting and success clear the hint", () => {
    const m = session();
    m.tick();
    m.answer({ RetryPoll: true });
    assert.equal(m.activeChallenge.retrying, true);
    assert.equal(m.error, undefined);
    assert.equal(m.pollTimer.interval, 2000);
    m.tick();
    m.answer(m.waiting);
    assert.equal(m.activeChallenge.retrying, false);
    m.tick();
    m.answer({ Finished: { summary: { warnings: [], hints: [] } } });
    assert.equal(m.activeSession, null);
    assert.equal(m.activeChallenge, null);
    assert.equal(m.error, undefined);
    assert.deepEqual(m.calls, ["session_poll", "session_poll", "session_poll"]);
});

test("neither Network nor StillWaiting extends the deadline, expiry releases the login", () => {
    const m = session(5);
    m.tick();
    m.answer({ RetryPoll: true });
    m.tick();
    m.answer(m.waiting);
    m.tick();
    assert.equal(m.now, 5000);
    assert.equal(m.error, undefined);
    assert.equal(m.activeChallenge.busy, true);
    m.closed();
    assert.equal(m.error, "Die Freigabe ist abgelaufen. Bitte den Abruf neu starten.");
    assert.equal(m.pollTimer.running, false);
    assert.deepEqual(m.calls, ["session_poll", "session_poll", "session_cancel"]);
});

test("a new approval gets its own deadline, a fetch never inherits the login deadline", () => {
    const m = session(3);
    m.tick();
    const next = { ...m.waiting.StillWaiting.challenge, title: "Next approval" };
    m.answer({ StillWaiting: { challenge: next } });
    m.tick();
    assert.equal(m.now, 4000);
    m.answer({ StillWaiting: { challenge: next }, fetching: true });
    m.tick();
    assert.equal(m.now, 6000);
    assert.deepEqual(m.calls, ["session_poll", "session_poll", "session_poll"]);
});

test("without an expiry ordinary waiting continues past ten minutes, Network then closes the session", () => {
    const m = session(null, 0);
    m.tick();
    m.now += 600000;
    m.answer(m.waiting);
    m.tick();
    assert.equal(m.now, 602000);
    m.answer({ RetryPoll: true });
    m.closed();
    assert.equal(m.error, "Verbindung unterbrochen. Bitte den Abruf neu starten.");
    assert.deepEqual(m.calls, ["session_poll", "session_poll", "session_cancel"]);
});

test("a retry without an expiry stops ten minutes from the original approval, even after StillWaiting", () => {
    const m = session(null, 2);
    m.tick();
    m.now = 597000;
    m.answer(m.waiting);
    m.tick();
    m.answer({ RetryPoll: true });
    m.tick();
    assert.equal(m.now, 600000);
    assert.deepEqual(m.calls, ["session_poll", "session_poll", "session_cancel"]);
});

test("a longer bank expiry takes precedence over the retry limit", () => {
    const m = session(900);
    m.tick();
    m.now = 600000;
    m.answer({ RetryPoll: true });
    m.tick();
    assert.deepEqual(m.calls, ["session_poll", "session_poll"]);
});

test("a progress poll is not an approval and cannot be retried", () => {
    const m = session(null, 1, "Progress");
    m.tick();
    m.answer({ RetryPoll: true });
    assert.deepEqual(m.calls, ["session_poll", "session_cancel"]);
    assert.equal(m.pollTimer.running, false);
});

test("other errors, including Network after entering the fetch, end the sync immediately", () => {
    for (const kind of ["Authentication", "Bank", "Network", "SessionClosed"]) {
        const m = session();
        const error = "\u0001" + JSON.stringify({ kind, message: "offline" });
        m.tick();
        m.fail(error);
        assert.equal(m.error, error);
        assert.equal(m.pollTimer.running, false);
    }
});

test("a login slow_down above 30 seconds also applies to the retry", () => {
    const m = session(120, 29);
    m.tick();
    const slower = { ...m.waiting.StillWaiting.challenge, poll_interval_seconds: 31 };
    m.answer({ StillWaiting: { challenge: slower } });
    m.tick();
    assert.equal(m.now, 60000);
    m.answer({ RetryPoll: true });
    assert.equal(m.pollTimer.interval, 31000);
    assert.equal(m.activeChallenge.expiresAt, 120000);
});

test("a late retry cannot reopen a cancelled dialog", () => {
    const m = session(null, 60);
    m.tick();
    assert.equal(m.now, 60000);
    m.activeSession = null;
    m.activeChallenge = null;
    m.answer({ RetryPoll: true });
    assert.equal(m.activeChallenge, null);
    assert.equal(m.sessionPollsInFlight, 0);
    assert.equal(m.pollTimer.running, false);
});
