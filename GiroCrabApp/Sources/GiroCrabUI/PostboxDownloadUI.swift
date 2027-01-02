import SwiftUI
import WebKit
import GiroCrabCore

/// Postfach of the online banking (norisbank, #2379) in the browser window: the user signs in
/// and downloads documents as usual; every downloaded PDF goes into the vault.
/// Design: `docs/BELEGE_UND_POSTBOX_UI.md` › Postfach im Browserfenster.
struct PostboxDownloadSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let connectionID: Int64
    @State private var browser: PortalBrowser
    @State private var uiDelegate = AmazonUIDelegate()
    @State private var imported = 0
    @State private var known = 0
    @State private var notice: String?

    init(connectionID: Int64, url: URL) {
        self.connectionID = connectionID
        _browser = State(initialValue: PortalBrowser(url: url, domains: PortalDomains([url.host ?? ""]), captureTraffic: false))
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                VStack(alignment: .leading, spacing: 3) {
                    Text("Dokumente aus dem Postfach").appFont(.headline)
                    if let notice {
                        Text(notice).appFont(.caption).foregroundStyle(Theme.warning)
                    } else if imported + known > 0 {
                        Text("Übernommen: \(imported), schon vorhanden: \(known)").appFont(.caption)
                    } else {
                        Text("Melden Sie sich an, öffnen Sie das Postfach und laden Sie die gewünschten Dokumente herunter. GiroCrab übernimmt jedes PDF, dessen Download fertig ist, solange dieses Fenster offen ist.")
                            .appFont(.caption)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                Spacer()
                if browser.loading { ProgressView().controlSize(.small) }
            }
            .padding(14)
            Divider()
            PortalWebView(browser: browser).macFrame(minWidth: 760, minHeight: 620)
            Divider()
            HStack {
                Spacer()
                Button("Fertig") { dismiss() }.keyboardShortcut(.defaultAction)
            }
            .padding(12)
        }
        .webPageDialogs(uiDelegate)
        .task {
            browser.webView.uiDelegate = uiDelegate
            browser.onDownload = { name, data in Task { await take(name, data) } }
        }
        .onDisappear {
            browser.onDownload = nil
            browser.teardown()
        }
    }

    private func take(_ name: String, _ data: Data) async {
        let id = connectionID
        do {
            let stored = try await model.requireVaultOffMain {
                try $0.importPostboxDownload(connectionId: id, fileName: name, bytes: data)
            }
            if stored { imported += 1 } else { known += 1 }
            // also for a known one: a stored copy may have got its account (#4111)
            model.documentsVersion += 1
            notice = nil
        } catch {
            notice = describe(error)
        }
    }
}
