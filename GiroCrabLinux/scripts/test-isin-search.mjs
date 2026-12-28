import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// ISIN bei DuckDuckGo suchen (#3096, DepotMetrics.qml): only a string in the form of an ISIN goes
// into the address (IsinSearch.url(isin:) in IsinSearch.swift).
const source = readFileSync(new URL("../qml/DepotMetrics.qml", import.meta.url), "utf8");
const marker = "function isinSearchUrl(isin)";
assert.ok(source.includes(marker));
const line = source.slice(source.indexOf(marker)).split("\n")[0];
const ctx = {};
vm.createContext(ctx);
vm.runInContext(line, ctx);

test("an ISIN opens the search", () => {
    assert.equal(ctx.isinSearchUrl("IE00B4L5Y983"), "https://duckduckgo.com/?q=IE00B4L5Y983");
    assert.equal(ctx.isinSearchUrl("US0378331005"), "https://duckduckgo.com/?q=US0378331005");
});

test("anything else does not", () => {
    for (const s of ["", null, "A0RPWH", "ie00b4l5y983", "IE00B4L5Y98X", "IE00B4L5Y983 ", "IE00B4L5Y983&x=1", "DE000A0RPWH"])
        assert.equal(ctx.isinSearchUrl(s), "", String(s));
});
