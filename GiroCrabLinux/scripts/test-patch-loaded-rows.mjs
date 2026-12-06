// patchLoadedRows in the Linux app (#2643): an edit shows at once on the loaded rows and on the
// sticky inspector copy, before the reload; the objects it was given stay unchanged.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const model = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
const tagsModel = readFileSync(new URL("../qml/TagsModel.qml", import.meta.url), "utf8");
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
const MODEL_FUNCTIONS = [
    "patchLoadedRows(ids, change)", "categoryByID(id)", "setChecked(on, b)", "setCheckedIds(ids, checked)",
    "markAllChecked(accountIDs, quietWhenEmpty)", "updateNote(b, note)", "updateText(b, counterparty, purpose)",
    "setCategoryFor(list, categoryID, replaceSplits, categoryName, skippedZero)",
];

const booking = (id, extra) => Object.assign({
    id, checked: false, note: "", counterparty: "Laden", purpose: "Einkauf", split_count: 0, tags: [],
    category_id: null, category_name: "", category_path: "", category_color_hex: "", category_symbol: "",
    category_source: "None",
}, extra);
const same = (a, b) => assert.equal(JSON.stringify(a), JSON.stringify(b));

/// AppModel with the given rows and sticky booking; the core calls are recorded.
function context(rows, sticky) {
    const s = {
        bookings: rows, stickyBooking: sticky, rebuilt: 0, calls: [], reloadSaw: [],
        isUnlocked: true, demoActive: false, statusFilter: "all", sidebarSelection: "all",
        selectedBookingID: null, selectedBooking: null, showRuleEditor: false, scope: "All",
        toast: "", errorMessage: "",
        categories: [{ id: 5, name: "Lebensmittel", path: "Essen › Lebensmittel", color_hex: "#3a7", sf_symbol: "cart" }],
        qsTr: t => ({ arg: x => t.replace("%1", x) }),
        // like AppModel.run: a core error is shown and yields undefined
        run(fn) { try { return fn() } catch (e) { s.errorMessage = e.message; return undefined } },
        core(name, args) { if (s.failCore) throw new Error("refused"); s.calls.push([name, args]) },
        coreAsync(name, args, done) { s.calls.push([name, args]); done(s.asyncResult) },
        UndoManager: { register(name, fn) { s.undo = fn } },
        rebuildStream() { s.rebuilt++ },
        reloadBookings() { s.reloadSaw.push(JSON.parse(JSON.stringify(s.stickyBooking))) },
        reloadAccounts() {}, reloadCategories() {}, reloadPlanning() {}, reloadLoans() {},
        freshBooking: b => b,
    };
    vm.createContext(s);
    for (const sig of MODEL_FUNCTIONS) vm.runInContext(`function ${sig} {${bodyAfter(`function ${sig}`, model)}}`, s);
    return s;
}

test("the listed row and the sticky copy show the change; other rows and the given objects stay", () => {
    const a = booking(1), b = booking(2), sticky = booking(1);
    const s = context([a, b], sticky);
    s.patchLoadedRows([1], c => { c.note = "neu" });
    assert.equal(s.bookings[0].note, "neu");
    assert.equal(s.stickyBooking.note, "neu");
    assert.equal(s.bookings[1], b, "a row the change does not name is the same object");
    assert.equal(a.note, "", "the listed object is not mutated");
    assert.equal(sticky.note, "", "the sticky object is not mutated");
    assert.equal(s.rebuilt, 1);
});

test("a booking only in the sticky copy changes there and leaves the list alone", () => {
    const rows = [booking(2)];
    const s = context(rows, booking(1));
    s.patchLoadedRows([1], c => { c.checked = true });
    assert.equal(s.stickyBooking.checked, true);
    assert.equal(s.bookings, rows);
    assert.equal(s.rebuilt, 0);
});

test("ids neither listed nor sticky change nothing", () => {
    const rows = [booking(2)], sticky = booking(3);
    const s = context(rows, sticky);
    s.patchLoadedRows([1], c => { c.note = "neu" });
    assert.equal(s.bookings, rows);
    assert.equal(s.stickyBooking, sticky);
    assert.equal(s.rebuilt, 0);
});

