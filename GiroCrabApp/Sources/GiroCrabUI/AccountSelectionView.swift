import SwiftUI
import GiroCrabCore

/// The selection of one login while it is edited: loaded once, then saved by the list's own
/// button or by the "Speichern" of the sheet around it, so a change is never lost.
@MainActor @Observable
final class AccountSelectionDraft {
    var choices: [ConnectionAccountChoice] = []
    var enabled: Set<String> = []
    var loaded = false
    var error: String?
    /// The switches are locked while a save runs, so that taking over the stored state loses nothing.
    private(set) var saving = false
    /// What was on when the list was loaded.
    private var original: Set<String> = []
    private var snapshot: ConnectionAccountSelectionSnapshot?
    private var needsReplayRetry = false

    var hasChanges: Bool { loaded && (enabled != original || needsReplayRetry) }

    /// Held-back accounts start as "Abrufen" off: the user has to opt in.
    func adopt(_ rows: [ConnectionAccountChoice]) {
        choices = rows
        original = Set(rows.filter(\.enabled).map(\.accountRef))
        enabled = original
        loaded = true
    }

    func load(model: AppModel, connectionId: Int64) async {
        guard !loaded else { return }
        await reload(model: model, connectionId: connectionId)
        loaded = true
    }

    private func stored(model: AppModel, connectionId: Int64) async -> ConnectionAccountSelectionSnapshot? {
        try? await model.vaultOffMain { try $0.connectionAccountSelectionSnapshot(connectionId: connectionId) }
    }

    /// Takes over what is stored now. Without it there is nothing a save could be checked against.
    private func reload(model: AppModel, connectionId: Int64) async {
        snapshot = await stored(model: model, connectionId: connectionId)
        if let snapshot { adopt(snapshot.choices) }
    }

    /// Saves the selection; false (with `error`) when it failed.
    func save(model: AppModel, connectionId: Int64) async -> Bool {
        // A second save would unlock the switches while the first one still runs.
        guard !saving else { return false }
        let refs = Array(enabled)
        // accounts switched off by this save are archived, and archived accounts are hidden (#720)
        let switchedOff = AccountSelectionList.switchesAnythingOff(choices, enabled: enabled)
        saving = true
        defer { saving = false }
        do {
            guard let snapshot else {
                await reload(model: model, connectionId: connectionId)
                error = String(localized: "Die Kontenauswahl konnte nicht gelesen werden. Bitte erneut speichern.")
                return false
            }
            _ = try await model.requireVaultOffMain {
                try $0.setConnectionAccountChoicesFromSnapshot(connectionId: connectionId, snapshot: snapshot, enabledRefs: refs)
            }
            if switchedOff { model.showArchivedAccounts = false }
            original = Set(refs)
            needsReplayRetry = false
            await reload(model: model, connectionId: connectionId)
            error = nil
            model.reloadAll()
            return true
        } catch {
            self.error = describe(error)
            // The choice can be stored although a held-back import failed afterwards: go on from there.
            if let fresh = await stored(model: model, connectionId: connectionId) {
                let prior = snapshot
                let storedAsRequested = prior.map {
                    fresh.dabIncarnation == $0.dabIncarnation
                        && Set(fresh.choices.map(\.accountRef)) == Set($0.choices.map(\.accountRef))
                        && Set(fresh.choices.filter(\.enabled).map(\.accountRef)) == Set(refs)
                        && Set(fresh.archivedRefs).isDisjoint(with: Set(refs))
                        && Set($0.archivedRefs).subtracting(refs).isSubset(of: Set(fresh.archivedRefs))
                } ?? false
                let changed = prior.map {
                    fresh.dabIncarnation != $0.dabIncarnation
                        || Set(fresh.choices.map(\.accountRef)) != Set($0.choices.map(\.accountRef))
                        || Set(fresh.choices.filter(\.enabled).map(\.accountRef)) != Set($0.choices.filter(\.enabled).map(\.accountRef))
                        || Set(fresh.choices.filter(\.pending).map(\.accountRef)) != Set($0.choices.filter(\.pending).map(\.accountRef))
                        || Set(fresh.archivedRefs) != Set($0.archivedRefs)
                } ?? true
                snapshot = fresh
                if storedAsRequested || changed {
                    adopt(fresh.choices)
                    needsReplayRetry = true
                    if !storedAsRequested {
                        // Show the current choice for review; do not silently replay
                        // the user's stale archive/restore decisions.
                        self.error = String(localized: "Kontenauswahl geändert. Bitte erneut prüfen.")
                    }
                }
                // A failed write with unchanged data keeps the user's edits.
            }
            // If recovery cannot read, retain the draft and its prior snapshot.
            // Core revalidates the DAB snapshot before the next write.
            return false
        }
    }

    /// For a sheet's "Speichern": nothing to do (true) unless the selection was changed.
    func saveIfChanged(model: AppModel, connectionId: Int64) async -> Bool {
        guard !saving else { return false }
        return hasChanges ? await save(model: model, connectionId: connectionId) : true
    }
}

