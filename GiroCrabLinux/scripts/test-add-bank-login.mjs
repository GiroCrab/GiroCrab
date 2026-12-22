import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

// BankPicker.swift › KindAddForm.loginRequired: the Linux form asks for the login of the same
// connectors as the Mac (Trading 212 needs its API key, #1784). Read from both sources, so a
// connector added on one side only fails here.
const linux = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
const mac = readFileSync(new URL("../../GiroCrabApp/Sources/GiroCrabUI/BankPicker.swift", import.meta.url), "utf8");

function linuxList() {
    const m = linux.match(/function loginRequired\(kind\) \{\s*return \[([^\]]*)\]/);
    assert.ok(m, "loginRequired in AppModel.qml");
    return [...m[1].matchAll(/"([A-Za-z0-9]+)"/g)].map(x => x[1]).sort();
}
function macList() {
    const m = mac.match(/static func loginRequired\(_ kind: ConnectorKind\) -> Bool \{([\s\S]*?)\.contains\(kind\)/);
    assert.ok(m, "loginRequired in BankPicker.swift");
    // .finTsGeneric -> FinTsGeneric (the serde name of ConnectorKind)
    return [...m[1].matchAll(/\.([a-zA-Z0-9]+)/g)].map(x => x[1][0].toUpperCase() + x[1].slice(1)).sort();
}

test("the same connectors require a login as in the Mac app", () => {
    assert.deepEqual(linuxList(), macList());
});

test("FFB asks for its login", () => {
    assert.ok(linuxList().includes("Ffb"));
});

test("Trading 212 asks for its API key", () => {
    assert.ok(linuxList().includes("Trading212"));
});
