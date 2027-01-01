import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// A demo run never opens the user's own vault (#4395): every way there ends in the demo with a notice.
const read = f => readFileSync(new URL(`../qml/${f}`, import.meta.url), "utf8");
const model = read("AppModel.qml"), offline = read("OfflineAccounts.qml");
function fn(source, name) {
    const start = source.indexOf(`    function ${name}(`);
    assert.ok(start >= 0, name);
    return source.slice(start, source.indexOf("\n    }", start) + 6);
}
function world(optionDemoSeed) {
    const w = { optionDemoSeed, errorTitle: "", errorMessage: "", vaultState: "open", demoActive: true, hasOwnVault: false, lockPreview: false, calls: [], pendingOwnVaultAction: null,
        vaultInfo: { size: -1 }, unlockPhase: "", demoDismissedLock: false, qsTr: t => t, openDemo() { w.calls.push("demo"); w.vaultState = "open"; },
        core: m => { w.calls.push(m); return { size: -1 }; }, coreAsync: m => w.calls.push(m), useVault() { w.calls.push("use_own"); } };
    w.AppModel = w;
    vm.createContext(w);
    for (const [s, n] of [[model, "ownVaultRefused"], [model, "showOwnVault"], [model, "unlock"], [offline, "runInOwnVault"]]) vm.runInContext(fn(s, n), w);
    return w;
}

test("a demo run stays in the demo, whatever asks for the own vault", () => {
    for (const ask of [w => w.showOwnVault(), w => w.runInOwnVault(() => w.calls.push("action"))]) {
        const w = world(true);
        ask(w);
        assert.deepEqual(w.calls, []);
        assert.equal(w.vaultState, "open");
        assert.equal(w.pendingOwnVaultAction, null);
        assert.match(w.errorMessage, /Das ist ein Demo-Lauf/);
    }
    // the lock screen shown to try it out
    const w = world(true);
    w.vaultState = "locked"; w.lockPreview = true;
    w.unlock();
    assert.deepEqual(w.calls, ["demo"]);
    assert.equal(w.lockPreview, false);
});

test("a normal start opens the own vault as before", () => {
    for (const ask of [w => w.showOwnVault(), w => w.runInOwnVault(() => {})]) {
        const w = world(false);
        ask(w);
        assert.ok(w.calls.includes("unlock_own"));
        assert.equal(w.errorMessage, "");
    }
});
