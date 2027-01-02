import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// A cancelled order may go out all the same (#4048, OneOrderAtATimeTests.swift): no other order can be approved
// until the core's `cancel()` returns, and then the user hears what became of it. Runs the order code of
// AppModel, Payments and DirectDebits with a bank whose answers come when the test gives them.
const read = f => readFileSync(new URL(`../qml/${f}`, import.meta.url), "utf8");
const model = read("AppModel.qml"), payments = read("Payments.qml"), debits = read("DirectDebits.qml"), main = read("Main.qml");
function fn(source, name) {
    const start = source.indexOf(`    function ${name}(`);
    assert.ok(start >= 0, name);
    return source.slice(start, source.indexOf("}\n", source.indexOf("\n", start) - 2) === source.indexOf("\n", start) - 1
        ? source.indexOf("\n", start) : source.indexOf("\n    }\n", start) + 6);
}
function property(name) {
    const marker = `readonly property bool ${name}: `, at = model.indexOf(marker);
    assert.ok(at >= 0, name);
    const lines = model.slice(at + marker.length).split("\n");
    let end = 1;   // an expression goes on where a line ends or the next one begins with ||
    while (lines[end - 1].trim().endsWith("||") || lines[end].trim().startsWith("||")) end++;
    return lines.slice(0, end).join("\n");
}
const EXECUTED = { CancellationFailed: { reason: "bereits ausgeführt" } };
const UNKNOWN = { CancellationUnknown: { reason: "unklar" } };

