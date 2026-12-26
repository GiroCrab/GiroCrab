import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Linked receipts (#590): DocumentLinkTests.swift. The core's side is tested in dispatch.rs.
const source = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
function fn(name) {
    const at = source.indexOf(`    function ${name}(`);
    assert.ok(at >= 0, name);
    let depth = 0, end = source.indexOf(") {", at) + 2;
    do { if (source[end] === "{") depth++; if (source[end] === "}") depth--; end++ } while (depth);
    return source.slice(at, end);
}
function model(o = {}) {
    const ctx = vm.createContext({ opened: [], copied: [], calls: [], toast: "", documentActionsOff: false,
        qsTr: s => s, Qt: { openUrlExternally: u => ctx.opened.push(u) }, copyToClipboard: t => ctx.copied.push(t),
        run: f => f(), core: (m, a) => { ctx.calls.push([m, a]); return "/tmp/x.pdf" }, documentsChanged() { ctx.calls.push(["changed"]) },
        parseCoreError: m => ({ message: m }), ...o });
    vm.runInContext(["isWebLink", "linkURL", "linkHost", "openDocumentLink", "copyDocumentLink", "attachLink", "quickLook", "docSymbol"].map(fn).join("\n"), ctx);
    vm.runInContext('String.prototype.arg = function (v) { return this.replace("%1", v) }', ctx);
    return ctx;
}
const link = { id: -4, link_url: "https://archiv.example:8443/documents/42", mime_type: "", doc_type: "beleg" };
const file = { id: 4, link_url: "", mime_type: "application/pdf", doc_type: "beleg" };

test("only web addresses are linked", () => {
    const m = model();
    for (const ok of ["https://archiv.example/x", "HTTPS://archiv.example/x", "http://nas/42?a=b#c"]) assert.equal(m.isWebLink(ok), true, ok);
    for (const no of ["", "https://", "file:///home/test/Rechnung.pdf", "javascript:alert(1)", "girocrab-bookings:1,2", "archiv.example/x", "https://a b"])
        assert.equal(m.isWebLink(no), false, no);
});

test("a link opens in the browser, a file through the core", () => {
    const m = model();
    m.quickLook(link);
    assert.deepEqual(m.opened, [link.link_url]);
    assert.equal(m.calls.length, 0, "a link has no file to write");
    m.quickLook(file);
    assert.equal(m.calls[0][0], "document_temp_file");
    m.openDocumentLink({ link_url: "file:///etc/passwd" });
    assert.equal(m.opened.length, 2, "an address that is no web address never opens");
});

test("the row names the host only", () => {
    const m = model();
    assert.equal(m.linkHost(link), "archiv.example");
    assert.equal(m.linkHost({ link_url: "https://erika:geheim@archiv.example/x" }), "archiv.example");
    assert.equal(m.docSymbol(link), "link");
    assert.equal(m.docSymbol(file), "doc.text.fill");
});

test("privacy mode copies no link", () => {
    const off = model({ documentActionsOff: true }), on = model();
    off.copyDocumentLink(link); on.copyDocumentLink(link);
    assert.deepEqual(off.copied, []);
    assert.deepEqual(on.copied, [link.link_url]);
});

test("the address is stored trimmed, a refusal is shown and changes nothing", () => {
    const m = model();
    assert.equal(m.attachLink("  https://archiv.example/42 ", "Rechnung", { id: 7, merchant_name: "Werkstatt" }), "");
    assert.equal(JSON.stringify(m.calls), JSON.stringify([["attach_document_link", { booking_id: 7, url: "https://archiv.example/42", title: "Rechnung" }], ["changed"]]));
    const refused = model({ core() { throw new Error("schon da") } });
    assert.equal(refused.attachLink("https://archiv.example/42", "", { id: 7, merchant_name: "Werkstatt" }), "schon da");
    assert.equal(refused.toast, "");
});
