import SwiftUI
import GiroCrabCore

// Depot positions kept by hand (#867, design: docs/DEPOT_UND_VERMOEGEN_UI.md): securities the user
// holds at a broker GiroCrab is not connected to. Such a depot looks like any other depot; this file
// adds its dialogs and the bar with "Position hinzufügen …" and "Kurse übernehmen".
//
// No price is fetched from the internet: a position is valued with the price the connected depot of
// this vault reports for the same ISIN. Only where no depot knows the ISIN, the price entered by
// hand is used.

@Observable final class ManualDepotStore {
    var accountIDs: Set<Int64> = []
    var showNewAccount = false
    /// The position sheet on screen.
    var editor: ManualPositionRequest?
    /// The position whose removal is being asked.
    var deleting: ManualPositionRequest?
    var refreshing = false
    /// Counts the changes, so the depot view reloads even when the balance stays the same.
    var revision = 0
}

/// A new position (`previousIsin` nil) or the one held under `previousIsin`.
struct ManualPositionRequest: Identifiable {
    let id = UUID()
    let accountId: Int64
    var previousIsin: String?
    var name: String = ""
    var quantity: Double = 0
    /// Per unit in EUR cents.
    var purchaseCents: Int64?
    /// Per unit in EUR cents, used only without a depot that reports this ISIN.
    var priceCents: Int64?

    static func edit(accountId: Int64, _ p: DepotPosition) -> ManualPositionRequest {
        ManualPositionRequest(accountId: accountId, previousIsin: p.holding.isin, name: p.displayName,
                              quantity: p.holding.quantity,
                              purchaseCents: p.holding.purchasePriceCents > 0 ? p.holding.purchasePriceCents : nil,
                              priceCents: p.holding.currentPriceCents > 0 ? p.holding.currentPriceCents : nil)
    }
}

/// Above the positions of a manual depot.
struct ManualDepotBar: View {
    @Environment(AppModel.self) private var model
    let accountId: Int64

    var body: some View {
        HStack(spacing: 12) {
            Button("Position hinzufügen …", systemImage: "plus") {
                model.manualStore.editor = ManualPositionRequest(accountId: accountId)
            }
            Button("Kurse übernehmen", systemImage: "arrow.clockwise") { model.refreshManualPrices() }
                .disabled(model.manualStore.refreshing)
            if model.manualStore.refreshing { ProgressView().controlSize(.small) }
            Spacer(minLength: 0)
            Text("Der Kurs kommt aus dem Depot mit derselben ISIN")
                .appFont(.caption).foregroundStyle(Theme.secondary)
        }
        .buttonStyle(.borderless)
        .padding(.horizontal, 4)
    }
}

extension View {
    /// The dialogs of the manual depots, driven by `model.manualStore`.
    func manualDepotSheets(_ model: AppModel) -> some View {
        modifier(ManualDepotSheetsModifier(model: model))
    }
}

private struct ManualDepotSheetsModifier: ViewModifier {
    @Bindable var model: AppModel

    func body(content: Content) -> some View {
        content
            .capturableSheet(isPresented: Binding(get: { model.manualStore.showNewAccount },
                                                 set: { model.manualStore.showNewAccount = $0 })) {
                NewManualDepotSheet().environment(model)
            }
            .capturableSheet(item: Binding(get: { model.manualStore.editor }, set: { model.manualStore.editor = $0 })) { request in
                ManualPositionSheet(request: request).environment(model)
            }
            .alert("Position löschen?", isPresented: Binding(
                get: { model.manualStore.deleting != nil },
                set: { if !$0 { model.manualStore.deleting = nil } }
            )) {
                Button("Löschen", role: .destructive) {
                    if let r = model.manualStore.deleting { model.deleteManualPosition(r) }
                    model.manualStore.deleting = nil
                }
                Button("Abbrechen", role: .cancel) { model.manualStore.deleting = nil }
            } message: {
                Text("Die Position wird aus dem Depot entfernt.")
            }
            // the requests name accounts of this vault: another vault (demo / own) closes them
            .onChange(of: model.vaultRevision) {
                model.manualStore.editor = nil
                model.manualStore.deleting = nil
                model.manualStore.refreshing = false
            }
    }
}

/// "Neuer Depot-Bestand …": a name, then an empty depot.
struct NewManualDepotSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var error: String?
    @State private var busy = false
    /// The vault the sheet was opened for (`runInOwnVault` switches first, then opens it): a later
    /// switch to the demo must not receive the new depot.
    @State private var pin: VaultPin?

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Neuer Depot-Bestand").appFont(.headline)
            Form {
                TextField("Name", text: $name, prompt: Text("z. B. Depot im Ausland")).sensitive().onSubmit(create)
            }
            // create() works with the name it started with
            .disabled(busy)
            Text("Ein Depot ohne Bankzugang. Die Stückzahl tragen Sie ein; den Kurs nimmt GiroCrab aus dem Depot, das dieselbe ISIN hat.")
                .appFont(.caption).foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if let error { Text(error).foregroundStyle(Theme.negative).appFont(.caption) }
            HStack {
                Button("Abbrechen", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction).disabled(busy)
                Spacer()
                Button("Anlegen", action: create).buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction)
                    .disabled(busy || pin == nil)
            }
        }
        .padding(20).macFrame(width: 420)
        .interactiveDismissDisabled(busy)
        .onAppear { pin = model.pinVault() }
    }

    private func create() {
        guard let pin, !busy else { return }
        let name = name
        busy = true
        Task {
            do {
                let id = try await pin.run { try $0.createManualDepot(name: name) }
                busy = false
                if model.isCurrent(pin) {
                    model.manualDepotCreated(id)
                } else {
                    model.toast = String(localized: "Der Depot-Bestand wurde im zuvor geöffneten Tresor angelegt.")
                }
                dismiss()
            } catch {
                busy = false
                self.error = describe(error)
            }
        }
    }
}

