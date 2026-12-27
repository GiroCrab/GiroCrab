import SwiftUI

/// Staged backup awaiting an explicit decision on legacy RAH-10 key adoption (GCI-FD-2).
struct LegacyRah10RestoreRequest: Identifiable {
    let id = UUID()
    let url: URL
    let password: String
}

/// Stages a picked backup, asks the core for its localized legacy RAH-10 confirmation
/// prompt and only then restores: explicit confirmation or explicit rejection (with
/// the core's re-setup notice shown in the success toast). Cancelling leaves the vault
/// untouched. No prompt means default-deny without a dialog.
struct LegacyRah10ConfirmationModifier: ViewModifier {
    @Environment(AppModel.self) private var model
    @Binding var request: LegacyRah10RestoreRequest?
    let onDone: (Bool) -> Void
    @State private var pending: (staged: URL, prompt: String, password: String)?
    @State private var asking = false

    func body(content: Content) -> some View {
        content
            .onChange(of: request?.id) { _, _ in
                guard let request else { return }
                self.request = nil
                Task {
                    guard let prepared = await model.stageBackupForRestore(from: request.url, password: request.password) else {
                        onDone(false)
                        return
                    }
                    if prepared.prompt.isEmpty {
                        let ok = await model.restoreStagedBackup(prepared.staged, password: request.password, confirmLegacyRah10: false)
                        onDone(ok)
                    } else {
                        pending = (prepared.staged, prepared.prompt, request.password)
                        asking = true
                    }
                }
            }
            .confirmationDialog("Gerätegebundene RAH-10-Schlüssel übernehmen?", isPresented: $asking, titleVisibility: .visible) {
                Button("Schlüssel übernehmen") { decide(true) }
                Button("Ohne Schlüssel wiederherstellen") { decide(false) }
                Button("Abbrechen", role: .cancel) { cancel() }
            } message: {
                Text(pending?.prompt ?? "")
            }
            .onDisappear { cancel() }
    }

    private func decide(_ confirm: Bool) {
        guard let pending else { return }
        self.pending = nil
        Task {
            let ok = await model.restoreStagedBackup(pending.staged, password: pending.password, confirmLegacyRah10: confirm)
            onDone(ok)
        }
    }

    private func cancel() {
        guard let pending else { return }
        self.pending = nil
        try? FileManager.default.removeItem(at: pending.staged)
        onDone(false)
    }
}

extension View {
    func legacyRah10Confirmation(request: Binding<LegacyRah10RestoreRequest?>, onDone: @escaping (Bool) -> Void) -> some View {
        modifier(LegacyRah10ConfirmationModifier(request: request, onDone: onDone))
    }
}
