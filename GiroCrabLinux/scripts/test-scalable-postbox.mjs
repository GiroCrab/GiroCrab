import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Scalable-Postfach (#4543): ScalableWebLoginFlow.qml (ScalablePostboxUI.swift › ScalableWebLoginSheet),
// the model glue in AppModel.qml (AppModel+Documents.swift) and the host guard in WebLoginSheet.qml.
const path = f => new URL(`../qml/${f}`, import.meta.url);
const read = f => readFileSync(path(f), "utf8");
const flow = read("ScalableWebLoginFlow.qml"), base = read("WebLoginFlow.qml"), sheet = read("WebLoginSheet.qml");
const model = read("AppModel.qml"), edit = read("ConnectionEditSheet.qml"), docs = read("AccountDocumentsSheet.qml");
const rust = readFileSync(new URL("../src/web_login.rs", import.meta.url), "utf8");
const dispatch = readFileSync(new URL("../src/dispatch.rs", import.meta.url), "utf8");

/// Values made in the vm context have its prototypes: compared by their JSON.
const eq = (actual, expected, message) => assert.deepEqual(JSON.parse(JSON.stringify(actual)), expected, message);
/// `function name(…) { … }` of a QML file, as plain JavaScript.
function extract(source, name) {
    const start = source.indexOf(`function ${name}(`);
    assert.ok(start >= 0, name);
    let depth = 0;
    for (let i = source.indexOf("{", start); i < source.length; i++) {
        if (source[i] === "{") depth++;
        else if (source[i] === "}" && --depth === 0) return source.slice(start, i + 1);
    }
    throw new Error(name);
}
/// The block `{ … }` that follows `marker` (after `from`).
function blockAfter(source, marker, from = 0) {
    const at = source.indexOf(marker, from);
    assert.ok(at >= 0, marker);
    const start = source.indexOf("{", at);
    let depth = 0;
    for (let i = start; i < source.length; i++) {
        if (source[i] === "{") depth++;
        else if (source[i] === "}" && --depth === 0) return source.slice(start + 1, i);
    }
    throw new Error(marker);
}

// MARK: - browser window

const flowCtx = { URL };
vm.createContext(flowCtx);
for (const f of ["plainAuthority", "allowsMainFrame", "isCockpitURL"]) vm.runInContext(extract(flow, f), flowCtx);

test("the main frame stays on Scalable's https hosts (ScalableWebLoginSheet.allowsMainFrame)", () => {
    const ok = u => flowCtx.allowsMainFrame(u);
    assert.equal(ok("https://de.scalable.capital/secure-login"), true);
    assert.equal(ok("https://scalable.capital/"), true);
    assert.equal(ok("https://secure.scalable.capital/u/login?state=x"), true);
    assert.equal(ok("https://DE.Scalable.Capital/cockpit"), true);
    // not https, another port, user info, look-alikes and other hosts
    assert.equal(ok("http://de.scalable.capital/"), false);
    assert.equal(ok("https://de.scalable.capital:8443/"), false);
    // an explicit standard port too (`URL` drops it, the Mac refuses any port)
    assert.equal(ok("https://de.scalable.capital:443/"), false);
    assert.equal(ok("https://de.scalable.capital:/"), false);
    assert.equal(ok("https://user:pw@de.scalable.capital/"), false);
    assert.equal(ok("https://user@de.scalable.capital/"), false);
    assert.equal(ok("https://notscalable.capital/"), false);
    assert.equal(ok("https://de.scalable.capital.evil.example/"), false);
    assert.equal(ok("https://evil.example/?u=https://de.scalable.capital/"), false);
    assert.equal(ok("javascript:alert(1)"), false);
    assert.equal(ok("data:text/html,x"), false);
    assert.equal(ok("file:///etc/passwd"), false);
    assert.equal(ok(""), false);
});

test("the hand-over waits for the cockpit or broker area (ScalableWebLoginSheet.isCockpitURL)", () => {
    const at = u => flowCtx.isCockpitURL(u);
    assert.equal(at("https://de.scalable.capital/cockpit"), true);
    assert.equal(at("https://de.scalable.capital/cockpit/"), true);
    assert.equal(at("https://de.scalable.capital/cockpit/mailbox?x=1"), true);
    assert.equal(at("https://de.scalable.capital/broker/portfolio"), true);
    assert.equal(at("https://de.scalable.capital/Broker"), true);
    // sign-in, its confirmation, other hosts and look-alike paths
    assert.equal(at("https://de.scalable.capital/secure-login"), false);
    assert.equal(at("https://de.scalable.capital/login"), false);
    assert.equal(at("https://de.scalable.capital/auth/callback"), false);
    assert.equal(at("https://de.scalable.capital/cockpitx"), false);
    assert.equal(at("https://de.scalable.capital/login?next=/cockpit"), false);
    assert.equal(at("https://secure.scalable.capital/cockpit"), false);
    assert.equal(at("https://scalable.capital/cockpit"), false);
    assert.equal(at("http://de.scalable.capital/cockpit"), false);
    assert.equal(at("https://de.scalable.capital:444/cockpit"), false);
    assert.equal(at("https://de.scalable.capital:443/cockpit"), false);
    assert.equal(at("about:blank"), false);
    assert.equal(at(""), false);
});

test("other flows keep the plain https guard; the sheet asks the flow only for https pages", () => {
    const ctx = {};
    vm.createContext(ctx);
    vm.runInContext(extract(base, "allowsMainFrame"), ctx);
    assert.equal(ctx.allowsMainFrame("https://app.traderepublic.com/login"), true);
    const guard = blockAfter(sheet, "onNavigationRequested: request =>");
    assert.match(guard, /u\.toLowerCase\(\)\.startsWith\("https:"\) && sheet\.flow\.allowsMainFrame\(u\)/);
    assert.match(guard, /request\.reject\(\)/);
});

test("the sheet opens the Scalable flow and drops its cookies when it closes", () => {
    assert.match(sheet, /ScalableCapital: "ScalableWebLoginFlow\.qml"/);
    assert.ok(existsSync(path("ScalableWebLoginFlow.qml")));
    const changed = blockAfter(sheet, "onConnectionChanged:");
    assert.match(changed, /lastConnection\.connector === "ScalableCapital"\) AppModel\.clearScalableWebData\(\)/);
    // … before `lastConnection` moves on to the next login
    assert.ok(changed.indexOf("clearScalableWebData") < changed.indexOf("lastConnection = connection"));
});

