import SwiftUI
import WebKit
import GiroCrabCore

/// Commerzbank Business Card / Corporate Card ("Firmenkartenportal").
/// Design: `docs/commerzbank-firmenkarten-connector.md`.
///
/// The sign-in (user name, password, reCAPTCHA, second factor) and all requests stay in the
/// page. The script remembers the request headers of the portal's own booking-list request in
/// its closure and sends the portal's own requests again with them; neither the headers nor
/// cookies reach Swift, logs or the vault. Only whitelisted card and booking fields are handed over.
enum CommerzbankCardsScripts {
    static let origin = "https://firmenkartenportal.commerzbank.com"
    static let loginURL = URL(string: origin + "/login-business")!

    /// Installed before the portal's first request.
    static let hook = #"""
    (() => {
      const origin = 'https://firmenkartenportal.commerzbank.com';
      if (location.origin !== origin || window.__gcCobaCards) return;
      const prefix = 'Commerzbank Firmenkartenportal: ';
      const relogin = prefix + 'Bitte erneut anmelden und die Startseite mit der Karte öffnen.';
      const api = '/api/services/';
      const listPath = api + 'transaction/transactions';
      const statusPath = api + 'login/auth/user-status';
      const contextPath = api + 'card-service/card/card-context-by-id';
      // the portal asks for 15 bookings a page; history is tried from the longest range down (the
      // portal answers 400 days with a server error on every fetch, 90 days are the most it gave)
      const size = 15, maxPages = 200, ranges = [90, 30], pause = 150;
      let stopped = false;   // the window was closed: send and hand over nothing more
      let captured = null;   // {headers, lost} of the portal's latest successful booking-list request
      let sent = 0, answered = 0;   // the portal's own booking-list requests, in order
      let pending = null;    // the request under way of the running collection
      const pathOf = url => {
        try { const u = new URL(url, location.href); return u.origin === origin ? u.pathname : null; } catch { return null; }
      };
      const open = XMLHttpRequest.prototype.open;
      const setHeader = XMLHttpRequest.prototype.setRequestHeader;
      const send = XMLHttpRequest.prototype.send;
      const requests = new WeakMap();
      XMLHttpRequest.prototype.open = function(method, url) {
        requests.set(this, {path: pathOf(String(url)), headers: {}});
        return open.apply(this, arguments);
      };
      XMLHttpRequest.prototype.setRequestHeader = function(name, value) {
        const r = requests.get(this);
        if (r) r.headers[String(name)] = String(value);
        return setHeader.apply(this, arguments);
      };
      // a sign-in page answered with 200 is no booking list; a binary body is not judged
      const isList = x => {
        try {
          const type = x.responseType || 'text';
          const data = type === 'json' ? x.response : type === 'text' ? JSON.parse(x.responseText) : {transactions: []};
          return Array.isArray(data?.transactions);
        } catch { return false; }
      };
      XMLHttpRequest.prototype.send = function() {
        const r = requests.get(this);
        if (r && r.path === listPath) {
          const number = ++sent;
          this.addEventListener('load', () => {
            if (number < answered) return;   // a late answer says nothing about the newer session
            if (this.status >= 200 && this.status < 300 && isList(this)) {
              answered = number;
              captured = {headers: r.headers};
            } else if (this.status === 401 || this.status === 403) {
              answered = number;
              if (captured) captured.lost = true;   // also ends a collection that uses it
              captured = null;
            }
          }, {once: true});
        }
        return send.apply(this, arguments);
      };
      // Sends a request the way the portal sends its own: XMLHttpRequest, same headers, cookies of
      // the page. The original methods are used, so these requests are not captured again.
      const call = (cap, method, path, body) => new Promise((resolve, reject) => {
        const x = pending = new XMLHttpRequest();
        open.call(x, method, origin + path, true);
        const headers = Object.assign({}, cap.headers);
        const has = name => Object.keys(headers).some(n => n.toLowerCase() === name);
        if (!has('accept')) headers['Accept'] = 'application/json';
        if (body !== undefined && !has('content-type')) headers['Content-Type'] = 'application/json';
        for (const name of Object.keys(headers)) setHeader.call(x, name, headers[name]);
        x.timeout = 30000;
        x.onload = () => resolve({status: x.status, text: x.responseText});
        x.onabort = () => reject(new Error(prefix + 'Abruf abgebrochen.'));
        x.onerror = () => reject(new Error(prefix + 'Netzwerkfehler beim Abruf. Bitte erneut anmelden.'));
        x.ontimeout = () => reject(new Error(prefix + 'Zeitüberschreitung beim Abruf.'));
        send.call(x, body === undefined ? null : JSON.stringify(body));
      });
      const json = async (cap, method, path, body) => {
        if (location.origin !== origin || !cap) throw new Error(relogin);
        if (stopped) throw new Error(prefix + 'Abruf abgebrochen.');
        if (cap.lost) throw Object.assign(new Error(relogin), {status: 401});
        const r = await call(cap, method, path, body);
        if (r.status < 200 || r.status >= 300) {
          if (r.status === 401 || r.status === 403) {
            cap.lost = true;
            // a newer request of the portal may have replaced the headers of this run meanwhile
            if (captured === cap) captured = null;
          }
          const error = new Error(prefix + 'Abruf fehlgeschlagen (HTTP ' + r.status + '). Bitte erneut anmelden.');
          error.status = r.status;
          throw error;
        }
        try { return JSON.parse(r.text); } catch { throw new Error(prefix + 'Ungültige Antwort des Portals.'); }
      };
      const pad = (n, length = 2) => String(n).padStart(length, '0');
      const day = d => d.getFullYear() + '-' + pad(d.getMonth() + 1) + '-' + pad(d.getDate());
      // the portal's own format: 2026-03-04T17:05:12.123+0100
      const stamp = d => {
        const offset = -d.getTimezoneOffset(), minutes = Math.abs(offset);
        return day(d) + 'T' + pad(d.getHours()) + ':' + pad(d.getMinutes()) + ':' + pad(d.getSeconds())
          + '.' + pad(d.getMilliseconds(), 3) + (offset < 0 ? '-' : '+') + pad(Math.floor(minutes / 60)) + pad(minutes % 60);
      };
      const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
      // Only plain values leave the page, and of a card number only its last four digits.
      const plain = v => typeof v === 'string' || typeof v === 'number' ? v : null;
      const digits = v => (String(plain(v) ?? '').match(/\d{4}$/) || [null])[0];
      const row = t => ({
        id: plain(t?.transactionId), status: plain(t?.transactionStatus), description: plain(t?.transactionDescription),
        cardLast4: digits(t?.cardIdValue), merchant: plain(t?.merchant?.merchantName),
        location: plain(t?.merchant?.merchantLocation), nation: plain(t?.merchant?.merchantNation),
        amount: plain(t?.chargeCurrencyAmount?.amount), currency: plain(t?.chargeCurrencyAmount?.currency),
        originalAmount: plain(t?.originalCurrencyAmount?.amount), originalCurrency: plain(t?.originalCurrencyAmount?.currency),
        fee: plain(t?.fee?.amount), feeCurrency: plain(t?.fee?.currency),
        transactionDate: plain(t?.transactionDate), accountingDate: plain(t?.accountingDate)
      });
      // All bookings of the last `days` days, or null when the portal refuses the range. A list
      // that does not end within `maxPages` is an error: a shorter range would hide the gap.
      const list = async (cap, cardId, days, now) => {
        const from = new Date(now.getTime());
        from.setDate(from.getDate() - days);
        const rows = [], ids = new Set();
        for (let page = 1; page <= maxPages; page++) {
          let data;
          try {
            data = await json(cap, 'POST', listPath,
              {cardId: cardId, dateFrom: stamp(from), dateTo: stamp(now), pageLimit: size, pageNumber: page});
          } catch (error) {
            if (page === 1 && error.status >= 400 && error.status < 500 && ![401, 403, 408, 429].includes(error.status)) return null;
            error.firstPage = page === 1;
            throw error;
          }
          if (!Array.isArray(data?.transactions)) throw new Error(prefix + 'Ungültige Umsatzliste.');
          // the list of another card: the bookings of this one would be missing unnoticed
          if (data.cardId != null && String(data.cardId) !== String(cardId)) throw new Error(prefix + 'Ungültige Umsatzliste.');
          const next = data.transactions.map(row);
          // the same page again: the rest of the list would be missing unnoticed
          if (next.length && next.every(r => r.id !== null && ids.has(r.id))) throw new Error(prefix + 'Ungültige Umsatzliste.');
          for (const r of next) ids.add(r.id);
          rows.push(...next);
          if (data.transactions.length < size) return rows;
          await wait(pause);
        }
        throw new Error(prefix + 'Die Umsatzliste konnte nicht vollständig abgerufen werden.');
      };
      // `shortened`: the portal failed on a longer range, so older bookings may be missing.
      // `days`: the range the list covers; the core compares it with the last fetch.
      const history = async (cap, cardId, now) => {
        let empty = null, failure = null;
        for (const days of ranges) {
          let rows;
          try { rows = await list(cap, cardId, days, now); } catch (error) {
            if (stopped || !error.firstPage || !(error.status >= 500 || error.status === 408)) throw error;
            failure = error;
            continue;
          }
          if (rows && rows.length) return {rows: rows, shortened: !!failure, days: days};
          if (rows && !empty) empty = {rows: rows, days: days};
        }
        if (empty) return {rows: empty.rows, shortened: !!failure, days: empty.days};
        throw failure || new Error(prefix + 'Die Umsatzliste konnte nicht vollständig abgerufen werden.');
      };
      // The cards are kept in euros; the core refuses a booking charged in another currency.
      const info = (index, context) => {
        const i = context?.cardContext?.cardInfo;
        return {index: index, id: plain(i?.panAlias), last4: digits(i?.card?.pan), status: plain(i?.validityStatus),
          currency: 'EUR', spent: plain(i?.spentCard), limit: plain(i?.usageLimit)};
      };
      // The answer names the card that was asked for, its status and, for an active one, its key.
      const readable = (c, card, context) => context?.cardContext?.cardInfo?.card?.id === c.id
        && !!card.status && (card.status !== 'ACTIVE' || (!!card.id && !!card.last4));
      // A lost session or a closed window ends the run; any other failure concerns one card only.
      const lost = error => stopped || error.status === 401 || error.status === 403;
      window.__gcCobaCards = {
        ready: () => !stopped && !!captured,
        stop: () => { stopped = true; if (pending) pending.abort(); },
        collect: async () => {
          // pinned at the start: a request the portal sends meanwhile does not change this run
          const cap = captured;
          if (!cap) throw new Error(relogin);
          const status = await json(cap, 'GET', statusPath);
          const listed = status?.userInfo?.cards;
          if (!Array.isArray(listed) || !listed.length) throw new Error(prefix + 'Keine Karte erkannt.');
          const current = status?.cardContext?.cardInfo?.card?.id;
          const cards = [];
          let switched = false, failure = null, now;
          try {
            for (const c of listed) {
              if (!Number.isInteger(c?.id)) throw new Error(prefix + 'Keine Karte erkannt.');
              let context = status;
              if (c.id !== current) {
                // the portal's own request when its holder switches to another card
                switched = true;
                try { context = await json(cap, 'POST', contextPath, {cardId: c.id}); } catch (error) {
                  if (lost(error)) throw error;
                  failure = error;
                  cards.push({index: c.id, last4: digits(c.pan), failed: true});
                  continue;
                }
              }
              const card = info(c.id, context);
              if (!readable(c, card, context)) {
                failure = new Error(prefix + 'Ungültige Kartendaten.');
                cards.push({index: c.id, last4: digits(c.pan), failed: true});
                continue;
              }
              cards.push(card);
            }
            // A blocked card next to an active one (a replaced card) shows the same list.
            const active = cards.filter(c => c.status === 'ACTIVE');
            // a card that was not read may be the active one: do not take a blocked one instead
            if (!active.length && failure) throw failure;
            now = new Date();
            let fetched = 0;
            for (const c of (active.length ? active : cards)) {
              try {
                const h = await history(cap, c.index, now);
                c.transactions = h.rows;
                c.days = h.days;
                if (h.shortened) c.shortened = true;
                fetched++;
              } catch (error) {
                if (lost(error)) throw error;
                failure = error;
                c.failed = true;
              }
            }
            if (!fetched) throw failure;
          } finally {
            // leave the portal on the card it showed
            if (switched && Number.isInteger(current)) {
              try { await json(cap, 'POST', contextPath, {cardId: current}); } catch {}
            }
          }
          if (stopped) throw new Error(prefix + 'Abruf abgebrochen.');
          if (cap.lost) throw Object.assign(new Error(relogin), {status: 401});   // also while restoring the card
          // the day the ranges were counted from, also when the fetch ends after midnight
          return JSON.stringify({version: 1, fetchedOn: day(now), cards: cards});
        }
      };
    })();
    """#

    /// The page shows the sign-in form: one password field that is longer than a code. The
    /// code of the second factor is typed on the same address, one character per field; the
    /// stored password must never end up there. `fillLogin` checks this again as it types.
    static let signInForm = #"""
    (() => {
      if (location.origin !== 'https://firmenkartenportal.commerzbank.com') return false;
      const fields = Array.from(document.querySelectorAll('input[type=password]'));
      return fields.length === 1 && (fields[0].maxLength < 0 || fields[0].maxLength > 6)
        && !/one-time-code/i.test(fields[0].autocomplete || '');
    })()
    """#

    static let probe = #"""
    location.origin === 'https://firmenkartenportal.commerzbank.com' && !!window.__gcCobaCards?.ready()
    """#
}

struct CommerzbankCardsWebSheet: View {
    @Environment(\.reportRedaction) private var redaction
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let connection: BankConnection
    @State private var browser: PortalBrowser
    @State private var uiDelegate = AmazonUIDelegate()
    @State private var ready = false
    @State private var running = false
    @State private var progress = ""
    @State private var notice: String?
    @State private var task: Task<Void, Never>?
    /// The fetch starts by itself once per window; afterwards the user steers.
    @State private var autoFetched = false
    /// The window is closing: nothing is started any more.
    @State private var closed = false
    /// Stored login was filled in (or none is stored).
    @State private var loginFilled = false
    @State private var missingTries = 0
    /// Counts "Neu anmelden": what an earlier attempt still reads is not typed into the new page.
    @State private var attempt = 0

    /// `dataStore`: the login's own (`PortalLoginSheet`). The fetch starts by itself, so a
    /// session of another login must never be open here.
    init(connection: BankConnection, dataStore: WKWebsiteDataStore) {
        self.connection = connection
        _browser = State(initialValue: PortalBrowser(url: CommerzbankCardsScripts.loginURL,
            domains: PortalDomains(kind: .commerzbankCards), captureTraffic: false,
            userScript: CommerzbankCardsScripts.hook, websiteDataStore: dataStore))
    }

    /// Privacy mode covers the portal page (see `body`): say so instead of asking to sign in.
    private var hidden: Bool { !redaction.effective.isDisjoint(with: [.personal, .amounts]) }

    /// The stored login is only typed on the portal's sign-in page.
    static func isSignInPage(_ url: URL?) -> Bool {
        let login = CommerzbankCardsScripts.loginURL
        return url?.scheme?.lowercased() == "https" && url?.host?.lowercased() == login.host && url?.path == login.path
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                VStack(alignment: .leading, spacing: 3) {
                    Text("\(redaction.masking(connection.displayName)) – Commerzbank Firmenkartenportal").appFont(.headline)
                    if running { Text(progress).appFont(.caption) }
                    else if hidden, !ready { Text("Der Privatmodus verdeckt die Portalseite. Schalten Sie ihn aus, um sich anzumelden.").appFont(.caption).foregroundStyle(Theme.warning) }
                    else if let notice { Text(notice).appFont(.caption).foregroundStyle(Theme.warning) }
                    else { Text(ready
                        ? String(localized: "Umsatzübersicht erkannt – die Umsätze können abgerufen werden.")
                        : String(localized: "Melden Sie sich im Firmenkartenportal an. Sobald die Startseite mit Ihrer Karte und den Transaktionen erscheint, startet der Abruf von selbst.")).appFont(.caption) }
                }
                Spacer()
                if running || browser.loading { ProgressView().controlSize(.small) }
            }.padding(14)
            Divider()
            // Taken out of the window, not only covered: a web view could keep the focus and its
            // selection, and ⌘C would copy it. The browser keeps the page and the session.
            Group {
                if hidden { Color.clear } else { PortalWebView(browser: browser) }
            }.sensitive([.personal, .amounts]).macFrame(minWidth: 760, minHeight: 620)
            Divider()
            HStack {
                Button("Schließen", role: .cancel) { stop(); close() }.keyboardShortcut(.cancelAction)
                Button("Neu anmelden") { signInAgain() }.disabled(running)
                Spacer()
                Button("Umsätze abrufen") { start() }.buttonStyle(.borderedProminent).disabled(!ready || running)
            }.padding(12)
        }
        .webPageDialogs(uiDelegate)
        .task {
            browser.webView.uiDelegate = uiDelegate
            while !Task.isCancelled, !closed {
                // The user submits the form and confirms the second factor themselves.
                if !running, !loginFilled, !browser.loading, Self.isSignInPage(browser.currentURL),
                   await holds(CommerzbankCardsScripts.signInForm) {
                    let started = attempt
                    let filled = await PortalWebSheet.fillStoredLogin(connection, model: model, browser: browser,
                                                                      missingTries: $missingTries,
                                                                      stillWanted: { !closed && attempt == started })
                    if attempt == started { loginFilled = filled }
                }
                let seen = await holds(CommerzbankCardsScripts.probe)
                let ok = browser.onPortal && seen
                if ready != ok { ready = ok }
                if ok, !autoFetched, !running { start() } // not after closing, see `start`
                try? await Task.sleep(nanoseconds: 1_000_000_000)
            }
        }
        .onDisappear { stop(); browser.teardown() }
        .interactiveDismissDisabled(running)
    }

    private func holds(_ script: String) async -> Bool {
        (try? await browser.webView.evaluateJavaScript(script)) as? Bool ?? false
    }

    /// Also ends the collection in the page: the running task keeps the vault open until then.
    private func stop() {
        closed = true
        task?.cancel()
        stopPage()
    }

    /// The page shown now sends nothing more and is no longer ready; a newly loaded one starts afresh.
    private func stopPage() {
        browser.webView.evaluateJavaScript("window.__gcCobaCards?.stop()", completionHandler: nil)
    }

    private func signInAgain() {
        stopPage()
        attempt += 1
        loginFilled = false
        missingTries = 0
        ready = false
        notice = nil
        browser.webView.load(URLRequest(url: CommerzbankCardsScripts.loginURL))
    }

    private func collect() async throws -> String {
        try Task.checkCancellation()
        let guardScript = "if (location.origin !== '\(CommerzbankCardsScripts.origin)' || !window.__gcCobaCards) throw new Error('Commerzbank Firmenkartenportal: Bitte erneut anmelden.');\n"
        let result = try await browser.webView.callAsyncJavaScript(guardScript + "return await window.__gcCobaCards.collect();",
            arguments: [:], in: nil, contentWorld: .page)
        try Task.checkCancellation()
        guard let string = result as? String else { throw CommerzbankCardsError.unreadable }
        return string
    }

    private func start() {
        guard !closed else { return }
        // also set by the button: a failed manual fetch is not repeated by itself
        autoFetched = true
        running = true
        notice = nil
        task = Task {
            guard let pin = model.pinVault() else { running = false; return }
            let connectionId = connection.id
            // The core logs the import itself. Only collection failures belong here.
            var collecting = true
            do {
                progress = String(localized: "Umsätze abrufen …")
                let snapshot = try await collect()
                collecting = false
                let summary = try await pin.run { try $0.importCommerzbankCardsSnapshot(connectionId: connectionId, snapshotJson: snapshot) }
                guard model.isCurrent(pin) else { running = false; return }
                // "Alle Konten abrufen": this login counts as fetched once the window closes
                model.webLoginImportedInSyncRun(connectionId, imported: Int(summary.transactionsImported))
                let done = String(localized: "Commerzbank Firmenkartenportal: \(summary.accountsUpdated) Konten aktualisiert, \(summary.transactionsImported) neue Buchungen.")
                model.toast = ([done] + summary.warnings).joined(separator: " · ")
                // "Schließen" does not stop a running import: the sheet is gone then, and
                // closing again would dismiss a login window opened since.
                if !Task.isCancelled { close() }
            } catch is CancellationError {
            } catch _ where collecting && Task.isCancelled { // the page script reports the stop as an error
            } catch {
                let message = AirPlusWebSheet.message(error)
                notice = message
                if collecting, model.isCurrent(pin) {
                    model.logSync(connectionID: connectionId, source: .manual, outcome: .error, message: message)
                }
            }
            if collecting {
                await pin.checkpoint()
            } else if model.isCurrent(pin) {
                // logged_import already checkpointed the vault. Refresh an open log window.
                model.syncLogVersion &+= 1
            }
            running = false
            model.reloadAll()
            // accounts another login already delivers wait for a choice (#346)
            model.checkPendingAccountSelection()
        }
    }

    private func close() { model.webLoginConnection = nil; dismiss() }
}

private enum CommerzbankCardsError: LocalizedError {
    case unreadable
    var errorDescription: String? { String(localized: "Commerzbank Firmenkartenportal: Die Portalantwort konnte nicht gelesen werden.") }
}
