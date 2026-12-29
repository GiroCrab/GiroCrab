import SwiftUI
import UniformTypeIdentifiers

/// Rules and names for „Tresor sichern …“ (see `AppModel+Backup.swift`).
enum VaultBackup {
    static let minPasswordLength = 8
    static let fileExtension = "girocrab-backup"
    /// Declared with that extension in `Xcode/LaunchInfo.plist` and `package-macos-app.sh`: for an
    /// undeclared (dynamic) type the macOS save panel adds the extension a second time.
    static let contentType = UTType(exportedAs: "de.girocrab.backup", conformingTo: .data)

    /// Long enough and typed the same twice.
    static func acceptable(_ password: String, repeated: String) -> Bool {
        password.count >= minPasswordLength && password == repeated
    }

    /// „Passwort vorschlagen“: lower-case letters and digits without
    /// look-alikes (l/1, o/0), easy to read and type if it must be.
    static let passwordAlphabet = Array("abcdefghijkmnpqrstuvwxyz23456789")

    /// Three groups of six like the Passwords app, e.g. "kawxe7-hupdyq-bomtiz":
    /// 18 characters from 32, about 90 bits, from the system's secure generator.
    static func suggestedPassword() -> String {
        var rng = SystemRandomNumberGenerator()
        return (0..<3).map { _ in
            String((0..<6).map { _ in passwordAlphabet.randomElement(using: &rng)! })
        }.joined(separator: "-")
    }

    /// E.g. "GiroCrab-Sicherung 2026-11-15.girocrab-backup".
    static func fileName(date: Date = .now) -> String {
        let day = date.formatted(.iso8601.year().month().day())
        return "GiroCrab-Sicherung \(day).\(fileExtension)"
    }
}

/// The backup handed to `.fileExporter`.
struct VaultBackupDocument: FileDocument {
    static var readableContentTypes: [UTType] { [VaultBackup.contentType] }
    var data: Data
    init(data: Data) { self.data = data }
    init(configuration: ReadConfiguration) throws { data = configuration.file.regularFileContents ?? Data() }
    func fileWrapper(configuration: WriteConfiguration) -> FileWrapper { FileWrapper(regularFileWithContents: data) }
}

/// Einstellungen › Sicherheit: save the own vault with a password, or replace
/// it with such a backup.
enum VaultBackupStep: Identifiable {
    case backup
    case restore(URL)
    var id: String { if case .restore(let url) = self { url.path } else { "backup" } }
}

/// State of the backup flow. It lives above the Form (see
/// `vaultBackupPresenter()`), so the Section only sets it.
@MainActor @Observable final class VaultBackupFlow {
    var step: VaultBackupStep?
    var document: VaultBackupDocument?
    var exporting = false
    var importing = false
    /// Confirmed with a password, handed on when the sheet has closed.
    var restore: RestoreRequest?
}

struct VaultBackupSection: View {
    @Environment(VaultBackupFlow.self) private var flow
    @Environment(AppModel.self) private var model
    @AppStorage(AppModel.vaultBackedUpKey, store: AppDefaults.store) private var backedUp = false

    var body: some View {
        Section {
            if model.showsBackupHint(backedUp: backedUp) {
                Label("Sichern Sie Ihren Tresor. Geht der Schlüssel dieses Geräts verloren, lässt sich der Tresor ohne Sicherung oder passenden Schlüssel nicht öffnen. Den Schlüssel zu kopieren ist keine Sicherung.", systemImage: "exclamationmark.shield")
                    .appFont(.callout)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Button("Tresor sichern …", systemImage: "externaldrive.badge.plus") { flow.step = .backup }
            Button("Tresor wiederherstellen …", systemImage: "clock.arrow.circlepath") { flow.importing = true }
            Text("Die Sicherung enthält alle Konten, Buchungen, Kategorien, Regeln und Einstellungen des Tresors, verschlüsselt mit einem Passwort Ihrer Wahl. Sie lässt sich auf jedem Gerät wiederherstellen, auch ohne diesen Schlüsselbund – aber nicht ohne das Passwort.")
                .appFont(.callout).foregroundStyle(.secondary)
        } header: { Text("Sicherung").appSectionHeader() }
    }
}

/// Presents the backup sheet and file dialogs from the stable Form, not from
/// a Section that iOS distributes across its rows (it closed the sheet at once, #2267).
private struct VaultBackupPresenter: ViewModifier {
    @Environment(AppModel.self) private var model
    @State private var flow = VaultBackupFlow()
    @State private var restoreRequest: RestoreRequest?

    private var backupAllowed: Bool {
        model.hasOwnVault && !AppDefaults.store.bool(forKey: PrivacyMode.enabledKey)
    }

