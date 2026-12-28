import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// A tag change in the Linux TagsModel reads the booking list again: its rows come from the Rust
// BookingListModel (#2143), which shows a change only with a new list, like after any other edit.
const source = readFileSync(new URL("../qml/TagsModel.qml", import.meta.url), "utf8");
function fn(signature) {
    assert.ok(source.includes(signature), signature);
    const start = source.indexOf("{", source.indexOf(signature));
    let depth = 1, end = start + 1;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    assert.equal(depth, 0);
    return `${signature} {${source.slice(start + 1, end - 1)}}`;
}

function setup({ changed = [8], filter = false, selected = null } = {}) {
    const calls = [];
    const rows = [{ id: 7, tags: [] }, { id: 8, tags: [] }];
    const ctx = {
        calls,
        qsTr: s => s,
        AppModel: {
            isUnlocked: true, selectedBookingID: selected, sidebarSelection: "all",
            bookingByID(id) { return rows.find(b => b.id === id) || null },
            core(method, args) { calls.push([method, args]); return { tag_id: args.tag_id, changed, skipped_split: [] } },
            run(f) { try { return f() } catch (e) { return undefined } },
            reloadBookings() { calls.push(["reloadBookings"]) },
            keepSticky(b) { calls.push(["keepSticky", b.id]) },
        },
        TagFilter: { isActive: filter },
        UndoManager: { register(name, f) { calls.push(["undo", name]); ctx.undo = f } },
        reload() { calls.push(["reload"]) },
        // the patch of loaded rows this replaced (never reached the list's rows)
        showTag() { calls.push(["showTag"]) },
    };
    ctx.tm = ctx;
    vm.createContext(ctx);
    vm.runInContext([
        fn("function changeTag(tagID, bookingIDs, adding, historyName)"),
        fn("function applyTagChange(method, args, adding, historyName)"),
    ].join("\n"), ctx);
    return ctx;
}
const names = calls => calls.map(c => c[0]);

test("a tag change reads the list again", () => {
    const ctx = setup();
    ctx.changeTag(1, [7, 8], true);
    assert.deepEqual(names(ctx.calls), ["add_tag_to_bookings", "reloadBookings", "reload", "undo"]);
    // undo reads the list again too
    ctx.calls.length = 0;
    ctx.undo();
    assert.deepEqual(names(ctx.calls), ["remove_tag_from_bookings", "reloadBookings", "reload", "undo"]);
});

test("a removed tag reads the list again", () => {
    const ctx = setup();
    ctx.changeTag(1, [8], false);
    assert.deepEqual(names(ctx.calls), ["remove_tag_from_bookings", "reloadBookings", "reload", "undo"]);
});

test("nothing changed: the list stays", () => {
    const ctx = setup({ changed: [] });
    ctx.changeTag(1, [7], true);
    assert.deepEqual(names(ctx.calls), ["add_tag_to_bookings"]);
});

test("under a tag filter the selected booking stays in the inspector", () => {
    const ctx = setup({ filter: true, selected: 8 });
    ctx.changeTag(1, [8], false);
    assert.deepEqual(names(ctx.calls), ["remove_tag_from_bookings", "keepSticky", "reloadBookings", "reload", "undo"]);
});
