// The Linux EquatePlus flow (GiroCrabLinux/qml/EquatePlusWebLoginFlow.qml) runs exactly the
// scripts of EquatePlusUI.swift, and they work when run as the Linux browser sheet runs them
// (page world, `runAsync` = an async function body). Synthetic data only; the full script
// tests are GiroCrabApp/Tools/test-equateplus.mjs.
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const vm = require('node:vm');
const {webcrypto} = require('node:crypto');

const {pathToFileURL} = require('node:url');
const read = p => readFileSync(new URL(p, pathToFileURL(__filename)), 'utf8');
const swift = read('../GiroCrabApp/Sources/GiroCrabUI/EquatePlusUI.swift');
const qml = read('../GiroCrabLinux/qml/EquatePlusWebLoginFlow.qml');
const linux = Object.fromEntries([...qml.matchAll(/readonly property string (\w+): `((?:\\[\s\S]|[^`\\])*)`/g)]
  .map(m => [m[1], vm.runInNewContext('`' + m[2] + '`')]));
const dedent = (s, n) => s.split('\n').map(l => l.startsWith(' '.repeat(n)) ? l.slice(n) : l.trimStart()).join('\n');

test('the Linux flow runs exactly the scripts of the Swift file', () => {
  const hook = swift.match(/static let hook = #"""\n([\s\S]*?)\n    """#/)[1];
  const guard = swift.match(/let guardScript = """\n([\s\S]*?)\n        """/)[1];
  const probe = swift.match(/static let probe = "([^"\n]*)"/)[1];
  const collect = swift.match(/callAsyncJavaScript\(\n\s*"([^"\n]*collect\(debug\);)"/)[1];
  assert.deepEqual(Object.keys(linux).sort(), ['collect', 'guard', 'hook', 'probe']);
  const expected = {hook: dedent(hook, 4), guard: dedent(guard, 8), probe, collect};
  for (const name of Object.keys(expected))
    assert.equal(linux[name], expected[name], `${name} differs: run python3 -I scripts/gen-equateplus-qml.py`);
});

const profile = {participant: {userId: 'test-user'}, reportingCurrency: {code: 'EUR'}, privateAddress: 'do not export'};
function portal(host = 'www.equateplus.com') {
  const calls = [];
  const document = {scripts: [{textContent: 'csrfRegisterAjax("csrfpId", "bootstrap-csrf");'}], login: false,
    querySelector(selector) { return selector === '#loginForm' && this.login ? {} : null; }};
  class XHR { open() {} setRequestHeader() {} addEventListener() {} }
  const json = data => new Response(JSON.stringify(data), {headers: {'content-type': 'application/json'}});
  const context = vm.createContext({URL, Headers, Request, Response, AbortController, crypto: webcrypto, setTimeout, clearTimeout, btoa,
    location: new URL('https://' + host + '/EquatePlusParticipant2/'), document, XMLHttpRequest: XHR,
    fetch: async (url, init = {}) => {
      const u = new URL(url, 'https://' + host);
      calls.push({u, init});
      if (u.pathname.endsWith('user/get')) return json(profile);
      if (u.pathname.endsWith('planSummary/get')) return json({entries: [{id: 'test-plan', planModuleId: 'test-module', name: 'Test Programm'}]});
      if (u.pathname.endsWith('planDetails/get')) return json({name: 'Test Programm', planModuleId: 'test-module', secret: 'do not export',
        totals: [{type: 'TOTAL', quantity: {amount: 1.25}, value: {amount: 125}}],
        entries: [{vehicle: 'TEST', productType: 'RSU', marketPrice: {amount: 100, unit: {code: 'EUR'}}, canTrade: false,
          entries: [{VEHICLE: 'Test RSU', LOCKED_QTY: {amount: 1.25}}]}]});
      if (u.pathname.endsWith('documents/library')) return json({documents: [{id: 'doc1', date: '2011-05-26T00:00:00',
        description: 'Test', documentType: 'Dividendenbestätigung', plan: null, url: '/services/statements/download?documentId=doc1'}]});
      if (u.pathname.endsWith('/download')) return new Response(new TextEncoder().encode('%PDF-1.4 test'), {headers: {'content-type': 'application/pdf'}});
      return json({ok: true});
    }});
  vm.runInContext('window = globalThis', context);
  // WebLoginSheet.addScript: user script at document creation in the main (page) world
  vm.runInContext(linux.hook, context);
  // WebLoginSheet.runAsync: the body runs as an async function with the arguments as parameters
  const runAsync = (body, args = {}) => vm.runInContext(
    `(async function(${Object.keys(args).join(',')}){\n${body}\n})(${Object.values(args).map(v => JSON.stringify(v)).join(',')})`, context);
  return {runAsync, document, calls};
}

test('probe, holdings and documents as the Linux flow calls them', async () => {
  const {runAsync, document, calls} = portal();
  document.login = true;
  assert.equal(await runAsync(linux.probe), false, 'no probe on a login or 2FA form');
  assert.equal(calls.length, 0);
  document.login = false;
  assert.equal(await runAsync(linux.probe), true);
  const snapshot = await runAsync(linux.collect, {debug: false});
  assert(!snapshot.includes('"shape"'));
  assert((await runAsync(linux.collect, {debug: true})).includes('"shape":{"VEHICLE":"","LOCKED_QTY":{"amount":0}}'));
  assert.equal(typeof snapshot, 'string');
  assert(!snapshot.includes('do not export') && !snapshot.includes('bootstrap-csrf'));
  assert.equal(JSON.parse(snapshot).plans[0].details.entries[0].entries[0].LOCKED_QTY.amount, 1.25);
  const list = JSON.parse(await runAsync(linux.guard + 'return await window.__gcEquatePlus.documents();'));
  const pdf = await runAsync(linux.guard + 'return await window.__gcEquatePlus.pdf(url);', {url: list[0].url});
  assert.equal(Buffer.from(pdf, 'base64').toString('latin1'), '%PDF-1.4 test');
});

test('the guard refuses a page that is not signed in', async () => {
  const {runAsync} = portal();
  await assert.rejects(runAsync(linux.guard + 'return "x";'), /EquatePlus: Bitte erneut anmelden\./);
  assert.equal(await runAsync(linux.collect, {debug: false}), 'failure:signed-out');
});

test('the hook stays out of foreign hosts', async () => {
  for (const host of ['evil.example', 'www.equateplus.com.evil.example']) {
    const {runAsync} = portal(host);
    assert.equal(await runAsync('return typeof window.__gcEquatePlus;'), 'undefined');
    await assert.rejects(runAsync(linux.guard + 'return "x";'), /Bitte erneut anmelden/);
  }
});

test('a failed fetch names the reason of the core or a fixed cause, never raw text', () => {
  const {importNotice, portalNotice} = flow();
  assert.equal(importNotice({kind: 'Bank', code: 'EQUATEPLUS_PRICE_MISSING', message: 'Testgrund'}), 'Testgrund');
  assert(!importNotice({kind: '', message: 'geheim'}).includes('geheim'));
  const general = portalNotice(undefined);
  for (const unknown of ['failure:unknown', 'failure:http-1234', 'SyntaxError: "HTTP 123 anmelden failure:http-123" is not valid JSON'])
    assert.equal(portalNotice(unknown), general);
  assert.equal(portalNotice('failure:http-500'), general + ' (HTTP 500)');
  assert.equal(portalNotice('failure:details'), general + ' (unvollständige Programmdetails)');
});

// The functions of the QML flow with a stand-in for AppModel; `calls` records what reaches a vault.
function flow(result, AppModel = {}) {
  const functions = qml.match(/\n    function (?:importNotice|portalNotice|start|startDocuments|endRun)\([\s\S]*?\n    }/g).join('');
  const calls = [];
  Object.assign(AppModel, {vaultGeneration: 1, depotDebug: () => false, syncLogVersion: 0, core() {}, reloadAll() {}, checkPendingAccountSelection() {},
    parseCoreError: e => e, logSync: (...a) => calls.push(['log', ...a]),
    coreAsync: (method, args, done, failed) => { calls.push([method]); failed({code: 'EQUATEPLUS_STORE', message: 'Testgrund'}); }});
  const connection = {id: 7};
  AppModel.webLoginConnection = connection;
  const context = vm.createContext({AppModel, calls, qsTr: text => text, generation: 0, connection, cancelled: {},
    guard: '', collect: '', running: false, notice: '', progress: '', run: () => result});
  vm.runInContext(functions, context);
  return context;
}
const settle = () => new Promise(resolve => setTimeout(resolve, 5));

test('a failed fetch is logged once, and never in another vault', async () => {
  const failed = flow(Promise.resolve('failure:http-500'));
  failed.start(); await settle();
  assert.deepEqual(failed.calls, [['log', 7, 'Error', failed.notice, 0, 'Manual']]);
  assert(failed.notice.endsWith('(HTTP 500)') && !failed.running);
  const rejected = flow(Promise.resolve('{}'));
  rejected.start(); await settle();
  assert.deepEqual(rejected.calls, [['import_equateplus_snapshot']], 'the core logs its reason itself');
  assert.equal(rejected.notice, 'Testgrund');
  for (const result of ['failure:http-500', '{}']) {
    const AppModel = {};
    const switched = flow(Promise.resolve(result), AppModel);
    switched.start(); AppModel.vaultGeneration++; await settle();
    assert.deepEqual(switched.calls, [], 'neither logged nor imported');
    assert(switched.notice !== '' && !switched.running);
  }
});

test('a vault switch closes the login first, and a later click does nothing', async () => {
  const model = read('../GiroCrabLinux/qml/AppModel.qml');
  const functions = model.match(/\n    function (?:openDemo|useVault|endWebLoginForSwitch|cancelWebLogin|skipPrompt|resetSyncBatch)\([^\n]*(?:\}|\{[\s\S]*?\n    \})(?=\n)/g).join('');
  for (const change of ['openDemo()', 'useVault(false)']) {
    const AppModel = {}, app = flow(Promise.resolve('failure:http-500'), AppModel), order = [];
    const context = vm.createContext({order, webLoginConnection: AppModel.webLoginConnection, syncBatchTotal: 2, syncQueue: [{id: 8}],
      syncNextInQueue: () => order.push('next login'), run: f => f(), reloadAll() {},
      core: method => order.push(method + (context.webLoginConnection === null ? ' after closing' : ' with open login')),
      vaultSwitched: () => { AppModel.vaultGeneration++; }});
    vm.runInContext(functions + '\n' + change, context);
    assert.deepEqual(order, [change === 'openDemo()' ? 'open_demo after closing' : 'use_own after closing']);
    assert.equal(context.syncQueue.length, 0, 'the rest of the batch belongs to the old vault');
    AppModel.webLoginConnection = context.webLoginConnection;
    app.start(); app.startDocuments(); await settle();
    assert.deepEqual(app.calls, []);
    assert(!app.running);
  }
});

test('everything handed to the core is bound to the vault the run started in', async () => {
  for (const [begin, results] of [['start', ['{}']], ['startDocuments', ['[]', 'cGRm']]]) {
    const AppModel = {}, app = flow(null, AppModel), handed = [];
    let vault = 'first';
    // the vault changes right after the start: the core must still get the first one
    AppModel.core = method => method === 'refund_vault_identity' ? vault : undefined;
    AppModel.coreAsync = (method, args, done) => { handed.push([method, args.vault_identity]); done({accounts_updated: 1}); };
    AppModel.corePromise = async (method, args) => {
      handed.push([method, args.vault_identity]);
      return method === 'pending_equateplus_documents' ? ['{"url":"/x"}'] : true;
    };
    const text = {arg: () => text};
    Object.assign(app, {run: async () => results.shift(), close() {}, finish() {}, qsTr: () => text});
    app[begin](); vault = 'second'; await settle();
    assert.deepEqual(handed, begin === 'start' ? [['import_equateplus_snapshot', 'first']]
      : [['pending_equateplus_documents', 'first'], ['import_equateplus_document', 'first']]);
  }
});
