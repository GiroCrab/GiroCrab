import SwiftUI
import WebKit
import GiroCrabCore

/// Opens `de.scalable.capital/secure-login` in an embedded WKWebView so the user can complete
/// login, any Auth0 captcha, and Scalable app 2FA natively. Once the cockpit loads, the web
/// session cookies are handed over to the Rust core (stored encrypted in the vault until Scalable
/// rejects them or the user clears the session, never in a persistent WebKit store on disk) and the
/// window closes automatically so the core fetches all mailbox and broker PDFs in the background (#4543).
///
/// The WebKit data store lives in memory only (`nonPersistent`) so cookies never linger on disk
/// outside the encrypted vault.
struct ScalableWebLoginSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.reportRedaction) private var redaction
    let connection: BankConnection

    @State private var webHolder = ScalableWebHolder()
    @State private var currentURL: URL?
    @State private var foundCookies: String?
    /// Restarts the cookie polling after a confirmation found the session gone.
    @State private var pollRound = 0
    /// „Sitzung übernehmen“ reading the cookies; cancelled when the login closes.
    @State private var confirmTask: Task<Void, Never>?
    /// Vault the sheet was opened in: a login handed to another vault would name another connection there.
    @State private var openedRevision: Int?
    @State private var info = String(localized: "Melden Sie sich wie gewohnt bei Scalable Capital an und bestätigen Sie die Freigabe in der Scalable-App. Danach schließt sich das Fenster automatisch.")

    @MainActor private static var lastAutoApply: [Int64: Date] = [:]

    private var hidden: Bool { !redaction.effective.isDisjoint(with: [.personal, .amounts]) }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                SymbolTile(symbol: "safari", tint: connection.connector.tint, size: 28)
                VStack(alignment: .leading, spacing: 1) {
                    Text("Scalable Capital – Anmeldung für das Postfach").appFont(.headline)
                    if hidden {
                        Text("Der Privatmodus verdeckt die Portalseite. Schalten Sie ihn aus, um sich anzumelden.")
                            .appFont(.caption).foregroundStyle(Theme.warning)
                    } else {
                        Text(info).appFont(.caption).foregroundStyle(Theme.secondary)
                    }
                }
                Spacer()
                SyncBatchProgressLabel()
                if foundCookies != nil {
                    Label("Sitzung gefunden", systemImage: "checkmark.seal.fill")
                        .foregroundStyle(Theme.inflow)
                        .appFont(.caption)
                } else {
                    ProgressView().controlSize(.small)
                }
            }
            .padding(14)
            Divider()
            // Taken out of the window while privacy mode hides personal data or amounts, keeping
            // the WKWebView alive in `webHolder` so toggling privacy mode does not reload login.
            Group {
                if hidden {
                    Color.clear
                } else {
                    ScalableWebView(
                        holder: webHolder,
                        url: URL(string: "https://de.scalable.capital/secure-login")!,
                        onURLChanged: { currentURL = $0 }
                    )
                }
            }
            .sensitive([.personal, .amounts])
            .macFrame(minWidth: 760, minHeight: 640)
            Divider()
            SyncPromptButtons(cancel: { model.cancelWebLogin() }) {
                Button {
                    confirm()
                } label: {
                    Text("Sitzung übernehmen").frame(maxWidth: .infinity)
                }
                .keyboardShortcut(.defaultAction)
                .buttonStyle(.borderedProminent)
                .disabled(foundCookies == nil)
            }
            .padding(12)
        }
        .onAppear { if openedRevision == nil { openedRevision = model.vaultRevision } }
        .onDisappear { confirmTask?.cancel() }
        .task(id: pollRound) {
            while !Task.isCancelled {
                if Self.isCockpitURL(currentURL), await Self.scalableCookies(in: webHolder.store) != nil {
                    guard !Task.isCancelled else { return }
                    let recent = Self.lastAutoApply[connection.id].map { Date().timeIntervalSince($0) < 120 } ?? false
                    if recent {
                        if let fresh = await Self.scalableCookies(in: webHolder.store) {
                            guard !Task.isCancelled else { return }
                            foundCookies = fresh
                            info = String(localized: "Sitzung gefunden – bitte „Sitzung übernehmen“ wählen.")
                            return
                        }
                    } else {
                        info = String(localized: "Angemeldet – Sitzung wird übernommen …")
                        try? await Task.sleep(nanoseconds: 800_000_000)
                        guard !Task.isCancelled else { return }
                        // Re-verify the web view is still in the cockpit/broker area (not bounced
                        // back to /secure-login) and read fresh cookies after the settle pause.
                        if Self.isCockpitURL(currentURL), let fresh = await Self.scalableCookies(in: webHolder.store) {
                            guard !Task.isCancelled else { return }
                            foundCookies = fresh
                            Self.lastAutoApply[connection.id] = Date()
                            handOver(cookies: fresh)
                            return
                        }
                        info = String(localized: "Melden Sie sich wie gewohnt bei Scalable Capital an und bestätigen Sie die Freigabe in der Scalable-App. Danach schließt sich das Fenster automatisch.")
                    }
                }
                try? await Task.sleep(nanoseconds: 700_000_000)
            }
        }
    }

    /// Hands over the browser's current session, not the header cached when the sheet found it: the portal may
    /// have replaced or dropped its cookies since. Without a usable session the login stays open.
    private func confirm() {
        confirmTask?.cancel()
        confirmTask = Task { @MainActor in
            let fresh = await Self.scalableCookies(in: webHolder.store)
            // „Abbrechen“ meanwhile, or the prompt is no longer this login's: nothing is handed over
            guard !Task.isCancelled, model.webLoginConnection?.id == connection.id else { return }
            if let fresh {
                handOver(cookies: fresh)
            } else {
                foundCookies = nil
                info = String(localized: "Die Sitzung ist nicht mehr gültig. Bitte melden Sie sich erneut bei Scalable Capital an.")
                pollRound += 1
            }
        }
    }

    private func handOver(cookies: String) {
        if let openedRevision, openedRevision != model.vaultRevision {
            model.cancelWebLogin()
            dismiss()
            model.showError(String(localized: "Anmeldung nicht übernommen"),
                            String(localized: "Der Tresor wurde gewechselt, während das Anmeldefenster offen war."))
            return
        }
        model.applyScalableWebSession(connection, cookies: cookies)
        dismiss()
    }

    /// Restricts main-frame navigations inside the embedded login window to Scalable Capital
    /// HTTPS hosts (subframes remain allowed for Auth0/captcha widgets).
    static func allowsMainFrame(_ url: URL?) -> Bool {
        guard let url, url.scheme == "https", url.port == nil,
              let host = url.host?.lowercased() else { return false }
        return host == "scalable.capital" || host.hasSuffix(".scalable.capital")
    }

    /// True once the user completed login + 2FA and landed on the Scalable cockpit/broker area.
    static func isCockpitURL(_ url: URL?) -> Bool {
        guard let url, url.scheme == "https", url.port == nil,
              url.host?.lowercased() == "de.scalable.capital" else { return false }
        let path = url.path.lowercased()
        return path.hasPrefix("/cockpit") || path.hasPrefix("/broker")
    }

    /// Cookie host belonging to Scalable Capital (`de.scalable.capital` or `.scalable.capital`).
    static func isScalableCookieHost(_ domain: String?) -> Bool {
        guard var h = domain?.lowercased() else { return false }
        if h.hasPrefix(".") { h.removeFirst() }
        if h.hasSuffix(".") { h.removeLast() }
        return h == "scalable.capital" || h == "de.scalable.capital"
    }

    static func cookieHeader(from cookies: [HTTPCookie]) -> String? {
        let matching = cookies.filter { isScalableCookieHost($0.domain) }
        guard !matching.isEmpty else { return nil }
        if matching.contains(where: { $0.name == "auth0Session" && $0.value.lowercased() == "false" }) {
            return nil
        }
        let pairs = matching.compactMap { c -> String? in
            let name = c.name.trimmingCharacters(in: .whitespacesAndNewlines)
            let value = c.value.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !name.isEmpty,
                  !name.contains("\r"), !name.contains("\n"), !name.contains(";"), !name.contains("="),
                  !value.contains("\r"), !value.contains("\n"), !value.contains(";") else { return nil }
            return "\(name)=\(value)"
        }
        return pairs.isEmpty ? nil : pairs.joined(separator: "; ")
    }

    @MainActor
    static func scalableCookies(in store: WKWebsiteDataStore) async -> String? {
        let cookies = await store.httpCookieStore.allCookies()
        return cookieHeader(from: cookies)
    }
}

