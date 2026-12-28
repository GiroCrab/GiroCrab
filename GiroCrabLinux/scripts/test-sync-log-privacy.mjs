// Abruf-Protokoll in privacy mode: names and messages are covered, so neither search, copy nor
// export may give them away.
// Run: node --test GiroCrabLinux/scripts/test-sync-log-privacy.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const qml = readFileSync(new URL("../qml/SyncLogWindow.qml", import.meta.url), "utf8");

/** The `{ … }` block that follows `marker`, without the braces. */
function bodyAfter(marker) {
    const at = qml.indexOf(marker);
    assert.ok(at >= 0, `missing marker: ${marker}`);
    const start = qml.indexOf("{", at);
    let depth = 1, end = start + 1;
    for (; depth; end++) {
        if (qml[end] === "{") depth++;
        if (qml[end] === "}") depth--;
    }
    return qml.slice(start + 1, end - 1);
}

function makeWindow(privacy, search, loadedSearch = search) {
    const copied = [];
    const ctx = vm.createContext({
        AppModel: {
            exportAllowed: !privacy,
            effectiveRedaction: privacy ? 1 : 0,
            redactPersonal: 1,
            copyToClipboard: s => copied.push(s),
        },
        search,
        loadedSearch,
        sortKey: "time",
        ascending: false,
        entries: [{ id: 1, timestamp_ms: 1, connection_name: "Musterbank Erika" }],
        selection: { 1: true },
        message: () => "neue Konten: Tagesgeld Beispiel",
    });
    const hidden = qml.match(/readonly property bool searchHidden:\s*(.+)/)?.[1];
    assert.ok(hidden, "missing searchHidden");
    ctx.searchHidden = vm.runInContext(`(${hidden})`, ctx);
    ctx.sorted = vm.runInContext(`(function () {${bodyAfter("readonly property var sorted:")}})()`, ctx);
    vm.runInContext(`function copySelection() {${bodyAfter("function copySelection()")}}`, ctx);
    return { ctx, copied };
}

test("privacy mode: a search shows no rows", () => {
    assert.equal(makeWindow(true, "Erika").ctx.sorted.length, 0);
});

test("privacy mode: a search for the mask itself shows no rows", () => {
    assert.equal(makeWindow(true, "•••").ctx.sorted.length, 0);
});

test("privacy mode: the hits of a cleared search stay hidden until the next read", () => {
    assert.equal(makeWindow(true, "", "Erika").ctx.sorted.length, 0);
});

test("privacy mode: without a search the rows stay", () => {
    assert.equal(makeWindow(true, "").ctx.sorted.length, 1);
});

test("privacy mode: nothing is copied", () => {
    const { ctx, copied } = makeWindow(true, "");
    ctx.copySelection();
    assert.deepEqual(copied, []);
});

test("privacy mode off: search and copy as before", () => {
    const { ctx, copied } = makeWindow(false, "Erika");
    assert.equal(ctx.sorted.length, 1);
    ctx.copySelection();
    assert.deepEqual(copied, ["neue Konten: Tagesgeld Beispiel"]);
});

test("privacy mode: the log can be cleared while a cleared search reloads", () => {
    const { ctx } = makeWindow(true, "", "Erika");
    const enabled = qml.match(/symbol: "trash".*?enabled:\s*(.+)/)?.[1];
    assert.ok(enabled, "missing clear button");
    ctx.win = { sorted: ctx.sorted, filtered: false, searchHidden: ctx.searchHidden };
    assert.equal(vm.runInContext(`(${enabled})`, ctx), true);
});
