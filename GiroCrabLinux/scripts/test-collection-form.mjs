import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// „Einzug vorbereiten“ (#4079, DirectDebitTests.swift): a debit the bank has, or may have, is not ticked again.
// Runs the code of DirectDebits.qml with a bank whose answers come when the test gives them.
const source = readFileSync(new URL("../qml/DirectDebits.qml", import.meta.url), "utf8");
const sheet = readFileSync(new URL("../qml/CollectionSheet.qml", import.meta.url), "utf8");
function fn(name) {
    const start = source.indexOf(`    function ${name}(`);
    assert.ok(start >= 0, name);
    const line = source.indexOf("\n", start);
    return source[line - 1] === "}" ? source.slice(start, line) : source.slice(start, source.indexOf("\n    }", start) + 6);
}
const pad = n => String(n).padStart(2, "0");
const iso = d => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const day = n => { const d = new Date(); d.setHours(12, 0, 0, 0); d.setDate(d.getDate() + n); return iso(d); };
const mandate = (id, more) => ({ id, active: true, one_off: false, debtor_name: "Zahler " + id, reference: "M-" + id, next_sequence: "RCUR",
    default_amount_cents: 1000, default_purpose: "Beitrag", last_collected: null, unclear_due: null, ...more });
const file = (...ids) => ({ mandate_ids: ids, sequence: "RCUR", file_name: ids.join() });

function world(mandates) {
    const lines = [];
    const w = { mandates, calls: [], begun: [], refuse: null, reloads: 0 };
    vm.createContext(w);
    Object.assign(w, {
        collectionLines: { get count() { return lines.length; }, get: i => lines[i], clear() { lines.length = 0; }, append: l => lines.push(l), set: (i, p) => Object.assign(lines[i], p) },
        linesRevision: 0, collectionBuild: 0, collectionDue: null, collectionFiles: [], debitRun: null, marking: false, error: "", unclearText: "Ob die Bank den Einzug angenommen hat, ist unklar.", showCollectionSheet: false,
        account: { id: 1 }, pinStored: true, changed() { w.reloads++; }, draftFrom: m => ({ ...m }), input: d => d, sequenceText: s => s,
        qsTr: t => ({ toString: () => t, arg: v => t.replace("%1", v) }), Payments: { plannedVersion: 0 },
        Fmt: { iso, medium: s => s, plain: c => String(c / 100), parseCents: t => { const n = Number(t); return t === "" || isNaN(n) ? null : Math.round(n * 100); } },
        AppModel: {
            isDemo: false, vaultGeneration: 0, accountsByID: { 1: { connection_id: 9 } }, connections: [{ id: 9 }], bankingGateForAccount: () => null,
            withFreshBankingPolicy: then => then(), startOrder: (_, action) => action(), parseCoreError: m => ({ message: m }), reloadAll() {},
            core: (_, a) => { if (w.refuse) throw new Error(w.refuse); w.begun.push(a.request); return w.begun.length; },
            coreAsync: (method, a, done, failed) => w.calls.push({ method, a, done, failed }), runPaymentSession() {}
        }
    });
    const names = ["openCollectionHint", "unclearHint", "submittedHint", "untick", "lineCents", "setLine", "setDue", "collectionItems", "openCollection",
        "buildCollection", "markCollected", "setActive", "submitCollection", "startNextGroup", "finishGroup", "failRun", "outcomeUnknown"];
    for (const n of names) vm.runInContext(fn(n), w, { filename: n });
    w.ticked = () => lines.filter(l => l.included).map(l => l.mandateId);
    w.files = () => Array.from(w.collectionFiles, f => f.file_name);   // arrays of the other realm
    w.hint = id => String(lines.find(l => l.mandateId === id).hint);
    w.submit = files => { w.openCollection(); w.collectionFiles = files; w.submitCollection(new Date(`${day(5)}T12:00`), false, ""); };
    return w;
}

