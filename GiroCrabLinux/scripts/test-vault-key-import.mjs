import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Vault key import state in AppModel (#3114): replies are held back to run in any order.
const source = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
function bodyAfter(marker) {
    const start = source.indexOf("{", source.indexOf(marker));
    assert.ok(source.includes(marker) && start >= 0);
    let depth = 1, end = start + 1;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    return source.slice(start + 1, end - 1);
}
function model() {
    const calls = [];
    const m = {
        keyImportBusy: false, keyImportError: "", keyImportPending: "", keyPasteOpen: true, errorMessage: "", vaultGeneration: 0, toast: "", vaultInfo: {}, hasOwnVault: true,
        vaultState: "open", calls, qsTr: s => s, core: () => ({}), unlock() {},
        coreAsync(name, args, ok, fail) { calls.push({ name, ok, fail }) },
    };
    vm.createContext(m);
    vm.runInContext(`function importVaultKey(text, done, failed) {${bodyAfter("function importVaultKey(text, done, failed)")}}`, m);
    return m;
}
const imports = m => m.calls.filter(c => c.name === "import_key");

test("a second import is refused while the first runs", () => {
    const m = model();
    m.importVaultKey("a");
    m.importVaultKey("b");
    assert.equal(imports(m).length, 1);
    assert.equal(m.keyImportBusy, true);
});
test("busy resets on success and on failure; the error outlives the sheet", () => {
    const m = model();
    let closed = 0;
    m.importVaultKey("a", () => closed++);
    imports(m)[0].ok();
    assert.equal(m.keyImportBusy, false);
    assert.equal(closed, 1);
    m.importVaultKey("b");   // sheet closed and reopened meanwhile: nothing to call back into
    imports(m)[1].fail("keep the pasted key");
    assert.equal(m.keyImportBusy, false);
    assert.equal(m.keyImportError, "keep the pasted key");
    m.importVaultKey("c");
    assert.equal(m.keyImportError, "");
    assert.equal(m.errorMessage, "");   // the open sheet showed it
});
test("a failed import keeps only a key the vault now uses, until an import succeeds", () => {
    const m = model();
    m.core = (name, args) => name === "key_opens_vault" && args.text === "a";
    m.importVaultKey("a");
    imports(m)[0].fail("keep the pasted key");
    assert.equal(m.keyImportPending, "a");
    m.importVaultKey("typo");
    imports(m)[1].fail("does not match");
    assert.equal(m.keyImportPending, "a");
    m.importVaultKey("a");
    imports(m)[2].ok();
    assert.equal(m.keyImportPending, "");
});
test("a restored key unlocks the vault even if the sheet callback throws", () => {
    const m = model();
    let unlocks = 0;
    m.hasOwnVault = false; m.vaultState = "failed"; m.unlock = () => unlocks++;
    m.importVaultKey("a", () => { throw new Error("sheet is gone") });
    assert.throws(() => imports(m)[0].ok());
    assert.equal(unlocks, 1);
    assert.equal(m.keyImportBusy, false);
});
test("a vault locked during the import stays locked", () => {
    const m = model();
    let unlocks = 0;
    m.unlock = () => unlocks++;
    m.importVaultKey("a");            // started on the open vault
    m.hasOwnVault = false; m.vaultState = "locked"; m.vaultGeneration++;
    imports(m)[0].ok();
    m.importVaultKey("b");            // a restore, but the vault changed meanwhile
    m.vaultGeneration++;
    imports(m)[1].ok();
    assert.equal(unlocks, 0);
});
test("a failure that arrives with the sheet closed goes to the app alert too", () => {
    const m = model();
    m.importVaultKey("a");
    m.keyPasteOpen = false;
    imports(m)[0].fail("keep the pasted key");
    assert.equal(m.errorMessage, "keep the pasted key");
    assert.equal(m.keyImportError, "keep the pasted key");
    // another alert is on screen (e.g. a failed bank sync): its text stays, the warning joins it
    m.errorMessage = "sync failed";
    m.importVaultKey("b");
    imports(m)[1].fail("keep the pasted key");
    assert.equal(m.errorMessage, "sync failed\n\nkeep the pasted key");
});