test("the flow never sees a cookie: it only asks whether a session is there", () => {
    assert.match(flow, /AppModel\.core\("web_has_scalable_session"\)/);
    assert.match(flow, /AppModel\.applyScalableWebSession\(connection, identity\)/);
    assert.doesNotMatch(flow, /web_cookies|web_save_cookies|web_restore_cookies|apply_web_session|document\.cookie/);
    assert.match(flow, /startURL: "https:\/\/de\.scalable\.capital\/secure-login"/);
    assert.match(flow, /readyToLoad: false/);
    assert.match(flow, /SyncPromptButtons \{/);
    assert.match(flow, /defaultTitle: qsTr\("Sitzung übernehmen"\)/);
    // the profile is emptied of Scalable cookies before the sign-in loads
    const started = blockAfter(flow, "Component.onCompleted: {");
    const cleared = started.indexOf("clearScalableWebData"), loads = started.indexOf("storeCleared.start()");
    assert.ok(cleared >= 0 && loads >= 0, "both steps are there");
    assert.ok(cleared < loads);
});

test("privacy mode covers the page and says why (ScalableWebLoginSheet.hidden)", () => {
    assert.match(flow, /covering: hidden/);
    assert.match(flow, /infoWarning: hidden/);
    assert.match(flow, /info: hidden \? qsTr\("Der Privatmodus verdeckt die Portalseite\. Schalten Sie ihn aus, um sich anzumelden\."\) : status/);
    const cover = blockAfter(flow, "cover: Component");
    assert.match(cover, /color: Theme\.card/);
    assert.match(cover, /MouseArea \{ anchors\.fill: parent; acceptedButtons: Qt\.AllButtons/);
    assert.match(cover, /Keys\.onPressed: event => event\.accepted = true/);
    // personal data or amounts hidden: covered; labels only or nothing: the page shows
    const expr = /readonly property bool hidden: (.+)/.exec(flow)[1];
    const hidden = effectiveRedaction => vm.runInNewContext(expr, { AppModel: { effectiveRedaction, redactPersonal: 1, redactAmounts: 4 } });
    assert.equal(hidden(0), false);
    assert.equal(hidden(2), false);
    assert.equal(hidden(1 | 4), true);
    assert.equal(hidden(4), true);
    // the sheet lays the flow's cover over the page
    assert.match(sheet, /active: !!sheet\.flow && sheet\.flow\.covering && sheet\.flow\.cover !== null/);
    // the flow's own texts go to `status`, never over the privacy notice
    assert.doesNotMatch(flow, /\binfo = /);
});

// The flow's polling: cockpit + session -> 800 ms pause -> checked again -> hand-over, at most once
// automatically within two minutes (TrWebLoginFlow's loop guard).
function flowRun() {
    const ctx = {
        URL, Date,
        found: false, settling: false, handingOver: false, status: "", defaultInfo: "default", identity: "token-1",
        connection: { id: 7 },
        browser: { currentURL: "", lastAutoApply: {} },
        session: true,
        applied: [],
        settleTimer: { running: false, start() { this.running = true }, stop() { this.running = false } },
        AppModel: { applyScalableWebSession(c, identity) { ctx.applied.push([c.id, identity]) } },
        qsTr: s => s,
    };
    ctx.flow = ctx;
    vm.createContext(ctx);
    for (const f of ["plainAuthority", "isCockpitURL", "check", "apply"]) vm.runInContext(extract(flow, f), ctx);
    vm.runInContext("function hasSession() { return session }", ctx);
    const settle = blockAfter(flow, "onTriggered:", flow.indexOf("id: settleTimer"));
    vm.runInContext(`function settled() {${settle}}`, ctx);
    return ctx;
}

test("cockpit and session: a settle pause, checked again, then one hand-over", () => {
    const f = flowRun();
    f.browser.currentURL = "https://de.scalable.capital/secure-login";
    f.check();
    assert.equal(f.settleTimer.running, false);
    f.browser.currentURL = "https://de.scalable.capital/cockpit/";
    f.session = false;
    f.check();
    assert.equal(f.settleTimer.running, false);
    f.session = true;
    f.check();
    assert.equal(f.settling, true);
    assert.equal(f.settleTimer.running, true);
    eq(f.applied, []);
    f.settleTimer.running = false;
    f.settled();
    eq(f.applied, [[7, "token-1"]]);
    assert.ok(f.browser.lastAutoApply[7] > 0);
    f.apply();
    f.check();
    assert.equal(f.applied.length, 1);
});

test("bounced back to the sign-in during the pause: no hand-over", () => {
    const f = flowRun();
    f.browser.currentURL = "https://de.scalable.capital/broker";
    f.check();
    f.browser.currentURL = "https://de.scalable.capital/secure-login";
    f.settled();
    eq(f.applied, []);
    assert.equal(f.status, "default");
    assert.equal(f.settling, false);
    // session gone meanwhile
    f.browser.currentURL = "https://de.scalable.capital/broker";
    f.check();
    f.session = false;
    f.settled();
    eq(f.applied, []);
});

test("a second login within two minutes waits for „Sitzung übernehmen“", () => {
    const f = flowRun();
    f.browser.lastAutoApply[7] = Date.now() - 1000;
    f.browser.currentURL = "https://de.scalable.capital/cockpit";
    f.check();
    assert.equal(f.found, true);
    assert.equal(f.settleTimer.running, false);
    eq(f.applied, []);
    f.apply();
    eq(f.applied, [[7, "token-1"]]);
});

// MARK: - model

function modelRun(overrides = {}) {
    const ctx = {
        URL, console,
        isDemo: false, isUnlocked: true, vaultGeneration: 1, syncingConnectionID: null, webLoginConnection: null,
        syncBatchTotal: 0, documentsOffConnectionIDs: [], accountsByID: {}, connections: [],
        calls: [], errorTitle: "", errorMessage: "", toast: "", gate: null, postboxOn: false, session: false,
        policyCallbacks: [], bankingPolicyChecking: false, pendingLogin: null, setupRequest: null, activeChallenge: null,
        postboxConnectionID: null, scalableWebSessionJustAppliedID: null, scalablePostboxAfterSync: null, syncBatchSkipped: [],
        syncQueue: [], scalableHandoffEpoch: 0,
        qsTr: s => s,
        requestSyncChecked(c) { ctx.calls.push(["requestSyncChecked", c.id, ctx.postboxConnectionID, ctx.scalableWebSessionJustAppliedID]) },
        cancelWebLogin() { ctx.calls.push(["cancelWebLogin", ctx.webLoginConnection && ctx.webLoginConnection.id]); ctx.webLoginConnection = null },
        skipPrompt(c) { ctx.calls.push(["skipPrompt", c && c.id]) },
        syncNextInQueue() { ctx.calls.push(["syncNextInQueue"]) },
        resetSyncBatch() { ctx.calls.push(["resetSyncBatch"]) },
        withFreshBankingPolicy(then) { ctx.policyCallbacks.push(then) },
        bankingGate() { return ctx.gate },
        showBankingGate(g) { ctx.errorTitle = g.title },
        fetchComdirectPostbox(c) { ctx.calls.push(["fetchComdirectPostbox", c.id]) },
        comdirectPostbox() { return ctx.postboxOn },
        setComdirectPostbox(id, on) { ctx.calls.push(["setComdirectPostbox", id, on]); ctx.postboxOn = on },
        scalableWebSessionActive() { return ctx.session },
        parseCoreError(e) { return { message: String(e) } },
        run(fn) { return fn() },
        coreOrNull(method, args) { try { return ctx.core(method, args) } catch (e) { return null } },
        core(method, args) {
            ctx.calls.push([method, args, ctx.webLoginConnection ? ctx.webLoginConnection.id : null]);
            if (ctx.coreFails && method === ctx.coreFails) throw new Error("refused");
            return null;
        },
        ...overrides,
    };
    vm.createContext(ctx);
    vm.runInContext('String.prototype.arg = function (a) { return this.replace("%1", a) }', ctx);
    for (const f of ["canFetchStatements", "fetchStatements", "fetchScalablePostbox", "applyScalableWebSession",
                     "startScalablePostbox", "runScalablePostbox", "runQueuedScalablePostbox", "reopensScalableLogin",
                     "cancelScalableWebLogin", "keepsWebCookies", "webCookieArgs", "saveWebCookies", "restoreWebCookies",
                     "portalURL", "portalHosts", "portalDomains", "clearScalableWebData"])
        vm.runInContext(extract(model, f), ctx);
    // the stubs above stand in for the model's own versions
    for (const k of ["scalableWebSessionActive", "comdirectPostbox", "setComdirectPostbox", "fetchComdirectPostbox"]) ctx[k] = overrides[k] || ctx[k];
    // the model's binding, read live
    const canRun = /readonly property bool scalablePostboxCanRun: ([\s\S]+?)\n    onScalablePostboxCanRunChanged/.exec(model)[1];
    Object.defineProperty(ctx, "scalablePostboxCanRun", { get: () => vm.runInContext(canRun, ctx) });
    ctx.flushPolicy = () => { const cbs = ctx.policyCallbacks; ctx.policyCallbacks = []; cbs.forEach(f => f()) };
    return ctx;
}
const scalable = { id: 5, connector: "ScalableCapital", display_name: "Depot" };
const account = { id: 50, connection_id: 5, connector: "ScalableCapital", kind: "Portfolio", archived_unix: null };

test("„Kontoauszüge abrufen“ for live Scalable accounts, not in the demo, archived or with documents off", () => {
    const m = modelRun();
    assert.equal(m.canFetchStatements(account), true);
    assert.equal(m.canFetchStatements({ ...account, archived_unix: 1700000000 }), false);
    assert.equal(m.canFetchStatements({ ...account, connection_id: null }), false);
    m.documentsOffConnectionIDs = [5];
    assert.equal(m.canFetchStatements(account), false);
    m.documentsOffConnectionIDs = [];
    m.isDemo = true;
    assert.equal(m.canFetchStatements(account), false);
});

test("a fresh session fetches the Postfach, otherwise the browser login opens (after the policy check)", () => {
    const m = modelRun();
    m.connections = [scalable];
    m.accountsByID = { 50: account };
    m.fetchStatements(account);
    assert.equal(m.webLoginConnection, null, "nothing before the banking policy answered");
    m.flushPolicy();
    assert.equal(m.webLoginConnection, scalable);
    eq(m.calls.filter(c => c[0] === "setComdirectPostbox"), [["setComdirectPostbox", 5, true]]);

    const n = modelRun({ session: true, postboxOn: true });
    n.connections = [scalable];
    n.fetchScalablePostbox(scalable, false);
    n.flushPolicy();
    assert.equal(n.webLoginConnection, null);
    // straight to the sync: the policy was just checked, no second round in which the vault could change
    eq(n.calls, [["requestSyncChecked", 5, 5, null]]);
    assert.equal(n.policyCallbacks.length, 0);

    // „Im Browser-Fenster neu anmelden …“: the window even with a session
    const f = modelRun({ session: true, postboxOn: true });
    f.connections = [scalable];
    f.fetchScalablePostbox(scalable, true);
    f.flushPolicy();
    assert.equal(f.webLoginConnection, scalable);
});

test("no Postfach fetch in the demo, during a sync, another login, „Alle abrufen“, a vault switch or a lock", () => {
    const blocked = [
        m => { m.isDemo = true },
        m => { m.syncingConnectionID = 9 },
        m => { m.webLoginConnection = { id: 9 } },
        m => { m.syncBatchTotal = 3 },
        m => { m.isUnlocked = false },
    ];
    for (const block of blocked) {
        // before the policy check …
        const a = modelRun();
        a.connections = [scalable];
        block(a);
        a.fetchScalablePostbox(scalable, false);
        assert.equal(a.policyCallbacks.length, 0);
        // … and after it
        const b = modelRun();
        b.connections = [scalable];
        b.fetchScalablePostbox(scalable, false);
        block(b);
        const before = b.webLoginConnection;
        b.flushPolicy();
        assert.equal(b.webLoginConnection, before);
        eq(b.calls, []);
    }
    const v = modelRun();
    v.connections = [scalable];
    v.fetchScalablePostbox(scalable, false);
    v.vaultGeneration++;
    v.flushPolicy();
    assert.equal(v.webLoginConnection, null);
    // the login was removed or its documents switched off meanwhile
    const r = modelRun();
    r.connections = [scalable];
    r.fetchScalablePostbox(scalable, false);
    r.connections = [];
    r.flushPolicy();
    assert.equal(r.webLoginConnection, null);
    const d = modelRun();
    d.connections = [scalable];
    d.fetchScalablePostbox(scalable, false);
    d.documentsOffConnectionIDs = [5];
    d.flushPolicy();
    assert.equal(d.webLoginConnection, null);
    // the banking policy blocks the login
    const g = modelRun({ gate: { title: "gesperrt" } });
    g.connections = [scalable];
    g.fetchScalablePostbox(scalable, false);
    g.flushPolicy();
    assert.equal(g.webLoginConnection, null);
    assert.equal(g.errorTitle, "gesperrt");
    // never for another bank
    const o = modelRun();
    o.fetchScalablePostbox({ id: 3, connector: "TradeRepublic" }, false);
    assert.equal(o.policyCallbacks.length, 0);
});

test("the hand-over reads the cookies while the window is open, then closes it and fetches", () => {
    const m = modelRun({ postboxOn: true });
    m.connections = [scalable];
    m.webLoginConnection = scalable;
    m.applyScalableWebSession(scalable, "token-1");
    const apply = m.calls.find(c => c[0] === "apply_scalable_web_session");
    eq(apply, ["apply_scalable_web_session", { connection_id: 5, vault_identity: "token-1" }, 5]);
    assert.equal(m.webLoginConnection, null);
    m.flushPolicy();
    // the fetch is marked as coming from the window: a refusal does not reopen it (no loop)
    eq(m.calls.at(-1), ["requestSyncChecked", 5, 5, 5]);

    // the vault changed while the policy was checked: nothing starts
    const v = modelRun({ postboxOn: true });
    v.connections = [scalable];
    v.webLoginConnection = scalable;
    v.applyScalableWebSession(scalable, "token-1");
    v.vaultGeneration++;
    v.flushPolicy();
    assert.equal(v.calls.some(c => c[0] === "requestSyncChecked"), false);
});

test("a hand-over during a sync is queued behind it (AppModel+Documents.swift › requestSync)", () => {
    const s = modelRun();
    s.connections = [scalable];
    s.webLoginConnection = scalable;
    s.syncingConnectionID = 8;
    s.applyScalableWebSession(scalable, "token-1");
    assert.equal(s.calls.some(c => c[0] === "requestSyncChecked"), false);
    eq(s.calls.filter(c => c[0] === "setComdirectPostbox"), [["setComdirectPostbox", 5, true]]);
    assert.equal(s.toast, "Scalable-Sitzung übernommen");
    eq(s.scalablePostboxAfterSync, { id: 5, generation: 1 });
    // still busy: nothing
    assert.equal(s.scalablePostboxCanRun, false);
    s.runQueuedScalablePostbox();
    assert.equal(s.policyCallbacks.length, 0);
    // „Alle abrufen“ goes on after that sync: still waiting
    s.syncingConnectionID = null;
    s.syncBatchTotal = 3;
    assert.equal(s.scalablePostboxCanRun, false);
    // all idle: the Postfach of this login, once
    s.syncBatchTotal = 0;
    assert.equal(s.scalablePostboxCanRun, true);
    s.runQueuedScalablePostbox();
    assert.equal(s.scalablePostboxAfterSync, null);
    s.flushPolicy();
    eq(s.calls.filter(c => c[0] === "requestSyncChecked"), [["requestSyncChecked", 5, 5, 5]]);
    s.runQueuedScalablePostbox();
    assert.equal(s.policyCallbacks.length, 0);

    // a lock or vault switch in between: the queued fetch is dropped
    const l = modelRun();
    l.connections = [scalable];
    l.scalablePostboxAfterSync = { id: 5, generation: 1 };
    l.vaultGeneration = 2;
    l.runQueuedScalablePostbox();
    assert.equal(l.scalablePostboxAfterSync, null);
    assert.equal(l.policyCallbacks.length, 0);
    // a sync started while the policy was checked: queued again
    const r = modelRun();
    r.connections = [scalable];
    r.runScalablePostbox(5, true);
    r.syncingConnectionID = 9;
    r.flushPolicy();
    eq(r.scalablePostboxAfterSync, { id: 5, generation: 1 });
    assert.equal(r.calls.some(c => c[0] === "requestSyncChecked"), false);
    // „Alle abbrechen“ and the lock drop it too
    assert.match(extract(model, "cancelSync"), /scalablePostboxAfterSync = null/);
    assert.match(extract(model, "endBankDialogsForLock"), /scalablePostboxAfterSync = null/);
    assert.match(model, /onScalablePostboxCanRunChanged: if \(scalablePostboxCanRun\) Qt\.callLater\(runQueuedScalablePostbox\)/);
});

test("„Alle abbrechen“ or the lock while the hand-over's policy check runs: no Postfach fetch", () => {
    for (const cancel of ["cancelSync", "endBankDialogsForLock"]) {
        assert.match(extract(model, cancel), /scalableHandoffEpoch\+\+/, cancel);
        const m = modelRun();
        m.connections = [scalable];
        m.webLoginConnection = scalable;
        m.applyScalableWebSession(scalable, "token-1");
        m.scalableHandoffEpoch++;   // what the cancel does
        m.flushPolicy();
        assert.equal(m.calls.some(c => c[0] === "requestSyncChecked"), false, cancel);
        assert.equal(m.scalablePostboxAfterSync, null, cancel);
    }
    // a batch (or its prompt) that started meanwhile and still runs: queued behind it, not started inside it
    for (const meanwhile of [m => { m.syncBatchTotal = 3 }, m => { m.pendingLogin = { id: 8 } },
                             m => { m.activeChallenge = {} }, m => { m.webLoginConnection = { id: 8 } }]) {
        const m = modelRun();
        m.connections = [scalable];
        m.webLoginConnection = scalable;
        m.applyScalableWebSession(scalable, "token-1");
        meanwhile(m);
        m.flushPolicy();
        assert.equal(m.calls.some(c => c[0] === "requestSyncChecked"), false);
        eq(m.scalablePostboxAfterSync, { id: 5, generation: 1 });
    }
});

test("as the waiting login of „Alle abrufen“ the hand-over fetches at once, a block or failure skips it", () => {
    const b = modelRun();
    b.connections = [scalable];
    b.webLoginConnection = scalable;
    b.syncBatchTotal = 3;
    b.applyScalableWebSession(scalable, "token-1");
    b.flushPolicy();
    eq(b.calls.at(-1), ["requestSyncChecked", 5, 5, 5]);
    // blocked by the banking policy: skipped, the batch goes on
    const g = modelRun({ gate: { title: "gesperrt", all: false } });
    g.connections = [scalable];
    g.webLoginConnection = scalable;
    g.syncBatchTotal = 3;
    g.applyScalableWebSession(scalable, "token-1");
    g.flushPolicy();
    eq(g.syncBatchSkipped, ["Depot (Sicherheitssperre)"]);
    eq(g.calls.at(-1), ["syncNextInQueue"]);
    // the core refused the session: error, and the batch goes on
    const f = modelRun({ coreFails: "apply_scalable_web_session" });
    f.connections = [scalable];
    f.webLoginConnection = scalable;
    f.syncBatchTotal = 3;
    f.applyScalableWebSession(scalable, "token-1");
    eq(f.calls.at(-1), ["skipPrompt", 5]);
});

test("a refused session closes the window with an error instead of reopening it", () => {
    const m = modelRun({ coreFails: "apply_scalable_web_session" });
    m.connections = [scalable];
    m.webLoginConnection = scalable;
    m.applyScalableWebSession(scalable, "token-1");
    assert.equal(m.webLoginConnection, null);
    assert.equal(m.errorTitle, "Anmeldung konnte nicht übernommen werden");
    assert.equal(m.calls.some(c => c[0] === "requestSyncChecked" || c[0] === "setComdirectPostbox"), false);
    assert.equal(m.policyCallbacks.length, 0);
});

test("a hand-over for a window that is no longer this login's does nothing", () => {
    const m = modelRun();
    m.connections = [scalable];
    m.webLoginConnection = { id: 9, connector: "TradeRepublic" };
    m.applyScalableWebSession(scalable, "token-1");
    eq(m.calls, []);
    assert.equal(m.webLoginConnection.id, 9);
    m.cancelScalableWebLogin(scalable);
    assert.equal(m.webLoginConnection.id, 9);
    // „Abbrechen“ of its own window is the Mac's cancelWebLogin(): in „Alle abrufen“ it skips the login
    m.webLoginConnection = scalable;
    m.cancelScalableWebLogin(scalable);
    assert.equal(m.webLoginConnection, null);
    eq(m.calls.filter(c => c[0] === "cancelWebLogin"), [["cancelWebLogin", 5]]);
    assert.match(extract(model, "cancelWebLogin"), /skipPrompt\(c\)/);
    assert.match(flow, /function cancel\(\) \{ settleTimer\.stop\(\); AppModel\.cancelScalableWebLogin\(connection\) \}/);
});

test("a session the server refused reopens the browser login, not right after a hand-over", () => {
    const m = modelRun();
    const refused = { postbox_documents: null };
    assert.equal(m.reopensScalableLogin(scalable, refused, false), true);
    assert.equal(m.reopensScalableLogin(scalable, { postbox_documents: undefined }, false), true);
    // fresh from the window (loop guard), documents came, a session is left, another window, another bank
    assert.equal(m.reopensScalableLogin(scalable, refused, true), false);
    assert.equal(m.reopensScalableLogin(scalable, { postbox_documents: 0 }, false), false);
    m.session = true;
    assert.equal(m.reopensScalableLogin(scalable, refused, false), false);
    m.session = false;
    m.webLoginConnection = { id: 9 };
    assert.equal(m.reopensScalableLogin(scalable, refused, false), false);
    m.webLoginConnection = null;
    assert.equal(m.reopensScalableLogin({ id: 3, connector: "FinTsGeneric" }, refused, false), false);
    // onSyncFinished takes the flag once and asks this check
    assert.match(model, /const justApplied = scalableWebSessionJustAppliedID === connection\.id\s+if \(justApplied\) scalableWebSessionJustAppliedID = null/);
    assert.match(model, /if \(reopensScalableLogin\(connection, s, justApplied\)\) \{\s+toast = postboxNote\(s, connection\)\s+webLoginConnection = connection/);
});

test("removing the login drops its web session; prompts, cancel and lock clear the loop flag", () => {
    const removed = extract(model, "removeConnection");
    assert.match(removed, /if \(kind === "ScalableCapital"\) clearScalableWebSession\(id\)/);
    const m = modelRun();
    m.clearScalableWebSession = extract(model, "clearScalableWebSession");
    vm.runInContext(m.clearScalableWebSession, m);
    m.clearScalableWebSession(5);
    eq(m.calls.map(c => c[0]), ["clear_scalable_web_session", "web_clear_cookies"]);
    eq(m.calls[0][1], { connection_id: 5 });
    for (const f of ["cancelSync", "skipPrompt", "finishSync", "endBankDialogsForLock"])
        assert.match(extract(model, f), /scalableWebSessionJustAppliedID = null/, f);
});

test("Scalable cookies are never kept in `web.secret_cookies` (the core holds the session)", () => {
    const m = modelRun();
    assert.equal(m.keepsWebCookies(scalable), false);
    m.saveWebCookies(scalable);
    assert.equal(m.restoreWebCookies(scalable), 0);
    eq(m.calls, []);
    const tr = { id: 2, connector: "TradeRepublic" };
    assert.equal(m.keepsWebCookies(tr), true);
    m.saveWebCookies(tr);
    assert.equal(m.calls[0][0], "web_save_cookies");
    // the profile is cleared without naming a login: nothing in the vault is touched
    m.calls = [];
    m.clearScalableWebData();
    eq(m.calls[0][1], { domains: ["de.scalable.capital", "scalable.capital"], name: null, connection_id: null });
    // … and Rust refuses both calls for the Scalable hosts on its own
    assert.match(blockAfter(rust, '"web_save_cookies" =>'), /if is_scalable_login\(&domains\) \{\s*return ok\(false\);/);
    assert.match(blockAfter(rust, '"web_restore_cookies" =>'), /if is_scalable_login\(&domains\) \{\s*return ok\(0\);/);
});

test("the Rust bridge exposes the Postfach calls and pins the hand-over to its vault", () => {
    for (const m of ["set_scalable_cost_info(connection_id, enabled)", "scalable_cost_info_enabled(connection_id)",
                     "has_scalable_web_session(connection_id)", "clear_scalable_web_session(connection_id)"])
        assert.ok(dispatch.includes(m), m);
    assert.match(rust, /"apply_scalable_web_session" => pinned_write\(/);
    assert.match(rust, /const SCALABLE_COOKIE_HOSTS: \[&str; 2\] = \["scalable\.capital", "de\.scalable\.capital"\];/);
    for (const name of ["scalableCostInfo", "setScalableCostInfo", "scalableWebSessionActive", "clearScalableWebSession",
                        "fetchScalablePostbox", "applyScalableWebSession"])
        assert.ok(model.includes(`function ${name}(`), name);
});

// MARK: - settings and documents

test("„Postfach“ in the login's settings, with its buttons routed through saveThen", () => {
    const section = blockAfter(edit, "SettingsFormSection {", edit.lastIndexOf("SettingsFormSection {", edit.indexOf("id: scalablePostbox")));
    assert.match(section, /visible: sheet\.isScalable/);
    assert.match(section, /qsTr\("Postfach abrufen"\)/);
    assert.match(section, /qsTr\("Order-Kosteninformationen \(Ex-ante\) mit abrufen"\)/);
    assert.match(section, /label: qsTr\("Sitzung"\)/);
    assert.match(section, /sheet\.saveThen\(c => AppModel\.fetchScalablePostbox\(c, false\), true\)/);
    assert.match(section, /sheet\.saveThen\(c => AppModel\.fetchScalablePostbox\(c, true\), true\)/);
    assert.match(section, /AppModel\.clearScalableWebSession\(sheet\.connection\.id\)/);
    assert.match(section, /Wird nicht abgerufen, solange „Dokumente abrufen“ oben ausgeschaltet ist\./);
    // both switches are off while „Dokumente abrufen“ is
    assert.equal((section.match(/enabled: !sheet\.documentsBlocked/g) || []).length, 2);
    assert.match(section, /AppModel\.syncBatchTotal <= 1 && !AppModel\.isDemo && !sheet\.documentsBlocked/);
    assert.match(section, /bis Scalable sie bei einem Abruf ablehnt oder Sie sie löschen\./);
    assert.match(edit, /\|\| isScalable \? AppModel\.comdirectPostbox\(connection\.id\)/);
});

test("the account's documents sheet has no „automatisch beim Sync“ for Scalable", () => {
    assert.match(docs, /readonly property bool scalable: account !== null && account\.connector === "ScalableCapital"/);
    assert.match(docs, /visible: !sheet\.advanzia && !sheet\.scalable && sheet\.canFetch/);
    assert.match(docs, /!sheet\.scalable \|\| \(AppModel\.webLoginConnection === null && AppModel\.syncBatchTotal <= 1\)/);
});