function world() {
    const w = { calls: [], unrecorded: [], reloads: 0, links: 0, now: 5_000_000 };
    vm.createContext(w);
    Object.assign(w, {
        AppModel: w, Payments: w, DirectDebits: w, model: w, console, Date: { now: () => w.now },
        // Qt's String.arg
        qsTr: t => ({ __proto__: String.prototype, toString: () => t, valueOf: () => t, arg: v => t.replace(/%1/, () => v) }),
        coreAsync: (method, a, done, failed) => w.calls.push({ method, session: a.session, done, failed }),
        withFreshBankingPolicy: then => then(), parseCoreError: m => ({ message: m }), masking: t => t,
        reportUnrecordedOrder: (e, debit) => w.unrecorded.push([e, debit]), resumePaymentLink: () => { if (!w.orderEnding) w.links++; },
        reloadAll: () => w.reloads++, changed() {}, reloadStandingOrders() {}, pollTimer: { stop() {} },
        newTransferDraft: id => ({ account_id: id, name: "", pin: "" }), newStandingDraft: () => ({ name: "", pin: "" }),
        newBatchDraft: id => ({ account_id: id, pin: "" }), batchRow: () => ({ name: "" }), setBatchRows: r => { w.rows = r; }, copyDraft: d => ({ ...d }),
        accountsByID: { 1: { id: 1, connector: "FinTsGeneric" } }, untick: (f, hint) => w.unticked.push([f.file_name, String(hint)]), unticked: [],
        unclearHint: d => "unklar " + d, submittedHint: d => "eingereicht " + d, unclearText: "Ob die Bank den Einzug angenommen hat, ist unklar.",
        isUnlocked: true, vaultGeneration: 1, plannedVersion: 0, toast: "", error: "", transferError: "",
        waitingOrder: null, orderEnding: false, unclearOrder: null, noticeToldAt: 0, transferCancelNotice: null,
        activeTransfer: null, activeChallenge: null, payeeCheck: null, transferBusy: false, transferInstantDeclined: null, transferUnknown: null,
        activeTransferIsBatch: false, activeTransferIsStanding: false, activeTransferIsDebit: false, transferSubmitGeneration: 0,
        showTransferSheet: false, showBatchSheet: false, showStandingSheet: false, showCollectionSheet: false,
        batchDraft: { account_id: 1, pin: "" }, rows: [], standingDraft: { name: "", pin: "" }, standingOrders: [], standingUnknown: null,
        transferDraft: { account_id: 1, name: "", pin: "" }, debitRun: null, collectionFiles: [], draft: null, sent: []
    });
    for (const [source, names] of [
        [model, ["startOrder", "cancelOrderStart", "runPaymentSession", "orderKind", "sendOrder", "lateOrderAnswer", "endOrder", "cancelSession",
                 "reopenOrderForm", "dropOrderForm", "showUnconfirmedCancel", "transferCancelLeavesVault", "recheckTransferCancel",
                 "transferCancelMessage", "transferCancelFormMessage", "cancelTransfer", "cancelPayee", "confirmPayee", "submitTransferCode",
                 "pollTransfer", "finishTransfer", "endTransferForLock", "handleTransfer", "schedulePoll", "setDraft"]],
        [payments, ["setBatch", "setStanding", "resetBatchDraft", "failBatch", "dropPins", "dropStandingDraft", "failStandingOrder"]],
        [debits, ["failRun", "dropCollection"]]
    ]) for (const n of names) if (n !== "schedulePoll") vm.runInContext(fn(source, n), w, { filename: n });
    w.schedulePoll = () => {};
    for (const [source, n] of [[payments, "lockPayments"], [debits, "lockDebits"]])
        vm.runInContext(fn(source, "endForLock").replace("endForLock", n), w);
    w.endForLock = () => { w.lockPayments(); w.lockDebits(); };
    for (const p of ["orderFormShown", "transferCancelShown"])
        Object.defineProperty(w, p, { get: () => vm.runInContext(property(p), w) });
    /// The bank or the core answers the oldest open call of the kind.
    w.answer = (method, value) => {
        const i = w.calls.findIndex(c => c.method === method);
        assert.ok(i >= 0, "open: " + method);
        w.calls.splice(i, 1)[0].done(value);
    };
    w.open = () => w.calls.map(c => c.method);
    w.lock = () => { w.endTransferForLock(); w.transferCancelLeavesVault(); w.isUnlocked = false; w.vaultGeneration++; };
    w.unlock = () => { w.isUnlocked = true; w.vaultGeneration++; };
    w.message = () => String(w.transferError) + String(w.error);
    return w;
}
let nextSession = 0;
/// The four kinds: fills the form and approves it, whether its form is open, and whether one more click could send it.
const kinds = {
    "Überweisung": {
        fill: w => { w.transferDraft = { account_id: 1, name: "Anna", pin: "123" }; w.showTransferSheet = true; },
        go: (w, s) => { w.showTransferSheet = false; w.transferBusy = true; w.activeTransfer = s; w.sendOrder(s, { id: 9 }); },
        shown: w => w.showTransferSheet, filled: w => w.transferDraft.name === "Anna", pin: w => w.transferDraft.pin, booking: true
    },
    "Sammelüberweisung": {
        fill: w => { w.batchDraft = { account_id: 1, pin: "123" }; w.rows = [{ name: "Anna" }]; w.showBatchSheet = true; },
        go: (w, s) => { w.showBatchSheet = false; w.runPaymentSession(s, { id: 9 }, "batch"); },
        shown: w => w.showBatchSheet, filled: w => w.rows[0].name === "Anna", pin: w => w.batchDraft.pin, booking: true
    },
    "Dauerauftrag": {
        fill: w => { w.standingDraft = { name: "Anna", pin: "123" }; w.showStandingSheet = true; },
        go: (w, s) => { w.showStandingSheet = false; w.runPaymentSession(s, { id: 9 }, "standing"); },
        shown: w => w.showStandingSheet, filled: w => w.standingDraft.name === "Anna", pin: w => w.standingDraft.pin
    },
    "Lastschrift": {
        fill: w => { w.collectionFiles = [{ file_name: "a.xml" }]; w.debitRun = { pin: "123", due: "2027-02-01", remaining: w.collectionFiles.slice() }; w.showCollectionSheet = true; },
        go: (w, s) => { w.showCollectionSheet = false; w.runPaymentSession(s, { id: 9 }, "debit"); },
        shown: w => w.showCollectionSheet, filled: w => w.collectionFiles.length > 0, pin: w => w.debitRun === null ? "" : w.debitRun.pin
    }
};
function approve(w, k) {
    k.fill(w);
    const session = ++nextSession;
    w.startOrder(() => "same", () => { w.sent.push(session); k.go(w, session); },
                 text => { if (k === kinds["Lastschrift"]) w.error = text; else w.transferError = text; });
    return session;
}
const blocked = (w, k) => { const n = w.sent.length; approve(w, k); assert.equal(w.sent.length, n, "nothing goes out"); w.showTransferSheet = w.showBatchSheet = w.showStandingSheet = w.showCollectionSheet = false; };

