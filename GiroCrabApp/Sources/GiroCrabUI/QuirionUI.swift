import SwiftUI
import WebKit
import GiroCrabCore

/// Authorization stays in the page's JavaScript closure, never in Swift, logs
/// or the vault. Installed before the portal's first authenticated request.
enum QuirionScripts {
    static let hook = #"""
    (() => {
      if (location.origin !== 'https://banking.quirion.de' || window.__gcQuirion) return;
      const origin = 'https://api.it-aws-prod.quirion.de';
      const prefix = '/legacy/v1/';
      const nativeFetch = window.fetch;
      let authorization = null;
      const trusted = url => {
        try { const u = new URL(url, location.href);
          return u.origin === origin && u.pathname.startsWith(prefix);
        } catch { return false; }
      };
      const remember = (url, headers) => {
        if (!trusted(url)) return;
        const value = new Headers(headers || {}).get('authorization');
        if (value) authorization = value;
      };
      window.fetch = function(input, init) {
        const url = input instanceof Request ? input.url : String(input);
        const headers = init?.headers || (input instanceof Request ? input.headers : {});
        const response = nativeFetch.apply(this, arguments);
        if (trusted(url)) response.then(r => { if (r.ok) remember(url, headers); }).catch(() => {});
        return response;
      };
      const open = XMLHttpRequest.prototype.open;
      const setHeader = XMLHttpRequest.prototype.setRequestHeader;
      const requests = new WeakMap();
      XMLHttpRequest.prototype.open = function(method, url) {
        const request = {url: String(url), headers: {}};
        requests.set(this, request);
        this.addEventListener('load', () => {
          if (this.status >= 200 && this.status < 300) remember(request.url, request.headers);
        }, {once:true});
        return open.apply(this, arguments);
      };
      XMLHttpRequest.prototype.setRequestHeader = function(name, value) {
        const request = requests.get(this);
        if (request && trusted(request.url)) request.headers[name] = value;
        return setHeader.apply(this, arguments);
      };
      const request = async (path, body, read) => {
        if (location.origin !== 'https://banking.quirion.de' || !authorization)
          throw new Error('quirion: Bitte erneut anmelden.');
        if (!path.startsWith(prefix) || path.includes('://')) throw new Error('quirion: Ungültiger Abruf.');
        const controller = new AbortController();
        const timeout = setTimeout(() => controller.abort(), 30000);
        try {
          const r = await nativeFetch.call(window, origin + path, {
            method: body === undefined ? 'GET' : 'POST', credentials: 'omit', redirect: 'error',
            headers: {'Authorization':authorization, 'Accept':'application/json', 'Content-Type':'application/json'},
            ...(body === undefined ? {} : {body:JSON.stringify(body)}), signal:controller.signal
          });
          if (!r.ok) {
            if (r.status === 401 || r.status === 403) authorization = null;
            throw new Error('quirion: Abruf fehlgeschlagen (HTTP ' + r.status + '). Bitte erneut anmelden.');
          }
          return await read(r);  // the time limit covers the body too
        } finally { clearTimeout(timeout); }
      };
      const json = (path, body) => request(path, body, r => r.json());
      const identifier = n => {
        if (!Number.isSafeInteger(n) || n <= 0) throw new Error('quirion: Ungültige Konto-ID.');
        return String(n);
      };
      // GIROCRAB_DEPOT_DEBUG=1 only: a row's field names ('?' = not in `keys`) with every value blanked.
      let shapes = false;
      const blank = (v, keys) => Array.isArray(v) ? [] : v && typeof v === 'object'
        ? Object.fromEntries(Object.entries(v).map(([k,x]) =>
            [(keys.includes(k) ? '' : '?') + (/^[A-Za-z_]{1,39}[0-9]?$/.test(k) ? k : '<id>'), blank(x,keys)]))
        : {number:0,string:'',boolean:false}[typeof v] ?? null;
      const fields = (object, keys) => ({...Object.fromEntries(keys.filter(k => object?.[k] !== undefined).map(k => [k, object[k]])),
        ...(shapes && object ? {shape:blank(object,keys)} : {})});
      const cashKeys = ['accountHolder','iban','sortKey','currency','exchangeRate','balance'];
      const txKeys = ['amount','currency','status','bookingDate','valutaDate','type','verwendungszweck','Verwendungszweck',
        'creditorAccountHolder','creditorIban','debtorAccountHolder','debtorIban'];
      const history = async (businessPartnerId, ipsId, start) => {
        const timestamp = Date.parse(start);
        if (!Number.isFinite(timestamp)) throw new Error('quirion: Unbekannter Beginn der Umsatzhistorie.');
        const range = Math.max(3000, Math.ceil((Date.now() - timestamp) / 86400000) + 366);
        const body = {businessPartnerId, range, status:'CLOSED', type:'ALL'};
        if (ipsId !== undefined) body.ipsId = ipsId;
        const tx = await json(prefix + 'transactions', body);
        if (!Array.isArray(tx)) throw new Error('quirion: Ungültige Umsatzhistorie.');
        return tx.map(t => fields(t, txKeys));
      };
      window.__gcQuirion = {
        ready: () => !!authorization,
        collect: async debug => {
          shapes = debug === true;
          const user = await json(prefix + 'user');
          if (!Array.isArray(user.businessPartner)) throw new Error('quirion: Keine Konten erkannt.');
          const partners = [];
          for (const bp of user.businessPartner.filter(b => b.status === 'OPEN')) {
            const bpId = identifier(bp.businessPartnerId);
            const base = prefix + 'business-partners/' + bpId;
            const b = await json(base + '?clearing=true&products=true&history=false&historyYear=false&reference=false&users=false&wphg=false');
            if (b.businessPartnerId !== bp.businessPartnerId || !Array.isArray(b.products)) throw new Error('quirion: Unvollständige Kontoübersicht.');
            const partner = {businessPartnerId:bp.businessPartnerId, name:bp.name, balanceDate:bp.balanceDate,
              clearing:b.clearing ? fields(b.clearing, cashKeys) : null, products:[]};
            if (partner.clearing) partner.clearingTransactions = await history(bp.businessPartnerId, undefined, bp.createdAt);
            for (const p of b.products.filter(p => p.status === 'OPEN')) {
              const productId = identifier(p.ipsId);
              const d = await json(base + '/products/' + productId + '?condition=false&debit=false&depotitems=true&liquid=true&history=false&historyYear=false&savingsplans=false&transactions=false&wphg=false');
              if (!d.liquid || !Array.isArray(d.depotItems)) throw new Error('quirion: Unvollständiges Depot.');
              partner.products.push({
                summary:fields(p,['ipsId','businessPartnerId','name','status','depotBalance','balance','balanceDate']),
                detail:{liquid:fields(d.liquid,cashKeys), depotItems:d.depotItems.map(i => fields(i,
                  ['isin','name','shortName','quantity','value','aktuellerKurs','einstandskurs','exchangeRate']))},
                transactions:await history(bp.businessPartnerId, p.ipsId, p.createdAt)
              });
            }
            partners.push(partner);
          }
          return JSON.stringify({version:1,partners});
        },
        documents: async () => {
          const data = await json(prefix + 'postbox?status=ALL&from=2000-01-01&to=' + new Date().toISOString().slice(0,10));
          if (!Array.isArray(data.documents)) throw new Error('quirion: Ungültige Postbox.');
          return JSON.stringify(data.documents.map(d => fields(d,['id','businessPartnerId','displayName','createdAt'])));
        },
        pdf: async id => {
          if (typeof id !== 'string' || !id) throw new Error('quirion: Ungültige Dokument-ID.');
          let encoded = await request(prefix + 'postbox/download', {doc:id}, r => r.text());
          if (encoded.startsWith('"')) encoded = JSON.parse(encoded);
          if (!atob(encoded).startsWith('%PDF-')) throw new Error('quirion: Der Download ist kein PDF.');
          return encoded;
        }
      };
    })();
    """#

    static let probe = #"""
    location.origin === 'https://banking.quirion.de' && !!window.__gcQuirion?.ready()
    """#

    static let loginURL = URL(string: "https://banking.quirion.de/login/")!

    /// The page a stale session ends on (`/logout/inactivity`).
    static func isLoggedOutPage(_ url: URL?) -> Bool {
        url?.host?.lowercased() == loginURL.host && url?.pathComponents.dropFirst().first == "logout"
    }
}

/// One fetch of a quirion login. It outlives the window: with a stored login it runs unseen
/// (`QuirionBackgroundModifier`) and shows the window only when it needs the user.
@MainActor
@Observable
final class QuirionSession {
    let connection: BankConnection
    let browser: PortalBrowser
    let uiDelegate = AmazonUIDelegate()
    /// Runs without a window. Never set again once the window was shown.
    private(set) var hidden: Bool
    private(set) var ready = false
    private(set) var running = false
    private(set) var progress = ""
    private(set) var notice: String?
    var includeDocuments: Bool
    @ObservationIgnored private weak var model: AppModel?
    @ObservationIgnored private var loop: Task<Void, Never>?
    @ObservationIgnored private var task: Task<Void, Never>?
    /// Stored login was filled in (or none is stored).
    @ObservationIgnored private var loginFilled = false
    @ObservationIgnored private var missingTries = 0
    /// Once per session each: a rejected password is never sent again (the portal could lock
    /// the login), and after the first fetch the user steers.
    @ObservationIgnored private var loginSubmitted = false
    @ObservationIgnored private var autoFetched = false
    @ObservationIgnored private var loggedOutPolls = 0
    /// Bookings stored so far: a retry for missing PDFs brings none and must not hide them.
    @ObservationIgnored private var imported = 0
    /// The vault is storing the bookings: ended now, the run would not count them.
    @ObservationIgnored var importing = false
    /// What the user asked for meanwhile, done right after: skip or close, or "Alle abbrechen".
    private enum End { case login, run }
    @ObservationIgnored private var afterImport: End?
    /// Polls (one per second) without progress while hidden.
    @ObservationIgnored private var idlePolls = 0

    init(connection: BankConnection, model: AppModel, dataStore: WKWebsiteDataStore) {
        self.connection = connection
        self.model = model
        hidden = model.connectionStatus(connection.id)?.hasPin == true && !Self.autofillDisabled(connection)
        includeDocuments = !model.documentsOffConnectionIDs.contains(connection.id)
        browser = PortalBrowser(url: QuirionScripts.loginURL, domains: PortalDomains(kind: .quirion),
                                captureTraffic: false, userScript: QuirionScripts.hook, websiteDataStore: dataStore)
        browser.webView.uiDelegate = uiDelegate
    }

    private static func autofillDisabled(_ c: BankConnection) -> Bool {
        AppDefaults.store.bool(forKey: AppModel.portalLoginAutofillDisabledKey(c.id))
    }

    /// Whether a hidden fetch shows its window: the form did not take the stored login, or the
    /// portal wants something else after it (code, approval, new password, an unknown page).
    nonisolated static func needsUser(loginFilled: Bool, loginSubmitted: Bool, idlePolls: Int) -> Bool {
        idlePolls >= (loginFilled && !loginSubmitted ? 5 : loginSubmitted ? 12 : 25)
    }

    func show() { hidden = false }

    /// Skipped or cancelled while the bookings are being stored: ends right after. False otherwise.
    func endAfterImport(wholeRun: Bool = false) -> Bool {
        guard importing else { return false }
        // a skip after "Alle abbrechen" does not let the run go on
        if afterImport != .run { afterImport = wholeRun ? .run : .login }
        return true
    }

    /// Does what `endAfterImport` put off, unless another login took over. False if nothing was.
    func endIfWanted() -> Bool {
        guard let end = afterImport else { return false }
        afterImport = nil
        if let model, model.quirionSession === self { end == .run ? model.cancelAllSync() : model.cancelWebLogin() }
        return true
    }

    /// "Schließen" / "Abbrechen".
    func closeByUser() {
        if !endAfterImport() { close() }
    }

    func start() {
        guard loop == nil else { return }
        loop = Task { [weak self] in
            while !Task.isCancelled {
                await self?.poll()
                try? await Task.sleep(nanoseconds: 1_000_000_000)
            }
        }
    }

    func stop() {
        loop?.cancel()
        task?.cancel()
        browser.teardown()
    }

    private func poll() async {
        guard let model, !running else { return }
        // The second poll there: the page has ended the stale session by then.
        if !browser.loading, QuirionScripts.isLoggedOutPage(browser.currentURL) {
            loggedOutPolls += 1
            if loggedOutPolls == 2 { browser.webView.load(URLRequest(url: QuirionScripts.loginURL)) }
        } else if !browser.loading { loggedOutPolls = 0 }
        if !ready, !loginFilled, !browser.loading, browser.onPortal, browser.onLoginPage {
            loginFilled = await PortalWebSheet.fillStoredLogin(
                connection, model: model, browser: browser,
                missingTries: Binding(get: { self.missingTries }, set: { self.missingTries = $0 }), requireLoginForm: true)
            if loginFilled { idlePolls = 0 }
        }
        // Only a login GiroCrab filled in; a code or approval stays with the user. Asked again
        // here: the session may have ended or privacy mode begun since it was filled in.
        guard !Task.isCancelled else { return }
        if !ready, loginFilled, !loginSubmitted, !browser.loading,
           !PortalWebSheet.redactedNow(), !Self.autofillDisabled(connection), let host = QuirionScripts.loginURL.host {
            loginSubmitted = await browser.submitFilledLogin(onlyHost: host)
            if loginSubmitted { idlePolls = 0 }
        }
        let authenticated = (try? await browser.webView.evaluateJavaScript(QuirionScripts.probe)) as? Bool ?? false
        guard !Task.isCancelled else { return }
        let ok = browser.onPortal && !browser.onLoginPage && authenticated
        if ready != ok { ready = ok }
        if ok, !autoFetched { fetch(); return }
        idlePolls += 1
        if hidden, Self.needsUser(loginFilled: loginFilled, loginSubmitted: loginSubmitted, idlePolls: idlePolls) { show() }
    }

    private func run(_ script: String, arguments: [String: Any] = [:]) async throws -> String {
        try Task.checkCancellation()
        let guardScript = "if (location.origin !== 'https://banking.quirion.de' || !window.__gcQuirion) throw new Error('quirion: Bitte erneut anmelden.');\n"
        let result = try await browser.webView.callAsyncJavaScript(guardScript + script, arguments: arguments, in: nil, contentWorld: .page)
        try Task.checkCancellation()
        guard let string = result as? String else { throw QuirionError.unreadable }
        return string
    }

    func fetch() {
        guard let model, !running else { return }
        // also set by the button: a failed manual fetch is not repeated by itself
        autoFetched = true
        running = true
        notice = nil
        task = Task { [self] in
            guard let pin = model.pinVault() else { running = false; return }
            let connectionId = connection.id
            do {
                progress = String(localized: "Depotpositionen und Umsatzhistorie abrufen …")
                let snapshot = try await run("return await window.__gcQuirion.collect(debug);", arguments: ["debug": AppModel.debugLogEnabled])
                importing = true
                defer { importing = false }
                let summary = try await pin.run { try $0.importQuirionSnapshot(connectionId: connectionId, snapshotJson: snapshot) }
                // ended meanwhile: a newer attempt of a sync run must not count this import
                try Task.checkCancellation()
                let withDocuments = includeDocuments && !model.documentsOffConnectionIDs.contains(connectionId)
                imported += Int(summary.transactionsImported)
                // the bookings are stored; the note stays unless the documents get through too
                model.webLoginImportedInSyncRun(connectionId, imported: imported,
                                                note: withDocuments ? String(localized: "PDF-Postbox nicht vollständig abgerufen") : nil)
                importing = false
                if endIfWanted() { throw CancellationError() }
                var downloaded = 0
                var failed = 0
                if withDocuments {
                    progress = String(localized: "Postbox und Archiv auflisten …")
                    let list = try await run("return await window.__gcQuirion.documents();")
                    let pending = try await pin.run { try $0.pendingQuirionDocuments(connectionId: connectionId, documentsJson: list) }
                    var streak = QuirionFailureStreak()
                    for (index, metadata) in pending.enumerated() {
                        try Task.checkCancellation()
                        progress = String(localized: "PDF \(index + 1) von \(pending.count) …")
                        do {
                            guard let data = metadata.data(using: .utf8),
                                  let doc = try JSONSerialization.jsonObject(with: data) as? [String: Any],
                                  let id = doc["id"] as? String else { throw QuirionError.unreadable }
                            let encoded = try await run("return await window.__gcQuirion.pdf(id);", arguments: ["id":id])
                            guard let bytes = Data(base64Encoded: encoded) else { throw QuirionError.unreadable }
                            if try await pin.run({ try $0.importQuirionDocument(connectionId: connectionId, documentJson: metadata, bytes: bytes) }) { downloaded += 1 }
                            streak.succeeded()
                        } catch is CancellationError { throw CancellationError() }
                        catch {
                            failed += 1
                            if streak.failed() { failed += pending.count - index - 1; break }
                        }
                    }
                }
                let message = String(localized: "quirion: \(summary.accountsUpdated) Konten/Depots aktualisiert, \(summary.transactionsImported) neue Buchungen, \(downloaded) neue PDFs.")
                try Task.checkCancellation()
                model.toast = message
                if failed == 0 {
                    model.webLoginImportedInSyncRun(connectionId, imported: imported)
                    close()
                }
                else { notice = message + " " + String(localized: "\(failed) PDFs nicht abrufbar. Ein erneuter Abruf lädt nur fehlende Dokumente.") }
            } catch is CancellationError {
            } catch {
                if !endIfWanted() { notice = describe(error) }
            }
            await pin.checkpoint()
            running = false
            if notice != nil { show() }
            model.documentsVersion += 1
            model.reloadAll()
            // accounts another login already delivers wait for a choice (#346)
            model.checkPendingAccountSelection()
        }
    }

    /// Ends this session only: closed meanwhile, another login window may be open.
    private func close() {
        if model?.quirionSession === self { model?.webLoginConnection = nil }
    }
}

/// Runs the fetch of a quirion login and keeps its web view mounted with a desktop layout,
/// outside the visible content, while no window shows it.
struct QuirionBackgroundModifier: ViewModifier {
    @Environment(AppModel.self) private var model

    func body(content: Content) -> some View {
        content
            .onChange(of: model.webLoginConnection?.id, initial: true) { model.updateQuirionSession() }
            .background(alignment: .topLeading) {
                if let session = model.quirionSession, session.hidden {
                    AdvanziaWebHost(browser: session.browser).frame(width: 900, height: 650)
                        .frame(width: 0, height: 0, alignment: .topLeading)
                        .clipped().opacity(0).allowsHitTesting(false).accessibilityHidden(true)
                }
            }
            .overlay(alignment: .bottom) {
                if let session = model.quirionSession, session.hidden {
                    HStack(spacing: 10) {
                        ProgressView().controlSize(.small)
                        Text("quirion wird abgerufen …")
                        Button("Fenster zeigen") { session.show() }
                        Button("Abbrechen", role: .cancel) { session.closeByUser() }
                    }.appFont(.caption).padding(10)
                        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10)).padding(8)
                }
            }
    }
}

struct QuirionWebSheet: View {
    @Environment(AppModel.self) private var model
    let connection: BankConnection

    var body: some View {
        if let session = model.quirionSession, session.connection.id == connection.id {
            QuirionSessionView(session: session)
        }
    }
}

private struct QuirionSessionView: View {
    @Environment(\.reportRedaction) private var redaction
    @Environment(AppModel.self) private var model
    @Bindable var session: QuirionSession
    /// "Dokumente abrufen" of the connection (bank connection dialog): off = no list, no PDFs.
    private var documentsOn: Bool { !model.documentsOffConnectionIDs.contains(session.connection.id) }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                VStack(alignment: .leading, spacing: 3) {
                    Text("\(redaction.masking(session.connection.displayName)) – quirion").appFont(.headline)
                    if session.running { Text(session.progress).appFont(.caption) }
                    else if let notice = session.notice { Text(notice).appFont(.caption).foregroundStyle(Theme.warning) }
                    else { Text(session.ready ? String(localized: "Angemeldet – Depot, Konten und Historie können abgerufen werden.") : String(localized: "Melden Sie sich bei quirion an und bestätigen Sie gegebenenfalls die Anmeldung.")).appFont(.caption) }
                }
                Spacer()
                if session.running || session.browser.loading { ProgressView().controlSize(.small) }
            }.padding(14)
            Divider()
            AdvanziaWebHost(browser: session.browser).macFrame(minWidth: 760, minHeight: 620)
            Divider()
            HStack {
                Button("Schließen", role: .cancel) { session.closeByUser() }.keyboardShortcut(.cancelAction)
                Toggle("PDF-Postbox inkl. Archiv", isOn: $session.includeDocuments).disabled(session.running || !documentsOn)
                Spacer()
                Button("Depot und Konten abrufen") { session.fetch() }.buttonStyle(.borderedProminent)
                    .disabled(!session.ready || session.running)
            }.padding(12)
        }
        .webPageDialogs(session.uiDelegate)
        .interactiveDismissDisabled(session.running)
    }
}

/// Aborts the PDF loop after repeated failures in a row (expired session, portal change).
struct QuirionFailureStreak {
    static let limit = 3
    private var count = 0
    mutating func succeeded() { count = 0 }
    /// Returns true once the limit of consecutive failures is reached.
    mutating func failed() -> Bool { count += 1; return count >= Self.limit }
}

private enum QuirionError: LocalizedError {
    case unreadable
    var errorDescription: String? { String(localized: "quirion: Die Portalantwort konnte nicht gelesen werden.") }
}
