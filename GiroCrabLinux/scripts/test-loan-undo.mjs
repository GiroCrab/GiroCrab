import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Undo of „Darlehen ändern“ and „Darlehen anlegen“ overwrites nothing newer (#4482, LoanCreationUndoTests.swift):
// the functions of AppModel.qml with the real UndoManager.qml and a core that compares like loans.rs.
const read = f => readFileSync(new URL(`../qml/${f}`, import.meta.url), "utf8");
const model = read("AppModel.qml"), undo = read("UndoManager.qml");
function fn(source, name) {
    const start = source.indexOf(`    function ${name}(`);
    assert.ok(start >= 0, name);
    const line = source.indexOf("\n", start);
    return source[line - 1] === "}" ? source.slice(start, line) : source.slice(start, source.indexOf("\n    }", start) + 6);
}
function world() {
    const um = { undoStack: [], redoStack: [], phase: 0, busy: false, branch: 0 };
    um.um = um;
    const w = { loans: {}, next: 1, errorTitle: "", errorMessage: "", sidebarSelection: "all", failing: false,
        qsTr: t => t, UndoManager: um, reloadAccounts() {}, reloadLoansNow() {}, reloadBookings() {}, reloadHistory() {},
        manualLoan: id => w.loans[id] ? { setup: { name: w.loans[id] } } : null,
        run(f) { try { return f(); } catch (e) { w.errorMessage = e.message; return undefined; } },
        coreOrNull: (m, a) => { try { return w.core(m, a); } catch { return null; } },
        core(method, a) {
            if (w.failing) throw new Error("Tresor voll");
            const now = w.loans[a.account_id];
            switch (method) {
            case "create_manual_loan": w.loans[w.next] = a.setup.name; return w.next++;
            case "update_manual_loan": w.loans[a.account_id] = a.setup.name; return null;
            case "loan_state": return now;
            case "undo_loan_change": if (now !== a.after.name) return false; w.loans[a.account_id] = a.before.name; return true;
            case "delete_unchanged_loan": if (now !== a.state) return false; delete w.loans[a.account_id]; return true;
            }
            throw new Error(method);
        } };
    um.AppModel = w;
    vm.createContext(um); vm.createContext(w);
    vm.runInContext(["register", "undo", "redo", "perform"].map(n => fn(undo, n)).join("\n"), um);
    vm.runInContext(["saveLoan", "undoLoanChange", "removeCreatedLoan"].map(n => fn(model, n)).join("\n"), w);
    return { w, um };
}

test("a change is undone and redone while nothing newer is stored", () => {
    const { w, um } = world();
    const id = w.saveLoan({ name: "Alt" }, null);
    w.saveLoan({ name: "Neu" }, id);
    for (let i = 0; i < 2; i++) {
        um.undo();
        assert.equal(w.loans[id], "Alt");
        um.redo();
        assert.equal(w.loans[id], "Neu");
    }
    assert.equal(w.errorMessage, "");
});

test("a newer value stays, and the app says so", () => {
    for (const redo of [false, true]) {
        const { w, um } = world();
        const id = w.saveLoan({ name: "Alt" }, null);
        w.saveLoan({ name: "Neu" }, id);
        if (redo) um.undo();
        w.loans[id] = "Vom anderen Gerät";
        if (redo) um.redo(); else um.undo();
        assert.equal(w.loans[id], "Vom anderen Gerät");
        assert.equal(w.errorTitle, "Änderung nicht übernommen");
        assert.equal(redo ? um.redoStack.length : um.undoStack.length, redo ? 0 : 1, "only the step of the creation is left");
    }
});

test("a new loan is removed and created again, but not once it was changed", () => {
    const { w, um } = world();
    const id = w.saveLoan({ name: "Kredit" }, null);
    w.sidebarSelection = "account:" + id;
    um.undo();
    assert.deepEqual(w.loans, {});
    assert.equal(w.sidebarSelection, "all");
    um.redo();
    const again = Number(Object.keys(w.loans)[0]);
    assert.equal(w.sidebarSelection, "account:" + again);
    w.loans[again] = "Geändert";
    um.undo();
    assert.equal(w.loans[again], "Geändert");
    assert.equal(w.errorTitle, "Darlehen nicht gelöscht");
    assert.equal(um.redoStack.length, 0);
});

test("a failed undo registers nothing and shows the error", () => {
    const { w, um } = world();
    const id = w.saveLoan({ name: "Alt" }, null);
    w.saveLoan({ name: "Neu" }, id);
    w.failing = true;
    um.undo();
    assert.equal(w.loans[id], "Neu");
    assert.equal(w.errorMessage, "Tresor voll");
    assert.equal(um.redoStack.length, 0);
});
