import SwiftUI
import GiroCrabCore

// Automatic interest for offline savings accounts (GitHub #1785).
// The user enters rate, interval and start date; the core accrues the interest
// day by day and books a "Zinsgutschrift" at every period end. The views here
// only configure it and show the state from `savings.rs`.

/// Savings terms and state the views read; refreshed with the accounts.
@Observable final class SavingsStore {
    var accounts: [SavingsAccountInfo] = []
    /// Whether `accounts` is an authoritative answer for the open vault (also true
    /// when it holds no savings setup). Cleared with the snapshot on a vault change.
    var loaded = false
    /// The "Zinsen" sheet on screen.
    var editor: SavingsEditorRequest?
    /// The running off-main reload (`AppModel.reloadSavings`).
    @ObservationIgnored var loadTask: Task<Void, Never>?
}

struct SavingsEditorRequest: Identifiable {
    let id = UUID()
    let accountId: Int64
}

extension AppModel {
    /// Reloads the savings accounts off the main thread. A newer reload cancels
    /// the running one, so the last call wins.
    func reloadSavings() {
        savingsStore.loadTask?.cancel()
        savingsStore.loadTask = Task { [weak self] in
            await self?.loadSavings()
        }
    }

    /// Awaitable form of `reloadSavings` (tests, callers that need the result).
    func loadSavings() async {
        do {
            guard let accounts = try await vaultOffMain({ try $0.listSavingsAccounts() }),
                  !Task.isCancelled else { return }
            savingsStore.accounts = accounts
            savingsStore.loaded = true
        } catch is CancellationError {
        } catch {
            errorMessage = describe(error)
        }
    }

    /// Waits for the running list load, or loads once, so the editor opens with
    /// the stored terms instead of mistaking "not loaded" for "no setup".
    func ensureSavingsLoaded() async {
        if savingsStore.loaded { return }
        if let task = savingsStore.loadTask {
            await task.value
        }
        if !savingsStore.loaded, !Task.isCancelled {
            await loadSavings()
        }
    }

    func savingsInfo(_ accountId: Int64) -> SavingsAccountInfo? {
        savingsStore.accounts.first { $0.accountId == accountId }
    }

    /// An offline savings account: the only kind that takes automatic interest.
    func canConfigureSavings(_ account: Account) -> Bool {
        account.kind == .savings && isOffline(account.id) && !account.isArchived
    }

    func openSavingsEditor(_ accountId: Int64) {
        savingsStore.editor = SavingsEditorRequest(accountId: accountId)
    }

    /// Changes the automatic interest off the main thread in the pinned vault.
    /// Credits that are already booked stay. Returns whether the pinned vault
    /// is still the open one, so a sheet of a previous vault does not publish.
    @discardableResult
    func saveSavingsSetup(_ accountId: Int64, setup: SavingsSetup) async throws -> Bool {
        guard let pin = pinVault() else { throw CoreError.Database(message: "vault locked") }
        do {
            try await pin.run { try $0.updateSavingsSetup(accountId: accountId, setup: setup) }
        } catch {
            if isCurrent(pin) { throw error }
            return false
        }
        guard isCurrent(pin) else { return false }
        reloadAccounts(); reloadBookings(); reloadHistory(); reloadCategories()
        reloadSavings()
        return true
    }

    /// Books every credit whose period has ended, now (the card's button), off
    /// the main thread in the pinned vault.
    func bookSavingsInterestNow(_ accountId: Int64) async {
        guard let pin = pinVault() else { return }
        do {
            let booked = try await pin.run { try $0.bookSavingsInterest(accountId: accountId) }
            guard isCurrent(pin) else { return }
            if booked > 0 {
                toast = String(localized: "\(Int(booked)) Zinsgutschrift(en) gebucht")
            } else {
                toast = String(localized: "Keine Zinsen fällig")
            }
            reloadAccounts(); reloadBookings(); reloadHistory(); reloadCategories()
            reloadSavings()
        } catch {
            guard isCurrent(pin) else { return }
            errorMessage = describe(error)
        }
    }

    /// Books due credits for every savings account after opening the vault or a
    /// sync. Idempotent, so it is safe to call often.
    func bookDueSavingsInterest() {
        guard isUnlocked else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                guard let booked = try await self.vaultOffMain({ try $0.bookSavingsInterest(accountId: nil) }),
                      booked > 0 else { return }
                self.toast = String(localized: "\(Int(booked)) Zinsgutschrift(en) gebucht")
                self.reloadAccounts()
                self.reloadBookings()
                self.reloadHistory()
                self.reloadCategories()
                self.reloadSavings()
            } catch is CancellationError {
            } catch {
                self.errorMessage = describe(error)
            }
        }
    }
}