// Each edit: the sticky inspector copy (a booking that left the list) shows the new value
// before the reload; the caller's booking stays as it was.
const edits = [
    ["setChecked", "setChecked(true, b)", c => c.checked === true],
    ["setCheckedIds", "setCheckedIds([7], true)", c => c.checked === true],
    ["markAllChecked", "asyncResult = [7]; markAllChecked([1], false)", c => c.checked === true],
    ["updateNote", 'updateNote(b, "Notiz")', c => c.note === "Notiz"],
    ["updateText", 'updateText(b, "Bäckerei", "Brötchen")', c => c.counterparty === "Bäckerei" && c.purpose === "Brötchen"],
    ["setCategoryFor", "setCategoryFor([b], 5)", c => c.category_id === 5 && c.category_name === "Lebensmittel"
        && c.category_path === "Essen › Lebensmittel" && c.category_color_hex === "#3a7"
        && c.category_symbol === "cart" && c.category_source === "Manual"],
];
for (const [name, call, shows] of edits) {
    test(`${name} updates the sticky copy before the reload`, () => {
        const b = booking(7);
        const s = context([], booking(7));
        s.b = b;
        vm.runInContext(call, s);
        assert.ok(shows(s.stickyBooking), JSON.stringify(s.stickyBooking));
        assert.ok(s.reloadSaw.length && shows(s.reloadSaw[0]), "the reload already sees the new value");
        same(b, booking(7));
    });
}

test("a refused edit shows nothing new", () => {
    for (const call of ["setChecked(true, b)", 'updateNote(b, "Notiz")', 'updateText(b, "X", "Y")', "setCategoryFor([b], 5)"]) {
        const s = context([booking(7)], booking(7));
        s.b = booking(7);
        s.failCore = true;
        vm.runInContext(call, s);
        assert.equal(s.errorMessage, "refused", call);
        same(s.stickyBooking, booking(7));
        same(s.bookings, [booking(7)]);
    }
});

test("removing the category shows the booking as uncategorized", () => {
    const shown = booking(7, { category_id: 5, category_name: "Lebensmittel", category_path: "Essen › Lebensmittel",
                               category_color_hex: "#3a7", category_symbol: "cart", category_source: "Manual" });
    const s = context([shown], shown);
    s.setCategoryFor([shown], null);
    for (const c of [s.bookings[0], s.stickyBooking]) same(c, booking(7));
});

test("a category not loaded yet (created this moment) leaves the rows to the reload", () => {
    const shown = () => booking(7, { category_id: 5, category_name: "Lebensmittel", category_source: "Manual" });
    const s = context([shown()], shown());
    s.setCategoryFor([shown()], 99, false, "Neu angelegt");
    same(s.calls, [["set_transaction_category", { transaction_id: 7, category_id: 99 }]]);
    same(s.bookings, [shown()]);
    same(s.stickyBooking, shown());
});

test("checking the selected booking in „Neue Umsätze“ keeps its row through the rebuild", () => {
    const s = context([booking(6), booking(7)], null);
    Object.assign(s, { sidebarSelection: "newBookings", selectedBookingID: 7, lingeringBookingID: null, b: booking(7) });
    const lingering = [];
    s.rebuildStream = () => lingering.push(s.lingeringBookingID);
    vm.runInContext("setChecked(true, b)", s);
    same(lingering, [7]);
    assert.equal(s.stickyBooking.checked, true);
    assert.equal(s.bookings[1].checked, true);
});

test("a split booking replaced by a category waits for the reload", () => {
    const split = booking(7, { split_count: 2, amount_cents: -800 }), plain = booking(8);
    const s = context([split, plain], null);
    s.setCategoryFor([split, plain], 5, true);
    same(s.calls.map(c => c[0]), ["replace_split_with_category", "set_transaction_category"]);
    assert.equal(s.bookings[0], split, "the split booking's row is left to the reload");
    assert.equal(s.bookings[1].category_id, 5);
});

test("adding a tag updates the listed row and the sticky copy through patchLoadedRows", () => {
    const s = context([booking(7)], booking(7));
    s.AppModel = s;
    s.tags = [{ id: 1, name: "Urlaub", color_hex: "#f80" }, { id: 2, name: "Arbeit", color_hex: "#08f" }];
    for (const sig of ["showTag(tagID, ids, adding)", "rank(t)"])
        vm.runInContext(`function ${sig} {${bodyAfter(`function ${sig}`, tagsModel)}}`, s);
    s.showTag(2, [7], true);
    s.showTag(1, [7], true);
    for (const c of [s.bookings[0], s.stickyBooking]) same(c.tags.map(t => t.id), [1, 2]);
    s.showTag(2, [7], false);
    for (const c of [s.bookings[0], s.stickyBooking]) same(c.tags.map(t => t.name), ["Urlaub"]);
});
