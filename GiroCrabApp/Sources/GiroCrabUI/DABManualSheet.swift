#if os(macOS)
import SwiftUI
import WebKit
import GiroCrabCore

// Design: docs/dab-connector.md
// Only a reconciled snapshot of the manually selected product may be imported.
// The canonical JSON also binds the confirmation to the currency and actual rows.
struct DABManualCapture: Equatable, Sendable {
    let reference: String
    let json: String

    init?(_ info: [String: Any]) {
        guard let reference = DABTable.selectedProductRef(info),
              let number = info["number"] as? String else { return nil }
        let payload: [String: Any]
        if let depot = info["depot"] as? [String: Any],
           let rows = depot["positions"] as? [[String]], let sum = depot["total"] as? String {
            guard rows.allSatisfy({ $0.count == 13 }) else { return nil }
            payload = ["product":"depot", "number":number, "balance":sum, "date":"", "opening":"", "rows":rows]
        } else if let table = info["cash"] as? [[String]],
                  let currency = DABTable.cashCurrency(DABTable.cashTable(table)),
                  let rows = DABTable.bookings(table), let start = table.last, let end = table.first,
                  let date = end[0].split(whereSeparator: { $0.isWhitespace }).last {
            payload = ["product":"cash", "currency":currency, "number":number, "balance":end[1],
                       "date":String(date), "opening":start[1], "rows":rows]
        } else { return nil }
        guard let bytes = try? JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys]) else { return nil }
        self.reference = reference
        json = String(decoding: bytes, as: UTF8.self)
    }
}

/// No persistent cookies, captured credentials, auto-submission, downloads or bank-side
/// mutations. Read the DOM of the bank page only after an explicit user action.
@MainActor
final class DABManualBrowser: NSObject, ObservableObject, WKNavigationDelegate {
    let web: WKWebView
    @Published private(set) var ready = false
    private var navigationRevision = 0
    private var allowed: () -> Bool = { false }

    override init() {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        web = WKWebView(frame: .zero, configuration: config)
        super.init()
        web.navigationDelegate = self
    }

    func start(allowed: @escaping () -> Bool) {
        self.allowed = allowed
        guard allowed(), let url = URL(string: "https://b2b.dab-bank.de/Tradingcenter/") else { return }
        web.load(URLRequest(url: url))
    }

    // Developer screenshot only; the inert page has neither links nor scripts.
    func showDemo() {
        allowed = { false }
        web.loadHTMLString("""
        <!doctype html><meta charset="utf-8"><style>
        body{font:16px -apple-system,sans-serif;margin:32px;color:#21332d;background:#fafafa}
        h1{font-size:22px;border-bottom:3px solid #007956;padding-bottom:12px}
        table{width:100%;border-collapse:collapse;background:white}
        th,td{padding:14px;text-align:left;border-bottom:1px solid #ddd}
        th{background:#e8f3ed}
        </style><h1>DAB Tradingcenter · Demo</h1><p>Beispieldepot · 000000001234</p>
        <table><tr><th>Wertpapier</th><th>Bestand</th><th>Kurs</th><th>Marktwert</th></tr>
        <tr><td>Beispiel AG (TEST01)</td><td>10 Stück</td><td>14,00 EUR</td><td>140,00 EUR</td></tr>
        <tr><td>Demo AG (TEST02)</td><td>5 Stück</td><td>20,00 EUR</td><td>100,00 EUR</td></tr>
        <tr><th colspan="3">Summe</th><th>240,00 EUR</th></tr></table>
        """, baseURL: nil)
    }

    func stop() {
        allowed = { false }
        ready = false
        navigationRevision &+= 1
        web.stopLoading()
        web.loadHTMLString("", baseURL: nil)
    }