// MARK: - Card

/// "Zinsen" on an offline savings account: terms, credited total, accrued
/// interest and the next credit. Offers the editor and an immediate booking.
struct SavingsInterestCard: View {
    @Environment(AppModel.self) private var model
    let account: Account
    var compact = false
    @State private var booking = false

    private var info: SavingsAccountInfo? { model.savingsInfo(account.id) }

    var body: some View {
        if let info {
            content(info)
                .modifier(SavingsCardChrome(enabled: !compact))
        } else if model.canConfigureSavings(account), !compact {
            VStack(alignment: .leading, spacing: 8) {
                Label("Zinsen", systemImage: "percent").appFont(.headline)
                Text("Hinterlegen Sie Zinssatz und Gutschrift-Intervall – GiroCrab berechnet die Zinsen taggenau und bucht sie automatisch.")
                    .appFont(.callout).foregroundStyle(Theme.secondary)
                Button("Zinsen automatisch berechnen …") { model.openSavingsEditor(account.id) }
                    .controlSize(.small)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .flatSection()
        }
    }

    private func content(_ info: SavingsAccountInfo) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Label("Zinsen", systemImage: "percent").appFont(.headline)
                Spacer(minLength: 0)
                Text(terms(info.setup))
                    .appFont(.callout, weight: .semibold)
                    .foregroundStyle(Theme.secondary)
                    .sensitive(.amounts)
            }
            if compact {
                HStack(spacing: 8) {
                    Text("Gutgeschrieben: \(Money.format(info.status.creditedCents, currency: account.currency))")
                        .sensitive(.amounts)
                    Spacer(minLength: 0)
                    Button("Zinsen …") { model.openSavingsEditor(account.id) }
                        .buttonStyle(.borderless).appFont(.caption)
                }
                .appFont(.callout)
            } else {
                row("Gutgeschrieben", value: Money.format(info.status.creditedCents, currency: account.currency))
                if info.status.accruedCents != 0 {
                    row("Seit letzter Gutschrift", value: Money.format(info.status.accruedCents, currency: account.currency))
                }
                if !info.status.nextCreditDate.isEmpty {
                    row("Nächste Gutschrift", value: "\(DateText.medium(info.status.nextCreditDate)) · \(Money.format(info.status.nextCreditCents, currency: account.currency))")
                }
                HStack {
                    Button("Jetzt buchen") {
                        booking = true
                        Task { @MainActor in
                            await model.bookSavingsInterestNow(account.id)
                            booking = false
                        }
                    }
                    .controlSize(.small)
                    .disabled(info.status.accruedCents == 0 || booking)
                    Button("Zinsen bearbeiten …") { model.openSavingsEditor(account.id) }
                        .controlSize(.small)
                    Spacer(minLength: 0)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func row(_ title: LocalizedStringKey, value: String) -> some View {
        HStack {
            Text(title).foregroundStyle(Theme.secondary)
            Spacer(minLength: 8)
            Text(value).monospacedDigit()
        }
        .appFont(.callout)
        .sensitive(.amounts)
    }

    private func terms(_ setup: SavingsSetup) -> String {
        let interval: String = switch setup.interval {
        case .monthly: String(localized: "monatlich")
        case .quarterly: String(localized: "vierteljährlich")
        case .yearly: String(localized: "jährlich")
        }
        return "\(PercentText.format(setup.ratePpm)) % p. a. · \(interval)"
    }
}

private struct SavingsCardChrome: ViewModifier {
    let enabled: Bool
    func body(content: Content) -> some View {
        if enabled { content.flatSection() } else { content }
    }
}

// MARK: - Menu

/// "Zinsen …" in the context menu of an offline savings account.
struct SavingsAccountMenuItems: View {
    @Environment(AppModel.self) private var model
    let account: Account

    var body: some View {
        if model.canConfigureSavings(account) {
            Button(model.savingsInfo(account.id) == nil
                   ? "Zinsen automatisch berechnen …" : "Zinsen bearbeiten …",
                   systemImage: "percent") {
                model.openSavingsEditor(account.id)
            }
        }
    }
}

// MARK: - Sheet

extension View {
    /// The savings editor, driven by `model.savingsStore.editor`.
    func savingsInterestSheets(_ model: AppModel) -> some View {
        modifier(SavingsInterestSheets(model: model))
    }
}

private struct SavingsInterestSheets: ViewModifier {
    @Bindable var model: AppModel

    func body(content: Content) -> some View {
        @Bindable var store = model.savingsStore
        content.capturableSheet(item: $store.editor) { req in
            SavingsInterestSheet(request: req).environment(model)
        }
    }
}

/// Rate, interval and start date of an offline savings account.
struct SavingsInterestSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let request: SavingsEditorRequest

    @State private var rateText = ""
    @State private var interval: SavingsInterval = .monthly
    @State private var start = Date()
    @State private var saveError: String?
    /// Set once the authoritative savings list was read for this vault.
    @State private var initialized = false
    /// Whether the account had stored terms when the editor initialized.
    @State private var wasConfigured = false
    @State private var saving = false

    private var account: Account? { model.account(for: request.accountId) }
    private var existing: SavingsAccountInfo? { model.savingsInfo(request.accountId) }

    /// "3,5" / "3.5" / "3,5 %" -> 35_000; nil while no usable rate is typed.
    private var rate: Int64? {
        let trimmed = rateText.trimmingCharacters(in: .whitespaces)
        guard !trimmed.isEmpty, let ppm = PercentText.ppm(trimmed), (0...1_000_000).contains(ppm) else { return nil }
        return ppm
    }

    private var setup: SavingsSetup? {
        guard let rate else { return nil }
        return SavingsSetup(ratePpm: rate, interval: interval, startDate: DateText.iso(start))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(!initialized ? "Zinsen" : (wasConfigured ? "Zinsen bearbeiten" : "Zinsen automatisch berechnen"))
                .appFont(.title3, weight: .bold)
            if let account {
                Text(account.name)
                    .appFont(.callout).foregroundStyle(Theme.secondary)
                    .sensitive()
            }
            Form {
                Section {
                    TextField("Zinssatz p. a. in %", text: $rateText, prompt: Text("z. B. 3,5"))
                        .sensitive(.amounts)
                } footer: {
                    FormFooter("Nominaler Jahreszins. GiroCrab rechnet taggenau (actual/365) auf den jeweiligen Saldo.")
                }
                Section {
                    Picker("Gutschrift", selection: $interval) {
                        Text("Monatlich").tag(SavingsInterval.monthly)
                        Text("Vierteljährlich").tag(SavingsInterval.quarterly)
                        Text("Jährlich").tag(SavingsInterval.yearly)
                    }
                    DatePicker("Zinsen ab", selection: $start, displayedComponents: .date)
                } footer: {
                    FormFooter("Die Gutschrift erfolgt am Monats-, Quartals- bzw. Jahresende. Bereits gebuchte Zinsen bleiben unverändert; der Zinseszins wird mit jedem Saldo automatisch berücksichtigt.")
                }
                if let info = existing {
                    Section {
                        LabeledContent("Bisher gutgeschrieben") {
                            Text(Money.format(info.status.creditedCents, currency: account?.currency ?? "EUR"))
                                .sensitive(.amounts)
                        }
                        LabeledContent("Seit letzter Gutschrift") {
                            Text(Money.format(info.status.accruedCents, currency: account?.currency ?? "EUR"))
                                .sensitive(.amounts)
                        }
                        LabeledContent("Letzte Gutschrift", value: info.status.lastCreditDate.isEmpty ? "–" : DateText.medium(info.status.lastCreditDate))
                    } header: {
                        Text("Stand").appSectionHeader()
                    }
                }
            }
            .disabled(!initialized)
            if !initialized {
                ProgressView()
                    .frame(maxWidth: .infinity, minHeight: 120)
            }
            if let saveError {
                Text(saveError).appFont(.caption).foregroundStyle(Theme.outflow)
            }
            HStack {
                Spacer()
                Button("Abbrechen", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                    .disabled(saving)
                Button(wasConfigured ? "Speichern" : "Aktivieren", action: save)
                    .keyboardShortcut(.defaultAction).buttonStyle(.borderedProminent)
                    .disabled(!initialized || saving || setup == nil)
            }
        }
        .disabled(saving)
        .padding(22)
        .macFrame(width: 460)
        .interactiveDismissDisabled(saving)
        .task { await load() }
    }

    private func load() async {
        guard !initialized else { return }
        await model.ensureSavingsLoaded()
        guard !Task.isCancelled, model.savingsStore.loaded else { return }
        if let existing = model.savingsInfo(request.accountId) {
            wasConfigured = true
            rateText = PercentText.format(existing.setup.ratePpm)
            interval = existing.setup.interval
            start = DateText.date(existing.setup.startDate) ?? Date()
        } else {
            wasConfigured = false
        }
        initialized = true
    }

    private func save() {
        guard !saving, initialized, let setup else { return }
        saving = true
        Task { @MainActor in
            defer { saving = false }
            do {
                if try await model.saveSavingsSetup(request.accountId, setup: setup) {
                    dismiss()
                }
            } catch {
                saveError = describe(error)
            }
        }
    }
}