/// Which accounts of one login are fetched (#346). Accounts that are already
/// reachable through another login are held back until the user decides; skipped
/// accounts stay listed so the choice can be changed later.
struct AccountSelectionList: View {
    @Environment(AppModel.self) private var model
    @Environment(\.reportRedaction) private var redaction
    let connection: BankConnection
    /// Called after a successful save (the sheet closes itself).
    var onSaved: () -> Void = {}
    var showsSaveButton = true
    var saveTitle: LocalizedStringKey = "Auswahl speichern"
    /// The edited selection. Without one, the list owns its own and saves it by its button.
    var draft: AccountSelectionDraft?
    @State private var ownDraft = AccountSelectionDraft()
    private var d: AccountSelectionDraft { draft ?? ownDraft }


    var body: some View {
        Group {
            if !d.loaded {
                ProgressView()
            } else if d.choices.isEmpty {
                Text("Noch keine Konten abgerufen.").foregroundStyle(.secondary)
            } else {
                ForEach(d.choices, id: \.accountRef) { c in
                    Toggle(isOn: Binding(
                        get: { d.enabled.contains(c.accountRef) },
                        set: { on in
                            if on { d.enabled.insert(c.accountRef) } else { d.enabled.remove(c.accountRef) }
                        })) {
                        VStack(alignment: .leading, spacing: 2) {
                            HStack(alignment: .firstTextBaseline) {
                                Text(c.name).sensitive()
                                Spacer(minLength: 8)
                                Text(detail(c)).appFont(.caption).foregroundStyle(.secondary).sensitive()
                                    .lineLimit(1).truncationMode(.middle)
                            }
                            if c.pending, !c.existingConnection.isEmpty {
                                Label("Bereits über „\(redaction.masking(c.existingConnection))“ eingebunden", systemImage: "exclamationmark.triangle")
                                    .appFont(.caption).foregroundStyle(Theme.warning)
                            }
                        }
                    }
                    .disabled(d.saving)
                }
                Text("Aus: Das Konto wird archiviert und ausgeblendet, seine Daten bleiben erhalten.")
                    .appFont(.caption).foregroundStyle(.secondary)
                    .help("Abrufen: Konto, Umsätze und Dokumente werden über diesen Zugang importiert. Überspringen: nichts davon; das Konto wird archiviert und ausgeblendet und behält seine gespeicherten Daten. Das Archiv-Symbol in der Seitenleiste zeigt archivierte Konten wieder an.")
                if let error = d.error { Text(error).appFont(.caption).foregroundStyle(Theme.negative) }
                if showsSaveButton {
                    Button(saveTitle) { save() }
                        .buttonStyle(.borderedProminent)
                        .disabled(d.saving)
                }
            }
        }
        .task { await d.load(model: model, connectionId: connection.id) }
    }

    private func detail(_ c: ConnectionAccountChoice) -> String {
        [c.number, c.owner].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// True when the save switches off an account that was on: it gets archived, and the sidebar
    /// then hides archived accounts so the account disappears (#720).
    static func switchesAnythingOff(_ choices: [ConnectionAccountChoice], enabled: Set<String>) -> Bool {
        choices.contains { $0.enabled && !enabled.contains($0.accountRef) }
    }

    func save() {
        Task {
            if await d.save(model: model, connectionId: connection.id) { onSaved() }
        }
    }
}

/// The choice itself: title, explanation, the list and "Später". Used as a sheet and
/// inside a running portal fetch (before documents are downloaded).
struct AccountSelectionPanel: View {
    @Environment(\.reportRedaction) private var redaction
    let connection: BankConnection
    var onDone: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 6) {
                if connection.connector == .americanExpress {
                    // several cards behind one login (#243)
                    Text("Welche Karten sollen abgerufen werden?").appFont(.title3, weight: .bold)
                    Text("Unter „\(redaction.masking(connection.displayName))“ gibt es mehrere Karten. Jede gewählte Karte wird ein eigenes Konto, nicht gewählte werden übersprungen.")
                        .appFont(.callout).foregroundStyle(.secondary)
                } else {
                    Text("Konten auswählen – \(redaction.masking(connection.displayName))").appFont(.title3, weight: .bold)
                    Text("Einige Konten sind bereits über einen anderen Zugang eingebunden. Wählen Sie, welche über diesen Zugang abgerufen werden sollen. Ohne Auswahl werden sie übersprungen.")
                        .appFont(.callout).foregroundStyle(.secondary)
                }
            }
            .padding(20)
            Divider()
            Form { AccountSelectionList(connection: connection, onSaved: onDone, saveTitle: "Übernehmen und fortfahren") }
                .formStyle(.grouped)
            Divider()
            HStack {
                Spacer()
                Button("Später") { onDone() }
            }
            .padding(14)
        }
    }
}

/// Shown after a fetch when an account was found that another login already delivers.
struct AccountSelectionSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let connection: BankConnection

    var body: some View {
        AccountSelectionPanel(connection: connection) {
            dismiss()
            model.checkPendingAccountSelection()
        }
        .frame(minWidth: 460, idealWidth: 520, minHeight: 560)
    }
}
