// Loan links of split parts in the Linux app (#2345): assigning updates the listed row at once
// (the inspector's booking is read again by `run()`, #2710) and can be undone. Saving a split without
// some of its parts asks when links or tags would go with them (#4049).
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

const store = bodyAfter("function store(inputs)", sheet);
const NONE = { refunds: false, loans: false, tags: false };
/// The sheet asked to save `inputs`; `lost` is what the core reads for them (null: it can't be read).
function ask(inputs, lost) {
    const saved = [], asked = [];
    const s = {
        booking: booking(), splitState: "read", loadGeneration: 1, confirmRemoval: null, error: "", closed: false,
        close() { s.closed = true }, inputs, parts: [{ uuid: "a", amount: "8,00", note: "Rest" }],   // the rows of the sheet
        AppModel: {
            splitLosses: (parts, b) => { asked.push([parts, b.id]); return lost },
            saveSplits: (parts, b, state) => { saved.push([parts, b.id, state]); return "" },
        },
        qsTr: t => ({ toString: () => t, arg: x => t.replace("%1", x) }),
    };
    vm.createContext(s);
    vm.runInContext(`function store(inputs) {${store}}
        function removalMessage(request) {${bodyAfter("function removalMessage(request)", sheet)}}
        function storeAsking(inputs) {${bodyAfter("function storeAsking(inputs)", sheet)}}
        storeAsking(inputs)`, s);
    return { s, saved, asked };
}
const left = [{ uuid: "a", category_id: null, amount_cents: "-800", note: "" }, { uuid: null, category_id: null, amount_cents: "0", note: "" }];

test("both ways to remove parts ask about what is stored, not about the copy the sheet opened with", () => {
    assert.match(sheet, /text: qsTr\("Aufteilung aufheben"\)\n[^\n]*\n\s*onClicked: sheet\.storeAsking\(\[\]\)/);
    assert.match(bodyAfter("function save()", sheet), /storeAsking\(inputs\)/);
    const { asked } = ask(left, NONE);
    assert.deepEqual(asked, [[left, 7]]);
});

test("nothing is saved before the question about lost links and tags is answered (#4049)", () => {
    for (const kind of ["refunds", "loans", "tags"]) {
        for (const inputs of [left, []]) {
            const { s, saved } = ask(inputs, { ...NONE, [kind]: true });
            assert.equal(s.confirmRemoval.inputs, inputs, kind);
            assert.equal(saved.length, 0, kind);
            assert.equal(s.closed, false, kind);
        }
    }
});

/// Answers the open question with the dialog's own handlers, in ConfirmDialog's order: it closes, then confirms.
function answer(s, confirm) {
    const dialog = sheet.slice(sheet.indexOf("readonly property var request: sheet.confirmRemoval"));
    const handler = (name, line) => dialog.match(line)?.[1] ?? bodyAfter(`${name}: {`, dialog);
    s.sheet = s;
    s.request = s.confirmRemoval;
    vm.runInContext(`var current = null; ${handler("onAboutToShow", /onAboutToShow: ([^{\n]+)\n/)};
        ${handler("onClosed", /onClosed: ([^{\n]+)\n/)}`, s);
    if (confirm) vm.runInContext(`(function () {${handler("onConfirmed", /onConfirmed: ([^{\n]+)\n/)}})()`, s);
}

test("only „Teile entfernen“ or „Aufteilung aufheben“ saves, once and what was asked about (#4049)", () => {
    for (const inputs of [left, []]) {
        const before = structuredClone(inputs);
        const question = () => ask(inputs, { ...NONE, tags: true });

        const cancelled = question();
        const rows = structuredClone(cancelled.s.parts);
        answer(cancelled.s, false);
        assert.equal(cancelled.saved.length, 0);
        assert.equal(cancelled.s.closed, false);
        assert.equal(cancelled.s.confirmRemoval, null);
        assert.deepEqual(cancelled.s.parts, rows, "the rows stay as edited");
        assert.deepEqual(inputs, before);

        const confirmed = question();
        confirmed.s.canWrite = true;
        answer(confirmed.s, true);
        assert.deepEqual(confirmed.saved, [[before, 7, "read"]]);
        assert.equal(confirmed.s.closed, true);

        // the booking went or its split changed while the question was open
        const outdated = question();
        outdated.s.canWrite = false;
        answer(outdated.s, true);
        assert.equal(outdated.saved.length, 0);
        assert.equal(outdated.s.closed, false);
    }
});

test("without losses the split is saved at once", () => {
    for (const inputs of [left, []]) {
        const { s, saved } = ask(inputs, NONE);
        assert.equal(s.confirmRemoval, null);
        assert.deepEqual(saved, [[inputs, 7, "read"]]);
        assert.equal(s.closed, true);
    }
});

test("nothing is saved when it can't be read what would be lost", () => {
    const { s, saved } = ask([], null);
    assert.equal(String(s.error), "Die bestehende Aufteilung konnte nicht geladen werden.");
    assert.equal(s.confirmRemoval, null);
    assert.equal(saved.length, 0);
});

test("the question names what is lost", () => {
    const message = (inputs, lost) => {
        const { s } = ask(inputs, { ...NONE, ...lost });
        return String(vm.runInContext("removalMessage(confirmRemoval)", s));
    };
    assert.equal(message(left, { tags: true }), "Mit den entfernten Teilen gehen auch verloren: Tags.");
    assert.equal(message(left, { refunds: true, loans: true, tags: true }),
        "Mit den entfernten Teilen gehen auch verloren: Erstattungszuordnungen, Darlehenszuordnungen und Tags.");
    assert.equal(message([], { refunds: true, loans: true }), "Damit gehen auch verloren: Erstattungszuordnungen und Darlehenszuordnungen.");
    assert.match(message([], { loans: true }), /^Mindestens ein Teil dieser Buchung ist einem Darlehen zugeordnet\./);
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
