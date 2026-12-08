// AppModel.qml runs in Qt's QJSEngine, which has no ES2019 String.prototype.trimEnd or
// Array.prototype.flatMap (#2853: a transfer failed before its TAN with a TypeError). The
// functions run here in a context without them, like in the app.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const model = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
function bodyAfter(marker) {
    assert.ok(model.includes(marker), marker);
    const start = model.indexOf("{", model.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < model.length; end++) {
        if (model[end] === "{") depth++;
        if (model[end] === "}") depth--;
    }
    assert.equal(depth, 0);
    return model.slice(start + 1, end - 1);
}
function qjsContext(globals) {
    const s = vm.createContext(globals);
    vm.runInContext("delete String.prototype.trimEnd; delete String.prototype.trimRight;"
        + "delete Array.prototype.flatMap; delete Array.prototype.flat", s);
    return s;
}

test("the TAN comparison of a transfer works without trimEnd (#2853)", () => {
    const s = qjsContext({ Fmt: { money: c => `${c} ct` } });
    vm.runInContext(`function groupedIBAN(raw) {${bodyAfter("function groupedIBAN(raw)")}}
        function makeTanComparison(iban, cents) {${bodyAfter("function makeTanComparison(iban, cents)")}}`, s);
    // 24 characters: the compared end is a whole group, the space before it is dropped
    assert.deepEqual({ ...vm.runInContext('makeTanComparison("ES9121000418450200051332", 1250)', s) },
        { iban: "ES91 2100 0418 4502 0005 1332", ibanPrefix: "ES91 2100 0418 4502 0005",
          endCharacters: "1332", amount: "1250 ct" });
    assert.equal(vm.runInContext('makeTanComparison("DE89370400440532013000", 1).ibanPrefix', s),
        "DE89 3704 0044 0532 01");
});

test("arrow keys in „Neue Umsätze“ move across account sections without flatMap (#2853)", () => {
    const s = qjsContext({ listSource: null, sidebarSelection: "newBookings", selectedBookingID: 2 });
    // arrays made in the context, so they lack flatMap like QJSEngine's
    vm.runInContext(`var bookings = []
        function newBookingSections() { return [{ bookings: [{ id: 1 }, { id: 2 }] }, { bookings: [{ id: 3 }] }] }
        function moveSelection(delta) {${bodyAfter("function moveSelection(delta)")}}`, s);
    vm.runInContext("moveSelection(1)", s);
    assert.equal(s.selectedBookingID, 3);
    vm.runInContext("moveSelection(-Infinity)", s);
    assert.equal(s.selectedBookingID, 1);
});
