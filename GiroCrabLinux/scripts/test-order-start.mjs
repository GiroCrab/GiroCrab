import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// „Freigeben“ (#3854): while the banking policy is checked a second click starts nothing, and what goes
// out is what the click approved. Runs the order starts of all four dialogs with a held-back check.
const read = f => readFileSync(new URL(`../qml/${f}`, import.meta.url), "utf8");
function fn(source, signature) {
    const start = source.indexOf("function " + signature + " {");
    assert.ok(start >= 0, signature);
    let depth = 1, end = start + ("function " + signature + " {").length;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    return source.slice(start, end);
}
const model = read("AppModel.qml"), payments = read("Payments.qml"), debits = read("DirectDebits.qml");

function world() {
    const w = { checks: [], begun: [], sent: [] };
    vm.createContext(w);
    Object.assign(w, {
        AppModel: w, qsTr: t => t, Fmt: { iso: d => d.toISOString().slice(0, 10) }, gate: null, demoPIN: "",
        withFreshBankingPolicy: then => w.checks.push(then), bankingGateForAccount: () => w.gate, canSendTransfer: () => true, isDemo: false,
        accountsByID: { 1: { id: 1, connection_id: 9, connector: "FinTsGeneric" } }, connections: [{ id: 9 }], connectionStatus: () => ({ has_pin: true }),
        offersInstantChoice: () => true, executionDateISO: () => null, batchExecutionDateISO: () => null, makeTanComparison: () => null,
        handleTransfer() {}, finishTransfer() {}, parseCoreError: m => ({ message: m }),
        core: (method, a) => {
            if (method === "parse_amount_to_cents") return Math.round(Number(a.text.replace(",", ".")) * 100);
            w.begun.push({ method, request: a.request, secret: a.secret });
            return w.begun.length;
        },
        coreAsync: (method, a, done) => { if (method === "session_start") w.sent.push(a.session); if (method === "session_cancel") w.cancels.push(done); },
        Payments: w, cancels: [], vaultGeneration: 1, transferCancelsPending: 0, transferCancelNotice: null, resumePaymentLink() {},
        setDraft: p => { w.transferDraft = { ...w.transferDraft, ...p }; }, setBatch: p => { w.batchDraft = { ...w.batchDraft, ...p }; }, setStanding: p => { w.standingDraft = { ...w.standingDraft, ...p }; },
        waitingOrder: null, activeTransfer: null, transferBusy: false, transferError: "", showTransferSheet: true,
        transferDraft: { account_id: 1, amountText: "12,34", bic: "", name: "Anna", iban: "DE1", purpose: "", pin: "" },
        batchDraft: { account_id: 1, pin: "", singleBookings: false }, rows: [{ name: "Anna", iban: "DE1", bic: "", purpose: "", amountText: "12,34" }],
        batchRowList: () => w.rows.map(r => ({ ...r })), copyDraft: d => ({ ...d }), showBatchSheet: true,
        standingDraft: { account_id: 1, pin: "", amountText: "12,34" }, showStandingSheet: true,
        standingRequest: d => ({ amount_cents: Math.round(Number(d.amountText.replace(",", ".")) * 100), recipient_iban: "DE1" }),
        account: { id: 1 }, pinStored: true, debitRun: null, marking: false, error: "", showCollectionSheet: true, collectionDue: new Date(0),
        collectionFiles: [{ mandate_ids: [1], sequence: "RCUR" }], cents: 1234, collectionItems: () => [{ mandate_id: 1, amount_cents: w.cents }]
    });
    for (const [source, signatures] of [
        [model, ["startOrder(approved, action, changed)", "cancelOrderStart()", "cancelTransferSession(session, confirmedMessage)", "settleTransferCancel(session, outcome, confirmedMessage, generation)", "startTransfer()", "startTransferChecked(d)", "runPaymentSession(session, connection, kind, comparison)"]],
        [payments, ["startBatch()", "startBatchChecked(d, rows, executionDate)", "sessionTarget(accountID, pin)", "startStandingOrder()", "startStandingOrderChecked(d)"]],
        [debits, ["submitCollection(due, b2bConfirmed, pin)", "startNextGroup()"]]
    ]) for (const s of signatures) vm.runInContext(fn(source, s), w);
    w.answer = () => { while (w.checks.length) w.checks.shift()(); };
    return w;
}
const amount = r => r.payments ? r.payments[0].amount_cents : r.items ? r.items[0].amount_cents : r.amount_cents;
const dialogs = {
    "Überweisung": { start: w => w.startTransfer(), change: w => { w.transferDraft = { ...w.transferDraft, amountText: "999,99" }; } },
    "Sammelüberweisung": { start: w => w.startBatch(), change: w => { w.rows[0].amountText = "999,99"; } },
    "Dauerauftrag": { start: w => w.startStandingOrder(), change: w => { w.standingDraft = { ...w.standingDraft, amountText: "999,99" }; } },
    "Lastschrift": { start: w => w.submitCollection(new Date(0), false, ""), change: w => { w.cents = 99999; } }
};
const message = w => w.transferError + w.error;