test("a debit the bank has or may have is not ticked, and the line says why", () => {
    const w = world([mandate(1), mandate(2, { last_collected: day(3) }), mandate(3, { last_collected: day(0) }), mandate(4, { last_collected: day(-1) }),
        mandate(5, { unclear_due: day(2) }), mandate(6, { unclear_due: day(2), last_collected: day(9) }), mandate(7, { unclear_due: day(-1) }),
        mandate(8, { one_off: true, last_collected: day(-30) }), mandate(9, { one_off: true }), mandate(10, { active: false })]);
    w.openCollection();
    assert.deepEqual(w.ticked(), [1, 4, 7, 9]);
    assert.equal(w.hint(1), "");
    assert.match(w.hint(2), new RegExp(`bereits eingereicht, fällig am ${day(3)}`));
    assert.match(w.hint(3), /bereits eingereicht/, "due today");
    assert.match(w.hint(5), /Status unklar/);
    assert.match(w.hint(6), /Status unklar/, "unclear comes first");
    assert.match(w.hint(8), /Einmalmandat, bereits eingezogen/);
    // on purpose it stays possible
    w.setLine(1, { included: true });
    assert.deepEqual(w.ticked(), [1, 2, 4, 7, 9]);
});

test("after the first file only the rest is offered, and its mandates are not ticked any more", () => {
    for (const end of [w => w.failRun("weg"), w => { w.refuse = "abgelehnt"; }]) {
        const w = world([mandate(1), mandate(2), mandate(3)]);
        w.submit([file(1, 2), file(3)]);
        assert.equal(w.begun.length, 1);
        end(w);
        if (w.refuse === null) {
            assert.deepEqual(w.files(), ["1,2", "3"], "nothing accepted yet");
            assert.deepEqual(w.ticked(), [1, 2, 3]);
            continue;
        }
        w.finishGroup();
        assert.deepEqual(w.files(), [], "files the core refused are not offered either");
        assert.deepEqual(w.ticked(), [3]);
        assert.equal(w.error, "abgelehnt");
        assert.equal(w.showCollectionSheet, true);
        assert.equal(w.debitRun, null);
    }
    const w = world([mandate(1), mandate(2), mandate(3)]);
    w.submit([file(1, 2), file(3)]);
    w.finishGroup();
    assert.equal(w.begun.length, 2);
    w.failRun("Verbindung weg");
    assert.deepEqual(w.files(), ["3"]);
    assert.deepEqual(w.ticked(), [3]);
    assert.match(w.hint(1), new RegExp(`bereits eingereicht, fällig am ${day(5)}`));
    assert.equal(w.showCollectionSheet, true);
});

test("an unclear file goes, the ones after it stay and wait for another click (#4390)", () => {
    const w = world([mandate(1), mandate(2), mandate(3)]);
    w.submit([file(1), file(2), file(3)]);
    w.finishGroup();
    w.outcomeUnknown("keine Antwort");
    assert.deepEqual(w.files(), ["3"]);
    assert.deepEqual(w.ticked(), [3]);
    assert.match(w.error, /Das betrifft „2“/);
    assert.equal(w.begun.length, 2, "not by itself");
    w.submitCollection(new Date(`${day(5)}T12:00`), false, "");
    assert.equal(w.begun.length, 3);
    assert.deepEqual(Array.from(w.begun[2].items, i => i.mandate_id), [3], "nothing of the unclear file");
    w.outcomeUnknown("keine Antwort");
    assert.deepEqual(w.files(), []);
    assert.doesNotMatch(w.error, /Das betrifft/);
    assert.match(w.hint(1), /bereits eingereicht/);
    assert.match(w.hint(2), /Status unklar/);
});

test("a mandate changed meanwhile: the core refuses, and no file is offered any more", () => {
    const app = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
    const at = app.indexOf("    function finishTransfer(err) {");
    for (const kind of ["BankingBlocked", "Network"]) {
        const w = world([mandate(1), mandate(2)]);
        w.submit([file(1), file(2)]);
        Object.assign(w, { pollTimer: { stop() {} }, setDraft() {}, activeTransferIsDebit: true, DirectDebits: w, parseCoreError: e => e });
        vm.runInContext(app.slice(at, app.indexOf("\n    }", at) + 6), w);
        w.finishTransfer({ kind, message: "Status" });
        assert.deepEqual(w.files(), kind === "Network" ? ["1", "2"] : [], kind);
        assert.equal(w.error, "Status");
        assert.equal(w.showCollectionSheet, true);
    }
});

