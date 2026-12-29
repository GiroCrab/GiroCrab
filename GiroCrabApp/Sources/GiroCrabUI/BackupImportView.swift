import SwiftUI

/// „Vorhandene Daten importieren“ › Datenbank › GiroCrab: restores a backup
/// from „Tresor sichern …“, like Einstellungen › Sicherheit › „Tresor
/// wiederherstellen …“. Unlike the other sources it replaces the vault.
struct BackupImportView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    /// Tells the sheet that the restore is running (it locks the source switch).
    @Binding var running: Bool
    @Binding var source: MoneyMoneyImportSheet.Source

    @State private var fileURL: URL?
    @State private var password = ""
    @State private var picking = false
    @State private var request: RestoreRequest?
    @State private var restoring = false
    @State private var error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            ImportAssistantHeader(title: String(localized: "Vorhandene Daten importieren"),
                                  subtitle: String(localized: "Wählen Sie, woher die Daten kommen. Die Originaldaten bleiben unverändert."))
            Form {
                ImportSourceSection(source: $source).disabled(restoring)
                Section {
                    ImportFileRow(title: "Sicherung", url: fileURL, name: fileURL?.lastPathComponent ?? "") { picking = true }
                    SecureField("Passwort", text: $password)
                        .visibleInsertionPoint()
                        .textContentType(.password)
                } header: {
                    Text("Datei").appSectionHeader()
                } footer: {
                    Text("Ersetzt alle Daten dieses Tresors durch die Sicherung. Ist der Abgleich aktiv, kommen Änderungen Ihrer anderen Geräte beim nächsten Abgleich wieder hinzu.")
                        .appFont(.caption).foregroundStyle(Theme.secondary)
                        .leadingFooter()
                }
            }
            .formStyle(.grouped)
            .scrollContentBackground(.hidden) // flush with the sheet, like the other sources
            #if os(macOS)
            .scrollDisabled(true)
            .frame(maxWidth: .infinity, minHeight: 470, maxHeight: 470, alignment: .top)
            #endif
            if let error {
                Label(error, systemImage: "exclamationmark.triangle")
                    .appFont(.callout).foregroundStyle(Theme.warning)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            AssistantFooter(cancelDisabled: restoring, cancel: { dismiss() },
                            nextTitle: "Wiederherstellen",
                            nextDisabled: fileURL == nil || password.isEmpty || restoring,
                            busy: restoring) {
                guard let url = fileURL else { return }
                restoring = true; error = nil
                request = RestoreRequest(url: url, password: password)
            }
        }
        .interactiveDismissDisabled(restoring)
        .onChange(of: restoring) { _, now in running = now }
        .fileImporter(isPresented: $picking, allowedContentTypes: [VaultBackup.contentType, .data]) { result in
            if case .success(let url) = result { fileURL = url; error = nil }
        }
        #if os(macOS)
        // always start in the home folder, not wherever the last panel of any kind ended (#779)
        .fileDialogDefaultDirectory(FileManager.default.homeDirectoryForCurrentUser)
        #endif
        .restoreConfirmation($request) { answer in
            restoring = false
            switch answer {
            case .restored: dismiss()
            case .failed: error = model.toast; model.toast = nil
            case .cancelled: break
            }
        }

    }
}
