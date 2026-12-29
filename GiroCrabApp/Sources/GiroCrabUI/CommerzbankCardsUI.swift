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
      // the portal asks for 15 bookings a page; history is tried from the longest range down
      const size = 15, maxPages = 200, ranges = [400, 90, 30], pause = 150;
      let stopped = false;   // the window was closed: send nothing more
      let captured = null;   // {headers} of the portal's latest successful booking-list request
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
      XMLHttpRequest.prototype.send = function() {
        const r = requests.get(this);
        if (r && r.path === listPath) {
          this.addEventListener('load', () => {
            if (this.status >= 200 && this.status < 300) captured = {headers: r.headers};
            else if (this.status === 401 || this.status === 403) captured = null;
          }, {once: true});
        }
        return send.apply(this, arguments);
      };
      // Sends a request the way the portal sends its own: XMLHttpRequest, same headers, cookies of
      // the page. The original methods are used, so these requests are not captured again.
      const call = (cap, method, path, body) => new Promise((resolve, reject) => {
        const x = new XMLHttpRequest();
        open.call(x, method, origin + path, true);
        const headers = Object.assign({}, cap.headers);
        const has = name => Object.keys(headers).some(n => n.toLowerCase() === name);
        if (!has('accept')) headers['Accept'] = 'application/json';
        if (body !== undefined && !has('content-type')) headers['Content-Type'] = 'application/json';
        for (const name of Object.keys(headers)) setHeader.call(x, name, headers[name]);
        x.timeout = 30000;
        x.onload = () => resolve({status: x.status, text: x.responseText});
        x.onerror = () => reject(new Error(prefix + 'Netzwerkfehler beim Abruf. Bitte erneut anmelden.'));
        x.ontimeout = () => reject(new Error(prefix + 'Zeitüberschreitung beim Abruf.'));
        send.call(x, body === undefined ? null : JSON.stringify(body));
      });
      const json = async (cap, method, path, body) => {
        if (location.origin !== origin || !cap) throw new Error(relogin);
        if (stopped) throw new Error(prefix + 'Abruf abgebrochen.');
        const r = await call(cap, method, path, body);
        if (r.status < 200 || r.status >= 300) {
          if (r.status === 401 || r.status === 403) captured = null;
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
      const row = t => ({
        id: t?.transactionId, status: t?.transactionStatus, description: t?.transactionDescription,
        cardLast4: t?.cardIdValue, merchant: t?.merchant?.merchantName,
        location: t?.merchant?.merchantLocation, nation: t?.merchant?.merchantNation,
        amount: t?.chargeCurrencyAmount?.amount, currency: t?.chargeCurrencyAmount?.currency,
        originalAmount: t?.originalCurrencyAmount?.amount ?? null,
        originalCurrency: t?.originalCurrencyAmount?.currency ?? null,
        fee: t?.fee?.amount ?? null, feeCurrency: t?.fee?.currency ?? null,
        transactionDate: t?.transactionDate, accountingDate: t?.accountingDate ?? null
      });
      // All bookings of the last `days` days, or null when the portal refuses the range. A list
      // that does not end within `maxPages` is an error: a shorter range would hide the gap.
      const list = async (cap, cardId, days, now) => {
        const from = new Date(now.getTime());
        from.setDate(from.getDate() - days);
        const rows = [];
        for (let page = 1; page <= maxPages; page++) {
          let data;
          try {
            data = await json(cap, 'POST', listPath,
              {cardId: cardId, dateFrom: stamp(from), dateTo: stamp(now), pageLimit: size, pageNumber: page});
          } catch (error) {
            if (page === 1 && error.status && error.status !== 401 && error.status !== 403) return null;
            throw error;
          }
          if (!Array.isArray(data?.transactions)) throw new Error(prefix + 'Ungültige Umsatzliste.');
          rows.push(...data.transactions.map(row));
          if (data.transactions.length < size) return rows;
          await wait(pause);
        }
        throw new Error(prefix + 'Die Umsatzliste konnte nicht vollständig abgerufen werden.');
      };
      const history = async (cap, cardId, now) => {
        let empty = null;
        for (const days of ranges) {
          const rows = await list(cap, cardId, days, now);
          if (rows && rows.length) return rows;
          if (rows) empty = rows;
        }
        if (empty) return empty;
        throw new Error(prefix + 'Die Umsatzliste konnte nicht vollständig abgerufen werden.');
      };
      const info = (index, context) => {
        const i = context?.cardContext?.cardInfo;
        return {index: index, id: i?.panAlias, last4: i?.card?.pan, status: i?.validityStatus, currency: 'EUR',
          spent: i?.spentCard ?? null, limit: i?.usageLimit ?? null};
      };
      // A lost session or a closed window ends the run; any other failure concerns one card only.
      const lost = error => stopped || error.status === 401 || error.status === 403;
      window.__gcCobaCards = {
        ready: () => !!captured,
        stop: () => { stopped = true; },
        collect: async () => {
          // pinned at the start: a request the portal sends meanwhile does not change this run
          const cap = captured;
          stopped = false;
          if (!cap) throw new Error(relogin);
          const status = await json(cap, 'GET', statusPath);
          const listed = status?.userInfo?.cards;
          if (!Array.isArray(listed) || !listed.length) throw new Error(prefix + 'Keine Karte erkannt.');
          const current = status?.cardContext?.cardInfo?.card?.id;
          const cards = [];
          let switched = false, failure = null;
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
                  cards.push({index: c.id, last4: c.pan ?? null, failed: true});
                  continue;
                }
              }
              cards.push(info(c.id, context));
            }
            // A blocked card next to an active one (a replaced card) shows the same list.
            const active = cards.filter(c => c.status === 'ACTIVE');
            // a card that was not read may be the active one: do not take a blocked one instead
            if (!active.length && failure) throw failure;
            const now = new Date();
            let fetched = 0;
            for (const c of (active.length ? active : cards)) {
              try {
                c.transactions = await history(cap, c.index, now);
                c.currency = c.transactions.find(t => t.status === 'R' && t.currency)?.currency || 'EUR';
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
          return JSON.stringify({version: 1, fetchedOn: day(new Date()), cards: cards});
        }
      };
    })();
    """#

    /// The page shows the sign-in form: one password field that takes more than a digit. The
    /// code of the second factor is typed on the same address, one character per field; the
    /// stored password must never end up there.
    static let signInForm = #"""
    (() => {
      if (location.origin !== 'https://firmenkartenportal.commerzbank.com') return false;
      const fields = Array.from(document.querySelectorAll('input[type=password]'));
      return fields.length === 1 && fields[0].maxLength !== 1;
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
    /// Stored login was filled in (or none is stored).
    @State private var loginFilled = false
    @State private var missingTries = 0

    /// `dataStore`: the login's own (`PortalLoginSheet`). The fetch starts by itself, so a
    /// session of another login must never be open here.
    init(connection: BankConnection, dataStore: WKWebsiteDataStore) {
        self.connection = connection
        _browser = State(initialValue: PortalBrowser(url: CommerzbankCardsScripts.loginURL,
            domains: PortalDomains(kind: .commerzbankCards), captureTraffic: false,
            userScript: CommerzbankCardsScripts.hook, websiteDataStore: dataStore))
    }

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
                    else if let notice { Text(notice).appFont(.caption).foregroundStyle(Theme.warning) }
                    else { Text(ready
                        ? String(localized: "Umsatzübersicht erkannt – die Umsätze können abgerufen werden.")
                        : String(localized: "Melden Sie sich im Firmenkartenportal an. Sobald die Startseite mit Ihrer Karte und den Transaktionen erscheint, startet der Abruf von selbst.")).appFont(.caption) }
                }
                Spacer()
                if running || browser.loading { ProgressView().controlSize(.small) }
            }.padding(14)
            Divider()
            PortalWebView(browser: browser).sensitive([.personal, .amounts]).macFrame(minWidth: 760, minHeight: 620)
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
            while !Task.isCancelled {
                // The user submits the form and confirms the second factor themselves.
                if !running, !loginFilled, !browser.loading, Self.isSignInPage(browser.currentURL),
                   await holds(CommerzbankCardsScripts.signInForm) {
                    loginFilled = await PortalWebSheet.fillStoredLogin(connection, model: model, browser: browser,
                                                                       missingTries: $missingTries)
                }
                let seen = await holds(CommerzbankCardsScripts.probe)
                let ok = browser.onPortal && seen
                if ready != ok { ready = ok }
                if ok, !autoFetched, !running { start() }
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
        task?.cancel()
        browser.webView.evaluateJavaScript("window.__gcCobaCards?.stop()", completionHandler: nil)
    }

    private func signInAgain() {
        loginFilled = false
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
                let done = String(localized: "Commerzbank Firmenkartenportal: \(summary.accountsUpdated) Konten aktualisiert, \(summary.transactionsImported) neue Buchungen.")
                model.toast = ([done] + summary.warnings).joined(separator: " · ")
                // "Schließen" does not stop a running import: the sheet is gone then, and
                // closing again would dismiss a login window opened since.
                if !Task.isCancelled { close() }
            } catch is CancellationError {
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
