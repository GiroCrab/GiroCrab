import SwiftUI

/// „Tresor-Schlüssel kopieren“ with its confirmation; counts down while the key is on the
/// clipboard (Einstellungen › Sicherheit › Abgleich zwischen Geräten).
struct VaultKeyCopyButton: View {
    @Environment(AppModel.self) private var model
    /// Shown by the view around it: a toast would land in the main window, behind Settings on macOS.
    @Binding var error: String?
    @AppStorage(PrivacyMode.enabledKey, store: AppDefaults.store) private var privacyOn = false
    @State private var confirming = false

    private var blocked: Bool { privacyOn || !model.canCopyVaultKey || model.isCopyingVaultKey }

    var body: some View {
        Button {
            confirming = true
        } label: {
            // ticks every second while the key is on the clipboard, then offers copying again
            TimelineView(.periodic(from: .now, by: 1)) { tick in
                Label(KeyCopyCountdown.title(secondsLeft: KeyCopyCountdown.secondsLeft(until: model.vaultKeyCopiedUntil, now: tick.date)),
                      systemImage: "key")
                    .monospacedDigit()
                    #if os(iOS)
                    // a Form row draws this label in full colour although the button is disabled
                    .foregroundStyle(blocked ? AnyShapeStyle(.tertiary) : AnyShapeStyle(.tint))
                    #endif
            }
        }
        .disabled(blocked)
        .confirmationDialog("Tresor-Schlüssel kopieren?", isPresented: $confirming, titleVisibility: .visible) {
            Button("Schlüssel kopieren") {
                error = nil
                Task { error = await model.copyVaultKey() }
            }
            Button("Abbrechen", role: .cancel) {}
        } message: {
            Text("Der Schlüssel entschlüsselt Ihren gesamten Tresor. Er liegt 60 Sekunden in der Zwischenablage, nicht als Text. Über die geteilte Zwischenablage (Handoff, gleicher Apple Account) übernehmen Sie ihn auf dem anderen Gerät mit „Schlüssel einfügen …“ › „Aus Zwischenablage einfügen“; danach wird er dort aus der Zwischenablage gelöscht.")
        }
    }
}

struct VaultKeyCopyErrorLabel: View {
    let error: String?

    var body: some View {
        if let error {
            Label(error, systemImage: "exclamationmark.triangle.fill")
                .appFont(.caption).foregroundStyle(Theme.negative)
        }
    }
}