    func capture() async throws -> DABManualCapture? {
        try Task.checkCancellation()
        guard allowed(), ready, DABTable.allowed(web.url), !web.isLoading else { return nil }
        let source = web.url
        let revision = navigationRevision
        let result = try await web.callAsyncJavaScript("return " + DABTable.snapshotScript,
                                                       arguments: [:], in: nil, contentWorld: .defaultClient)
        try Task.checkCancellation()
        guard allowed(), navigationRevision == revision, ready,
              web.url == source, !web.isLoading, let info = result as? [String: Any] else { return nil }
        return DABManualCapture(info)
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        navigationRevision &+= 1
        ready = false
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        ready = allowed() && DABTable.allowed(webView.url)
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        ready = false
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        ready = false
    }

    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction,
                 decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
        let url = navigationAction.request.url
        // New windows and non-HTTPS navigation are not needed for this read-only flow.
        guard navigationAction.targetFrame != nil, !navigationAction.shouldPerformDownload else {
            decisionHandler(.cancel); return
        }
        decisionHandler(webView === web && (url?.absoluteString == "about:blank"
                       || (allowed() && ConsentRedirect.allowsMainFrame(url) && DABTable.allowed(url))) ? .allow : .cancel)
    }

    func webView(_ webView: WKWebView, decidePolicyFor navigationResponse: WKNavigationResponse,
                 decisionHandler: @escaping @MainActor @Sendable (WKNavigationResponsePolicy) -> Void) {
        let url = navigationResponse.response.url
        let disposition = (navigationResponse.response as? HTTPURLResponse)?.value(forHTTPHeaderField: "Content-Disposition") ?? ""
        decisionHandler(webView === web && (url?.absoluteString == "about:blank"
                       || (allowed() && DABTable.allowed(url) && navigationResponse.canShowMIMEType
                           && !disposition.lowercased().hasPrefix("attachment"))) ? .allow : .cancel)
    }
}

private struct DABManualWebView: NSViewRepresentable {
    let browser: DABManualBrowser
    func makeNSView(context: Context) -> WKWebView { browser.web }
    func updateNSView(_ view: WKWebView, context: Context) {}
}

