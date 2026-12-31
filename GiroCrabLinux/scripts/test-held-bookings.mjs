// The Linux sheets hold the id of their booking and read the booking by id (#2710, #2722):
// a failed save shows its error in the sheet only, a closed or moved holder drops its read, and
// „Umsatz aufteilen“ reads the stored split again when the booking's amount changed meanwhile
// (also during a read), and „Individueller Turnus“ saves nothing for a missing booking.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const model = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
const sheet = readFileSync(new URL("../qml/SplitSheet.qml", import.meta.url), "utf8");
function bodyAfter(marker, text = model) {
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

function appModel() {
    const s = {
        errorMessage: "", calls: [], writes: 0, held: [], reads: 0, read: null,
        selectedBookingID: null, splitBookingID: null, customRecurringBookingID: null,
        console: { warn() {} },
        core(name, args) {
            s.calls.push([name, args]);
            if (name === "thread_write_count") return { count: s.writes, vault: 1 };
            if (s.fail) throw new Error("refused");
            s.writes++;   // the save wrote
            return null;
        },
        refreshHeldBookings() { s.reads++; s.read = vm.runInContext("heldBookingIDs()", s) },
        refundLinksRevision: 0,
        reloadBookings() { s.reloads++ }, reloadCategories() {}, reloadAccounts() {}, reloadPlanning() {}, reloadLoans() {},
    };
    vm.createContext(s);
    vm.runInContext(`function run(fn) {${bodyAfter("function run(fn)")}}
        function saveSplits(parts, booking, splitState) {${bodyAfter("function saveSplits(parts, booking, splitState)")}}
        function splitEditorData(booking, done) {${bodyAfter("function splitEditorData(booking, done)")}}
        function heldBookingIDs() {${bodyAfter("function heldBookingIDs()")}}
        function pruneHeldBookings() {${bodyAfter("function pruneHeldBookings()")}}`, s);
    s.reloads = 0;
    return s;
}

test("a refused split save names the error in the sheet only: no alert, no list reload", () => {
    const s = appModel();
    s.fail = true;
    assert.equal(vm.runInContext('saveSplits([], { id: 7 })', s), "refused");
    assert.equal(s.errorMessage, "", "the sheet shows the error");
    assert.equal(s.reloads, 0);
    assert.equal(s.reads, 0, "nothing was written");
});

test("a split save reads the held bookings again, reloads the list once and shows no error", () => {
    const s = appModel();
    s.splitBookingID = 7;   // the sheet that saves is open for this booking
    assert.equal(vm.runInContext('saveSplits([], { id: 7 })', s), "");
    assert.equal(s.errorMessage, "");
    assert.equal(s.read.join(), "7");
    assert.equal(s.reloads, 1);
});

test("the read of a booking nobody holds any more is dropped, also when another one took its place", () => {
    const s = appModel();
    Object.assign(s, { selectedBookingID: 1, splitBookingID: null, customRecurringBookingID: null,
        freshBookings: { 1: { id: 1 } }, goneBookingIDs: ({}) });
    // the split sheet closes and another one opens for a booking that is gone
    Object.assign(s, { selectedBookingID: null, splitBookingID: 2, customRecurringBookingID: null,
        freshBookings: { 1: { id: 1 }, 2: { id: 2 } }, goneBookingIDs: { 2: true } });
    vm.runInContext("pruneHeldBookings()", s);
    assert.deepEqual(Object.keys(s.freshBookings), ["2"]);
    assert.deepEqual(Object.keys(s.goneBookingIDs), ["2"]);
});

function splitSheet() {
    const s = {
        ready: false, error: "", hasSplits: false, storedPartsDiffer: false, ignoredShare: "", confirmRemoveSplit: false,
        parts: [], bookingCents: "", expense: true, nextUid: 0, focusUid: -1, reads: 0, gone: false,
        bookingChangedDuringRead: false, heldReads: 0, loadGeneration: 0, outdated: false,
        AppModel: {
            splitBookingID: 7, splitPresetPercent: null,
            splitEditorData(b, done) { s.reads++; s.lastRead = b.id; s.done = done },
            refreshHeldBookings() { s.heldReads++; if (s.deleted) s.gone = true },
        },
        qsTr: t => t,
        amountText: c => c,
        presetText: () => "",
    };
    vm.createContext(s);
    vm.runInContext(`function part(categoryID, amount, note, uuid) {${bodyAfter("function part(categoryID, amount, note, uuid)", sheet)}}
        function load() {${bodyAfter("function load()", sheet)}}
        function reload() {${bodyAfter("function reload()", sheet)}}
        function store(inputs) {${bodyAfter("function store(inputs)", sheet)}}
        function followBooking() {${bodyAfter("function followBooking()", sheet)}}`, s);
    s.data = { booking_cents: "-1000", parts: [], stored_parts_differ: false };
    return s;
}

test("opening „Umsatz aufteilen“ for a booking that is not known reads nothing and throws nothing", () => {
    const s = splitSheet();
    s.booking = null;
    vm.runInContext("load()", s);
    assert.equal(s.reads, 0);
    assert.equal(s.ready, false);
    assert.equal(s.parts.length, 0);
    // the sheet says why it is empty
    assert.match(sheet, /visible: sheet\.gone \|\| sheet\.booking === null; text: qsTr\("Die Buchung ist nicht mehr vorhanden\."\)/);
});

test("loading again after a refused save takes over the stored split and its state (#4049)", () => {
    const s = splitSheet();
    Object.assign(s, { booking: { id: 7, category_id: 4, amount_cents: -1000 }, outdated: true, error: "refused", splitState: "old" });
    vm.runInContext("load()", s);
    s.done({ booking_cents: "-1000", parts: [{ uuid: "a", category_id: 1, amount_cents: "-600", note: "" }, { uuid: "b", category_id: 2, amount_cents: "-400", note: "" }],
             stored_parts_differ: false, split_state: "new" });
    assert.equal(s.outdated, false);
    assert.equal(s.error, "");
    assert.equal(s.splitState, "new");
    assert.equal(s.parts.map(p => p.uuid).join(), "a,b");
});

test("a check after a refused save that answers after the sheet loaded again is dropped (#4049)", () => {
    const s = splitSheet();
    const data = state => ({ booking_cents: "-1000", parts: [], stored_parts_differ: false, split_state: state });
    s.booking = { id: 7, category_id: 4, amount_cents: -1000 };
    s.AppModel.saveSplits = () => "refused";
    vm.runInContext("load()", s);
    s.done(data("first"));
    vm.runInContext("store([])", s);
    const check = s.done;
    s.booking = { id: 7, category_id: 4, amount_cents: -1200 };
    vm.runInContext("followBooking()", s);
    s.done(data("third"));
    check(data("second"));
    assert.equal(s.outdated, false, "the sheet shows the current split");
});

test("an older check that answers late does not take back a conflict found meanwhile (#4049)", () => {
    const s = splitSheet();
    const data = state => ({ booking_cents: "-1000", parts: [], stored_parts_differ: false, split_state: state });
    s.booking = { id: 7, category_id: 4, amount_cents: -1000 };
    s.AppModel.saveSplits = () => "refused";
    vm.runInContext("load()", s);
    s.done(data("first"));
    vm.runInContext("store([])", s);
    const older = s.done;
    vm.runInContext("store([])", s);
    s.done(data("second"));
    assert.equal(s.outdated, true);
    older(data("first"));
    assert.equal(s.outdated, true, "only loading again clears it");
});

test("a split that cannot be read can be loaded again, with the booking as it is by then", () => {
    const s = splitSheet();
    s.booking = { id: 7, category_id: null, amount_cents: -1000 };
    vm.runInContext("load()", s);
    s.done(null);
    assert.equal(s.outdated, true);
    s.AppModel.refreshHeldBookings = () => { s.booking = { id: 7, category_id: 5, amount_cents: -1000 } };
    assert.match(sheet, /text: qsTr\("Aufteilung neu laden"\); onClicked: sheet\.reload\(\)/);
    vm.runInContext("reload()", s);
    s.done({ booking_cents: "-1000", parts: [], stored_parts_differ: false, split_state: "now" });
    assert.equal(s.outdated, false);
    assert.equal(s.ready, true);
    assert.equal(s.parts[0].categoryID, 5, "the category another program set meanwhile");
});

test("the split data of a booking that is not known is null, without a core call", () => {
    const s = appModel();
    s.got = "unset";
    vm.runInContext("splitEditorData(null, d => { got = d })", s);
    assert.equal(s.got, null);
    assert.equal(s.calls.length, 0);
});

test("a sync that changes the amount of the open booking loads the stored split again", () => {
    assert.match(sheet, /onBookingChanged: followBooking\(\)/);
    const s = splitSheet();
    s.booking = { id: 7, category_id: 4, amount_cents: -1000 };
    vm.runInContext("load()", s);
    s.done({ booking_cents: "-1000", parts: [], stored_parts_differ: false });
    assert.equal(s.ready, true);
    vm.runInContext('parts.push("typed")', s);
    // the list is published again: same amount, nothing to do
    s.booking = { id: 7, category_id: 4, amount_cents: -1000, category_name: "x" };
    vm.runInContext("followBooking()", s);
    assert.equal(s.reads, 1);
    assert.equal(s.parts[s.parts.length - 1], "typed");
    // the amount changed: the typed parts belonged to the old amount
    s.booking = { id: 7, category_id: 4, amount_cents: -1200 };
    vm.runInContext("followBooking()", s);
    assert.equal(s.reads, 2);
    assert.equal(s.lastRead, 7);
    assert.equal(s.ready, false, "nothing is saved before the read is there");
    assert.equal(s.parts.length, 0);
    s.done({ booking_cents: "-1200", parts: [], stored_parts_differ: false });
    assert.equal(s.bookingCents, "-1200");
    assert.equal(s.ready, true);
});

test("the answer of a read whose sheet closed is dropped", () => {
    const s = splitSheet();
    s.booking = { id: 7, category_id: 4, amount_cents: -1000 };
    vm.runInContext("load()", s);
    s.AppModel.splitBookingID = null;
    s.done({ booking_cents: "-1000", parts: [], stored_parts_differ: false });
    assert.equal(s.ready, false);
});

test("an amount that changes while the split is read loads it again once the read is there", () => {
    const s = splitSheet();
    s.booking = { id: 7, category_id: 4, amount_cents: -1000 };
    vm.runInContext("load()", s);
    // a held read publishes the new amount before the split read answers
    s.booking = { id: 7, category_id: 4, amount_cents: -1200 };
    vm.runInContext("followBooking()", s);
    assert.equal(s.reads, 1, "no second read while one runs");
    s.done({ booking_cents: "-1000", parts: [], stored_parts_differ: false });
    assert.equal(s.reads, 2, "the old amount's read is followed by a new one");
    assert.equal(s.ready, false);
    s.done({ booking_cents: "-1200", parts: [], stored_parts_differ: false });
    assert.equal(s.ready, true);
    assert.equal(s.reads, 2);
});

test("a held copy older than the split read does not read again and again", () => {
    const s = splitSheet();
    s.booking = { id: 7, category_id: 4, amount_cents: -1000 };
    vm.runInContext("load()", s);
    // the core has the newer amount already, the held copy not yet; nothing changed meanwhile
    s.done({ booking_cents: "-1200", parts: [], stored_parts_differ: false });
    assert.equal(s.ready, true);
    assert.equal(s.reads, 1);
});

test("a split that cannot be read because the booking was deleted says so, not a read error", () => {
    const s = splitSheet();
    s.booking = { id: 7, category_id: 4, amount_cents: -1000 };
    s.deleted = true;
    vm.runInContext("load()", s);
    s.done(null);
    assert.equal(s.heldReads, 1, "the held booking is read again");
    assert.equal(s.gone, true);
    assert.equal(s.error, "");
    assert.equal(s.ready, false, "nothing can be saved");
    // another read failure keeps its message
    const t = splitSheet();
    t.booking = { id: 7, category_id: 4, amount_cents: -1000 };
    vm.runInContext("load()", t);
    t.done(null);
    assert.equal(t.error, "Die bestehende Aufteilung konnte nicht geladen werden.");
    assert.equal(t.ready, false);
});

test("„Individueller Turnus“ saves nothing for a booking that is missing or gone, by Enter or the button", () => {
    const dates = readFileSync(new URL("../qml/CustomDatesSheet.qml", import.meta.url), "utf8");
    // Enter and the button both go through `save()`, which checks `canSave` itself
    assert.match(dates, /onAccepted: sheet\.save\(\)/);
    assert.match(dates, /enabled: sheet\.canSave; onClicked: sheet\.save\(\)/);
    assert.match(dates, /canSave: parsed\.valid\.length > 0 && parsed\.invalid\.length === 0 && booking !== null && !gone/);
    const s = { marked: [], closed: 0, parsed: { valid: ["03-15"], invalid: [] },
        AppModel: { markRecurring(b, kind, days) { s.marked.push([b.id, kind, days]) } },
        close() { s.closed++ } };
    vm.createContext(s);
    vm.runInContext(`function save() {${bodyAfter("function save()", dates)}}`, s);
    for (const [booking, gone] of [[null, false], [{ id: 7 }, true]]) {
        s.booking = booking; s.gone = gone; s.canSave = booking !== null && !gone;
        vm.runInContext("save()", s);
    }
    assert.deepEqual(s.marked, []);
    assert.equal(s.closed, 0);
    s.booking = { id: 7 }; s.gone = false; s.canSave = true;
    vm.runInContext("save()", s);
    assert.deepEqual(s.marked, [[7, "Custom", ["03-15"]]]);
    assert.equal(s.closed, 1);
});

test("„Individueller Turnus“ keeps the typed dates when its booking is read again, and says when it is gone", () => {
    const dates = readFileSync(new URL("../qml/CustomDatesSheet.qml", import.meta.url), "utf8");
    // the typed text is written only when the sheet opens: a new read of the booking
    // (a binding) or `gone` turning true leaves the draft alone
    assert.equal(dates.match(/field\.text\s*=[^=]/g).length, 1);
    const open = bodyAfter("onAboutToShow:", dates);
    assert.match(open, /field\.text =/);
    assert.doesNotMatch(dates, /on(Booking|Gone)Changed/);
    const s = { field: { text: "", focused: 0, forceActiveFocus() { s.field.focused++ } },
        AppModel: {
            recurringSeries: b => b.series,
            customDateShort: d => d.slice(8, 10) + "." + d.slice(5, 7) + ".",
        } };
    vm.createContext(s);
    const run = () => vm.runInContext(`(function () {${open}})()`, s);
    s.booking = { id: 7, series: { interval: "Custom", custom_dates: ["2026-03-15", "2026-08-15"] } };
    run();
    assert.equal(s.field.text, "15.03., 15.08.");
    // opened again for a booking that is not known (any more): an empty draft, no throw
    s.booking = null;
    run();
    assert.equal(s.field.text, "");
    // the notice is bound to `gone` and reads as the other sheets
    assert.match(dates, /Text \{ visible: sheet\.gone;[^}]*\n?[^}]*text: qsTr\("Die Buchung ist nicht mehr vorhanden\."\)/);
});
