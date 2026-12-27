import SwiftUI

/// „Tresor-Schlüssel kopieren“ with its confirmation; counts down while the key is on the
/// clipboard. Used by the reminder below and by Einstellungen › Sicherheit › Abgleich.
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

/// Reminder to back up the vault (#3032), in the welcome card and Einstellungen › Sicherheit ›
/// Tresor: gone for good once the key was copied. Not a proof of a backup, so it never says so.
/// Its parts become rows of the surrounding Form or stack.
struct VaultKeyHint: View {
    @Environment(AppModel.self) private var model
    @AppStorage(AppModel.vaultKeyCopiedKey, store: AppDefaults.store) private var copied = false
    @State private var error: String?

    var body: some View {
        if model.showsVaultKeyHint(copied: copied) {
            Label("Sichern Sie Ihren Tresor. Geht der Schlüssel verloren, lässt sich der Tresor ohne passenden Schlüssel oder eine geeignete verschlüsselte Sicherung nicht öffnen. Auf diesem Gerät liegt die Kopie nur 60 Sekunden in der Zwischenablage. Dauerhaft sichern Sie mit „Tresor sichern …“ unter Einstellungen › Sicherheit.", systemImage: "key.fill")
                .appFont(.callout).foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
            VaultKeyCopyButton(error: $error)
            VaultKeyCopyErrorLabel(error: error)
        }
    }
}