for (const [name, k] of Object.entries(kinds)) {
    test(`${name}: confirmed as cancelled, its form comes back without the PIN`, () => {
        const w = world();
        approve(w, k);
        w.cancelTransfer();
        assert.equal(k.shown(w), false, "not before the bank has answered");
        assert.equal(k.pin(w) || "", "", "the PIN goes at once");
        assert.equal(w.links, 0);
        w.answer("session_cancel", { outcome: "Cancelled" });
        assert.ok(k.shown(w) && k.filled(w));
        assert.match(w.message(), /abgebrochen/);
        assert.equal(w.transferCancelNotice, null);
        assert.equal(w.links, 1);
        approve(w, k);
        assert.equal(w.sent.length, 2, "and can be approved again");
    });

    test(`${name}: executed after the cancel, it is told and cannot be sent again`, () => {
        for (const outcome of [EXECUTED, UNKNOWN]) {
            const w = world();
            approve(w, k);
            w.cancelTransfer();
            for (const other of Object.values(kinds)) blocked(w, other);
            k.fill(w);
            w.showTransferSheet = w.showBatchSheet = w.showStandingSheet = w.showCollectionSheet = false;
            w.answer("session_start", { Finished: { outcome: {} } });
            assert.equal(w.orderEnding, true, "only the cancel's answer ends it");
            w.answer("session_cancel", { outcome });
            assert.equal(k.shown(w), false);
            assert.equal(k.filled(w), false, "the form is empty");
            assert.equal(w.transferCancelShown, true);
            assert.doesNotMatch(w.message(), /nichts gesendet/);
            assert.ok(w.reloads > 0);
            w.transferCancelNotice = null;
            w.now += 5000;
            approve(w, k);
            assert.equal(w.sent.length, 2, "the next order runs");
        }
    });

    test(`${name}: a lock before the answer loses no outcome`, () => {
        for (const cancelFirst of [true, false]) {
            const w = world();
            approve(w, k);
            if (cancelFirst) w.cancelTransfer();
            w.lock();
            assert.equal(w.calls.filter(c => c.method === "session_cancel").length, 1);
            w.unlock();
            blocked(w, k);
            w.isUnlocked = false;
            w.answer("session_cancel", { outcome: EXECUTED });
            assert.equal(w.transferCancelShown, false, "not over the lock screen");
            w.unlock();
            assert.equal(w.transferCancelShown, true);
            assert.equal(k.filled(w), false);
            assert.deepEqual([w.transferCancelNotice.session, w.transferCancelNotice.order], [null, null], "the session went with the vault");
            assert.match(w.transferCancelMessage(w.transferCancelNotice), k === kinds["Lastschrift"] ? /Einzug konnte nicht abgebrochen/ : /Online-Banking Ihrer Bank/);
        }
    });

    test(`${name}: cancelled and locked, no form opens in the next vault`, () => {
        const w = world();
        approve(w, k);
        w.cancelTransfer();
        w.lock();
        w.unlock();
        w.answer("session_cancel", { outcome: "Cancelled" });
        assert.equal(w.orderFormShown, false);
        assert.equal(w.transferCancelNotice, null);
        assert.equal(w.orderEnding, false);
    });

    test(`${name}: an unread notice is told in the form instead of sending`, () => {
        const w = world();
        w.transferCancelNotice = { session: 1, outcome: EXECUTED, busy: false, reference: "GC1" };
        approve(w, k);
        assert.equal(w.sent.length, 0);
        assert.match(w.message(), /noch nicht gesendet[^]*bereits ausgeführt/);
        assert.doesNotMatch(w.message(), /GC1|erneut prüfen/);
        w.now += 900; approve(w, k);
        w.now += 900; approve(w, k);
        assert.equal(w.sent.length, 0, "nor by the rest of a double click or a held Return");
        w.now += 1000; approve(w, k);
        assert.equal(w.sent.length, 1, "a later click sends");
    });
}

