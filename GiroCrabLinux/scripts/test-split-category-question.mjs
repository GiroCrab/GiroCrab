// A category for a split booking (#1662, #4049): the question names what goes with the split, the
// answer hands the core back what was asked about, and a refusal changes nothing and is shown.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const model = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
const dialogs = readFileSync(new URL("../qml/CategoryDialogs.qml", import.meta.url), "utf8");
const dialog = dialogs.slice(dialogs.indexOf("id: unsplit"));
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
const between = (from, to) => {
    const start = dialog.indexOf(from);
    assert.ok(start >= 0 && dialog.indexOf(to, start) > start, from);
    return dialog.slice(start + from.length, dialog.indexOf(to, start));
};
/// Qt's `"%1 …".arg(x)`: each call fills the lowest place left.
const template = t => Object.assign(new String(t), {
    arg: x => template(String(t).replaceAll("%" + Math.min(...String(t).match(/%\d/g).map(p => +p[1])), () => String(x))),
});

const REFUSAL = "Die Aufteilung wurde inzwischen geändert.";
/// The vault: `splits` maps a booking to the state of its split.
function app(splits, lost = {}) {
    const s = {
        splits, written: [], reloads: [], errorMessage: "", splitCategoryRequest: null, showRuleEditor: false, scope: "",
        qsTr: t => t,
        categoryByID: id => ({ id, name: "Haushalt" }),
        run(fn) { try { return fn() } catch (e) { s.errorMessage = e.message; return undefined } },
        core(name, args) {
            if (name === "category_replacement") {
                if (s.unreadable) throw new Error("unreadable");
                const targets = args.transaction_ids.map(id => ({ transaction_id: id, split_state: s.splits[id] || "" }));
                return { targets, split_count: targets.filter(t => t.split_state).length, notes: false, refunds: false, loans: false, ...lost };
            }
            if (name === "replace_splits_with_category") {
                if (args.targets.some(t => (s.splits[t.transaction_id] || "") !== t.split_state)) throw new Error(REFUSAL);
                for (const t of args.targets) { delete s.splits[t.transaction_id]; s.written.push([t.transaction_id, args.category_id]) }
                return null;
            }
            assert.equal(name, "set_transaction_category");
            s.written.push([args.transaction_id, args.category_id]);
            return null;
        },
    };
    for (const what of ["Accounts", "Categories", "Bookings", "Planning", "Loans", "Rules", "Dashboard"])
        s["reload" + what] = () => s.reloads.push(what);
    vm.createContext(s);
    const signature = "function setCategoryFor(list, categoryID, replacement, categoryName, skippedZero)";
    vm.runInContext(`${signature} {${bodyAfter(signature, model)}}`, s);
    s.AppModel = s;
    return s;
}
const row = (id, split_count = 0, amount_cents = -500) => ({ id, split_count, amount_cents });
/// The user's „Aufteilung entfernen“; ConfirmDialog closes first, which clears the request.
function confirm(s) {
    s.current = s.splitCategoryRequest;
    s.splitCategoryRequest = null;
    vm.runInContext(between("onConfirmed:", "\n"), s);
}
function question(s) {
    const c = { current: s.splitCategoryRequest, categoryName: "Haushalt", qsTr: template };
    vm.createContext(c);
    c.alsoLost = String(vm.runInContext(`(() => {${bodyAfter("readonly property string alsoLost:", dialog)}})()`, c));
    return String(vm.runInContext(between("message:", "actionTitle:"), c));
}

test("bookings without a split get the category without a question", () => {
    const s = app({});
    s.setCategoryFor([row(1), row(2)], 5);
    assert.equal(s.splitCategoryRequest, null);
    assert.deepEqual(s.written, [[1, 5], [2, 5]]);
    assert.ok(!s.reloads.includes("Loans"));
});

test("a split the list does not show yet is asked about, too", () => {
    const s = app({ 2: "a" });
    s.setCategoryFor([row(1), row(2)], 5);
    assert.deepEqual(s.written, []);
    assert.match(question(s), /^1 von 2 Buchungen sind aufgeteilt/);
    confirm(s);
    assert.deepEqual(s.written, [[1, 5], [2, 5]]);
    assert.ok(s.reloads.includes("Loans"));
});

test("the question names what goes with the split", () => {
    const ask = lost => {
        const s = app({ 1: "a" }, lost);
        s.setCategoryFor([row(1, 2)], 5);
        return question(s);
    };
    const plain = "Die Buchung ist aufgeteilt, ihre Teile haben eigene Kategorien. Mit der Kategorie „Haushalt“ wird die Aufteilung entfernt.";
    assert.equal(ask({}), plain);
    assert.equal(ask({ loans: true }), plain + "\n\nDamit gehen auch verloren: Darlehenszuordnungen.");
    assert.equal(ask({ notes: true, refunds: true, loans: true }),
                 plain + "\n\nDamit gehen auch verloren: Notizen, Erstattungszuordnungen und Darlehenszuordnungen.");
});

test("a split changed after the question stays, no booking changes and the core's message is shown", () => {
    const s = app({ 1: "a" });
    s.setCategoryFor([row(1, 2), row(2)], 5);
    s.splits[1] = "b";
    confirm(s);
    assert.deepEqual(s.written, []);
    assert.equal(s.splits[1], "b");
    assert.equal(s.errorMessage, REFUSAL);
    assert.ok(s.reloads.includes("Bookings") && s.reloads.includes("Loans"), "the list shows the changed split");
});

test("nothing is written when the splits can't be read", () => {
    const s = app({ 1: "a" });
    s.unreadable = true;
    s.setCategoryFor([row(1, 2)], 5);
    assert.equal(s.splitCategoryRequest, null);
    assert.deepEqual(s.written, []);
    assert.equal(s.errorMessage, "unreadable");
});

test("a split booking of 0 € is left out and said after the answer", () => {
    const s = app({ 1: "a", 3: "c" });
    s.setCategoryFor([row(1, 2), row(3, 2, 0)], 5);
    assert.equal(s.errorMessage, "", "no second dialog next to the question");
    confirm(s);
    assert.deepEqual(s.written, [[1, 5]]);
    assert.match(s.errorMessage, /^Eine Buchung über 0 €/);
});

test("„Ohne Kategorie“ asks nothing and removes no split", () => {
    const s = app({ 1: "a" });
    s.setCategoryFor([row(1, 2)], null);
    assert.equal(s.splitCategoryRequest, null);
    assert.deepEqual(s.written, [[1, null]]);
    assert.equal(s.splits[1], "a");
});
