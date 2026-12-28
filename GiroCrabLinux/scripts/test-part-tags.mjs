import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Tags of split bookings in the Linux TagsModel (#2773): a split booking carries its tags on its
// parts. The core leaves it out of changes for whole bookings and names it, the model says so;
// a part's change reads the list again.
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

function setup(rows) {
    const calls = [];
    const ctx = {
        calls,
        qsTr: s => ({ arg(v) { return s.replace("%1", v) }, toString() { return s }, [Symbol.toPrimitive]() { return s } }),
        tags: [{ id: 1, name: "Urlaub", color_hex: "#2E86DE" }, { id: 2, name: "Auto", color_hex: "#27AE60" }],
        AppModel: {
            isUnlocked: true, toast: "", bookings: rows, freshBookings: {}, selectedBookingID: null,
            sidebarSelection: "all",
            bookingByID(id) { return this.bookings.find(b => b.id === id) || null },
            // like the core: split bookings are left out and named; a typed name that no booking
            // can carry creates no tag
            core(method, args) {
                calls.push([method, args]);
                if (!args || !args.booking_ids) return null;
                const isSplit = id => rows.some(b => b.id === id && b.split_count > 0);
                const changed = args.booking_ids.filter(id => !isSplit(id));
                const tagID = method === "add_tag_named_to_bookings" ? (changed.length ? 3 : null) : args.tag_id;
                return { tag_id: tagID, changed, skipped_split: args.booking_ids.filter(isSplit) };
            },
            run(f) { try { return f() } catch (e) { return undefined } },
            reloadBookings(then) { calls.push(["reloadBookings"]); if (then) then() },
        },
        TagFilter: { isActive: false },
        palette: ["#2E86DE", "#27AE60"],
        UndoManager: { register(name, fn) { calls.push(["undo", String(name)]); ctx.undo = fn } },
        reload() { calls.push(["reload"]) },
        tagNamed(name) { calls.push(["tagNamed", name]); return ctx.tags[0] },
        rank(t) { return ctx.tags.findIndex(x => x.id === t.id) },
    };
    ctx.tm = ctx;
    vm.createContext(ctx);
    vm.runInContext([
        fn("function cleanTagName(name)"),
        fn("function splitSkippedNotice(skipped, total)"),
        fn("function changeTag(tagID, bookingIDs, adding, historyName)"),
        fn("function applyTagChange(method, args, adding, historyName)"),
        fn("function setPartTags(bookingID, partUUID, tagIDs, before, historyName)"),
        fn("function addPartTagNamed(name, b, part)"),
        fn("function partTagIDs(part)"),
        fn("function addTagNamed(name, bookings)"),
    ].join("\n"), ctx);
    return ctx;
}
const split = { id: 7, split_count: 2, tags: [], parts: [{ uuid: "a", tags: [] }, { uuid: "b", tags: [] }] };
const plain = { id: 8, split_count: 0, tags: [] };

// objects of the vm context: compared as JSON (another realm)
const json = v => JSON.stringify(v);
const only = (calls, name) => calls.filter(c => c[0] === name);

test("a change for whole bookings shows what the core left out", () => {
    const ctx = setup([split, plain]);
    ctx.changeTag(1, [7, 8], true);
    // the whole selection goes to the core, which decides
    assert.equal(json(ctx.calls[0]), json(["add_tag_to_bookings", { booking_ids: [7, 8], tag_id: 1 }]));
    assert.equal(String(ctx.AppModel.toast), "1 aufgeteilte Buchung übersprungen: Ihre Teile haben eigene Tags.");
    // the list is read again once (its rows come from BookingListModel)
    assert.equal(only(ctx.calls, "reloadBookings").length, 1);
    ctx.undo();
    assert.equal(json(only(ctx.calls, "remove_tag_from_bookings")),
        json([["remove_tag_from_bookings", { booking_ids: [8], tag_id: 1 }]]));
});

test("a split booking alone changes nothing, the toast points to its parts", () => {
    const ctx = setup([split, plain]);
    ctx.changeTag(1, [7], true);
    assert.match(String(ctx.AppModel.toast), /an den Teilen/);
    assert.equal(only(ctx.calls, "reloadBookings").length + only(ctx.calls, "undo").length, 0);
});

test("a part's change writes that part, reads the list again and can be undone", () => {
    const ctx = setup([split, plain]);
    ctx.pendingPartFocus = "a";
    ctx.setPartTags(7, "a", [1, 2], [1]);
    assert.equal(JSON.stringify(ctx.calls), JSON.stringify([
        ["set_part_tags", { booking_id: 7, part_uuid: "a", tag_ids: [1, 2] }],
        ["reloadBookings"],
        ["reload"],
        ["undo", "Tag hinzufügen"],
    ]));
    assert.equal(ctx.pendingPartFocus, "", "the field's focus request ends with the new list");
    ctx.calls.length = 0;
    ctx.undo();
    assert.equal(JSON.stringify(ctx.calls.filter(c => !["reloadBookings", "reload"].includes(c[0]))), JSON.stringify([
        ["set_part_tags", { booking_id: 7, part_uuid: "a", tag_ids: [1] }],
        ["undo", "Tag hinzufügen"],
    ]), "undo restores the part's tags and keeps the step's name");
});

test("only a new tag typed into a part's field asks to keep its focus", () => {
    const ctx = setup([split, plain]);
    let then = null;
    ctx.AppModel.reloadBookings = f => { ctx.calls.push(["reloadBookings"]); then = f };
    ctx.pendingPartFocus = "";
    ctx.addPartTagNamed("Urlaub", split, split.parts[0]);
    assert.equal(ctx.pendingPartFocus, "a", "kept while the list is still on its way");
    then();
    assert.equal(ctx.pendingPartFocus, "");
    ctx.calls.length = 0;
    ctx.addPartTagNamed("Urlaub", split, { uuid: "a", tags: [{ id: 1 }] });
    ctx.tagNamed = () => null;
    ctx.addPartTagNamed("???", split, split.parts[0]);
    assert.equal(ctx.pendingPartFocus, "", "a tag the part has or no tag: nothing is written, nothing waits");
    assert.equal(JSON.stringify(ctx.calls.filter(c => c[0] !== "tagNamed")), "[]");
});

test("a failed write still reads the list again and leaves no undo step", () => {
    const ctx = setup([split, plain]);
    ctx.AppModel.core = () => { throw new Error("locked") };
    ctx.setPartTags(7, "a", [], [1]);
    assert.equal(JSON.stringify(ctx.calls), JSON.stringify([["reloadBookings"], ["reload"]]));
});

test("a typed name goes to the core in one call, which creates no tag for split bookings only", () => {
    const ctx = setup([split, plain]);
    ctx.addTagNamed("  Neu ", [split]);
    assert.equal(json(ctx.calls[0]), json(["add_tag_named_to_bookings", { booking_ids: [7], name: "Neu", color_hex: "#2E86DE" }]));
    assert.match(String(ctx.AppModel.toast), /an den Teilen/);
    assert.equal(only(ctx.calls, "undo").length, 0);
});

test("a typed new tag is shown and undone with the id the core gave it", () => {
    const ctx = setup([split, plain]);
    ctx.addTagNamed("Neu", [plain]);
    // the list and the tag list (with the new tag) are read again
    assert.equal(json(ctx.calls.slice(1, 3)), json([["reloadBookings"], ["reload"]]));
    ctx.undo();
    assert.equal(json(only(ctx.calls, "remove_tag_from_bookings")),
        json([["remove_tag_from_bookings", { booking_ids: [8], tag_id: 3 }]]));
});

test("a failed change for whole bookings reads list and tags again, no toast and no undo step", () => {
    const ctx = setup([split, plain]);
    ctx.AppModel.core = () => { throw new Error("locked") };
    ctx.changeTag(1, [7, 8], true);
    assert.equal(json(ctx.calls), json([["reloadBookings"], ["reload"]]));
    assert.equal(String(ctx.AppModel.toast), "");
});
