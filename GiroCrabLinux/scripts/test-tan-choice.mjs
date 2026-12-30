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
        isFinTs: true, tanChoice: "910", initialTanChoice: "", fullHistory: "max", initialFullHistory: "",
        connection: { id: 7 }, AppModel: m, closed: 0, close() { s.closed++ },
    };
    vm.createContext(s);
    vm.runInContext([
        fn("saveFullHistoryIfChanged(force)", sheet),
        fn("saveTanChoiceIfChanged()", sheet),
        fn("save()", sheet),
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

test("a customer ID no login can take closes the sheet only when its login is gone (#3859)", () => {
    const step = sheet.slice(sheet.indexOf("if (isFinTs && customerID.trim() !== initialCustomerID) {"));
    const body = step.slice(0, step.indexOf("\n        }\n") + 10);
    for (const [mergedAway, stored, closed] of [[true, false, 1], [false, false, 0], [true, true, 0]]) {
        const s = vm.createContext({ isFinTs: true, customerID: " K1 ", initialCustomerID: "", mergedAway, connection: { id: 1 }, l: "x",
            closed: 0, close() { s.closed++ }, AppModel: { setFinTsCustomerID: () => stored } });
        assert.equal(vm.runInContext(`(() => { ${body}; return true })()`, s), stored);
        assert.equal(s.closed, closed);
        assert.equal(s.initialCustomerID, stored ? "K1" : "");
    }
});

test("an unreadable list does not count as a login that is gone (#3859)", () => {
    const exists = list => {
        const m = vm.createContext({ coreOrNull: () => list });
        vm.runInContext(fn("connectionExists(id)", appModel), m);
        return m.connectionExists(1);
    };
    assert.deepEqual([exists([{ id: 1 }]), exists([{ id: 2 }]), exists(null)], [true, false, null]);
    assert.match(sheet, /mergedAway = AppModel\.connectionExists\(connection\.id\) === false\n/);
});
