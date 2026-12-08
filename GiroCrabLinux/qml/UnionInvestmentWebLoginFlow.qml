import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// UnionInvestmentUI.swift › UnionInvestmentWebSheet: the user signs in to the UnionDepot
// portal (Keycloak, SMS code, captcha). A script installed before the portal's first
// authenticated request keeps the bearer token in the page's JavaScript closure (never in
// QML, logs or the vault) and fetches the depot and the postbox PDFs for the core
// (`import_unioninvestment_snapshot`, `pending_unioninvestment_documents`,
// `import_unioninvestment_document`).
WebLoginFlow {
    id: flow
    title: connection ? qsTr("%1 – Union Investment").arg(AppModel.masking(connection.display_name)) : ""
    busy: running
    infoWarning: !running && notice !== ""
    info: running ? progress : notice !== "" ? notice
        : ready ? qsTr("Angemeldet – das Depot kann abgerufen werden.")
        : qsTr("Melden Sie sich bei Union Investment an und bestätigen Sie den SMS-Code.")
    userScript: hook

    property bool ready: false
    property bool running: false
    /// „Dokumente abrufen“ of the connection (bank connection dialog): off = no list, no PDFs.
    readonly property bool documentsOn: !connection || AppModel.documentsOffConnectionIDs.indexOf(connection.id) < 0
    property string progress: ""
    property string notice: ""
    property int generation: 0
    readonly property string unreadable: qsTr("Union Investment: Die Portalantwort konnte nicht gelesen werden.")
    readonly property var cancelled: ({ unionInvestment: "cancelled" })

    /// UnionInvestmentScripts.hook (main frame, document start, page world).
    readonly property string hook: `(() => {
  const pageOrigin = 'https://anlegen.meindepot.union-investment.de';
  if (location.origin !== pageOrigin || window.__gcUnion) return;
  const origin = 'https://service.meindepot.union-investment.de';
  // The mailbox runs on its own host of the portal.
  const postboxOrigin = 'https://service-prod-cluster.meindepot.union-investment.de';
  const prefixes = ['/customer-functional-service/', '/anlageziel-functional-service/'];
  const postbox = '/postbox-functional-service';
  const originOf = path => path.startsWith(postbox) ? postboxOrigin : prefixes.some(p => path.startsWith(p)) ? origin : null;
  const nativeFetch = window.fetch;
  let authorization = null;
  // Portal requests are numbered when they start; a bearer is kept only from a request newer than
  // the one that delivered the stored bearer, so an older response finishing late never replaces it.
  let sequence = 0, storedSequence = 0;
  const keep = (value, n) => {
    if (n <= storedSequence) return;
    storedSequence = n;
    authorization = value;
  };
  const trusted = url => {
    try { const u = new URL(url, location.href);
      return u.origin === originOf(u.pathname);
    } catch { return false; }
  };
  const bearer = headers => {
    try {
      const value = new Headers(headers || {}).get('authorization');
      return value && /^Bearer /i.test(value) ? value : null;
    } catch { return null; }
  };
  const remember = (url, headers, n) => {
    if (!trusted(url)) return;
    const value = bearer(headers);
    if (value) keep(value, n);
  };
  window.fetch = function(input, init) {
    const url = input instanceof Request ? input.url : String(input);
    // The bearer this request sends, read before the page can change a shared Headers object.
    const sent = trusted(url) ? bearer(init?.headers || (input instanceof Request ? input.headers : {})) : null;
    const n = ++sequence;
    const response = nativeFetch.apply(this, arguments);
    if (sent) response.then(r => { if (r.ok) keep(sent, n); }).catch(() => {});
    return response;
  };
  const open = XMLHttpRequest.prototype.open;
  const setHeader = XMLHttpRequest.prototype.setRequestHeader;
  const requests = new WeakMap();
  XMLHttpRequest.prototype.open = function(method, url) {
    const request = {url: String(url), headers: {}, n: ++sequence};
    requests.set(this, request);
    this.addEventListener('load', () => {
      // A reopened XHR has a newer record; this listener belongs to a superseded request.
      if (requests.get(this) !== request) return;
      if (this.status >= 200 && this.status < 300) remember(request.url, request.headers, request.n);
    }, {once:true});
    return open.apply(this, arguments);
  };
  XMLHttpRequest.prototype.setRequestHeader = function(name, value) {
    const request = requests.get(this);
    if (request && trusted(request.url)) request.headers[name] = value;
    return setHeader.apply(this, arguments);
  };
  const GOALS = 'application/vv.anlageziel.v3+json';
  const request = async (path, accept = 'application/json, text/plain, */*', read = r => r) => {
    if (location.origin !== pageOrigin || !authorization)
      throw new Error('Union Investment: Bitte erneut anmelden.');
    if (!originOf(path) || path.includes('://') || path.includes('..'))
      throw new Error('Union Investment: Ungültiger Abruf.');
    const controller = new AbortController();
    const timeout = setTimeout(() => controller.abort(), 30000);
    try {
      const sent = authorization;
      const r = await nativeFetch.call(window, originOf(path) + path, {
        method: 'GET', credentials: 'omit', redirect: 'error',
        headers: {'Authorization':sent, 'Accept':accept}, signal:controller.signal
      });
      if (!r.ok) {
        // Keep a newer bearer the page stored while this request was pending.
        if ((r.status === 401 || r.status === 403) && authorization === sent) authorization = null;
        throw new Error('Union Investment: Abruf fehlgeschlagen (HTTP ' + r.status + '). Bitte erneut anmelden.');
      }
      return await read(r);
    } finally { clearTimeout(timeout); }
  };
  // A parser error quotes part of the response body (names, depot data): replace it with a fixed text.
  const json = (path, accept) => request(path, accept, r => r.json().catch(() => {
    throw new Error('Union Investment: Die Portalantwort konnte nicht gelesen werden.');
  }));
  const attachment = /^\\/postbox-functional-service\\/depot\\/(\\d+)\\/message\\/(\\d+)\\/attachment\\/(\\d+)$/;
  const ownerAttachment = /^\\/postbox-functional-service\\/user\\/depotowner\\/(\\d+)\\/message\\/(\\d+)\\/attachment\\/(\\d+)$/;
  // A postbox PDF is small; a larger response is refused while it streams, before it fills memory.
  const MAX_PDF = 50 * 1024 * 1024;
  const tooLarge = () => new Error('Union Investment: Das Dokument ist zu groß.');
  const limitedBytes = async r => {
    if (Number(r.headers.get('content-length')) > MAX_PDF) { r.body?.cancel().catch(() => {}); throw tooLarge(); }
    const reader = r.body.getReader();
    const parts = [];
    let size = 0;
    for (;;) {
      const {done, value} = await reader.read();
      if (done) break;
      size += value.length;
      if (size > MAX_PDF) { reader.cancel().catch(() => {}); throw tooLarge(); }
      parts.push(value);
    }
    const out = new Uint8Array(size);
    let offset = 0;
    for (const p of parts) { out.set(p, offset); offset += p.length; }
    return out;
  };
  const base64 = bytes => {
    let binary = '';
    for (let i = 0; i < bytes.length; i += 0x8000) binary += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    return btoa(binary);
  };
  window.__gcUnion = {
    ready: () => !!authorization,
    collect: async () => {
      const master = await json('/customer-functional-service/customer/depot/list/master-deposits');
      if (!Array.isArray(master.masterDeposits)) throw new Error('Union Investment: Keine Depots erkannt.');
      if (master.masterDeposits.length !== 1)
        throw new Error('Union Investment: Mehrere Depots werden noch nicht unterstützt.');
      const d = master.masterDeposits[0];
      const goals = await json('/anlageziel-functional-service/depot/anlageziel', GOALS + ', application/json;q=0.5');
      if (!Array.isArray(goals)) throw new Error('Union Investment: Ungültige Depotübersicht.');
      const items = goals.map(g => {
        const f = g?.produkt?.einzelfonds;
        if (!f) throw new Error('Union Investment: Ein Produkt ohne Einzelfonds wird noch nicht unterstützt.');
        return {isin:f.isin, name:g.name?.vergeben || g.name?.gewaehlt, quantity:f.stueckanzahl,
          price:f.ruecknahmePreis?.value, priceDate:f.ruecknahmePreis?.date, currency:f.ruecknahmePreis?.currency,
          value:g.betrag?.aktuellerWert, unrealized:g.gewinnUndVerlust?.realisierbarerGewinnUndVerlust};
      });
      return JSON.stringify({version:1, asOf:new Date().toISOString().slice(0,10), depots:[{
        number:d.daskaStammdepotNr, owner:d.depotOwnerDisplayName, name:d.depotTypeDisplayName,
        value:d.depotValue?.value, items}]});
    },
    documents: async () => {
      const depots = await json(postbox + '/depots');
      if (!Array.isArray(depots)) throw new Error('Union Investment: Ungültige Postbox.');
      const numbers = new Map(depots.map(d => [d.depotIndex, d.daskaStammdepotNr]));
      const docs = [];
      const problems = new Map();
      const problem = reason => problems.set(reason, (problems.get(reason) || 0) + 1);
      let offset = 0, total = Infinity;
      for (let page = 0; page < 200 && offset < total; page++) {
        const data = await json(postbox + '?folder=INBOX&offset=' + offset + '&refresh=' + (offset === 0) + '&maxResults=20');
        if (!Array.isArray(data.messages) || !Number.isSafeInteger(data.total)) throw new Error('Union Investment: Ungültige Postbox.');
        total = data.total;
        if (data.messages.length === 0) break;
        for (const m of data.messages) {
          if (m.customerUpload || !m.downloadable) continue;
          const match = attachment.exec(m.attachmentHref || '');
          const depotNumber = numbers.get(m.depotIndex);
          if (!m.attachmentHref) { problem('ohne Anhangspfad'); continue; }
          if (typeof m.sentDate !== 'string' || !/^\\d{4}-\\d{2}-\\d{2}/.test(m.sentDate)) { problem('ohne gültiges Datum'); continue; }
          const owner = ownerAttachment.exec(m.attachmentHref);
          if (owner) {
            docs.push({ownerIndex:owner[1], id:owner[2], attachmentId:owner[3], sentDate:m.sentDate, subject:typeof m.subject === 'string' ? m.subject : '', path:m.attachmentHref});
            continue;
          }
          // No path text in the message: a portal path may carry personal data.
          if (!match) { problem('unbekannter Anhangspfad'); continue; }
          if (!depotNumber) { problem('Depotindex ' + Number(m.depotIndex) + ' unbekannt'); continue; }
          if (String(m.depotIndex) !== match[1]) { problem('Depotindex ' + Number(m.depotIndex) + ' weicht vom Pfad ab'); continue; }
          docs.push({depotNumber, id:match[2], attachmentId:match[3], sentDate:m.sentDate, subject:typeof m.subject === 'string' ? m.subject : '', path:m.attachmentHref});
        }
        offset += data.messages.length;
      }
      if (offset < total)
        throw new Error('Union Investment: Postbox unvollständig (' + offset + ' von ' + total + ' Nachrichten).');
      if (problems.size > 0)
        throw new Error(('Union Investment: Unbekanntes Postbox-Format: ' +
          [...problems].map(([r, n]) => n + '× ' + r).join(', ')).slice(0, 150));
      return JSON.stringify(docs);
    },
    pdf: async path => {
      if (typeof path !== 'string' || !(attachment.test(path) || ownerAttachment.test(path))) throw new Error('Union Investment: Ungültiger Dokumentpfad.');
      const bytes = await request(path, undefined, limitedBytes);
      if (bytes.length < 5 || String.fromCharCode(...bytes.subarray(0, 5)) !== '%PDF-')
        throw new Error('Union Investment: Der Download ist kein PDF.');
      return base64(bytes);
    }
  };
})();`

    readonly property string probe: "location.origin === 'https://anlegen.meindepot.union-investment.de' && !!window.__gcUnion?.ready()"
    readonly property string guardScript: "if (location.origin !== 'https://anlegen.meindepot.union-investment.de' || !window.__gcUnion) throw new Error('Union Investment: Bitte erneut anmelden.');\n"

    Timer {
        interval: 1000
        repeat: true
        running: true
        onTriggered: flow.browser.evaluate(flow.probe, flow.browser.mainWorld, r => {
            const ok = flow.browser.onPortal && r === true
            if (flow.ready !== ok) flow.ready = ok
        })
    }

    function close(success) {
        generation++
        if (success) AppModel.closeWebLogin()
        else AppModel.cancelWebLogin()
    }
    function cancel() { if (!running) close(false) }

    /// Only the page script's own messages („Union Investment: …“) are shown. Any other text (parser
    /// errors quote the response body), long text or text with a URL (tokens) never reaches the sheet.
    function portalError(e) {
        if (e === null) return new Error(qsTr("Union Investment: Bitte erneut anmelden."))
        const message = e && e.message ? e.message : String(e)
        const own = !!message && message.indexOf("Union Investment: ") === 0
            && message.length <= 160 && message.indexOf("://") < 0
        return new Error(own ? message : unreadable)
    }

    function run(script, args, gen) {
        if (gen !== generation) return Promise.reject(cancelled)
        return browser.runAsync(guardScript + script, args || {}, browser.mainWorld).then(r => {
            if (gen !== generation) throw cancelled
            if (typeof r !== "string") throw new Error(unreadable)
            return r
        }, e => { throw gen !== generation ? cancelled : portalError(e) })
    }

    function start() {
        const model = AppModel
        let identity
        try { identity = model.core("refund_vault_identity") }
        catch (e) { notice = e.message; return }
        const owner = flow
        const login = connection
        running = true
        notice = ""
        const gen = ++generation
        const id = login.id
        const isCurrent = () => model.webLoginConnection === login && owner && gen === owner.generation
        // The sheet can unload this flow before the worker returns.
        const finish = () => {
            try { model.core("checkpoint") } catch (e) {}
            if (isCurrent()) owner.running = false
            model.documentsVersion++
            model.reloadAll()
            // Accounts another login already delivers wait for a choice (#346). A stale run does not
            // open it over another active login; the choice stays pending in the core for later.
            if (isCurrent() || model.webLoginConnection === null) model.checkPendingAccountSelection()
        }
        let summary = null, downloaded = 0, failed = 0
        progress = qsTr("Depot und Positionen abrufen …")
        run("return await window.__gcUnion.collect();", {}, gen)
            .then(snapshot => model.corePromise("import_unioninvestment_snapshot", {
                connection_id: id, snapshot_json: snapshot, vault_identity: identity
            }))
            .then(s => {
                if (!isCurrent()) return null
                summary = s
                if (!includeDocuments.checked || !flow.documentsOn) return null
                progress = qsTr("Postbox auflisten …")
                return run("return await window.__gcUnion.documents();", {}, gen)
                    .then(list => AppModel.corePromise("pending_unioninvestment_documents", {
                        connection_id: id, documents_json: list, vault_identity: identity
                    }))
                    .then(pending => {
                        // QuirionFailureStreak: abort after 3 failures in a row (expired session, portal change).
                        let streak = 0
                        const next = i => {
                            if (gen !== generation) return Promise.reject(cancelled)
                            if (i >= pending.length) return null
                            progress = qsTr("PDF %1 von %2 …").arg(i + 1).arg(pending.length)
                            const metadata = pending[i]
                            let path = ""
                            try { path = JSON.parse(metadata).path } catch (e) {}
                            const step = typeof path === "string" && path
                                ? run("return await window.__gcUnion.pdf(path);", { path: path }, gen)
                                    .then(b64 => model.corePromise("import_unioninvestment_document", {
                                        connection_id: id, document_json: metadata, bytes_base64: b64, vault_identity: identity
                                    }))
                                : Promise.reject(new Error(unreadable))
                            return step.then(stored => {
                                if (stored) downloaded++
                                streak = 0
                                return next(i + 1)
                            }, e => {
                                if (e === cancelled) throw e
                                failed++
                                if (++streak >= 3) { failed += pending.length - i - 1; return null }
                                return next(i + 1)
                            })
                        }
                        return next(0)
                    })
            })
            .then(() => {
                if (!isCurrent()) { finish(); return }
                const message = qsTr("Union Investment: %1 Depots aktualisiert, %2 neue PDFs.")
                    .arg(summary.accounts_updated).arg(downloaded)
                AppModel.toast = message
                if (failed === 0) { finish(); if (isCurrent()) close(true); return }
                notice = message + " " + qsTr("%1 PDFs nicht abrufbar. Ein erneuter Abruf lädt nur fehlende Dokumente.").arg(failed)
                finish()
            }, e => {
                if (isCurrent() && e !== cancelled) {
                    const error = e && e.message ? e.message : String(e)
                    // The depot import is already stored when only the postbox failed: say so.
                    notice = summary
                        ? qsTr("Union Investment: %1 Depots aktualisiert, %2 neue PDFs.")
                            .arg(summary.accounts_updated).arg(downloaded) + " " + error
                        : error
                }
                finish()
            })
    }

    Button { text: qsTr("Schließen"); onClicked: flow.close(false) }
    CheckBox { id: includeDocuments; visible: flow.documentsOn; text: qsTr("PDF-Postbox abrufen"); checked: true; enabled: !flow.running }
    Item { Layout.fillWidth: true }
    Button {
        text: qsTr("Depot abrufen")
        highlighted: true
        enabled: flow.ready && !flow.running
        onClicked: flow.start()
    }
}