final class ScalableWebCoordinator: NSObject, WKNavigationDelegate {
    private let onURLChanged: @MainActor (URL?) -> Void
    private var urlObservation: NSKeyValueObservation?

    init(onURLChanged: @escaping @MainActor (URL?) -> Void) {
        self.onURLChanged = onURLChanged
    }

    @MainActor
    func attach(to webView: WKWebView) {
        urlObservation = webView.observe(\.url, options: [.new]) { [weak self] view, _ in
            Task { @MainActor in
                self?.onURLChanged(view.url)
            }
        }
    }

    @MainActor
    static func makeConfiguration(store: WKWebsiteDataStore) -> WKWebViewConfiguration {
        let cfg = WKWebViewConfiguration()
        cfg.websiteDataStore = store
        cfg.defaultWebpagePreferences.preferredContentMode = .desktop
        return cfg
    }

    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction,
                 decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
        let ok = !(navigationAction.targetFrame?.isMainFrame ?? true)
            || ScalableWebLoginSheet.allowsMainFrame(navigationAction.request.url)
        decisionHandler(ok ? .allow : .cancel)
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        onURLChanged(webView.url)
    }
}

/// Owns the non-persistent `WKWebView` for the lifetime of the sheet so toggling privacy mode
/// hides and restores the view without tearing down or reloading an in-progress login.
@MainActor
final class ScalableWebHolder {
    let store = WKWebsiteDataStore.nonPersistent()
    private var webView: WKWebView?
    private var coordinator: ScalableWebCoordinator?

    func webView(url: URL, onURLChanged: @escaping @MainActor (URL?) -> Void) -> WKWebView {
        if let existing = webView { return existing }
        let coord = ScalableWebCoordinator(onURLChanged: onURLChanged)
        let v = WKWebView(frame: .zero, configuration: ScalableWebCoordinator.makeConfiguration(store: store))
        v.navigationDelegate = coord
        coord.attach(to: v)
        v.load(URLRequest(url: url))
        self.coordinator = coord
        self.webView = v
        return v
    }
}

#if os(macOS)
struct ScalableWebView: NSViewRepresentable {
    let holder: ScalableWebHolder
    let url: URL
    let onURLChanged: @MainActor (URL?) -> Void

    func makeNSView(context: Context) -> WKWebView {
        holder.webView(url: url, onURLChanged: onURLChanged)
    }

    func updateNSView(_ nsView: WKWebView, context: Context) {}
}
#else
struct ScalableWebView: UIViewRepresentable {
    let holder: ScalableWebHolder
    let url: URL
    let onURLChanged: @MainActor (URL?) -> Void

    func makeUIView(context: Context) -> WKWebView {
        holder.webView(url: url, onURLChanged: onURLChanged)
    }

    func updateUIView(_ uiView: WKWebView, context: Context) {}
}
#endif
