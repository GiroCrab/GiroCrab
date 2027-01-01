// Run the actual page script embedded in CommerzbankCardsUI.swift against a fake portal.
// Invented data only.
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const vm = require('node:vm');
const source = readFileSync(new URL('../GiroCrabApp/Sources/GiroCrabUI/CommerzbankCardsUI.swift', `file://${__filename}`), 'utf8');
const hook = source.match(/static let hook = #"""\n([\s\S]*?)\n    """#/)[1];
const probe = source.match(/static let probe = #"""\n([\s\S]*?)\n    """#/)[1];
const portal = 'https://firmenkartenportal.commerzbank.com';
const TOKEN = 'Bearer synthetic-test-token';

/// A page with the hook installed. `server(request)` answers {status, body}; `clock` is the time.
function page(server, origin = portal, clock = Date.now) {
  const log = [];
  class XHR {
    constructor() { this.listeners = []; this.headers = {}; this.status = 0; this.responseText = ''; }
    open(method, url) { this.method = method; this.url = new URL(url, origin + '/').href; }
    setRequestHeader(name, value) { this.headers[name] = value; }
    addEventListener(type, f) { if (type === 'load') this.listeners.push(f); }
    abort() { if (this.onabort) this.onabort(); }
    send(body) {
      const request = {method: this.method, path: new URL(this.url).pathname.replace('/api/services/', ''),
        headers: this.headers, body: body ? JSON.parse(body) : null};
      log.push(request);
      Promise.resolve().then(async () => {
        const answer = server(request);
        if (answer.after) await answer.after;   // a late answer
        if (answer.event) return this['on' + answer.event]();   // 'error', 'timeout', 'abort'
        this.status = answer.status;
        this.responseText = typeof answer.body === 'string' ? answer.body : JSON.stringify(answer.body);
        for (const f of this.listeners) f.call(this);
        if (this.onload) this.onload();
      });
    }
  }
  const window = {};
  class PageDate extends Date { constructor(...args) { super(...(args.length ? args : [clock()])); } }
  const context = vm.createContext({window, Date: PageDate, location: {origin, href: origin + '/'}, XMLHttpRequest: XHR, URL,
    setTimeout: f => setTimeout(f, 0)});
  vm.runInContext(hook, context);
  return {
    window, log,
    ready: () => vm.runInContext(probe, context),
    // the portal's own request for the booking list of the card it shows
    portalLoadsList: (headers, responseType = '') => new Promise(resolve => {
      const x = new XHR();
      x.responseType = responseType;
      x.open('POST', '/api/services/transaction/transactions');
      for (const [name, value] of Object.entries(headers)) x.setRequestHeader(name, value);
      x.onload = resolve;
      x.send(JSON.stringify({cardId: 0, dateFrom: 'a', dateTo: 'b', merchantName: 'suchwort', pageLimit: 15, pageNumber: 1}));
    }),
    collect: async () => JSON.parse(await window.__gcCobaCards.collect()),
  };
}

const booking = n => ({transactionId: String(100000000000 + n), transactionStatus: 'R', transactionDescription: 'Kartenzahlung',
  cardIdOriValue: '0002', cardIdValue: '0002',
  merchant: {merchantCode: 'DO NOT EXPORT', merchantLocation: 'MUSTERSTADT', merchantName: 'BEISPIEL ' + n, merchantNation: 'USA'},
  originalCurrencyAmount: {amount: 10 + n, currency: 'USD', value: String(10 + n)},
  chargeCurrencyAmount: {amount: 9 + n, currency: 'EUR', value: String(9 + n)},
  transactionDate: '2026-03-04T17:05:12', category: 'WORK', exchange: '1.0584',
  fee: {amount: 0.15, currency: 'EUR', value: '0.15'}, accountingDate: '2026-03-05', searchDate: '2026-03-05'});
const cardContext = (id, last4, status) => ({cardId: id, cardContext: {cardInfo: {card: {id, pan: last4}, validityStatus: status,
  panAlias: '990000000000000' + id, spentCard: '1.123,45', usageLimit: '5.000,00',
  holderName: 'DO NOT EXPORT', expirationDate: '2030-01-01T00:00:00.000+0100'}}});
const days = body => {
  const parse = s => Date.parse(s.replace(/([+-]\d\d)(\d\d)$/, '$1:$2'));
  return (parse(body.dateTo) - parse(body.dateFrom)) / 86400000;
};
/// Card 0 is blocked and the one the portal shows, card 1 is its active replacement.
function server(state) {
  return request => {
    if (request.headers.Authorization !== TOKEN) return {status: 401, body: {errcode: '401'}};
    if (request.path === 'login/auth/user-status') return {status: 200, body: Object.assign(cardContext(0, '0001', 'BLOCKED'),
      {userInfo: {email: 'do-not-export@example.com', cards: state.cards || [{id: 0, pan: '0001'}, {id: 1, pan: '0002'}]}})};
    if (request.path === 'card-service/card/card-context-by-id') {
      if (state.contextFails === request.body.cardId) return {status: 500, body: {}};
      return {status: 200, body: request.body.cardId ? cardContext(request.body.cardId, '000' + (request.body.cardId + 1), state.second || 'ACTIVE') : cardContext(0, '0001', 'BLOCKED')};
    }
    if (request.path === 'transaction/transactions') {
      if (state.event) return {event: state.event};
      if (days(request.body) > (state.maxDays || 1000) + 1) return {status: state.refusal || 400, body: {errcode: 'x'}};
      if (state.unauthorizedAtPage === request.body.pageNumber) return {status: 401, body: {}};
      if (state.listFails?.includes(request.body.cardId)) return {status: 500, body: {}};
      if (state.broken) return {status: 200, body: {transactions: 'nein'}};
      const rows = state.emptyOver && days(request.body) > state.emptyOver ? [] : state.rows;
      const p = request.body.pageNumber, n = request.body.pageLimit;
      const answered = state.answers ? state.answers(request.body) : request.body.cardId;
      return {status: 200, body: {cardId: answered, transactions: rows.slice((p - 1) * n, p * n), pageNumber: p, pageLimit: n, nextPage: p + 1}};
    }
    return {status: 404, body: {}};
  };
}
const rows = count => Array.from({length: count}, (_, i) => booking(i + 1));
const lists = p => p.log.filter(r => r.path === 'transaction/transactions');
/// The ranges asked for, in calendar days: the clock change does not matter.
const ranges = p => lists(p).map(r => {
  const [from, to] = [r.body.dateFrom, r.body.dateTo].map(s => Date.parse(s.slice(0, 10) + 'T00:00:00Z'));
  return (to - from) / 86400000;
});

test('ready only after the portal loaded its booking list', async () => {
  const p = page(server({rows: rows(3)}));
  assert.equal(p.ready(), false);
  await assert.rejects(p.window.__gcCobaCards.collect(), /erneut anmelden/);
  await p.portalLoadsList({Authorization: 'wrong'});
  assert.equal(p.ready(), false);
  await p.portalLoadsList({Authorization: TOKEN});
  assert.equal(p.ready(), true);
});

test('fetches the active card page by page with the portal headers and restores the shown card', async () => {
  const p = page(server({rows: rows(33), maxDays: 60}));
  await p.portalLoadsList({Authorization: TOKEN, application: 'CoBa', 'Content-Type': 'application/json'});
  p.log.length = 0;
  const snapshot = await p.collect();
  assert.deepEqual(p.log.map(r => [r.method, r.path, r.body?.cardId ?? null, r.body?.pageNumber ?? 0]), [
    ['GET', 'login/auth/user-status', null, 0],
    ['POST', 'card-service/card/card-context-by-id', 1, 0],
    ['POST', 'transaction/transactions', 1, 1],   // 90 days: refused
    ['POST', 'transaction/transactions', 1, 1], ['POST', 'transaction/transactions', 1, 2], ['POST', 'transaction/transactions', 1, 3],
    ['POST', 'card-service/card/card-context-by-id', 0, 0]]);
  assert.deepEqual(ranges(p), [90, 30, 30, 30]);
  assert.ok(p.log.every(r => r.headers.Authorization === TOKEN && r.headers.application === 'CoBa'));
  assert.ok(lists(p).every(r => !('merchantName' in r.body) && r.body.pageLimit === 15), 'a search word is not taken over');
  assert.match(lists(p)[0].body.dateFrom, /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}[+-]\d{4}$/);
  assert.equal(snapshot.version, 1);
  assert.match(snapshot.fetchedOn, /^\d{4}-\d\d-\d\d$/);
  assert.deepEqual(snapshot.cards[0], {index: 0, id: '9900000000000000', last4: '0001', status: 'BLOCKED', currency: 'EUR',
    spent: '1.123,45', limit: '5.000,00'});
  assert.equal(snapshot.cards[1].transactions.length, 33);
  assert.deepEqual(snapshot.cards[1].transactions[0], {id: '100000000001', status: 'R', description: 'Kartenzahlung', cardLast4: '0002',
    merchant: 'BEISPIEL 1', location: 'MUSTERSTADT', nation: 'USA', amount: 10, currency: 'EUR', originalAmount: 11,
    originalCurrency: 'USD', fee: 0.15, feeCurrency: 'EUR', transactionDate: '2026-03-04T17:05:12', accountingDate: '2026-03-05'});
  const text = JSON.stringify(snapshot);
  for (const secret of ['DO NOT EXPORT', 'do-not-export', 'synthetic-test-token', '2030-01-01']) assert.ok(!text.includes(secret), secret);
});

test('uses a shorter range when the longest one is empty and accepts a card without bookings', async () => {
  const p = page(server({rows: rows(33), emptyOver: 60}));
  await p.portalLoadsList({Authorization: TOKEN});
  p.log.length = 0;
  assert.equal((await p.collect()).cards[1].transactions.length, 33);
  assert.equal(lists(p).length, 1 + 3);
  // a list of exactly one full page ends with an empty page
  const full = page(server({rows: rows(15)}));
  await full.portalLoadsList({Authorization: TOKEN});
  assert.equal((await full.collect()).cards[1].transactions.length, 15);
  const none = page(server({rows: []}));
  await none.portalLoadsList({Authorization: TOKEN});
  none.log.length = 0;
  assert.equal((await none.collect()).cards[1].transactions.length, 0);
  assert.deepEqual(ranges(none), [90, 30], 'every range is asked once');
});

test('reports refused ranges, a lost session and broken answers', async () => {
  const refused = page(server({rows: rows(3), maxDays: 5}));
  await refused.portalLoadsList({Authorization: TOKEN});
  await assert.rejects(refused.window.__gcCobaCards.collect(), /nicht vollständig/);
  assert.equal(refused.ready(), true);
  const lost = page(server({rows: rows(33), unauthorizedAtPage: 2}));
  await lost.portalLoadsList({Authorization: TOKEN});
  await assert.rejects(lost.window.__gcCobaCards.collect(), /HTTP 401/);
  assert.equal(lost.ready(), false);
  const state = {rows: []};
  const broken = page(server(state));
  await broken.portalLoadsList({Authorization: TOKEN});
  state.broken = true;
  await assert.rejects(broken.window.__gcCobaCards.collect(), /Ungültige Umsatzliste/);
  const html = page(request => request.path === 'login/auth/user-status' ? {status: 200, body: '<html>'} : server({rows: []})(request));
  await html.portalLoadsList({Authorization: TOKEN});
  await assert.rejects(html.window.__gcCobaCards.collect(), /Ungültige Antwort/);
});

test('one shown card needs no card switch; without an active card the blocked ones are fetched', async () => {
  const single = page(server({rows: rows(3), cards: [{id: 0, pan: '0001'}]}));
  await single.portalLoadsList({Authorization: TOKEN});
  single.log.length = 0;
  const one = await single.collect();
  assert.ok(!single.log.some(r => r.path === 'card-service/card/card-context-by-id'));
  assert.equal(one.cards.length, 1);
  assert.equal(one.cards[0].transactions.length, 3);
  const blocked = page(server({rows: rows(3), second: 'BLOCKED'}));
  await blocked.portalLoadsList({Authorization: TOKEN});
  assert.ok((await blocked.collect()).cards.every(c => Array.isArray(c.transactions)));
});

test('a card that fails is marked and the others are fetched', async () => {
  const cards = [{id: 0, pan: '0001'}, {id: 1, pan: '0002'}, {id: 2, pan: '0003'}];
  const list = page(server({rows: rows(3), cards, listFails: [2]}));
  await list.portalLoadsList({Authorization: TOKEN});
  const one = await list.collect();
  assert.equal(one.cards[1].transactions.length, 3);
  assert.equal(one.cards[2].failed, true);
  assert.equal(one.cards[2].transactions, undefined);
  const context = page(server({rows: rows(3), cards, contextFails: 1}));
  await context.portalLoadsList({Authorization: TOKEN});
  const two = await context.collect();
  assert.deepEqual(two.cards[1], {index: 1, last4: '0002', failed: true});
  assert.equal(two.cards[2].transactions.length, 3);
  // no card left, or only a blocked one next to a card that was not read
  const all = page(server({rows: rows(3), cards, listFails: [1, 2]}));
  await all.portalLoadsList({Authorization: TOKEN});
  await assert.rejects(all.window.__gcCobaCards.collect(), /HTTP 500/);
  assert.deepEqual([all.log.at(-1).path, all.log.at(-1).body.cardId], ['card-service/card/card-context-by-id', 0],
    'the shown card is restored after a failure too');
  const unknown = page(server({rows: rows(3), contextFails: 1}));
  await unknown.portalLoadsList({Authorization: TOKEN});
  await assert.rejects(unknown.window.__gcCobaCards.collect(), /HTTP 500/);
});

test('a list longer than the page limit is an error, not a shorter history', async () => {
  const p = page(server({rows: rows(3001)}));
  await p.portalLoadsList({Authorization: TOKEN});
  p.log.length = 0;
  await assert.rejects(p.window.__gcCobaCards.collect(), /nicht vollständig/);
  assert.equal(lists(p).length, 200, 'no shorter range is tried');
});

test('a closed window ends the collection and the request under way', async () => {
  let p, seen = 0;
  const answer = server({rows: rows(33), cards: [{id: 0, pan: '0001'}, {id: 1, pan: '0002'}, {id: 2, pan: '0003'}]});
  p = page(request => {
    if (request.path === 'transaction/transactions' && request.body.cardId === 1 && ++seen === 2) p.window.__gcCobaCards.stop();
    return answer(request);
  });
  await p.portalLoadsList({Authorization: TOKEN});
  p.log.length = 0;
  await assert.rejects(p.window.__gcCobaCards.collect(), /abgebrochen/);
  assert.equal(lists(p).length, 2, 'neither the next page nor the next card is asked for');
  assert.equal(p.log.at(-1).path, 'transaction/transactions');
  // closing is final
  assert.equal(p.ready(), false);
  p.log.length = 0;
  await assert.rejects(p.window.__gcCobaCards.collect(), /abgebrochen/);
  assert.equal(p.log.length, 0);
});

test('a window closed during the very last page hands over nothing', async () => {
  let p;
  const answer = server({rows: rows(3), cards: [{id: 0, pan: '0001'}]});
  p = page(request => {
    if (request.path === 'transaction/transactions' && request.body.dateFrom !== 'a') p.window.__gcCobaCards.stop();
    return answer(request);
  });
  await p.portalLoadsList({Authorization: TOKEN});
  await assert.rejects(p.window.__gcCobaCards.collect(), /abgebrochen/);
});

test('only a refused range is shortened silently; a server error is marked, a rate limit is an error', async () => {
  // the longest range is one the portal answers: an ordinary fetch reports nothing
  const usual = page(server({rows: rows(3), maxDays: 90, refusal: 503}));
  await usual.portalLoadsList({Authorization: TOKEN});
  usual.log.length = 0;
  const full = (await usual.collect()).cards[1];
  assert.equal(full.shortened, undefined);
  assert.equal(full.days, 90, 'the core compares the covered days with the last fetch');
  assert.deepEqual(ranges(usual), [90]);
  // no bookings at all: the longest range answered is the one covered
  const none = page(server({rows: []}));
  await none.portalLoadsList({Authorization: TOKEN});
  assert.equal((await none.collect()).cards[1].days, 90);
  const run = async refusal => {
    const p = page(server({rows: rows(3), maxDays: 60, refusal}));
    await p.portalLoadsList({Authorization: TOKEN});
    return p;
  };
  const refused = (await (await run(400)).collect()).cards[1];
  assert.equal(refused.shortened, undefined);
  assert.equal(refused.days, 30);
  const failed = (await (await run(503)).collect()).cards[1];
  assert.equal(failed.shortened, true);
  assert.equal(failed.days, 30);
  assert.equal(failed.transactions.length, 3);
  await assert.rejects((await run(429)).window.__gcCobaCards.collect(), /HTTP 429/);
});

test('a fetch that ends after midnight names the day its ranges were counted from', async () => {
  let time = new Date(2026, 10, 22, 23, 59).getTime();
  const answer = server({rows: rows(3)});
  const p = page(request => {
    // the shown card is restored on the next day
    if (request.path === 'card-service/card/card-context-by-id' && request.body.cardId === 0) time += 120000;
    return answer(request);
  }, portal, () => time);
  await p.portalLoadsList({Authorization: TOKEN});
  p.log.length = 0;
  const snapshot = await p.collect();
  assert.equal(new Date(time).getDate(), 23);
  assert.equal(lists(p)[0].body.dateTo.slice(0, 10), '2026-11-22');
  assert.equal(snapshot.fetchedOn, '2026-11-22');
});

test('reports a network error, a timeout, an aborted request and a login without cards', async () => {
  for (const [event, message] of [['error', /Netzwerkfehler/], ['timeout', /Zeitüberschreitung/], ['abort', /abgebrochen/]]) {
    const state = {rows: rows(3)};
    const p = page(server(state));
    await p.portalLoadsList({Authorization: TOKEN});
    state.event = event;
    await assert.rejects(p.window.__gcCobaCards.collect(), message);
  }
  const none = page(server({rows: [], cards: []}));
  await none.portalLoadsList({Authorization: TOKEN});
  await assert.rejects(none.window.__gcCobaCards.collect(), /Keine Karte erkannt/);
});

test('an outdated session does not discard the one the portal opened meanwhile', async () => {
  let p, renewed;
  const answer = server({rows: rows(3)});
  p = page(request => {
    if (request.headers.Authorization === 'Bearer old') {
      if (request.path === 'transaction/transactions') return {status: 200, body: {transactions: []}};
      renewed ??= p.portalLoadsList({Authorization: TOKEN});
      return {status: 401, body: {}};
    }
    return answer(request);
  });
  await p.portalLoadsList({Authorization: 'Bearer old'});
  await assert.rejects(p.window.__gcCobaCards.collect(), /HTTP 401/);
  await renewed;
  assert.equal(p.ready(), true);
  assert.equal((await p.collect()).cards[1].transactions.length, 3);
  // the portal's own request is refused: signed out
  await p.portalLoadsList({Authorization: 'wrong'});
  assert.equal(p.ready(), false);
});

test('late answers of the portal do not replace the state of a newer request', async () => {
  for (const [first, second, ready] of [[401, 200, true], [200, 401, false]]) {
    let deliver;
    const after = new Promise(resolve => { deliver = resolve; });
    const answers = [{status: first, body: {transactions: []}, after}, {status: second, body: {transactions: []}}];
    const p = page(() => answers.shift());
    const early = p.portalLoadsList({Authorization: TOKEN});
    await p.portalLoadsList({Authorization: TOKEN});
    assert.equal(p.ready(), ready);
    deliver();
    await early;
    assert.equal(p.ready(), ready, `${first} after ${second}`);
  }
});

test('a sign-in page answered with 200 is no booking list', async () => {
  for (const type of ['', 'text']) {
    for (const [body, ready] of [['<html>', false], ['null', false], [{transactions: []}, true]]) {
      const p = page(() => ({status: 200, body}));
      await p.portalLoadsList({Authorization: TOKEN}, type);
      assert.equal(p.ready(), ready, `${type} ${body}`);
    }
  }
});

test('a session lost while the shown card is restored hands over nothing, another failure does not matter', async () => {
  for (const status of [401, 403, 500]) {
    const base = server({rows: rows(3)});
    const p = page(request => request.path === 'card-service/card/card-context-by-id' && request.body.cardId === 0
      ? {status, body: {}} : base(request));
    await p.portalLoadsList({Authorization: TOKEN});
    if (status === 500) assert.equal((await p.collect()).cards[1].transactions.length, 3);
    else await assert.rejects(p.window.__gcCobaCards.collect(), /erneut anmelden/);
    assert.equal(p.ready(), status === 500);
  }
});

test('a session the portal loses meanwhile ends the collection and is not used again', async () => {
  let p, lost;
  const answer = server({rows: rows(33)});
  p = page(request => {
    if (request.headers.Authorization === TOKEN && request.body?.pageNumber === 2 && !lost) lost = p.portalLoadsList({Authorization: 'wrong'});
    return answer(request);
  });
  await p.portalLoadsList({Authorization: TOKEN});
  await assert.rejects(p.window.__gcCobaCards.collect(), /erneut anmelden/);
  await lost;
  const own = p.log.filter(r => r.headers.Authorization === TOKEN);
  assert.equal(own.at(-1).path, 'transaction/transactions', 'the shown card is not restored with a lost session');
  assert.ok(own.at(-1).body.pageNumber <= 3);
});

test('a card answered without its details is a failed card, never replaced by a blocked one', async () => {
  const cards = [{id: 0, pan: '0001'}, {id: 1, pan: '0002'}, {id: 2, pan: '0003'}];
  const base = server({rows: rows(3), cards});
  for (const body of [{}, cardContext(2, '0003', 'ACTIVE'), cardContext(1, 'xx', 'ACTIVE')]) {
    const broken = request => request.path === 'card-service/card/card-context-by-id' && request.body.cardId === 1
      ? {status: 200, body} : base(request);
    const p = page(broken);
    await p.portalLoadsList({Authorization: TOKEN});
    const snapshot = await p.collect();
    assert.deepEqual(snapshot.cards[1], {index: 1, last4: '0002', failed: true});
    assert.equal(snapshot.cards[2].transactions.length, 3);
    // only a blocked card is left
    const two = page(request => {
      const r = broken(request);
      if (request.path === 'login/auth/user-status' && r.status === 200) r.body.userInfo.cards = cards.slice(0, 2);
      return r;
    });
    await two.portalLoadsList({Authorization: TOKEN});
    await assert.rejects(two.window.__gcCobaCards.collect(), /Ungültige Kartendaten/);
  }
});

test('the list of another card is not taken for the one that was asked for', async () => {
  const cards = [{id: 0, pan: '0001'}, {id: 1, pan: '0002'}, {id: 2, pan: '0003'}];
  // on the first page or only on a later one
  for (const from of [1, 2]) {
    const p = page(server({rows: rows(33), cards, answers: body => body.cardId === 2 && body.pageNumber >= from ? 1 : body.cardId}));
    await p.portalLoadsList({Authorization: TOKEN});
    p.log.length = 0;
    const snapshot = await p.collect();
    assert.equal(snapshot.cards[1].transactions.length, 33);
    assert.equal(snapshot.cards[2].failed, true);
    assert.equal(snapshot.cards[2].transactions, undefined);
    assert.equal(lists(p).filter(r => r.body.cardId === 2).length, from, 'no shorter range is tried');
  }
  const only = page(server({rows: rows(3), answers: () => 0}));
  await only.portalLoadsList({Authorization: TOKEN});
  await assert.rejects(only.window.__gcCobaCards.collect(), /Ungültige Umsatzliste/);
  // an answer that names no card, or names it as text, is accepted
  for (const answers of [() => undefined, () => null, body => String(body.cardId)]) {
    const p = page(server({rows: rows(3), answers}));
    await p.portalLoadsList({Authorization: TOKEN});
    assert.equal((await p.collect()).cards[1].transactions.length, 3);
  }
});

test('a repeated page is an error, not a complete list', async () => {
  const answer = server({rows: rows(33)});
  const p = page(request => answer(request.body?.pageNumber > 1 ? {...request, body: {...request.body, pageNumber: 1}} : request));
  await p.portalLoadsList({Authorization: TOKEN});
  await assert.rejects(p.window.__gcCobaCards.collect(), /Ungültige Umsatzliste/);
});

test('hands over plain values only and no full card number', async () => {
  const odd = booking(1);
  odd.merchant.merchantName = {holder: 'DO NOT EXPORT'};
  odd.cardIdValue = '9999888877770002';
  const p = page(server({rows: [odd]}));
  await p.portalLoadsList({Authorization: TOKEN});
  const text = await p.window.__gcCobaCards.collect();
  assert.ok(!text.includes('DO NOT EXPORT') && !text.includes('99998888'));
  const [row] = JSON.parse(text).cards[1].transactions;
  assert.deepEqual([row.merchant, row.cardLast4], [null, '0002']);
});

test('installs nothing outside the portal', () => {
  const foreign = page(server({rows: []}), 'https://example.com');
  assert.equal(foreign.window.__gcCobaCards, undefined);
  assert.equal(foreign.ready(), false);
});
