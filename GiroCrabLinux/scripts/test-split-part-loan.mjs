// Loan links of split parts in the Linux app (#2345): assigning updates the listed row at once
// (the inspector's booking is read again by `run()`, #2710) and can be undone, and removing a split checks the stored links, not the copy the sheet
// opened with.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const model = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
const sheet = readFileSync(new URL("../qml/SplitSheet.qml", import.meta.url), "utf8");
function bodyAfter(marker, text) {
    assert.ok(text.includes(marker), marker);
    const start = text.indexOf("{", text.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < text.length; end++) {
        if (text[end] === "{") depth++;
        if (text[end] === "}") depth--;
    }
    assert.equal(depth, 0);
    return text.slice(start + 1, end - 1);
}

const booking = () => ({ id: 7, merchant: { name: "Bank" }, counterparty: "", parts: [
    { uuid: "a", amount_cents: -500, loan_account_id: null, loan_account_name: "" },
    { uuid: "b", amount_cents: -300, loan_account_id: null, loan_account_name: "" },
] });

function assignContext(listed) {
    const b = booking();
    const s = {
        bookings: listed ? [b] : [], toast: "", calls: [], inRun: false,
        qsTr: t => ({ arg(x) { return qsTrArg(t, x) } }),
        // like AppModel.run: a core error is shown and yields undefined; a write inside it
        // reads the held bookings (the inspector's) again
        run(fn) {
            s.inRun = true
            try { return fn() } catch (e) { s.shownError = e.message; return undefined } finally { s.inRun = false }
        },
        core(name, args) { if (s.failCore) throw new Error("refused"); s.calls.push([name, args, s.inRun]) },
        UndoManager: { register(name, fn) { s.undo = fn } },
        manualLoan: id => id === 3 ? { setup: { name: "Haus" } } : null,
        rebuildStream() { s.rebuilt = true },
        reloadAccounts() {}, reloadLoansNow() {}, reloadBookings() { s.reloadSaw = s.bookings[0] },
    };
    function qsTrArg(t, x) { const r = t.replace("%1", x); return { arg: y => r.replace("%2", y) } }
    vm.createContext(s);
    vm.runInContext(`function assignPartLoan(loanId, part, b) {${bodyAfter("function assignPartLoan(loanId, part, b)", model)}}`, s);
    return { s, b };
}

for (const listed of [true, false]) {
    test(`assigning a part's loan writes through run()${listed ? " and updates the listed row before the reload" : ""}`, () => {
        const { s, b } = assignContext(listed);
        vm.runInContext("assignPartLoan(3, b.parts[1], b)", Object.assign(s, { b }));
        assert.equal(JSON.stringify(s.calls[0]), JSON.stringify(["set_split_part_loan", { transaction_id: 7, part_uuid: "b", loan_account_id: 3 }, true]));
        if (listed) {
            const row = s.bookings[0];
            assert.equal(row.parts[1].loan_account_id, 3);
            assert.equal(row.parts[1].loan_account_name, "Haus");
            assert.equal(row.parts[0].loan_account_id, null);
            assert.equal(s.reloadSaw.parts[1].loan_account_id, 3);
        } else {
            assert.equal(s.bookings.length, 0);
        }
        assert.equal(!!s.rebuilt, listed);
        assert.equal(b.parts[1].loan_account_id, null, "the caller's object is not mutated");
    });
}

test("unlinking a part clears the shown loan name too", () => {
    const { s, b } = assignContext(true);
    s.bookings[0].parts[0] = Object.assign({}, b.parts[0], { loan_account_id: 3, loan_account_name: "Haus" });
    vm.runInContext("assignPartLoan(null, bookings[0].parts[0], bookings[0])", s);
    assert.equal(s.bookings[0].parts[0].loan_account_id, null);
    assert.equal(s.bookings[0].parts[0].loan_account_name, "");
});

test("undo puts the part's previous loan back, in the core and in the listed row", () => {
    const { s, b } = assignContext(true);
    vm.runInContext("assignPartLoan(3, b.parts[1], b)", Object.assign(s, { b }));
    s.undo();
    assert.equal(JSON.stringify(s.calls[1]), JSON.stringify(["set_split_part_loan", { transaction_id: 7, part_uuid: "b", loan_account_id: null }, true]));
    assert.equal(s.bookings[0].parts[1].loan_account_id, null);
    assert.equal(s.bookings[0].parts[1].loan_account_name, "");
    s.undo();   // redo
    assert.equal(s.calls[2][1].loan_account_id, 3);
    assert.equal(s.bookings[0].parts[1].loan_account_id, 3);
});