for (const [name, d] of Object.entries(dialogs)) {
    test(`${name}: a second click during the check starts nothing`, () => {
        const w = world();
        d.start(w);
        assert.equal(w.transferBusy, true, "locked from the first click on");
        d.start(w);
        w.answer();
        assert.equal(w.sent.length, 1);
        assert.equal(amount(w.begun[0].request), 1234);
        assert.equal(w.transferBusy, true, "the running order keeps it locked");
        d.start(w);
        w.answer();
        assert.equal(w.sent.length, 1, "nor while the order runs");
    });

    test(`${name}: changed values are not sent`, () => {
        const w = world();
        d.start(w);
        d.change(w);
        w.answer();
        assert.equal(w.begun.length, 0);
        assert.equal(w.transferBusy, false);
        assert.match(message(w), /nichts gesendet/);
        d.start(w);
        w.answer();
        assert.equal(amount(w.begun[0].request), 99999, "a new approval sends the new values");
    });

    test(`${name}: „Zurück“ ends the click, a later one is its own`, () => {
        const w = world();
        for (const f of ["transferDraft", "batchDraft", "standingDraft"]) w[f].pin = "1234";
        d.start(w);
        const click = w.waitingOrder;
        assert.equal(w.cancelOrderStart(), true);
        assert.deepEqual([w.transferDraft.pin, w.batchDraft.pin, w.standingDraft.pin], ["", "", ""], "the PIN typed for it goes too");
        w.transferDraft.pin = "1234";
        assert.equal(w.cancelOrderStart(), false, "nothing waits any more");
        assert.equal(w.transferDraft.pin, "1234", "without a waiting click the PIN stays");
        w.transferDraft.pin = "";
        assert.equal(w.transferBusy, false);
        assert.deepEqual([click.approved, click.action], [null, null], "order and PIN are dropped at once");
        d.start(w);
        w.checks.shift()();
        assert.equal(w.begun.length, 0, "the check of the cancelled click");
        w.answer();
        assert.equal(w.sent.length, 1);
    });

    test(`${name}: a blocked bank sends nothing and unlocks`, () => {
        const w = world();
        d.start(w);
        w.gate = { message: "gesperrt" };
        w.answer();
        assert.equal(w.begun.length, 0);
        assert.equal(w.transferBusy, false);
        assert.equal(message(w), "gesperrt");
    });
}

test("no order goes out while an earlier one is still being cancelled, or may have gone out", () => {
    for (const [name, d] of Object.entries(dialogs)) for (const outcome of ["Cancelled", { CancellationFailed: { reason: "ausgeführt" } }]) {
        const w = world();
        w.cancelTransferSession(1, null);
        d.start(w);
        w.answer();
        assert.equal(w.begun.length, 0, name);
        assert.equal(w.transferBusy, false);
        assert.match(message(w), /wird noch beendet/, name);
        w.cancels.shift()({ outcome });
        assert.equal(w.transferCancelsPending, 0);
        d.start(w);
        w.answer();
        assert.equal(w.sent.length, outcome === "Cancelled" ? 1 : 0, name);
        if (outcome === "Cancelled") continue;
        assert.match(message(w), /nicht gesendet/, name);
        w.transferCancelNotice = null;   // read
        d.start(w);
        w.answer();
        assert.equal(w.sent.length, 1);
    }
});

