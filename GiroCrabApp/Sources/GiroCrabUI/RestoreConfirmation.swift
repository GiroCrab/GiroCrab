import GiroCrabCore
import SwiftUI

/// A picked backup and its password, waiting for the check of what it would replace.
struct RestoreRequest: Identifiable {
    let id = UUID()
    let url: URL
    let password: String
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
/// nothing is replaced and it asks again with the new figures.
private struct RestoreConfirmation: ViewModifier {
    @Environment(AppModel.self) private var model
    @Binding var request: RestoreRequest?
    /// Whether the backup was restored; false also when the user cancelled (then without a toast).
    let onDone: (Bool) -> Void
    @State private var pending: (request: RestoreRequest, preview: RestorePreview)?
    @State private var changed = false
    @State private var asking = false

    func body(content: Content) -> some View {
        content
            .onChange(of: request?.id) { _, _ in
                guard let request else { return }
                self.request = nil
                Task {
                    guard let preview = await model.restorePreview() else { return onDone(false) }
                    await proceed(request, preview, changed: false)
                }
            }
            // an alert: iOS shows a confirmation dialog without „Abbrechen“
            .alert("Tresor ersetzen?", isPresented: $asking) {
                Button("Ersetzen", role: .destructive) {
                    guard let pending else { return }
                    self.pending = nil
                    Task { await restore(pending.request, pending.preview) }
                }
                Button("Abbrechen", role: .cancel) { cancel() }
            } message: {
                Text(message)
            }
            // locking the vault takes the password and the figures away
            .onChange(of: model.isUnlocked) { _, open in if !open { asking = false; cancel() } }
    }

    private var message: String {
        let parts = [
            changed ? String(localized: "Die Daten in diesem Tresor haben sich gerade geändert. Bitte bestätigen Sie erneut.") : nil,
            ([String(localized: "Diese Daten werden durch den Inhalt der Sicherung ersetzt:")] + (pending?.preview.lines ?? []))
                .joined(separator: "\n"),
            String(localized: "Bank-Adressen und gespeicherte PINs dieses Geräts bleiben erhalten. Vorhandene Abrufintervalle pro Bankzugang werden aus der Sicherung übernommen. Fehlt für einen Zugang ein Intervall, gilt der bisherige globale Wert dieses Geräts."),
        ]
        return parts.compactMap { $0 }.joined(separator: "\n\n")
    }

    private func proceed(_ request: RestoreRequest, _ preview: RestorePreview, changed: Bool) async {
        guard preview.needsConfirmation else { return await restore(request, preview) }
        self.changed = changed
        pending = (request, preview)
        asking = true
    }

    private func restore(_ request: RestoreRequest, _ preview: RestorePreview) async {
        switch await model.restoreBackup(from: request.url, password: request.password, confirmed: preview) {
        case .restored: onDone(true)
        case .failed: onDone(false)
        case .changed(let now): await proceed(request, now, changed: true)
        }
    }

    private func cancel() {
        guard pending != nil else { return }
        pending = nil
        onDone(false)
    }
}

extension View {
    /// Restores the backup in `request` once the user has confirmed what it replaces.
    func restoreConfirmation(_ request: Binding<RestoreRequest?>, onDone: @escaping (Bool) -> Void) -> some View {
        modifier(RestoreConfirmation(request: request, onDone: onDone))
    }
}