test("a late answer leaves the next order alone", () => {
    const w = world();
    approve(w, kinds["Überweisung"]);
    w.cancelTransfer();
    w.answer("session_cancel", { outcome: "Cancelled" });
    const b = approve(w, kinds["Sammelüberweisung"]);
    for (const late of [{ Finished: { outcome: { record_error: "voll" } } }]) w.answer("session_start", late);
    assert.equal(w.activeTransfer, b);
    assert.equal(w.transferBusy, true);
    assert.deepEqual(w.unrecorded, [["voll", false]], "but an order that could not be stored is told");
});

for (const [name, k] of Object.entries(kinds)) test(`${name}: refused by the bank after the cancel`, () => {
    for (const nextRuns of [false, true]) {
        const w = world();
        approve(w, k);
        w.cancelTransfer();
        const refuse = w.calls.find(c => c.method === "session_start").failed;
        if (!nextRuns) refuse("abgelehnt");
        assert.equal(w.orderEnding, true);
        w.answer("session_cancel", { outcome: "Cancelled" });
        assert.ok(k.shown(w) && k.filled(w), "nothing was sent: the form comes back");
        assert.equal(w.transferCancelNotice, null);
        if (!nextRuns) continue;
        const b = approve(w, k);
        refuse("abgelehnt");
        assert.equal(w.activeTransfer, b, "the next order stays the running one");
        assert.equal(k.shown(w) && w.transferBusy === false, false);
        assert.doesNotMatch(w.message(), /abgelehnt/);
    }
});

test("cancelled while the TAN or the name check is with the bank", () => {
    for (const [method, act] of [
        ["session_submit", w => { w.activeChallenge = { connection: { id: 9 } }; w.submitTransferCode("1"); }],
        ["session_poll", w => w.pollTransfer({ id: 9 })],
        ["session_confirm_payee", w => { w.payeeCheck = { connection: { id: 9 }, check: {} }; w.confirmPayee(); }]
    ]) {
        const w = world();
        approve(w, kinds["Überweisung"]);
        w.calls.length = 0;
        act(w);
        w.cancelTransfer();
        w.answer(method, { OutcomeUnknown: { reason: "?", end_to_end_id: "GC7" } });
        w.answer("session_cancel", { outcome: UNKNOWN });
        assert.equal(w.transferUnknown, null);
        assert.equal(w.transferCancelNotice.reference, "GC7", method);
    }
});

test("the notice names the reference of an unclear transfer, whichever answer comes first", () => {
    for (const [name, k] of Object.entries(kinds)) for (const startFirst of [true, false]) {
        const w = world();
        approve(w, k);
        w.cancelTransfer();
        const answers = [() => w.answer("session_start", { OutcomeUnknown: { reason: "?", end_to_end_id: "GC7" } }), () => w.answer("session_cancel", { outcome: UNKNOWN })];
        for (const a of startFirst ? answers : answers.reverse()) a();
        const text = w.transferCancelMessage(w.transferCancelNotice);
        assert.equal(/GC7/.test(text) && /Status unklar/.test(text), k.booking === true, name);
        w.masking = () => "•••";
        assert.doesNotMatch(w.transferCancelMessage(w.transferCancelNotice), /GC7/, "covered in privacy mode");
        w.transferCancelLeavesVault();
        assert.equal(w.transferCancelNotice.reference, null, "it belongs to the vault");
    }
});

test("only an order at bunq can be asked about again, and only then the notice names bunq", () => {
    for (const [name, k] of Object.entries(kinds)) for (const connector of ["Bunq", "FinTsGeneric"]) {
        const w = world();
        w.accountsByID[1].connector = connector;
        const session = approve(w, k);
        w.cancelTransfer();
        w.answer("session_cancel", { outcome: UNKNOWN });
        const bunq = connector === "Bunq" && name === "Überweisung", text = w.transferCancelMessage(w.transferCancelNotice);
        assert.equal(w.transferCancelNotice.session, bunq ? session : null, name);
        assert.equal(/bunq/.test(text), bunq, name);
        // the core stored it as a booking, also where its reference does not come
        assert.equal(/Status unklar/.test(text), !bunq && k.booking === true, name);
    }
});

