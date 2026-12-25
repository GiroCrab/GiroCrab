// „TAN-Verfahren“ of a FinTS login (#2047): the AppModel.qml functions and the save step of
// ConnectionEditSheet.qml against a fake vault, like FinTsTanChoiceTests.swift on the Mac.
// Run: node --test GiroCrabLinux/scripts/test-tan-choice.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const appModel = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
const sheet = readFileSync(new URL("../qml/ConnectionEditSheet.qml", import.meta.url), "utf8");
function fn(signature, source) {
    const marker = `function ${signature}`;
    assert.ok(source.includes(marker), marker);
    const start = source.indexOf("{", source.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    return `function ${signature} {${source.slice(start + 1, end - 1)}}`;
}

const OFFERED = [{ code: "913", name: "chipTAN-QR" }, { code: "910", name: "chipTAN manuell" }];

/// AppModel with the settings `store`; `failing` makes every write throw.
function model(store) {
    const m = {
        store, failing: false, errorMessage: "", reloads: 0,
        revealSetting: k => store[k] || "",
        reloadSettings() { m.reloads++ },
        core(cmd, a) {
            assert.equal(cmd, "set_setting");
            if (m.failing) throw new Error("write failed");
            store[a.key] = a.value;
        },
    };
    vm.createContext(m);
    vm.runInContext([
        fn("finTsTanChoiceKey(id)", appModel),
        fn("finTsTanChoice(id, offered)", appModel),
        fn("setFinTsTanChoice(id, code)", appModel),
    ].join("\n"), m);
    return m;
}

test("a stored choice is shown only while the bank offers it", () => {
    const m = model({ "fints.tan_function.7": "910" });
    assert.equal(m.finTsTanChoice(7, OFFERED), "910");
    // no longer offered: shown as „Automatisch“, as the core then picks automatically
    assert.equal(m.finTsTanChoice(7, [OFFERED[0]]), "");
    assert.equal(m.finTsTanChoice(8, OFFERED), "", "another login has no choice");
    assert.equal(m.finTsTanChoice(7, []), "", "nothing offered before the first sync");
});

test("storing the choice reports a failed write", () => {
    const m = model({});
    assert.equal(m.setFinTsTanChoice(7, "910"), true);
    assert.equal(m.store["fints.tan_function.7"], "910");
    assert.equal(m.reloads, 1);
    m.failing = true;
    assert.equal(m.setFinTsTanChoice(7, ""), false);
    assert.equal(m.errorMessage, "write failed");
    assert.equal(m.store["fints.tan_function.7"], "910");
});

/// The sheet's draft with `AppModel` `m`: what is loaded, the edit and the save step.
function draft(m, isFinTs, stored) {
    const s = { isFinTs, tanChoice: stored, initialTanChoice: stored, connection: { id: 7 }, AppModel: m };
    vm.createContext(s);
    vm.runInContext(fn("saveTanChoiceIfChanged()", sheet), s);
    return s;
}

test("the sheet's draft stays changed until it is stored", () => {
    const m = model({ "fints.tan_function.7": "913" });
    const writes = [];
    const write = m.setFinTsTanChoice;
    m.setFinTsTanChoice = (id, code) => { writes.push(code); return write(id, code) };
    const s = draft(m, true, "913");
    assert.equal(s.saveTanChoiceIfChanged(), true);
    assert.deepEqual(writes, [], "nothing changed, nothing written");

    s.tanChoice = "910";
    m.failing = true;
    assert.equal(s.saveTanChoiceIfChanged(), false);
    assert.equal(s.initialTanChoice, "913", "a failed write is not stored");
    assert.equal(s.tanChoice, "910", "the draft stays");

    m.failing = false;
    assert.equal(s.saveTanChoiceIfChanged(), true);
    assert.equal(s.initialTanChoice, "910");
    assert.equal(m.store["fints.tan_function.7"], "910");
    assert.deepEqual(writes, ["910", "910"]);
});

test("other connectors store no TAN method", () => {
    const m = model({});
    const s = draft(m, false, "");
    s.tanChoice = "910";
    assert.equal(s.saveTanChoiceIfChanged(), true);
    assert.deepEqual(m.store, {});
});

test("a failed TAN write leaves the period of the next fetch unchanged", () => {
    const m = model({});
    const periods = [];
    m.setFullHistory = (id, value) => { periods.push(value); return true };
    m.failing = true;
    const s = {
        keyChangeBlocked: false, isFinTs: true, tanChoice: "910", initialTanChoice: "", fullHistory: "max", initialFullHistory: "",
        connection: { id: 7 }, AppModel: m, closed: 0, close() { s.closed++ },
    };
    vm.createContext(s);
    vm.runInContext([
        fn("saveFullHistoryIfChanged(force)", sheet),
        fn("saveTanChoiceIfChanged()", sheet),
        fn("save(forceHistory)", sheet),
        fn("saveAll(thenSync)", sheet),
        fn("saveThen(action, fetches)", sheet),
    ].join("\n"), s);

    assert.equal(s.save(), false);
    s.saveAll(true);
    s.saveThen(() => assert.fail("no action"), true);
    assert.deepEqual(periods, [], "nothing stored before the TAN method");
    assert.equal(s.initialFullHistory, "");
    assert.equal(s.closed, 0, "the sheet stays open with the draft");
});

test("a stale Bitvavo edit cannot cancel or replace history or erase a newly stored secret", () => {
    for (const period of ["", "365", "max"]) {
        const writes = [];
        const s = {
            kind: "Bitvavo", isFinTs: false, isTR: false, keyChangeBlocked: false,
            changingBitvavoKey: false, connection: { id: 7 }, name: "Rename", login: "old",
            bitvavoGuard: { login_name: "old", created_ms: 42 }, initialBitvavoStored: false, storePin: false, pin: "",
            documentsSupported: false, syncSchedule: 0, initialSyncSchedule: 0,
            fullHistory: period, initialFullHistory: "max",
            AppModel: {
                setFullHistory() { writes.push("history"); return true },
                updateConnectionWithSecret(id, name, login, expected, secret, history) {
                    writes.push([expected.login_name, expected.created_ms, secret, history]); return false
                },
            },
        };
        vm.createContext(s);
        for (const sig of ["saveFullHistoryIfChanged(force)", "saveTanChoiceIfChanged()", "save(forceHistory)", "saveAll(thenSync)", "saveThen(action, fetches)"])
            vm.runInContext(fn(sig, sheet), s);
        assert.equal(s.save(), false);
        s.saveAll(true);
        s.saveThen(() => assert.fail("no action"), true);
        assert.deepEqual(writes, [["old", 42, "", period === "max" ? null : period], ["old", 42, "", period], ["old", 42, "", period]]);
        assert.equal(s.initialFullHistory, "max");
    }
});

test("Bitvavo saves the period with the credentials before scheduling a sync", () => {
    const writes = [];
    const s = {
        kind: "Bitvavo", isFinTs: false, isTR: false, keyChangeBlocked: false,
        changingBitvavoKey: true, connection: { id: 7 }, name: "Demo", login: " new ",
        bitvavoGuard: { login_name: "old", created_ms: 42 }, initialBitvavoStored: true,
        storePin: true, pin: "fixture", sameAccount: { checked: true },
        documentsSupported: false, syncSchedule: 1, initialSyncSchedule: 0,
        fullHistory: "365", initialFullHistory: "max",
        keys: [], advancedKeys: [], postboxKeys: [], values: {}, isEBAppKey: () => false,
        saveSettings: () => true, AutoSync: { scheduleKey: () => "schedule" },
        AppModel: {
            updateConnectionWithSecret(id, name, login, expected, secret, history) {
                writes.push([expected.login_name, expected.created_ms, login, secret, history]);
                return true;
            },
            saveSetting(key, value) { writes.push([key, value]) },
        },
    };
    vm.createContext(s);
    for (const sig of ["saveTanChoiceIfChanged()", "save(forceHistory)"])
        vm.runInContext(fn(sig, sheet), s);
    assert.equal(s.save(true), true);
    assert.deepEqual(writes, [["old", 42, "new", "fixture", "365"], ["schedule", "1"]]);
    assert.equal(s.initialFullHistory, "365");
    assert.equal(s.bitvavoGuard.login_name, "new");
    assert.equal(s.bitvavoGuard.created_ms, 42);
    assert.equal(s.pin, "");
});
