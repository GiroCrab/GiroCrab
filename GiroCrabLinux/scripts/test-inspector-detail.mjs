import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Detailgrad des Inspektors: Einfach / Erweitert (#3484), InspectorDetailTests in InspectorLayoutTests.swift
const read = name => readFileSync(new URL(`../qml/${name}`, import.meta.url), "utf8");
const detail = read("InspectorDetail.qml"), simple = read("SimpleInspector.qml");
function fn(source, marker) {
    const at = source.indexOf(marker);
    assert.ok(at >= 0, marker);
    let depth = 0, end = source.indexOf("{", source.indexOf(")", at));
    do { if (source[end] === "{") depth++; if (source[end] === "}") depth--; end++ } while (depth);
    return source.slice(at, end);
}
function migrated(stored, hasData, requested = "") {
    const ctx = vm.createContext({ store: { inspectorDetail: stored } });
    vm.runInContext(`${fn(detail, "function isLevel(")}\n${fn(detail, "function migrate(")}`, ctx);
    ctx.migrate(hasData, requested);
    return ctx.store.inspectorDetail;
}

test("a new installation starts simple, an existing vault keeps the full inspector", () => {
    assert.equal(migrated("", false), "simple");
    assert.equal(migrated("", true), "advanced");
});

test("a stored choice is never overwritten, only the launch option sets another", () => {
    assert.equal(migrated("simple", true), "simple");
    assert.equal(migrated("advanced", false), "advanced");
    assert.equal(migrated("simple", true, "advanced"), "advanced");
    assert.equal(migrated("simple", true, "nonsense"), "simple");
});

test("the level is settled before any vault opens", () => {
    const start = fn(read("AppModel.qml"), "function bootstrap()");
    const at = start.indexOf("InspectorDetail.migrate(");
    assert.ok(at > 0 && at < start.indexOf("openDemo("), "before the demo answers hasRealData");
});

test("opened rows stay for the same booking and close for another", () => {
    const ctx = vm.createContext({ openRows: {}, openFor: null, booking: null, TagsModel: { pendingTagFocus: null } });
    const handler = simple.slice(simple.indexOf("onBookingChanged: {") + "onBookingChanged: ".length);
    vm.runInContext(`${fn(simple, "function toggle(")}\n${fn(simple, "function openForTagFocus(")}
        function changed() ${handler.slice(0, handler.indexOf("\n    }") + 6)}`, ctx);
    const show = id => { ctx.booking = { id }; ctx.changed() };
    show(1); ctx.toggle("category");
    show(1);
    assert.equal(ctx.openRows.category, true);
    show(2);
    assert.deepEqual(Object.keys(ctx.openRows), []);
    // „Tags bearbeiten“ on another booking opens its row, and does not close an open one
    ctx.TagsModel.pendingTagFocus = 3; show(3); ctx.openForTagFocus();
    assert.equal(ctx.openRows.tags, true);
});

test("the edit mode ends with the change to Einfach, not when the launch option asks for it", () => {
    const handler = read("InspectorView.qml").match(/function onLevelChanged\(\) (\{.+\}) \}/)[1];
    for (const [isSimple, editing] of [[true, false], [false, true]]) {
        const ctx = vm.createContext({ InspectorDetail: { simple: isSimple }, inspector: { editingLayout: true } });
        vm.runInContext(handler, ctx);
        assert.equal(ctx.inspector.editingLayout, editing);
    }
    const call = fn(read("AppModel.qml"), "function bootstrap()").match(/InspectorDetail\.migrate\(.+\)/)[0];
    const level = args => {
        const ctx = vm.createContext({ launchArgs: args, launchValue: f => args[args.indexOf(f) + 1] && args.includes(f) ? args[args.indexOf(f) + 1] : "",
            vaultMayHoldRealData: () => false, InspectorDetail: { migrate(_, requested) { ctx.requested = requested; } } });
        vm.runInContext(call, ctx);
        return ctx.requested;
    };
    assert.equal(level(["--demo-inspector-edit"]), "advanced");
    assert.equal(level(["--demo-inspector-detail", "simple"]), "simple");
    assert.equal(level([]), "");
});

test("the text editor saves to the booking it was opened for", () => {
    const source = read("BookingTextEditButton.qml");
    const line = marker => { const at = source.indexOf(marker); assert.ok(at >= 0, marker); return source.slice(at + marker.length, source.indexOf("\n", at)); };
    const saved = [];
    const ctx = vm.createContext({ booking: null, nameField: { text: "" }, purposeField: { text: "" },
        editPopup: { target: null, isOpen: false, open() { this.isOpen = true }, close() { if (this.isOpen) { this.isOpen = false; this.target = null } } },
        AppModel: { updateText: (b, name) => saved.push([b.id, name]) } });
    const select = id => { ctx.booking = id === null ? null : { id, counterparty: "K" + id, purpose: "" }; vm.runInContext(line("onBookingChanged: "), ctx); };
    const open = () => vm.runInContext(source.match(/\n    onClicked: (\{.+\})\n/)[1], ctx);
    const save = source.match(/onClicked: (\{ if \(editPopup\.target.+?close\(\) \})/)[1];
    select(1); open();
    ctx.nameField.text = "Neu";
    select(1);
    assert.equal(ctx.editPopup.isOpen, true, "a reload of the same booking keeps it open");
    // the selection has moved on, its signal has not come yet
    ctx.booking = { id: 2, counterparty: "K2", purpose: "" };
    vm.runInContext(save, ctx);
    assert.deepEqual(saved, [[1, "Neu"]]);
    select(1); open();
    select(2);
    assert.equal(ctx.editPopup.isOpen, false, "another booking closes it");
    vm.runInContext(save, ctx);
    assert.equal(saved.length, 1, "and nothing is saved then");
    open(); select(null);
    assert.equal(ctx.editPopup.isOpen, false);
});
