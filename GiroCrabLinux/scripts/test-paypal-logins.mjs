// PayPal credentials per login (#1846): the AppModel.qml functions against a fake vault.
// Run: node --test GiroCrabLinux/scripts/test-paypal-logins.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const source = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
function bodyAfter(marker) {
    assert.ok(source.includes(marker), marker);
    const start = source.indexOf("{", source.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    return source.slice(start + 1, end - 1);
}
const fn = (signature) => `function ${signature} {${bodyAfter(`function ${signature}`)}}`;
const property = (name) => source.match(new RegExp(`readonly property var ${name}: (.*)`))[1];

const SIGNATURE = { "paypal.api_username": "u", "paypal.api_password": "p", "paypal.api_signature": "s" };

/// AppModel with a vault of `store` and the PayPal logins `ids`; the global keys are the
/// ones the core lists (`list_settings`), the per-login keys are only read one by one.
function model(store, ids) {
    const s = {
        store, synced: [], settings: [], failing: null, breaksAll: false, broken: false, errorMessage: "",
        connections: ids.map(id => ({ id, connector: "PayPal", login_name: `login-${id}` })),
        run(f) { try { return f() } catch (e) { s.errorMessage = e.message; return undefined } }, isMagicDemoLogin: () => false, userRequiredKeys: r => r,
        descriptor: () => ({ required_settings: ["paypal.client_id", "paypal.client_secret"] }),
        core(cmd, a) {
            if (cmd !== "set_setting") return store[a.key] || ""
            if ((typeof s.failing === "function" ? s.failing(a) : a.key === s.failing) || s.broken) { s.broken = s.breaksAll; throw new Error("write failed") }
            store[a.key] = a.value
        },
        revealSetting: k => store[k] || "",
        reloadSettings() { s.settings = Object.keys(store).filter(k => !k.includes(".conn.")).map(k => ({ key: k, has_value: !!store[k] })) },
        settingEntry: k => s.settings.find(e => e.key === k) || null,
        saveSetting(k, v) { store[k] = v; s.reloadSettings() },
        requestSync: c => s.synced.push(c.id),
    };
    vm.createContext(s);
    vm.runInContext(`var payPalSignatureKeys = ${property("payPalSignatureKeys")};
        var payPalCredentialKeys = ${property("payPalCredentialKeys")};
        ${fn("missingSettings(c)")} ${fn("payPalOwnKey(key, connectionId)")} ${fn("payPalCredentials(connectionId)")}
        ${fn("keepPayPalCredentialsOfExistingLogins()")} ${fn("savePayPalCredentials(values, connectionId)")}
        ${fn("completeSetup(request, values)")}`, s);
    s.reloadSettings();
    return s;
}
const missing = (m, id) => [...vm.runInContext(`missingSettings(connections.find(c => c.id === ${id}))`, m)];
const creds = (m, id) => vm.runInContext(`payPalCredentials(${id})`, m);

test("a second login is set up without moving the first one's credentials", () => {
    const store = { ...SIGNATURE };
    const m = model(store, [1]);
    vm.runInContext("keepPayPalCredentialsOfExistingLogins()", m);
    for (const k in SIGNATURE) m.saveSetting(k, `${SIGNATURE[k]}-2`);
    m.connections.push({ id: 2, connector: "PayPal" });
    assert.equal(creds(m, 1)["paypal.api_username"], "u");
    assert.equal(creds(m, 2)["paypal.api_username"], "u-2");
    assert.deepEqual(missing(m, 1), []);
});

test("an own set replaces the default and is not filled from it", () => {
    const store = { ...SIGNATURE, "paypal.api_signature.conn.1": "own" };
    const m = model(store, [1, 2]);
    assert.deepEqual(missing(m, 1), ["paypal.api_username", "paypal.api_password"]);
    assert.deepEqual(missing(m, 2), []);
});

test("an own REST app hides the default API signature", () => {
    const store = { ...SIGNATURE, "paypal.client_id.conn.1": "id", "paypal.client_secret.conn.1": "secret" };
    const m = model(store, [1]);
    assert.deepEqual(missing(m, 1), []);
    assert.equal(creds(m, 1)["paypal.api_signature"], "");
});

test("the setup form fills the login's own set and leaves the default alone", () => {
    const store = { "paypal.api_signature.conn.1": "own" };
    const m = model(store, [1]);
    vm.runInContext(`completeSetup({ connection: connections[0] }, { "paypal.api_username": "own-user" })`, m);
    assert.equal(store["paypal.api_username.conn.1"], "own-user");
    assert.equal(store["paypal.api_username"] || "", "");
    assert.deepEqual(missing(m, 1), ["paypal.api_password"]);
    assert.deepEqual(m.synced, [1]);
});

test("a failed copy leaves the login on the default and reports it", () => {
    const store = { ...SIGNATURE };
    const m = model(store, [1]);
    m.failing = "paypal.api_signature.conn.1";
    assert.equal(vm.runInContext("keepPayPalCredentialsOfExistingLogins()", m), false);
    assert.equal(Object.keys(store).filter(k => k.includes(".conn.") && store[k]).length, 0);
    assert.equal(creds(m, 1)["paypal.api_username"], "u");
    assert.equal(m.errorMessage, "write failed");
});

test("a failed write in the setup form does not sync", () => {
    const store = { "paypal.api_signature.conn.1": "own" };
    const m = model(store, [1]);
    m.failing = "paypal.api_username.conn.1";
    vm.runInContext(`completeSetup({ connection: connections[0] }, { "paypal.api_username": "own-user" })`, m);
    assert.deepEqual(m.synced, []);
});

test("a retry after a failed write still completes the set from the default", () => {
    const store = { "paypal.api_username": "u", "paypal.api_signature": "s" };
    const m = model(store, [1]);
    m.failing = "paypal.api_password.conn.1";
    vm.runInContext(`completeSetup({ connection: connections[0] }, { "paypal.api_password": "p" })`, m);
    assert.equal(Object.keys(store).filter(k => k.includes(".conn.") && store[k]).length, 0);
    m.failing = null;
    vm.runInContext(`completeSetup({ connection: connections[0] }, { "paypal.api_password": "p" })`, m);
    assert.equal(store["paypal.api_signature.conn.1"], "s");
    assert.deepEqual(missing(m, 1), []);
    assert.deepEqual(m.synced, [1]);
});

test("a copy cut short without write-back never leaves a REST app alone", () => {
    const store = { ...SIGNATURE, "paypal.client_id": "id", "paypal.client_secret": "secret" };
    const m = model(store, [1]);
    m.failing = "paypal.api_password.conn.1";
    m.breaksAll = true;  // the write-back fails as well
    assert.equal(vm.runInContext("keepPayPalCredentialsOfExistingLogins()", m), false);
    const own = Object.keys(store).filter(k => k.includes(".conn.") && store[k]);
    assert.ok(!own.includes("paypal.client_id.conn.1"), own.join(","));
    assert.deepEqual(missing(m, 1), ["paypal.api_password", "paypal.api_signature"]);
});

test("a write-back cut short keeps no REST id without the signature", () => {
    const store = { ...SIGNATURE, "paypal.client_id": "id", "paypal.client_secret": "secret" };
    const m = model(store, [1]);
    // the copy stops at the REST secret, then clearing the REST id fails as well
    m.failing = a => a.key === "paypal.client_secret.conn.1" || (a.key === "paypal.client_id.conn.1" && a.value === "");
    assert.equal(vm.runInContext("keepPayPalCredentialsOfExistingLogins()", m), false);
    assert.equal(store["paypal.api_signature.conn.1"], "s");
    assert.equal(creds(m, 1)["paypal.api_username"], "u");
    assert.deepEqual(missing(m, 1), []);
});