test("files built from an older state come too late", () => {
    for (const change of [w => w.setLine(0, { amountText: "99" }), w => w.setLine(0, { included: false }), w => w.setDue(new Date()), w => w.openCollection(), w => w.buildCollection(new Date())]) {
        for (const answer of ["done", "failed"]) {
            const w = world([mandate(1)]);
            w.openCollection();
            w.buildCollection(new Date());
            const old = w.calls[0];
            change(w);
            old[answer](answer === "done" ? [file(1)] : "alt");
            assert.deepEqual(w.files(), []);
            assert.equal(w.error, "");
        }
    }
    const w = world([mandate(1)]);
    w.openCollection();
    w.buildCollection(new Date());
    w.calls[0].done([file(1)]);
    assert.equal(w.collectionFiles.length, 1);
    assert.match(sheet, /onPicked: d => DirectDebits\.setDue\(d\)/);
});

test("marking that failed keeps the form open", () => {
    const w = world([mandate(1)]);
    w.openCollection();
    w.markCollected([file(1)], new Date());
    w.calls[0].failed("Tresor voll");
    assert.equal(w.showCollectionSheet, true);
    assert.equal(w.error, "Tresor voll");
    w.markCollected([file(1)], new Date());
    w.calls[1].done();
    assert.equal(w.showCollectionSheet, false);
    assert.equal(w.error, "");
});

test("marking one file keeps the others", () => {
    const w = world([mandate(1), mandate(2)]);
    w.openCollection();
    w.collectionFiles = [file(1), file(2)];
    w.markCollected([w.collectionFiles[0]], new Date(`${day(3)}T12:00`));
    w.submitCollection(new Date(`${day(3)}T12:00`), false, "");
    w.markCollected(w.collectionFiles, new Date(`${day(3)}T12:00`));
    assert.ok(w.begun.length === 0 && w.calls.length === 1, "one after the other");
    w.calls[0].done();
    assert.deepEqual(w.files(), ["2"]);
    assert.deepEqual(w.ticked(), [2]);
    assert.equal(w.showCollectionSheet, true);
    w.markCollected(w.collectionFiles, new Date(`${day(3)}T12:00`));
    w.calls[1].done();
    assert.equal(w.showCollectionSheet, false);
});

test("the last collection is marked with one call, the core switches the mandate off (#4406)", () => {
    const w = world([mandate(1), mandate(2)]);
    w.openCollection();
    const files = [{ ...file(1), sequence: "FNAL" }, file(2)];
    w.markCollected(files, new Date(`${day(-1)}T12:00`));
    w.calls[0].done();
    assert.equal(w.calls.length, 1, "no second step that could fail on its own");
    assert.equal(w.calls[0].method, "mark_files_collected");
    assert.deepEqual(w.calls[0].a.files, files);
    assert.equal(w.calls[0].a.due_date, day(-1));
});

test("switching a mandate off that failed is told", () => {
    const w = world([mandate(1)]);
    w.setActive(w.mandates[0], false);
    assert.equal(w.calls[0].a.input.active, false);
    w.calls[0].failed("Tresor voll");
    assert.equal(w.error, "Tresor voll");
});

test("an answer that comes after the vault was left is dropped", () => {
    for (const start of [w => w.setActive(w.mandates[0], false), w => w.markCollected([file(1)], new Date())])
        for (const answer of [c => c.failed("Tresor voll"), c => c.done()]) {
            const w = world([mandate(1)]);
            w.openCollection();
            start(w);
            w.AppModel.vaultGeneration++;
            w.error = "neu";
            answer(w.calls[0]);
            assert.equal(w.error, "neu");
            assert.equal(w.showCollectionSheet, true);
        }
});

test("no second form while a collection runs, and no silent end without its login", () => {
    const w = world([mandate(1), mandate(2)]);
    w.submit([file(1), file(2)]);
    w.setLine(1, { amountText: "77" });
    w.openCollection();
    assert.equal(w.collectionLines.get(1).amountText, "77");
    w.AppModel.connections = [];
    w.finishGroup();
    assert.equal(w.showCollectionSheet, true);
    assert.match(String(w.error), /nicht mehr vorhanden/);
    assert.equal(w.debitRun, null);
});