test("a collection: its own words, its mandates not ticked, and what became of the files after it", () => {
    for (const [outcome, hint, head] of [[UNKNOWN, "unklar 2027-02-01", /^Ob die Bank den Einzug/], [EXECUTED, "eingereicht 2027-02-01", /^Der Einzug konnte nicht abgebrochen/]]) for (const more of [false, true]) {
        const w = world(), k = kinds["Lastschrift"];
        const fill = k.fill;
        approve(w, { ...k, fill: x => { fill(x); if (more) x.debitRun.remaining.push({ file_name: "b.xml" }); } });
        w.cancelTransfer();
        w.answer("session_cancel", { outcome });
        const text = w.transferCancelMessage(w.transferCancelNotice);
        assert.match(text, head);
        assert.doesNotMatch(text, /Überweisung|bunq/);
        assert.equal(/übrigen Dateien dieses Einzugs wurden nicht gesendet/.test(text), more);
        assert.deepEqual(w.unticked, [["a.xml", hint]]);
        assert.equal(w.error !== "", outcome === UNKNOWN, "the page warns as long as it is unclear");
    }
});

test("checking again blocks until the answer", () => {
    const w = world();
    w.accountsByID[1].connector = "Bunq";
    approve(w, kinds["Überweisung"]);
    w.cancelTransfer();
    w.answer("session_cancel", { outcome: { CancellationPending: { reason: "" } } });
    w.recheckTransferCancel();
    w.recheckTransferCancel();
    assert.deepEqual(w.open(), ["session_start", "session_cancel"], "asked once");
    blocked(w, kinds["Dauerauftrag"]);
    assert.notEqual(w.transferCancelNotice, null);
    w.answer("session_cancel", { outcome: "Cancelled" });
    assert.equal(w.transferCancelNotice, null);
    assert.match(String(w.toast), /storniert/);
    assert.equal(w.orderFormShown, false);
});

test("without any answer the order counts as unclear, never as cancelled", () => {
    const w = world();
    approve(w, kinds["Überweisung"]);
    w.cancelTransfer();
    w.calls.find(c => c.method === "session_cancel").failed("weg");
    assert.match(w.transferCancelMessage(w.transferCancelNotice), /unklar[^]*weg/);
    assert.equal(w.transferDraft.name, "");
});

test("the name check: the bank's name goes into the form once the order has ended", () => {
    for (const name of ["Überweisung", "Dauerauftrag"]) {
        const w = world();
        approve(w, kinds[name]);
        w.payeeCheck = { check: { bank_name: "Anna Beispiel" } };
        w.cancelPayee(true);
        w.answer("session_cancel", { outcome: "Cancelled" });
        assert.ok(kinds[name].shown(w));
        assert.equal((name === "Dauerauftrag" ? w.standingDraft : w.transferDraft).name, "Anna Beispiel");
        assert.match(w.message(), /übernommen/);
    }
});

test("no way to a form, a sync or a link while a cancelled order ends", () => {
    assert.match(model, /readonly property bool canTransfer: [^\n]*&& !orderEnding\n/);
    assert.match(fn(model, "presentPendingPaymentLink"), /\|\| orderEnding\n\s*\|\| transferCancelNotice !== null/);
    assert.match(debits, /AppModel\.activeTransfer === null && !AppModel\.orderEnding \}/);
    assert.match(read("DirectDebitsView.qml"), /enabled: [^\n]*!AppModel\.orderEnding\n\s*onClicked: DirectDebits\.openCollection\(\)/);
    assert.match(read("AutoSync.qml"), /!m\.transferBusy && !m\.orderEnding/);
    assert.match(fn(model, "vaultSwitched"), /transferCancelLeavesVault\(\)/);
    assert.match(fn(model, "endBankDialogsForLock"), /transferCancelLeavesVault\(\)/);
});

test("a lock hides the notice without counting as read", () => {
    assert.match(main, /visible: AppModel\.transferCancelShown\n[^\n]*\n\s*onClosed: if \(AppModel\.transferCancelShown\) AppModel\.transferCancelNotice = null\n/);
});
