import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// norisbank-Postfach im Browserfenster (#2379, PostboxWebLoginFlow.qml): only downloads the
// portal itself serves go into the vault (PortalDownloads.fromPortal in PostboxDownloadUI.swift).
const read = f => readFileSync(new URL(`../qml/${f}`, import.meta.url), "utf8");
function bodyAfter(source, marker) {
    assert.ok(source.includes(marker), marker);
    const start = source.indexOf("{", source.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    assert.equal(depth, 0);
    return source.slice(start + 1, end - 1);
}
const flow = read("PostboxWebLoginFlow.qml"), model = read("AppModel.qml"), sheet = read("WebLoginSheet.qml");
const ctx = { URL, startURL: "https://meine.norisbank.de/" };
vm.createContext(ctx);
vm.runInContext(`
function urlParts(u) {${bodyAfter(sheet, "function urlParts(u)")}}
var browser = { urlParts: urlParts };
var domains = (function () {${bodyAfter(flow, "domains: {")}})();
var AppModel = { domainAllows: function (domains, host) {${bodyAfter(model, "function domainAllows(domains, host)")}} };
function fromPortal(url) {${bodyAfter(flow, "function fromPortal(url)")}}`, ctx);

test("https downloads of the portal and its subdomains are taken", () => {
    assert.equal(ctx.fromPortal("https://meine.norisbank.de/postbox/doc.pdf"), true);
    assert.equal(ctx.fromPortal("https://files.meine.norisbank.de/a.pdf"), true);
});

test("the Postfach on a sibling host of the online banking counts (PortalDownloadsTests)", () => {
    assert.deepEqual([...ctx.domains], ["meine.norisbank.de", "norisbank.de"]);
    assert.equal(ctx.fromPortal("https://postfach.norisbank.de/api/gateway/wemo/file/v1/getContent"), true);
    assert.equal(ctx.fromPortal("blob:https://postfach.norisbank.de/0f6c2d4e-1111-4222-8333-944455556666"), true);
    assert.equal(ctx.fromPortal("http://postfach.norisbank.de/file.pdf"), false);
    assert.equal(ctx.fromPortal("https://norisbank.de.example.com/file.pdf"), false);
    assert.equal(ctx.fromPortal("blob:null/0f6c2d4e"), false);
});

test("blob: URLs count by the page that made them", () => {
    assert.equal(ctx.fromPortal("blob:https://meine.norisbank.de/0b6e-4f"), true);
    assert.equal(ctx.fromPortal("BLOB:https://meine.norisbank.de/0b6e-4f"), true);
    assert.equal(ctx.fromPortal("blob:https://evil.example/0b6e-4f"), false);
});

test("http, data:, other hosts and look-alikes are refused", () => {
    assert.equal(ctx.fromPortal("http://meine.norisbank.de/a.pdf"), false);
    assert.equal(ctx.fromPortal("data:application/pdf;base64,JVBERi0="), false);
    assert.equal(ctx.fromPortal("https://example.com/a.pdf"), false);
    assert.equal(ctx.fromPortal("https://meine.norisbank.de.evil.example/a.pdf"), false);
    assert.equal(ctx.fromPortal(""), false);
    assert.equal(ctx.fromPortal(null), false);
});
