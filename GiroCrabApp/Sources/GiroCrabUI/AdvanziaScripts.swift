import Foundation
import GiroCrabCore

/// The Advanzia web portals. `gebuhrenfrei` is the card portal under another brand
/// and domain; the savings portal has its own API. The portal is chosen once when
/// the connection is added and stored encrypted.
enum AdvanziaPortal: String, CaseIterable, Identifiable, Sendable, Hashable {
    case card
    case gebuhrenfrei
    case tagesgeld
    var id: String { rawValue }
    var title: String {
        switch self {
        case .card: return String(localized: "Kreditkarte")
        case .gebuhrenfrei: return String(localized: "Kreditkarte (Gebührenfrei)")
        case .tagesgeld: return String(localized: "Tagesgeld")
        }
    }
    private var domain: String {
        switch self {
        case .card: return "advanzia.com"
        case .gebuhrenfrei: return "gebuhrenfrei.com"
        case .tagesgeld: return "advanziakonto.com"
        }
    }
    var origin: String { "https://mein." + domain }
    var loginOrigin: String { "https://id." + domain }
    var host: String { URL(string: origin)?.host ?? "" }
    var loginHost: String { URL(string: loginOrigin)?.host ?? "" }
    var domains: PortalDomains { PortalDomains([host], includeBaseDomains: false) }
    var accountKind: AccountKind { isSavings ? .savings : .creditCard }
    var isSavings: Bool { self == .tagesgeld }
}

extension AdvanziaProfile {
    var portalKind: AdvanziaPortal { AdvanziaPortal(rawValue: portal) ?? .card }
}