struct DABManualSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.reportRedaction) private var redaction
    let connection: BankConnection
    @StateObject private var browser = DABManualBrowser()
    @State private var pin: VaultPin?
    @State private var revision: Int?
    @State private var incarnation: Int64?
    @State private var job: Task<Void, Never>?
    @State private var busy = false
    @State private var capture: DABManualCapture?
    @State private var confirming = false
    @State private var notice = ""

    private var demoPreview: Bool {
        model.isDemo && model.options.demoSheetName == "dab-manual" && AppModel.isMagicDemoLogin(connection.loginName)
    }

    private var permitted: Bool {
        guard let pin, let revision else { return false }
        return redaction.isEmpty && model.dabManualSessionCurrent(connection, pin: pin, revision: revision)
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                VStack(alignment: .leading, spacing: 4) {
                    Text("DAB BNP Paribas").appFont(.headline)
                    Text("Melden Sie sich auf der Bankseite an und öffnen Sie das gewünschte Konto oder Depot.")
                        .appFont(.caption)
                    if demoPreview { Text("Demo-Daten · Keine Bankverbindung").appFont(.caption) }
                    if !notice.isEmpty { Text(notice).appFont(.caption).sensitive() }
                }
                Spacer()
                if busy { ProgressView().controlSize(.small) }
            }.padding(14)
            Divider()
            DABManualWebView(browser: browser).frame(minWidth: 850, minHeight: 540).sensitive()
            Divider()
            HStack {
                Button("Schließen", role: .cancel) { close() }.keyboardShortcut(.cancelAction).disabled(busy)
                Spacer()
                Button("Auswahl synchronisieren") { prepareCapture() }
                    .buttonStyle(.borderedProminent).disabled(busy || !permitted || !browser.ready)
            }.padding(12)
        }
        .task {
            // Screenshot route: no bank contact or import, even with working credentials.
            if demoPreview {
                browser.showDemo()
                return
            }
            guard redaction.isEmpty, let pin = model.pinVault() else { return }
            let revision = model.vaultRevision
            self.pin = pin
            self.revision = revision
            busy = true
            defer { busy = false }
            do {
                let id = connection.id
                let token = try await pin.run { try $0.dabSyncIncarnation(connectionId: id) }
                guard !Task.isCancelled, permitted else { return }
                incarnation = token
                let login = connection
                browser.start { [weak model] in
                    guard let model else { return false }
                    return model.dabManualSessionCurrent(login, pin: pin, revision: revision)
                }
            } catch {
                if permitted { notice = String(localized: "DAB-Zugang konnte nicht geöffnet werden.") }
            }
        }
        .confirmationDialog("Auswahl synchronisieren?", isPresented: $confirming, titleVisibility: .visible) {
            Button("Auswahl synchronisieren") { commitCapture() }
            Button("Abbrechen", role: .cancel) { capture = nil }
        } message: {
            Text("Nur das ausgewählte Konto oder Depot wird aktualisiert. Der Bankzugang gilt dadurch nicht als vollständig abgerufen.")
        }
        .onChange(of: redaction) { _, value in
            if !value.isEmpty { job?.cancel(); browser.stop(); capture = nil }
        }
        .onChange(of: permitted) { _, value in
            if !value { job?.cancel(); browser.stop(); capture = nil }
        }
        .onDisappear { job?.cancel(); browser.stop(); capture = nil }
        .interactiveDismissDisabled(busy)
    }

    private func prepareCapture() {
        guard permitted, !busy else { return }
        capture = nil
        busy = true
        job = Task { @MainActor in
            defer { busy = false }
            let prepared = try? await browser.capture()
            guard permitted, !Task.isCancelled else { return }
            if let prepared {
                capture = prepared
                confirming = true
            } else {
                notice = String(localized: "DAB: Konto, Datum oder Beträge nicht eindeutig. Bitte die vollständige aktuelle Übersicht öffnen.")
            }
        }
    }

    private func commitCapture() {
        guard permitted, !busy, let expected = capture, let pin, let incarnation else { return }
        capture = nil
        busy = true
        job = Task { @MainActor in
            defer { busy = false }
            do {
                // AJAX can replace the selected table without changing its URL.
                guard try await browser.capture() == expected, permitted else {
                    if permitted { notice = String(localized: "Die Auswahl hat sich geändert. Bitte erneut prüfen.") }
                    return
                }
                try Task.checkCancellation()
                let id = connection.id, json = expected.json
                let summary = try await pin.run { try $0.importDabSnapshot(connectionId: id, incarnation: incarnation, snapshotJson: json) }
                await pin.checkpoint()
                guard permitted, !Task.isCancelled else { return }
                model.syncLogVersion &+= 1
                model.reloadAll()
                // In this stage DAB is deliberately not offered in the batch.
                if summary.accountsUpdated > 0 {
                    model.webLoginImportedInSyncRun(connection, summary)
                }
                if summary.accountsUpdated == 0 {
                    // A held-back overlapping account needs the normal selection sheet,
                    // which cannot be presented behind this browser window.
                    model.toast = String(localized: "DAB-Abruf unvollständig. Bitte Zugang prüfen.")
                    close()
                } else if !summary.warnings.isEmpty || summary.historyIncomplete || summary.approvalSkipped {
                    notice = String(localized: "DAB-Abruf unvollständig. Bitte Zugang prüfen.")
                } else {
                    notice = String(localized: "Auswahl aktualisiert.")
                }
            } catch is CancellationError {
            } catch {
                if permitted {
                    model.syncLogVersion &+= 1
                    notice = String(localized: "DAB: Übernahme nicht bestätigt. Bitte Konto, Datumsformat und Salden prüfen.")
                }
            }
        }
    }

    private func close() {
        job?.cancel()
        browser.stop()
        if demoPreview || (revision == model.vaultRevision && model.webLoginConnection?.id == connection.id) {
            model.webLoginConnection = nil
            if !demoPreview { model.checkPendingAccountSelection() }
        }
        dismiss()
    }
}
#endif
