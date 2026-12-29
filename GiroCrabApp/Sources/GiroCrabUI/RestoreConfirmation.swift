import GiroCrabCore
import SwiftUI

/// A picked backup and its password, waiting for the check of what it would replace.
struct RestoreRequest: Identifiable {
    let id = UUID()
    let url: URL
    let password: String
}

enum RestoreAnswer {
    case restored
    /// Nothing was replaced; the toast says why.
    case failed
    /// The user cancelled or the vault was locked: nothing to say.
    case cancelled
}

extension RestorePreview {
    /// What the user loses, one line each ("Konten: 3"); kinds without entries are left out.
    var lines: [String] {
        let counts = [
            (String(localized: "Konten"), accounts), (String(localized: "Buchungen"), bookings),
            (String(localized: "Kategorien"), categories), (String(localized: "Regeln"), rules),
            (String(localized: "Tags"), tags), (String(localized: "Belege"), documents),
        ]
        return counts.filter { $0.1 > 0 }.map { "\($0.0): \($0.1.formatted())" }
            + (other ? [String(localized: "Weitere eigene Daten, z. B. Bankzugänge oder Vorlagen")] : [])
    }
}

/// Asks before a backup replaces data of the own vault, whatever kind it is, also while the demo is
/// shown (#4049). An empty vault is restored at once. If the data changes while the dialog is open,
/// nothing is replaced and it asks again with the new figures. After the replace question, an
/// optional second question decides whether legacy RAH-10 keys are adopted (GCI-FD-2); both
/// decisions are passed to the core together.
private struct RestoreConfirmation: ViewModifier {
    @Environment(AppModel.self) private var model
    @Binding var request: RestoreRequest?
    let onDone: (RestoreAnswer) -> Void
    @State private var pending: (request: RestoreRequest, preview: RestorePreview)?
    @State private var changed = false
    @State private var asking = false
    @State private var rah10: (request: RestoreRequest, preview: RestorePreview, prompt: String)?
    @State private var askingRah10 = false

    func body(content: Content) -> some View {
        content
            .onChange(of: request?.id) { _, _ in
                guard let request else { return }
                self.request = nil
                Task {
                    guard let preview = await model.restorePreview() else { return onDone(.failed) }
                    await proceed(request, preview, changed: false)
                }
            }
            // an alert: iOS shows a confirmation dialog without „Abbrechen“
            .alert("Tresor ersetzen?", isPresented: $asking) {
                Button("Ersetzen", role: .destructive) {
                    guard let pending else { return }
                    self.pending = nil
                    Task { await prepareLegacy(pending.request, pending.preview) }
                }
                Button("Abbrechen", role: .cancel) { cancel() }
            } message: {
                Text(message)
            }
            .confirmationDialog("Gerätegebundene RAH-10-Schlüssel übernehmen?",
                                isPresented: $askingRah10, titleVisibility: .visible) {
                Button("Schlüssel übernehmen") { decideRah10(true) }
                Button("Ohne Schlüssel wiederherstellen") { decideRah10(false) }
                Button("Abbrechen", role: .cancel) { cancelRah10() }
            } message: {
                Text(rah10?.prompt ?? "")
            }
            // locking the vault takes the password, the figures and the prompt away
            .onChange(of: model.isUnlocked) { _, open in
                if !open { asking = false; askingRah10 = false; cancel() }
            }
    }

    private var message: String {
        let parts = [
            changed ? String(localized: "Die Daten in diesem Tresor haben sich gerade geändert. Bitte bestätigen Sie erneut.") : nil,
            ([String(localized: "Diese Daten werden durch den Inhalt der Sicherung ersetzt:")] + (pending?.preview.lines ?? []))
                .joined(separator: "\n"),
            String(localized: "Bank-Adressen dieses Geräts bleiben erhalten, gespeicherte PINs nur für Bankzugänge, die auch in der Sicherung stehen. Vorhandene Abrufintervalle pro Bankzugang werden aus der Sicherung übernommen. Fehlt für einen Zugang ein Intervall, gilt der bisherige globale Wert dieses Geräts."),
        ]
        return parts.compactMap { $0 }.joined(separator: "\n\n")
    }

    private func proceed(_ request: RestoreRequest, _ preview: RestorePreview, changed: Bool) async {
        // locked meanwhile, maybe with the demo shown since: the figures of a locked vault stay hidden
        // (the Mac keeps the window open)
        guard model.hasOwnVault else { return onDone(.cancelled) }
        guard preview.needsConfirmation else { return await prepareLegacy(request, preview) }
        self.changed = changed
        pending = (request, preview)
        asking = true
    }

    /// After the replace question: ask the core whether legacy RAH-10 keys are
    /// adoptable, and only then restore with both answers. No prompt means
    /// default-deny without a second dialog.
    private func prepareLegacy(_ request: RestoreRequest, _ preview: RestorePreview) async {
        guard model.hasOwnVault else { return onDone(.cancelled) }
        guard let prompt = await model.legacyRah10Prompt(from: request.url, password: request.password) else {
            return onDone(.failed)
        }
        guard model.hasOwnVault else { return onDone(.cancelled) }
        if prompt.isEmpty {
            await restore(request, preview, confirmLegacyRah10: false)
        } else {
            rah10 = (request, preview, prompt)
            askingRah10 = true
        }
    }

    private func decideRah10(_ confirm: Bool) {
        guard let pending = rah10 else { return }
        self.rah10 = nil
        Task { await restore(pending.request, pending.preview, confirmLegacyRah10: confirm) }
    }

    private func restore(_ request: RestoreRequest, _ preview: RestorePreview, confirmLegacyRah10: Bool) async {
        switch await model.restoreBackup(from: request.url, password: request.password,
                                        confirmed: preview, confirmLegacyRah10: confirmLegacyRah10) {
        case .restored: onDone(.restored)
        case .failed: onDone(.failed)
        case .changed(let now): await proceed(request, now, changed: true)
        }
    }

    private func cancelRah10() {
        rah10 = nil
        onDone(.cancelled)
    }

    private func cancel() {
        guard pending != nil || rah10 != nil || asking || askingRah10 else { return }
        pending = nil
        rah10 = nil
        asking = false
        askingRah10 = false
        onDone(.cancelled)
    }
}

extension View {
    /// Restores the backup in `request` once the user has confirmed what it replaces.
    func restoreConfirmation(_ request: Binding<RestoreRequest?>, onDone: @escaping (RestoreAnswer) -> Void) -> some View {
        modifier(RestoreConfirmation(request: request, onDone: onDone))
    }
}