/// Adds or changes a position. Its price comes from a connected depot with the same ISIN; the
/// "Kurs pro Stück" field is only used when no depot of this vault knows the ISIN.
struct ManualPositionSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let request: ManualPositionRequest
    @State private var isin = ""
    @State private var name = ""
    @State private var quantityText = ""
    /// The quantity as prefilled: unchanged, the stored (unrounded) quantity is saved.
    @State private var prefilledQuantity = ""
    @State private var purchaseText = ""
    @State private var priceText = ""
    @State private var busy = false
    @State private var error: String?
    /// The vault the sheet was opened for: a save never reaches another one.
    @State private var pin: VaultPin?

    private var ticker: String { isin.trimmingCharacters(in: .whitespaces).uppercased() }
    private var quantity: Double? {
        if request.quantity > 0, quantityText == prefilledQuantity { return request.quantity }
        return NumberText.double(quantityText).flatMap { $0 > 0 ? $0 : nil }
    }
    /// `.some(nil)` = nothing entered; nil = not a valid amount.
    private func cents(_ text: String) -> Int64?? {
        let t = text.trimmingCharacters(in: .whitespaces)
        if t.isEmpty { return .some(nil) }
        guard let c = Money.parseCents(t), c >= 0 else { return nil }
        return .some(c)
    }
    private var valid: Bool {
        !ticker.isEmpty && quantity != nil && cents(purchaseText) != nil && cents(priceText) != nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(request.previousIsin == nil ? "Position hinzufügen" : "Position bearbeiten").appFont(.headline)
            Form {
                TextField("ISIN", text: $isin, prompt: Text("z. B. IE00BK5BQT80")).sensitive(.labels)
                TextField("Name", text: $name, prompt: Text("optional, sonst aus dem Depot")).sensitive()
                TextField("Stückzahl", text: $quantityText, prompt: Text("z. B. 12")).sensitive(.amounts)
                TextField("Einstandskurs pro Stück (EUR, optional)", text: $purchaseText, prompt: Text("z. B. 150,00"))
                    .sensitive(.amounts)
                TextField("Kurs pro Stück (EUR, nur ohne Depot mit dieser ISIN)", text: $priceText, prompt: Text("z. B. 167,96"))
                    .sensitive(.amounts)
            }
            // save() works with the values it started with: no edits while it runs
            .disabled(busy)
            if !quantityText.isEmpty, quantity == nil {
                Text("Bitte eine Stückzahl größer als 0 eingeben.").foregroundStyle(Theme.negative).appFont(.caption)
            }
            if cents(purchaseText) == nil || cents(priceText) == nil {
                Text("Bitte einen Betrag von 0 oder mehr eingeben.").foregroundStyle(Theme.negative).appFont(.caption)
            }
            Text("Hat ein verbundenes Depot diese ISIN, ersetzt dessen EUR-Kurs die eigene Eingabe.")
                .appFont(.caption).foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
            // the message can name the ISIN, like the field above
            if let error { Text(error).foregroundStyle(Theme.negative).appFont(.caption).sensitive(.labels) }
            HStack {
                Button("Abbrechen", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction).disabled(busy)
                Spacer()
                if busy { ProgressView().controlSize(.small) }
                Button("Speichern", action: save).buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction).disabled(busy || !valid || pin == nil)
            }
        }
        .padding(20).macFrame(width: 460)
        .interactiveDismissDisabled(busy)
        .onAppear {
            isin = request.previousIsin ?? ""
            name = request.name
            if request.quantity > 0 {
                quantityText = NumberText.format(request.quantity, digits: 8)
                prefilledQuantity = quantityText
            }
            if let c = request.purchaseCents { purchaseText = Money.plain(c) }
            if let c = request.priceCents { priceText = Money.plain(c) }
            pin = model.pinVault()
        }
    }

    private func save() {
        guard valid, let quantity, let purchase = cents(purchaseText), let price = cents(priceText),
              let pin, !busy else { return }
        guard model.isCurrent(pin) else { dismiss(); return }
        let r = request, ticker = ticker, name = name
        busy = true
        error = nil
        Task {
            do {
                try await pin.run {
                    try $0.saveManualPosition(accountId: r.accountId, previousIsin: r.previousIsin, isin: ticker,
                                            name: name, quantity: quantity,
                                            purchasePriceCents: purchase, priceCents: price)
                }
                busy = false
                guard model.isCurrent(pin) else {
                    // saved in the vault the sheet was opened for, which is no longer shown
                    model.toast = String(localized: "Die Position wurde im zuvor geöffneten Tresor gespeichert.")
                    dismiss()
                    return
                }
                model.manualChanged()
                dismiss()
            } catch {
                busy = false
                self.error = describe(error)
            }
        }
    }
}