/// Only transaction responses are retained in the page. No authentication header,
/// cookie, customer response or /details body is copied into Swift or diagnostics.
enum AdvanziaScripts {
    static let hook = #"""
    (() => {
      if (location.origin !== 'https://mein.advanzia.com' || window.__gcAdvanzia) return;
      const nativeFetch = window.fetch.bind(window);
      const history = new Map();
      const accounts = new Set();
      const controllers = new Set();
      const path = value => {
        try {
          const u = new URL(value, location.href);
          if (u.origin !== 'https://mein.advanzia.com') return null;
          const m = u.pathname.match(/^\/api\/accounts\/([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12})\/(transactions(?:\/\d{4}\/\d{1,2})?|details)$/);
          return m ? {url:u.pathname,id:m[1].toLowerCase(),transactions:m[2].startsWith('transactions')} : null;
        } catch { return null; }
      };
      const project = j => {
        if (!j || !Array.isArray(j.transactions) || j.transactions.length > 1000) throw new Error('SCHEMA');
        const keys = ['amount','currency','transactionDate','merchantName','text','status','reference','uniqueReference'];
        return JSON.stringify({transactions:j.transactions.map(t => Object.fromEntries(keys.filter(k => t?.[k] !== undefined).map(k => [k,t[k]])))});
      };
      const remember = (url, text) => {
        const p = path(url);
        if (!p || typeof text !== 'string' || text.length > 3000000) return;
        accounts.add(p.id);
        if (!p.transactions) return;
        try {
          history.set(p.url, project(JSON.parse(text)));
          while (history.size > 36) history.delete(history.keys().next().value);
        } catch { /* Parser and explicit fresh fetch report invalid responses. */ }
      };
      window.fetch = function(input) {
        const url = input instanceof Request ? input.url : String(input);
        const p = path(url);
        if (p) accounts.add(p.id);
        const response = nativeFetch(...arguments);
        if (p?.transactions) response.then(r => { if (r.ok) r.clone().text().then(t => remember(url,t)).catch(() => {}); }).catch(() => {});
        return response;
      };
      const open = XMLHttpRequest.prototype.open;
      XMLHttpRequest.prototype.open = function(method,url) {
        const p = path(String(url));
        if (p) {
          accounts.add(p.id);
          this.addEventListener('load', () => {
            if (p.transactions && this.status >= 200 && this.status < 300 && (this.responseType === '' || this.responseType === 'text')) remember(String(url),this.responseText);
          }, {once:true});
        }
        return open.apply(this,arguments);
      };
      const read = async (url, signal) => {
        const r = await nativeFetch(url,{method:'GET',credentials:'same-origin',cache:'no-store',redirect:'error',headers:{Accept:'application/json'},signal});
        if (!r.ok) throw new Error(r.status === 401 || r.status === 403 ? 'AUTH' : 'HTTP');
        if (!(r.headers.get('content-type') || '').toLowerCase().includes('json')) throw new Error('SCHEMA');
        const reader = r.body.getReader();
        const decoder = new TextDecoder();
        let size=0, text='';
        while (true) {
          const {done,value} = await reader.read();
          if (done) break;
          size += value.byteLength;
          if (size > 3000000) { await reader.cancel(); throw new Error('SIZE'); }
          text += decoder.decode(value,{stream:true});
        }
        return JSON.parse(text + decoder.decode());
      };
      const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
      const sameAccount = id => location.origin === 'https://mein.advanzia.com' &&
        typeof id === 'string' && uuid.test(id) && id === id.toLowerCase() &&
        (accounts.size === 0 || (accounts.size === 1 && accounts.has(id)));
      const statement = async (id, document) => {
        if (!sameAccount(id) || (document !== null && (typeof document !== 'string' || !uuid.test(document))))
          return {error:'ACCOUNT'};
        const c = new AbortController(); controllers.add(c);
        const timeout = setTimeout(() => c.abort(),30000);
        try {
          const listing = document === null;
          const mime = listing ? 'application/json' : 'application/pdf';
          const limit = listing ? 512 * 1024 : 8 * 1024 * 1024;
          const url = '/api/accounts/' + id + '/statements' + (listing ? '' : '/' + document);
          const r = await nativeFetch(url,{method:'GET',credentials:'same-origin',cache:'no-store',redirect:'error',signal:c.signal});
          if (r.status === 401 || r.status === 403) throw new Error('AUTH');
          if (r.status !== 200 || r.redirected) throw new Error('HTTP');
          if ((r.headers.get('content-type') || '').split(';')[0].trim().toLowerCase() !== mime || !r.body)
            throw new Error('SCHEMA');
          if (Number(r.headers.get('content-length')) > limit) throw new Error('SIZE');
          const reader = r.body.getReader();
          let size = 0;
          const chunks = [];
          while (true) {
            const {done,value} = await reader.read();
            if (done) break;
            size += value.byteLength;
            if (size > limit) throw new Error('SIZE');
            chunks.push(value);
          }
          if (!sameAccount(id)) throw new Error('ACCOUNT');
          const bytes = new Uint8Array(size);
          let offset = 0;
          for (const chunk of chunks) { bytes.set(chunk, offset); offset += chunk.byteLength; }
          if (listing) {
            const list = JSON.parse(new TextDecoder('utf-8', {fatal:true}).decode(bytes));
            if (!Array.isArray(list) || list.length > 600) throw new Error('SCHEMA');
            return {listing:JSON.stringify(list.map(item => {
              if (!item || typeof item.statementId !== 'string' || !uuid.test(item.statementId) ||
                  typeof item.fileReference !== 'string' || item.fileReference.length > 512 ||
                  !Number.isInteger(item.forYear) || !Number.isInteger(item.forMonth))
                throw new Error('SCHEMA');
              return {statementId:item.statementId,fileReference:item.fileReference,forYear:item.forYear,forMonth:item.forMonth};
            }))};
          }
          if (String.fromCharCode(...bytes.subarray(0,5)) !== '%PDF-') throw new Error('SCHEMA');
          const chunks64 = [];
          // Multiples of three allow independent encoding without interior padding.
          for (let i = 0; i < size; i += 24576)
            chunks64.push(btoa(String.fromCharCode(...bytes.subarray(i,i+24576))));
          return {pdf:chunks64.join('')};
        } catch(e) {
          const safe = ['AUTH','HTTP','SCHEMA','SIZE','ACCOUNT'];
          return {error:c.signal.aborted?'TIMEOUT':safe.includes(e.message)?e.message:'NETWORK'};
        } finally { c.abort(); clearTimeout(timeout); controllers.delete(c); }
      };
      window.__gcAdvanzia = {
        discover: () => {
          for (const r of performance.getEntriesByType('resource')) { const p=path(r.name); if(p) accounts.add(p.id); }
          return Array.from(accounts);
        },
        openTransactions: () => {
          const labels=['umsätze','umsatzübersicht','transaktionen'];
          const candidates=Array.from(document.querySelectorAll('a,button,[role="tab"]')).filter(e =>
            labels.includes((e.textContent || '').replace(/\s+/g,' ').trim().toLowerCase()) &&
            !e.disabled && e.getBoundingClientRect().width>0);
          if(candidates.length!==1) return false;
          const link=candidates[0];
          if(link.href && new URL(link.href,location.href).origin!==location.origin) return false;
          link.click();return true;
        },
        statement,
        cancel: () => { for (const c of controllers) c.abort(); },
        collect: async id => {
          if (!sameAccount(id)) return {error:'ACCOUNT'};
          const c = new AbortController(); controllers.add(c);
          const timeout = setTimeout(() => c.abort(),30000);
          try {
            const base = '/api/accounts/' + id;
            const current = project(await read(base + '/transactions',c.signal));
            const details = await read(base + '/details',c.signal);
            if (typeof details?.accountId !== 'string' || details.accountId.toLowerCase() !== id || details.currency !== 'EUR' ||
                typeof details.balance !== 'number' || !Number.isFinite(details.balance)) throw new Error('BALANCE');
            const bodies = Array.from(history.entries()).filter(([url]) => url.startsWith(base + '/transactions/')).map(([,body])=>body);
            bodies.push(current);
            if (bodies.reduce((n,b)=>n+b.length,0)>12000000) throw new Error('SIZE');
            const amounts = {balance: details.balance};
            for (const key of ['creditLimit', 'openToBuy']) {
              if (Number.isFinite(details[key])) amounts[key] = details[key];
            }
            return {bodies,balance:JSON.stringify(amounts)};
          } catch(e) {
            const safe = ['AUTH','HTTP','SCHEMA','SIZE','BALANCE','ACCOUNT'];
            return {error:e.name==='AbortError'?'TIMEOUT':safe.includes(e.message)?e.message:'NETWORK'};
          } finally {clearTimeout(timeout);controllers.delete(c);}
        }
      };
    })();
    """#

    static func hook(for portal: AdvanziaPortal) -> String {
        // Both card portals run the same script, each bound to its own origin.
        portal.isSavings ? tagesgeldHook
            : hook.replacingOccurrences(of: AdvanziaPortal.card.origin, with: portal.origin)
    }

    static func discover(_ portal: AdvanziaPortal) -> String {
        "if(location.origin !== '\(portal.origin)') return []; return window.__gcAdvanzia?.discover() ?? [];"
    }

    static func openTransactions(_ portal: AdvanziaPortal) -> String {
        "if(location.origin !== '\(portal.origin)') return false; return window.__gcAdvanzia?.openTransactions() ?? false;"
    }

    static func collect(_ portal: AdvanziaPortal) -> String {
        "if(location.origin !== '\(portal.origin)' || !window.__gcAdvanzia) return {error:'AUTH'}; return await window.__gcAdvanzia.collect(account);"
    }

    static func statement(_ portal: AdvanziaPortal) -> String {
        "if(location.origin !== '\(portal.origin)' || !window.__gcAdvanzia) return {error:'AUTH'}; return await window.__gcAdvanzia.statement(account, statementID || null);"
    }

    /// The overnight savings portal (`mein.advanziakonto.com`) has a different
    /// API than the card portal. The IBAN from `accounts/details` is the stable
    /// account identity; transactions are read for the last 24 months.
    static let tagesgeldHook = #"""
    (() => {
      if (location.origin !== 'https://mein.advanziakonto.com' || window.__gcAdvanzia) return;
      const nativeFetch = window.fetch.bind(window);
      const controllers = new Set();
      let account = null;
      const normalize = value => typeof value === 'string' ? value.replace(/\s+/g, '').toUpperCase() : null;
      const isIban = value => typeof value === 'string' && /^[A-Z]{2}[0-9]{2}[A-Z0-9]{11,30}$/.test(value);
      const projectDetails = j => {
        if (!j || typeof j !== 'object' || typeof j.advanziaIban !== 'string' || j.currencyIso3 !== 'EUR')
          throw new Error('SCHEMA');
        const balance = typeof j.currentBalance === 'number' ? j.currentBalance
          : (typeof j.currentBalance === 'string' && j.currentBalance.trim() !== '' ? Number(j.currentBalance) : NaN);
        if (!Number.isFinite(balance)) throw new Error('SCHEMA');
        return JSON.stringify({
          advanziaIban: j.advanziaIban,
          coreBankingAccountNumber: typeof j.coreBankingAccountNumber === 'string' ? j.coreBankingAccountNumber : '',
          currencyIso3: j.currencyIso3,
          currentBalance: balance,
          beneficiary: typeof j.beneficiary === 'string' ? j.beneficiary : ''
        });
      };
      const remember = text => {
        if (typeof text !== 'string' || text.length > 512000) return;
        try {
          const j = JSON.parse(text);
          projectDetails(j);
          const iban = normalize(j.advanziaIban);
          if (isIban(iban)) account = iban;
        } catch { /* The explicit collect reports invalid responses. */ }
      };
      const path = value => {
        try {
          const u = new URL(value, location.href);
          if (u.origin !== 'https://mein.advanziakonto.com') return null;
          if (u.pathname === '/api/deposit/accounts/details') return {kind:'details'};
          if (/^\/api\/deposit\/transactions\/\d{4}\/\d{1,2}\/\d{4}\/\d{1,2}$/.test(u.pathname)) return {kind:'transactions'};
          if (/^\/api\/deposit\/statements(\/[0-9a-fA-F-]{36})?$/.test(u.pathname)) return {kind:'statements'};
          return null;
        } catch { return null; }
      };
      window.fetch = function(input) {
        const url = input instanceof Request ? input.url : String(input);
        const p = path(url);
        const response = nativeFetch(...arguments);
        if (p?.kind === 'details') response.then(r => { if (r.ok) r.clone().text().then(remember).catch(() => {}); }).catch(() => {});
        return response;
      };
      const open = XMLHttpRequest.prototype.open;
      XMLHttpRequest.prototype.open = function(method,url) {
        const p = path(String(url));
        if (p?.kind === 'details') this.addEventListener('load', () => {
          if (this.status >= 200 && this.status < 300 && (this.responseType === '' || this.responseType === 'text')) remember(this.responseText);
        }, {once:true});
        return open.apply(this,arguments);
      };
      const read = async (url, signal) => {
        const r = await nativeFetch(url,{method:'GET',credentials:'same-origin',cache:'no-store',redirect:'error',headers:{Accept:'application/json'},signal});
        if (!r.ok) throw new Error(r.status === 401 || r.status === 403 ? 'AUTH' : 'HTTP');
        if (!(r.headers.get('content-type') || '').toLowerCase().includes('json')) throw new Error('SCHEMA');
        const reader = r.body.getReader();
        const decoder = new TextDecoder();
        let size=0, text='';
        while (true) {
          const {done,value} = await reader.read();
          if (done) break;
          size += value.byteLength;
          if (size > 3000000) { await reader.cancel(); throw new Error('SIZE'); }
          text += decoder.decode(value,{stream:true});
        }
        return JSON.parse(text + decoder.decode());
      };
      const project = j => {
        if (!j || !Array.isArray(j.transactions) || j.transactions.length > 5000) throw new Error('SCHEMA');
        const keys = ['amount','currency','referenceNumber','text','transactionCode','transactionDate','transactionDateTime','type','uniqueReference'];
        return JSON.stringify({transactions:j.transactions.map(t => Object.fromEntries(keys.filter(k => t?.[k] !== undefined).map(k => [k,t[k]])))});
      };
      const sameAccount = id => location.origin === 'https://mein.advanziakonto.com' && isIban(id) &&
        (account === null || account === id);
      const statement = async (id, document) => {
        if (!sameAccount(id) || (document !== null && (typeof document !== 'string' || !/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(document))))
          return {error:'ACCOUNT'};
        const c = new AbortController(); controllers.add(c);
        const timeout = setTimeout(() => c.abort(),30000);
        try {
          const listing = document === null;
          const mime = listing ? 'application/json' : 'application/pdf';
          const limit = listing ? 512 * 1024 : 8 * 1024 * 1024;
          const url = '/api/deposit/statements' + (listing ? '' : '/' + document);
          const r = await nativeFetch(url,{method:'GET',credentials:'same-origin',cache:'no-store',redirect:'error',signal:c.signal});
          if (r.status === 401 || r.status === 403) throw new Error('AUTH');
          if (r.status !== 200 || r.redirected) throw new Error('HTTP');
          if ((r.headers.get('content-type') || '').split(';')[0].trim().toLowerCase() !== mime || !r.body)
            throw new Error('SCHEMA');
          if (Number(r.headers.get('content-length')) > limit) throw new Error('SIZE');
          const reader = r.body.getReader();
          let size = 0;
          const chunks = [];
          while (true) {
            const {done,value} = await reader.read();
            if (done) break;
            size += value.byteLength;
            if (size > limit) throw new Error('SIZE');
            chunks.push(value);
          }
          if (!sameAccount(id)) throw new Error('ACCOUNT');
          const bytes = new Uint8Array(size);
          let offset = 0;
          for (const chunk of chunks) { bytes.set(chunk, offset); offset += chunk.byteLength; }
          if (listing) {
            const list = JSON.parse(new TextDecoder('utf-8', {fatal:true}).decode(bytes));
            if (!Array.isArray(list) || list.length > 600) throw new Error('SCHEMA');
            return {listing:JSON.stringify(list.map(item => {
              if (!item || typeof item.statementId !== 'string' || !/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(item.statementId) ||
                  typeof item.fileReference !== 'string' || item.fileReference.length > 512 ||
                  !Number.isInteger(item.forYear) || !Number.isInteger(item.forMonth))
                throw new Error('SCHEMA');
              return {statementId:item.statementId,fileReference:item.fileReference,forYear:item.forYear,forMonth:item.forMonth};
            }))};
          }
          if (String.fromCharCode(...bytes.subarray(0,5)) !== '%PDF-') throw new Error('SCHEMA');
          const chunks64 = [];
          for (let i = 0; i < size; i += 24576)
            chunks64.push(btoa(String.fromCharCode(...bytes.subarray(i,i+24576))));
          return {pdf:chunks64.join('')};
        } catch(e) {
          const safe = ['AUTH','HTTP','SCHEMA','SIZE','ACCOUNT'];
          return {error:c.signal.aborted?'TIMEOUT':safe.includes(e.message)?e.message:'NETWORK'};
        } finally { c.abort(); clearTimeout(timeout); controllers.delete(c); }
      };
      // The SPA may have loaded the details before the hook was installed. A
      // single authenticated prefetch makes the IBAN available for discovery.
      try {
        nativeFetch('/api/deposit/accounts/details',{method:'GET',credentials:'same-origin',cache:'no-store',redirect:'error',headers:{Accept:'application/json'}})
          .then(r => r.ok ? r.text() : Promise.reject(new Error('HTTP')))
          .then(remember).catch(() => {});
      } catch { /* discovery stays empty; collect reports the real error */ }
      window.__gcAdvanzia = {
        discover: () => account ? [account] : [],
        openTransactions: () => false,
        statement,
        cancel: () => { for (const c of controllers) c.abort(); },
        collect: async id => {
          if (!sameAccount(id)) return {error:'ACCOUNT'};
          const c = new AbortController(); controllers.add(c);
          const timeout = setTimeout(() => c.abort(),30000);
          try {
            const details = await read('/api/deposit/accounts/details',c.signal);
            const detailsJson = projectDetails(details);
            const iban = normalize(details.advanziaIban);
            if (!isIban(iban) || iban !== id) throw new Error('ACCOUNT');
            const now = new Date();
            const toYear = now.getFullYear(), toMonth = now.getMonth() + 1;
            const from = new Date(Date.UTC(toYear, toMonth - 1, 1));
            from.setUTCMonth(from.getUTCMonth() - 23);
            const transactions = await read('/api/deposit/transactions/' + from.getUTCFullYear() + '/' +
              (from.getUTCMonth() + 1) + '/' + toYear + '/' + toMonth, c.signal);
            account = iban;
            return {details: detailsJson, transactions: project(transactions)};
          } catch(e) {
            const safe = ['AUTH','HTTP','SCHEMA','SIZE','ACCOUNT'];
            return {error:e.name==='AbortError'?'TIMEOUT':safe.includes(e.message)?e.message:'NETWORK'};
          } finally {clearTimeout(timeout);controllers.delete(c);}
        }
      };
    })();
    """#
}

enum AdvanziaSecurity {
    static func isPortalURL(_ url: URL?, portal: AdvanziaPortal = .card) -> Bool {
        allowed(url, host: portal.host)
    }
    static func isLoginURL(_ url: URL?, portal: AdvanziaPortal = .card) -> Bool {
        allowed(url, host: portal.loginHost)
    }
    private static func allowed(_ url: URL?, host: String) -> Bool {
        url?.scheme == "https" && url?.host == host && (url?.port == nil || url?.port == 443)
            && url?.user == nil && url?.password == nil
    }
    static func account(_ value: String, portal: AdvanziaPortal = .card) -> String? {
        if portal.isSavings {
            return normalizedSavingsIban(value)
        }
        return UUID(uuidString: value)?.uuidString.lowercased()
    }

    /// The portal's IBAN is the account identity: trim and uppercase, then check the
    /// country-specific length so a wrong-sized IBAN can never bind an account.
    private static func normalizedSavingsIban(_ value: String) -> String? {
        let iban = String(value.filter { !$0.isWhitespace }).uppercased()
        guard iban.count >= 5,
              let expectedLength = ibanLength(for: String(iban.prefix(2))),
              iban.count == expectedLength,
              iban.range(of: "^[A-Z]{2}[0-9]{2}[A-Z0-9]{11,30}$", options: .regularExpression) != nil
        else { return nil }
        return iban
    }

    /// ISO 13616 IBAN length per country code (country + check digits + BBAN).
    private static let ibanLengths: [String: Int] = [
        "AD": 24, "AE": 23, "AL": 28, "AT": 20, "AZ": 28, "BA": 20, "BE": 16, "BG": 22, "BH": 22,
        "BI": 27, "BR": 29, "BY": 28, "CH": 21, "CR": 22, "CY": 28, "CZ": 24, "DE": 22, "DJ": 27,
        "DK": 18, "DO": 28, "EE": 20, "EG": 29, "ES": 24, "FI": 18, "FK": 18, "FO": 34, "FR": 27,
        "GB": 22, "GE": 22, "GI": 23, "GL": 34, "GR": 27, "GT": 28, "HR": 21, "HU": 28, "IE": 22,
        "IL": 23, "IQ": 23, "IS": 26, "IT": 27, "JO": 30, "KW": 30, "KZ": 20, "LB": 28, "LC": 32,
        "LI": 21, "LT": 20, "LU": 20, "LV": 21, "LY": 25, "MC": 27, "MD": 24, "ME": 22, "MK": 19,
        "MN": 20, "MR": 34, "MT": 31, "NI": 28, "NL": 18, "NO": 15, "OM": 23, "PK": 24, "PL": 28,
        "PS": 29, "PT": 25, "QA": 29, "RO": 24, "RS": 22, "RU": 33, "SA": 24, "SC": 31, "SD": 18,
        "SE": 24, "SI": 19, "SK": 24, "SM": 27, "SO": 23, "ST": 25, "SV": 28, "TL": 23, "TN": 24,
        "TR": 28, "UA": 29, "VA": 22, "VG": 24, "XK": 20,
    ]

    private static func ibanLength(for country: String) -> Int? { ibanLengths[country] }
    static func errorMessage(_ code: String, portal: AdvanziaPortal = .card) -> String {
        switch code {
        case "AUTH": return String(localized: "Advanzia-Sitzung abgelaufen. Bitte erneut anmelden und die gewählte Freigabe bestätigen.")
        case "TIMEOUT": return String(localized: "Advanzia hat nicht rechtzeitig geantwortet. Bitte den Abruf erneut starten.")
        case "ACCOUNT":
            return portal.isSavings
                ? String(localized: "Advanzia meldet ein anderes Konto. Der Import wurde gestoppt.")
                : String(localized: "Advanzia meldet eine andere Karte. Der Import wurde gestoppt.")
        case "DISCOVERY":
            return portal.isSavings
                ? String(localized: "Das Advanzia-Tagesgeldkonto wurde noch nicht erkannt. Öffnen Sie im Bankfenster die Kontoseite; GiroCrab übernimmt die Daten anschließend automatisch.")
                : String(localized: "Die Advanzia-Karte wurde noch nicht erkannt. Öffnen Sie im Bankfenster die Umsatzübersicht; GiroCrab übernimmt die Daten anschließend automatisch.")
        case "HTTP": return String(localized: "Die Advanzia-API hat den Abruf abgelehnt. Bitte erneut anmelden oder den Abruf wiederholen.")
        case "SCHEMA": return String(localized: "Die Advanzia-Antwort hat ein unerwartetes Format. Es wurden keine unvollständigen Daten importiert.")
        case "SIZE": return String(localized: "Die Advanzia-Antwort ist zu groß. Es wurden keine unvollständigen Daten importiert.")
        case "BALANCE": return String(localized: "Der Advanzia-Bankkontostand konnte nicht bestätigt werden. Es wurden keine Umsätze importiert.")
        default: return portal.isSavings
            ? String(localized: "Advanzia konnte nicht sicher abgerufen werden. Bitte die Kontoseite öffnen und erneut versuchen.")
            : String(localized: "Advanzia konnte nicht sicher abgerufen werden. Bitte die Umsatzübersicht öffnen und erneut versuchen.")
        }
    }
}
