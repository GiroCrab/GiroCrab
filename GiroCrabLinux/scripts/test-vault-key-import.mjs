import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Vault key import/export state in AppModel (#3114): replies are held back to run in any order.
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
        keyImportBusy: false, keyImportError: "", keyImportPending: "", keyImports: 0, keyPasteOpen: true, errorMessage: "", vaultGeneration: 0, toast: "", vaultInfo: {}, hasOwnVault: true,
        vaultState: "open", calls, qsTr: s => s, core: () => ({}), unlock() {},
        coreAsync(name, args, ok, fail) { calls.push({ name, args, ok, fail }) },
    };
    vm.createContext(m);
    vm.runInContext(`function importVaultKey(text, done, failed) {${bodyAfter("function importVaultKey(text, done, failed)")}}
        function exportVaultKey(done) {${bodyAfter("function exportVaultKey(done)")}}`, m);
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
test("an import without an open own vault is a restore for the core, also while unlocking", () => {
    const m = model();
    m.importVaultKey("a");
    assert.equal(imports(m)[0].args.restore, false);
    imports(m)[0].ok();
    m.hasOwnVault = false; m.vaultState = "unlocking";
    m.importVaultKey("b");
    assert.equal(imports(m)[1].args.restore, true);
});
test("a restored key unlocks the vault even if the sheet callback throws", () => {
    const m = model();
    let unlocks = 0;
    m.hasOwnVault = false; m.vaultState = "failed"; m.unlock = () => unlocks++;
    m.importVaultKey("a", () => { throw new Error("sheet is gone") });
    assert.equal(imports(m)[0].args.restore, true);   // the core rejects it as a rekey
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
test("an export is refused during an import and dropped if an import overtook it", () => {
    const m = model();
    const copied = [];
    m.importVaultKey("a");
    m.exportVaultKey(k => copied.push(k));
    assert.equal(m.calls.filter(c => c.name === "export_key").length, 0);
    imports(m)[0].ok();
    m.exportVaultKey(k => copied.push(k));
    const stale = m.calls.at(-1);
    m.importVaultKey("b");
    stale.ok("old");          // answered while the import runs
    imports(m)[1].ok();
    m.exportVaultKey(k => copied.push(k));
    const late = m.calls.at(-1);
    m.importVaultKey("c");
    imports(m)[2].ok();
    late.ok("old");           // answered after a whole import ran in between
    m.exportVaultKey(k => copied.push(k));
    m.calls.at(-1).ok("new");
    assert.deepEqual(copied, ["new"]);
    // a stale error is dropped as well, a current one goes to the app alert
    m.exportVaultKey(k => copied.push(k));
    const staleError = m.calls.at(-1);
    m.importVaultKey("d");
    imports(m)[3].ok();
    staleError.fail("keyring does not match");
    assert.equal(m.errorMessage, "");
    m.exportVaultKey(k => copied.push(k));
    m.calls.at(-1).fail("keyring does not match");
    assert.equal(m.errorMessage, "keyring does not match");
    // an alert already showing (e.g. a failed sync) keeps its text: the error joins it
    m.errorMessage = "sync failed";
    m.exportVaultKey(k => copied.push(k));
    m.calls.at(-1).fail("keyring does not match");
    assert.equal(m.errorMessage, "sync failed\n\nkeyring does not match");
});