test("a cancellation confirmed in another vault opens no form there", () => {
    for (const switched of [false, true]) {
        const w = world();
        w.showTransferSheet = false;
        w.cancelTransferSession(1, "abgebrochen");
        if (switched) w.vaultGeneration++;
        w.cancels.shift()({ outcome: "Cancelled" });
        assert.equal(w.showTransferSheet, !switched);
        assert.equal(w.transferCancelsPending, 0);
    }
});

test("two different orders do not start side by side", () => {
    const w = world();
    w.startTransfer();
    w.startBatch();
    w.answer();
    assert.deepEqual(w.begun.map(b => b.method), ["begin_transfer"]);
});

test("closing a sheet, a lock and another vault end the click", () => {
    for (const flag of ["showTransferSheet", "Payments.showBatchSheet", "Payments.showStandingSheet"])
        assert.match(model, new RegExp(`if \\(!(model\\.)?${flag.replace(".", "\\.")}\\) \\{ model\\.cancelOrderStart\\(\\)`));
    assert.match(debits, /onShowCollectionSheetChanged: if \(!showCollectionSheet\) AppModel\.cancelOrderStart\(\)/);
    for (const s of ["vaultSwitched()", "endTransferForLock()"])
        assert.match(fn(model, s), /cancelOrderStart\(\)/);
});

test("„Zurück“, Esc and a withdrawn confirmation reach the waiting click in every dialog", () => {
    const sheets = Object.fromEntries(["TransferSheet", "BatchTransferSheet", "StandingOrderSheet", "CollectionSheet"].map(f => [f, read(f + ".qml")]));
    assert.match(fn(sheets.TransferSheet, "goBack()"), /AppModel\.cancelOrderStart\(\)/);
    assert.match(sheets.TransferSheet, /text: qsTr\("Zurück"\); onClicked: sheet\.goBack\(\)/);
    assert.match(sheets.TransferSheet, /sequence: "Escape"\n\s*enabled: [^\n]*!AppModel\.orderRunning[^\n]*\n\s*onActivated: sheet\.goBack\(\)/);
    for (const f of ["BatchTransferSheet", "StandingOrderSheet"])
        assert.ok(sheets[f].includes('text: qsTr("Zurück"); onClicked: { AppModel.cancelOrderStart(); '), f);
    // no „Zurück“ here: the confirmation can be taken back
    assert.match(sheets.CollectionSheet, /onB2bConfirmedChanged: AppModel\.cancelOrderStart\(\)/);
    // Esc closes the other dialogs while a click waits (closing ends it, see above), never a running order
    for (const f in sheets) {
        const policy = sheets[f].match(/\n    closePolicy: (.+)/)[1];
        const closes = state => vm.runInNewContext(policy, { AppModel: { orderRunning: false }, Popup: { NoAutoClose: false, CloseOnEscape: true }, suggestions: [], showsReview: false, ...state });
        assert.equal(closes({}), true, f);
        assert.equal(closes({ AppModel: { orderRunning: true } }), false, f + ": running order");
        if (f === "TransferSheet" || f === "StandingOrderSheet") assert.equal(closes({ suggestions: ["Anna"] }), false, f + ": Esc closes the suggestions first");
        if (f === "TransferSheet") assert.equal(closes({ showsReview: true }), false, f + ": Esc goes back to the form");
        assert.match(sheets[f], /onAboutToHide: AppModel\.cancelOrderStart\(\)/, f);
    }
});

test("the notice shows as long as a click waits, whatever an earlier check answers", () => {
    assert.match(model, /property bool orderStartWaiting: waitingOrder !== null\n/);
    assert.match(model, /property bool orderRunning: transferBusy && waitingOrder === null\n/);
});