    func body(content: Content) -> some View {
        @Bindable var flow = flow
        content
            .environment(flow)
            // the question what gets replaced comes once the password sheet is gone
            .capturableSheet(item: $flow.step, onDismiss: { restoreRequest = flow.restore; flow.restore = nil }) { step in
                switch step {
                case .backup:
                    BackupPasswordSheet(restoring: false) { password in
                        Task {
                            guard backupAllowed else { return }
                            guard let data = await model.makeBackup(password: password) else { return }
                            guard backupAllowed else { return }
                            flow.document = VaultBackupDocument(data: data)
                            flow.exporting = true
                        }
                    }
                case .restore(let url):
                    BackupPasswordSheet(restoring: true) { password in
                        flow.restore = RestoreRequest(url: url, password: password)
                    }
                }
            }
            .restoreConfirmation($restoreRequest) { _ in } // a failure shows as a toast
            .fileExporter(isPresented: $flow.exporting, document: flow.document, contentType: VaultBackup.contentType,
                          defaultFilename: VaultBackup.fileName()) { result in
                if case .success = result {
                    model.backupSaved()
                    model.toast = String(localized: "Sicherung gespeichert")
                }
                flow.document = nil
            }
            .fileImporter(isPresented: $flow.importing, allowedContentTypes: [VaultBackup.contentType, .data]) { result in
                if case .success(let url) = result { flow.step = .restore(url) }
            }
    }
}

extension View {
    func vaultBackupPresenter() -> some View { modifier(VaultBackupPresenter()) }
}

/// Asks for the backup password: twice when saving, once (with a warning)
/// when restoring.
struct BackupPasswordSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let restoring: Bool
    let confirm: (String) -> Void
    @State private var password = ""
    @State private var repeated = ""
    /// Shown while both fields still hold the suggested password.
    @State private var suggestion: String?
    @State private var copied = false
    @AppStorage(PrivacyMode.enabledKey) private var privacyMode = false

    private var ready: Bool {
        restoring ? !password.isEmpty : VaultBackup.acceptable(password, repeated: repeated)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(restoring ? "Tresor wiederherstellen" : "Tresor sichern").appFont(.headline)
            SecureField("Passwort", text: $password)
                .visibleInsertionPoint()
                // AutoFill from the Passwords app (or another password manager) instead of typing.
                .textContentType(.password)
            if restoring {
                Text("Ersetzt alle Daten dieses Tresors durch die Sicherung. Ist der Abgleich aktiv, kommen Änderungen Ihrer anderen Geräte beim nächsten Abgleich wieder hinzu.")
                    .appFont(.callout).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                SecureField("Passwort wiederholen", text: $repeated)
                .visibleInsertionPoint()
                Button("Passwort vorschlagen", systemImage: "key") {
                    let p = VaultBackup.suggestedPassword()
                    password = p; repeated = p; suggestion = p; copied = false
                }
                if let suggestion {
                    HStack {
                        SecretText(text: suggestion).appFont(.body, design: .monospaced)
                        Spacer()
                        Button(copied ? "Kopiert" : "Kopieren", systemImage: copied ? "checkmark" : "doc.on.doc") {
                            if SecretClipboard.copy(suggestion, privacyEnabled: privacyMode, isUnlocked: model.isUnlocked) {
                                copied = true
                            }
                        }
                        .disabled(SecretClipboard.actionsBlocked(privacyEnabled: privacyMode, isUnlocked: model.isUnlocked))
                    }
                    Text("Sichern Sie das Passwort jetzt in der Passwörter-App oder Ihrem Passwortmanager. Die Zwischenablage wird nach 60 Sekunden geleert.")
                        .appFont(.callout).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Text("Mindestens \(VaultBackup.minPasswordLength) Zeichen. Ohne dieses Passwort lässt sich die Sicherung nicht öffnen – auch nicht von GiroCrab.")
                    .appFont(.callout).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Spacer()
                Button("Abbrechen", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button(restoring ? "Wiederherstellen" : "Sichern", role: restoring ? .destructive : nil) {
                    confirm(password)
                    dismiss()
                }
                .keyboardShortcut(.defaultAction)
                .disabled(!ready)
            }
        }
        .textFieldStyle(.roundedBorder)
        .padding(20)
        .frame(minWidth: 360)
        // typed over the suggestion: it no longer applies
        .onChange(of: password) { _, p in if p != suggestion { suggestion = nil } }
        // locking the vault closes the sheet, and the suggested password with it
        .onChange(of: model.isUnlocked) { _, open in if !open { dismiss() } }
    }
}