test("a refused assignment changes nothing shown and registers no undo", () => {
    const { s, b } = assignContext(true);
    s.failCore = true;
    s.reloadSaw = "none";
    vm.runInContext("assignPartLoan(3, b.parts[1], b)", Object.assign(s, { b }));
    assert.equal(s.shownError, "refused");
    assert.equal(s.undo, undefined);
    assert.equal(s.reloadSaw, "none");
    assert.equal(s.toast, "");
    assert.equal(s.bookings[0].parts[1].loan_account_id, null);
});

test("the toast, which names the part and the loan, is covered in reports and privacy mode", () => {
    const main = readFileSync(new URL("../qml/Main.qml", import.meta.url), "utf8");
    assert.match(main, /Text \{ text: AppModel\.toast;[^\n]*Sensitive \{\} \}/);
});

const removeClick = bodyAfter('text: qsTr("Aufteilung aufheben")\n                palette.buttonText: Theme.negative\n                onClicked:', sheet);
const store = bodyAfter("function store(inputs)", sheet);
const hasPartLoanLinks = bodyAfter("function hasPartLoanLinks(b)", model);
function remove(stored) {
    const saved = [];
    const s = {
        sheet: { booking: booking(), splitState: "read", loadGeneration: 1, confirmRemoveSplit: false, error: "", closed: false, close() { this.closed = true } },
        AppModel: {
            freshBooking: () => stored,
            saveSplits: (parts, b, state) => { saved.push([parts, b.id, state]); return "" },
        },
    };
    vm.createContext(s);
    vm.runInContext(`AppModel.hasPartLoanLinks = function (b) {${hasPartLoanLinks}}`, s);
    vm.runInContext(`sheet.store = function (inputs) { with (this) {${store}} }`, s);
    vm.runInContext(removeClick, s);
    return { s, saved };
}

test("removing a split asks when the stored booking has a link the open copy lacks", () => {
    const stored = booking();
    stored.parts[1].loan_account_id = 3;
    const { s, saved } = remove(stored);
    assert.equal(s.sheet.confirmRemoveSplit, true);
    assert.equal(saved.length, 0);
});

test("removing a split asks when the stored booking can't be read", () => {
    const { s, saved } = remove(null);
    assert.equal(s.sheet.confirmRemoveSplit, true);
    assert.equal(saved.length, 0);
});

test("removing a split without stored links removes it at once", () => {
    const { s, saved } = remove(booking());
    assert.equal(s.sheet.confirmRemoveSplit, false);
    assert.equal(JSON.stringify(saved), '[[[],7,"read"]]');
    assert.equal(s.sheet.closed, true);
});

/// Saves over a split whose state in the vault is `stored` by now (null: it can't be read).
function storeOver(stored, refusal) {
    const s = {
        booking: booking(), splitState: "read", ready: true, loadGeneration: 1, outdated: false, error: "", closed: false,
        close() { s.closed = true },
        AppModel: {
            splitBookingID: 7,
            saveSplits: (parts, b, state) => { s.sent = state; return refusal },
            splitEditorData: (b, done) => done(stored === null ? null : { split_state: stored }),
        },
    };
    vm.createContext(s);
    vm.runInContext(`(function (inputs) {${store}})([])`, s);
    return s;
}

test("saving a split that another edit changed keeps the sheet open and offers to load it again", () => {
    const s = storeOver("changed", "refused");
    assert.equal(s.sent, "read");
    assert.equal(s.closed, false);
    assert.equal(s.error, "refused");
    assert.equal(s.outdated, true);
    // nothing can be saved over it until it was loaded again
    assert.match(sheet, /readonly property bool canWrite: [^\n]*&& !outdated/);
    assert.match(sheet, /visible: sheet\.outdated && !sheet\.gone/);
});

test("another error offers no reload, unless the stored split can't be read", () => {
    for (const stored of ["read", null]) {
        const s = storeOver(stored, "refused");
        assert.equal(s.outdated, stored === null);
        assert.equal(s.closed, false);
    }
});

test("a saved split closes the sheet", () => {
    const s = storeOver("changed", "");
    assert.equal(s.closed, true);
    assert.equal(s.outdated, false);
});
