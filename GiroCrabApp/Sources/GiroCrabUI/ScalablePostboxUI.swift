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
    let connection: BankConnection

    @State private var store = WKWebsiteDataStore.nonPersistent()
    @State private var currentURL: URL?
    @State private var foundCookies: String?
    @State private var info = String(localized: "Melden Sie sich wie gewohnt bei Scalable Capital an und bestätigen Sie die Freigabe in der Scalable-App. Danach schließt sich das Fenster automatisch.")

    @MainActor private static var lastAutoApply: [Int64: Date] = [:]

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                SymbolTile(symbol: "safari", tint: connection.connector.tint, size: 28)
                VStack(alignment: .leading, spacing: 1) {
                    Text("Scalable Capital – Anmeldung für das Postfach").appFont(.headline)
                    Text(info).appFont(.caption).foregroundStyle(Theme.secondary)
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
            ScalableWebView(
                url: URL(string: "https://de.scalable.capital/secure-login")!,
                store: store,
                onURLChanged: { currentURL = $0 }
            )
            .macFrame(minWidth: 760, minHeight: 640)
            Divider()
            SyncPromptButtons(cancel: { model.cancelWebLogin() }) {
                Button {
                    if let c = foundCookies { handOver(cookies: c) }
                } label: {
                    Text("Sitzung übernehmen").frame(maxWidth: .infinity)
                }
                .keyboardShortcut(.defaultAction)
                .buttonStyle(.borderedProminent)
                .disabled(foundCookies == nil)
            }
            .padding(12)
        }
        .task {
            while !Task.isCancelled {
                if Self.isCockpitURL(currentURL), await Self.scalableCookies(in: store) != nil {
                    let recent = Self.lastAutoApply[connection.id].map { Date().timeIntervalSince($0) < 120 } ?? false
                    if recent {
                        if let fresh = await Self.scalableCookies(in: store) {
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
                        if Self.isCockpitURL(currentURL), let fresh = await Self.scalableCookies(in: store) {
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

    private func handOver(cookies: String) {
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

#if os(macOS)
struct ScalableWebView: NSViewRepresentable {
    let url: URL
    let store: WKWebsiteDataStore
    let onURLChanged: @MainActor (URL?) -> Void

    func makeCoordinator() -> ScalableWebCoordinator {
        ScalableWebCoordinator(onURLChanged: onURLChanged)
    }

    func makeNSView(context: Context) -> WKWebView {
        let v = WKWebView(frame: .zero, configuration: ScalableWebCoordinator.makeConfiguration(store: store))
        v.navigationDelegate = context.coordinator
        context.coordinator.attach(to: v)
        v.load(URLRequest(url: url))
        return v
    }

    func updateNSView(_ nsView: WKWebView, context: Context) {}
}
#else
struct ScalableWebView: UIViewRepresentable {
    let url: URL
    let store: WKWebsiteDataStore
    let onURLChanged: @MainActor (URL?) -> Void

    func makeCoordinator() -> ScalableWebCoordinator {
        ScalableWebCoordinator(onURLChanged: onURLChanged)
    }

    func makeUIView(context: Context) -> WKWebView {
        let v = WKWebView(frame: .zero, configuration: ScalableWebCoordinator.makeConfiguration(store: store))
        v.navigationDelegate = context.coordinator
        context.coordinator.attach(to: v)
        v.load(URLRequest(url: url))
        return v
    }

    func updateUIView(_ uiView: WKWebView, context: Context) {}
}
#endif
