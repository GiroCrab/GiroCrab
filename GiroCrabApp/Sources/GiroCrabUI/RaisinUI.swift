import SwiftUI
import WebKit
import GiroCrabCore

/// Raisin / WeltSparen portal. Design page: `docs/raisin-connector.md`.
///
/// The user signs in (e-mail, password, SMS code) in the visible web view. The page script
/// remembers the customer id and the authorization the portal itself sends to its API, in a
/// JavaScript closure that never reaches Swift, logs or the vault, and then reads a fixed set of
/// GET endpoints. The sign-in requests are never read or replayed. Only selected account,
/// balance, booking and holdings fields cross the bridge.
enum RaisinScripts {
    static let hook = #"""
    (() => {
      const pageOrigin = 'https://www.raisin.com';
      if (location.origin !== pageOrigin || window.__gcRaisin) return;
      const api = 'https://api2.weltsparen.de';
      const nativeFetch = window.fetch;
      let authorization = null;
      let customer = null;
      class AuthenticationError extends Error {}
      const fail = message => { throw new Error('Raisin: ' + message); };
      const trusted = url => {
        try { return new URL(url, location.href).origin === api; } catch { return false; }
      };
      const note = url => {
        const m = /\/(BAC_[0-9_]+)(?:[/?]|$)|customer(?:_id|Id)(?:=|\+eq\+)(BAC_[0-9_]+)/.exec(String(url));
        if (m) customer = m[1] || m[2];
      };
      const remember = headers => {
        try { const value = new Headers(headers || {}).get('authorization'); if (value) authorization = value; } catch {}
      };
      window.fetch = function(input, init) {
        const url = input instanceof Request ? input.url : String(input);
        const headers = init?.headers || (input instanceof Request ? input.headers : {});
        const response = nativeFetch.apply(this, arguments);
        if (trusted(url)) {
          response.then(r => { if (r.ok) { note(url); remember(headers); } }).catch(() => {});
        }
        return response;
      };
      const open = XMLHttpRequest.prototype.open;
      const setHeader = XMLHttpRequest.prototype.setRequestHeader;
      const requests = new WeakMap();
      XMLHttpRequest.prototype.open = function(method, url) {
        const request = {url: String(url), headers: {}};
        requests.set(this, request);
        this.addEventListener('load', () => {
          if (this.status >= 200 && this.status < 300 && trusted(request.url)) { note(request.url); remember(request.headers); }
        }, {once:true});
        return open.apply(this, arguments);
      };
      XMLHttpRequest.prototype.setRequestHeader = function(name, value) {
        const request = requests.get(this);
        if (request && trusted(request.url)) request.headers[name] = value;
        return setHeader.apply(this, arguments);
      };
      const get = async (path, tolerate) => {
        if (location.origin !== pageOrigin || !customer) throw new AuthenticationError('Raisin: Bitte erneut anmelden.');
        const controller = new AbortController();
        const timeout = setTimeout(() => controller.abort(), 30000);
        try {
          const headers = {'Accept':'application/json'};
          if (authorization) headers.Authorization = authorization;
          const r = await nativeFetch.call(window, api + path, {
            method: 'GET', headers, credentials: authorization ? 'omit' : 'include',
            redirect: 'error', signal: controller.signal
          });
          if (tolerate && (r.status === 403 || r.status === 404)) return null;
          if (r.status === 401 || r.status === 403) {
            customer = null;
            authorization = null;
            throw new AuthenticationError('Raisin: Bitte erneut anmelden.');
          }
          if (!r.ok) fail('Abruf fehlgeschlagen (HTTP ' + r.status + '). Bitte erneut anmelden.');
          return await r.json();
        } catch (e) {
          if (e instanceof AuthenticationError || e && /^Raisin/.test(e.message)) throw e;
          fail('Abruf fehlgeschlagen.');
        } finally { clearTimeout(timeout); }
      };
      const amount = m => m && m.amount ? m.amount : null;
      // one deposit: only ids, type, bank, maturity and the two balances
      const deposit = e => {
        const d = e && e.deposit;
        if (!d || !d.id || !d.product_type) fail('Unbekanntes Anlageformat.');
        if (String(d.deposit_state).toUpperCase() !== 'OPENED') return null;
        const acc = e.accounting || {};
        const balance = amount(acc.balance), available = amount(acc.available_balance);
        if (balance && available && balance.currency !== available.currency) fail('Abweichende Währungen.');
        const bank = e.product && e.product.deposit_taking_bank || {};
        return {type:'deposit', id:String(d.id), productType:String(d.product_type),
          bankName:bank.name ? String(bank.name).slice(0, 80) : null,
          maturityDate:d.maturity_date ? String(d.maturity_date).slice(0, 10) : null,
          currency:String((balance || available || {}).currency || d.currency),
          balance:balance ? balance.denomination : null, available:available ? available.denomination : null};
      };
      // the single deposit lists its bookings (the dashboard does not); only these fields leave
      const depositBookings = async id => {
        const full = await get('/dbff/v1/public/deposits/' + encodeURIComponent(id) + '?customer_id=' +
          encodeURIComponent(customer || '') + '&locale=de-de', true);
        const list = full && full.accounting && full.accounting.transactions;
        if (!Array.isArray(list)) return null;
        return list.map(t => ({id:String(t.transaction_id), state:String(t.transaction_state),
          date:t.value_date ? String(t.value_date).slice(0, 10) : null, type:String(t.type),
          currency:t.amount && t.amount.currency, amount:t.amount && t.amount.denomination}));
      };
      const clearingBookings = async (id, since) => {
        const from = since ? String(since).slice(0, 10) : '2015-01-01', limit = 100, rows = [];
        for (let offset = 0; offset < 10000; offset += limit) {
          const page = await get('/tams/v1/accounts/' + encodeURIComponent(id) + '/transactions?offset=' +
            offset + '&limit=' + limit + '&date_from=' + encodeURIComponent(from));
          if (!Array.isArray(page)) fail('Keine Umsätze erkannt.');
          for (const t of page) rows.push({id:String(t.id), status:String(t.status), amount:t.amount,
            currency:t.currencyCode, bookingDate:t.bookingDate, valueDate:t.valueDate,
            counterparty:t.counterpartyName || null, counterpartyIban:t.counterpartyIban || null,
            purpose:t.referenceText || null, endToEndId:t.endToEndId || null});
          if (page.length < limit) return rows;
        }
        fail('Die Umsatzliste ist unvollständig.');
      };
      // positions with name and class; missing details skip this portfolio
      const positions = async inv => {
        const d = await get('/pia/api/v3/product-instance/' + encodeURIComponent(inv) +
          '/details?embed=model_portfolio');
        if (!d || !Array.isArray(d.current_allocation)) fail('Keine Positionen erkannt.');
        const info = {};
        const model = d.embedded && d.embedded.model_portfolio && d.embedded.model_portfolio.allocations;
        for (const a of Array.isArray(model) ? model : []) if (a && a.security) info[a.security.isin] = a.security;
        return d.current_allocation.map(a => ({isin:String(a.instrument_id), quantity:a.quantity,
          value:a.gross_amount, currency:a.currency,
          name:(info[a.instrument_id] || {}).title || null, category:(info[a.instrument_id] || {}).category || null}));
      };
      window.__gcRaisin = {
        ready: () => location.origin === pageOrigin && !!customer,
        collect: async () => {
          const cid = encodeURIComponent(customer || '');
          const accounts = [];
          const list = await get('/tams/v1/accounts?filter=customerId+eq+' + cid + '+%26+type+eq+TA_INTERNAL');
          if (!Array.isArray(list)) fail('Keine Kontodaten erkannt. Bitte erneut anmelden.');
          for (const item of list) {
            if (!item || !item.id) continue;
            const a = await get('/tams/v1/accounts/' + encodeURIComponent(item.id) + '?embed=balance');
            if (String(a.state).toUpperCase() !== 'ACTIVE') continue;
            accounts.push({type:'clearing', id:String(a.id), iban:a.iban || null,
              bankName:a.servicingBankDetail && a.servicingBankDetail.bankName || null,
              currency:String(a.currencyCode || 'EUR'), balance:a.balance ? a.balance.current : null,
              transactions:await clearingBookings(String(a.id), a.activationDate || a.createdDate)});
          }
          const deps = await get('/dbff/v1/public/deposits/dashboard/active?customer_id=' + cid +
            '&locale=de-DE&sort_by=opening_order_date&order_by=desc');
          if (!deps || !Array.isArray(deps.entries)) fail('Keine Anlagedaten erkannt. Bitte erneut anmelden.');
          // a partial list would leave deposits out silently
          if (Number.isFinite(deps.total) && deps.total > deps.entries.length) fail('Die Anlageliste ist unvollständig.');
          for (const e of deps.entries) {
            const d = deposit(e);
            if (d) { d.transactions = await depositBookings(d.id); accounts.push(d); }
          }
          const inv = await get('/pia/api/v2/product_instance?customer_domain_id=' + cid +
            '&pageId=%2Fde-de%2Fdashboard%2Finvestments%2F', true);
          for (const p of (inv && inv.product_instances) || []) {
            if (String(p.state).toUpperCase() !== 'ACTIVE') continue;
            const portfolio = {type:'investment', id:String(p.inv_number), name:p.name ? String(p.name).slice(0, 80) : null,
              currency:String(p.currency || 'EUR'), value:p.portfolio_value, cash:p.cash_balance,
              accountNumber:p.securities_account_number ? String(p.securities_account_number) : null};
            try {
              portfolio.holdings = await positions(portfolio.id);
            } catch (e) {
              if (e instanceof AuthenticationError) throw e;
              portfolio.positionsUnavailable = true;
            }
            accounts.push(portfolio);
          }
          return JSON.stringify({version:1, asOf:new Date().toISOString().slice(0, 10), accounts});
        }
      };
    })();
    """#

    static let probe = #"""
    location.origin === 'https://www.raisin.com' && !!window.__gcRaisin?.ready()
    """#
}

struct RaisinWebSheet: View {
    @Environment(\.reportRedaction) private var redaction
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let connection: BankConnection
    @State private var browser = PortalBrowser(url: URL(string: "https://www.raisin.com/")!,
        domains: PortalDomains(kind: .raisin), captureTraffic: false, userScript: RaisinScripts.hook)
    @State private var uiDelegate = AmazonUIDelegate()
    @State private var ready = false
    @State private var running = false
    @State private var progress = ""
    @State private var notice: String?
    @State private var task: Task<Void, Never>?

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                VStack(alignment: .leading, spacing: 3) {
                    Text("\(redaction.masking(connection.displayName)) – Raisin").appFont(.headline)
                    if running { Text(progress).appFont(.caption) }
                    else if let notice { Text(notice).appFont(.caption).foregroundStyle(Theme.warning) }
                    else { Text(ready ? String(localized: "Angemeldet – der Bestand kann abgerufen werden.") : String(localized: "Melden Sie sich bei Raisin an (E-Mail, Passwort und SMS-Code).")).appFont(.caption) }
                }
                Spacer()
                if running || browser.loading { ProgressView().controlSize(.small) }
            }.padding(14)
            Divider()
            PortalWebView(browser: browser).macFrame(minWidth: 760, minHeight: 620)
            Divider()
            HStack {
                Button("Schließen", role: .cancel) { task?.cancel(); close() }.keyboardShortcut(.cancelAction)
                Spacer()
                Button("Bestand abrufen") { start() }.buttonStyle(.borderedProminent).disabled(!ready || running)
            }.padding(12)
        }
        .webPageDialogs(uiDelegate)
        .task {
            browser.webView.uiDelegate = uiDelegate
            while !Task.isCancelled {
                let authenticated = (try? await browser.webView.evaluateJavaScript(RaisinScripts.probe)) as? Bool ?? false
                let ok = browser.onPortal && authenticated
                if ready != ok { ready = ok }
                try? await Task.sleep(nanoseconds: 1_000_000_000)
            }
        }
        .onDisappear { task?.cancel(); browser.teardown() }
        .interactiveDismissDisabled(running)
    }

    private func run(_ script: String) async throws -> String {
        try Task.checkCancellation()
        let guardScript = "if (location.origin !== 'https://www.raisin.com' || !window.__gcRaisin) throw new Error('Raisin: Bitte erneut anmelden.');\n"
        let result: Any?
        do {
            result = try await browser.webView.callAsyncJavaScript(guardScript + script, arguments: [:], in: nil, contentWorld: .page)
        } catch {
            try Task.checkCancellation()
            // The page script's own message; WebKit's generic text says nothing. Text that
            // carries a URL is never shown (it can hold tokens).
            let message = ((error as NSError).userInfo["WKJavaScriptExceptionMessage"] as? String) ?? ""
            if !message.isEmpty, message.count <= 160, !message.contains("://") {
                throw RaisinError.portal(message)
            }
            throw RaisinError.unreadable
        }
        try Task.checkCancellation()
        guard let string = result as? String else { throw RaisinError.unreadable }
        return string
    }

    private func start() {
        running = true
        notice = nil
        task = Task {
            guard let pin = model.pinVault() else { running = false; return }
            let connectionId = connection.id
            do {
                progress = String(localized: "Bestand abrufen …")
                let snapshot = try await run("return await window.__gcRaisin.collect();")
                let summary = try await pin.run { try $0.importRaisinSnapshot(connectionId: connectionId, snapshotJson: snapshot) }
                model.webLoginImportedInSyncRun(connection, summary)
                if model.isCurrent(pin) {
                    model.toast = String(localized: "Raisin: \(summary.accountsUpdated) Konten aktualisiert.")
                    close()
                }
            } catch is CancellationError {
            } catch { notice = describe(error) }
            await pin.checkpoint()
            running = false
            model.reloadAll()
            // accounts another login already delivers wait for a choice (#346)
            model.checkPendingAccountSelection()
        }
    }

    private func close() { model.webLoginConnection = nil; dismiss() }
}

private enum RaisinError: LocalizedError {
    case unreadable
    case portal(String)
    var errorDescription: String? {
        switch self {
        case .unreadable: return String(localized: "Raisin: Die Portalantwort konnte nicht gelesen werden.")
        case .portal(let message): return message
        }
    }
}
