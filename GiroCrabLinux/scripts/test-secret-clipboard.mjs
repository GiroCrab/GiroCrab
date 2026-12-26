import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Secrets on screen (#3804, SecretClipboard.swift): access key, MCP entry with key and suggested backup
// password are hidden and not copied in any privacy mode or while the vault is locked.
const read = f => readFileSync(new URL(`../qml/${f}`, import.meta.url), "utf8");
const model = read("AppModel.qml"), external = read("ExternalAccessSettings.qml"), backup = read("BackupPasswordSheet.qml");
const expression = (source, name) => {
    const marker = `readonly property bool ${name}: `, at = source.indexOf(marker);
    assert.ok(at >= 0, name);
    return source.slice(at + marker.length, source.indexOf("\n", at));
};
const copyBody = model.match(/function copyShownSecret\(text\) \{([\s\S]*?)\n    \}/)[1];

function copy(effectiveRedaction, isUnlocked) {
    const c = { effectiveRedaction, isUnlocked, copied: [] };
    c.copySecret = t => c.copied.push(t);
    vm.createContext(c);
    vm.runInContext(`var secretsBlocked = ${expression(model, "secretsBlocked")}; function copyShownSecret(text) {${copyBody}}`, c);
    const result = c.copyShownSecret("gcapi_x");
    assert.equal(result, c.copied.length === 1, "„Kopiert“ only after a copy");
    return result;
}

test("copied only without privacy mode and with an open vault", () => {
    assert.equal(copy(0, true), true);
    for (const redaction of [1 | 4, 4, 2]) assert.equal(copy(redaction, true), false, `redaction ${redaction}`);
    assert.equal(copy(0, false), false);
});

test("the MCP entry without a key stays usable", () => {
    const blocked = (newToken, secretsBlocked) => vm.runInNewContext(expression(external, "configBlocked"), { ExternalAccess: { newToken }, AppModel: { secretsBlocked } });
    assert.equal(blocked("", true), false);
    assert.equal(blocked("gcapi_x", true), true);
    assert.equal(blocked("gcapi_x", false), false);
});

test("the settings and the backup sheet use the guarded copy only", () => {
    for (const source of [external, backup]) assert.doesNotMatch(source, /AppModel\.copySecret\(/);
    // hidden with „Beträge“ alone too (Sensitive.qml), and out of reach of the keyboard
    assert.match(backup, /Sensitive \{ amounts: true \} \}\s+\/\/ a password/);
    assert.match(external, /enabled: !AppModel\.secretsBlocked[^\n]*\n\s+Sensitive \{ amounts: true \}/);
    assert.match(external, /enabled: !pane\.configBlocked\n\s+Sensitive \{ amounts: ExternalAccess\.newToken !== "" \}/);
});

test("a lock closes the sheet with the suggested password", () => {
    assert.match(backup, /onIsUnlockedChanged\(\) \{ if \(!AppModel\.isUnlocked && !sheet\.restoring\) sheet\.close\(\) \}/);
});
