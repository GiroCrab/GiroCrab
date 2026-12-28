import SwiftUI
import GiroCrabCore

// Crypto holdings (#1836): AppModel side, see CryptoHoldingsUI.swift.

extension AppModel {
    func reloadCryptoAccounts() {
        guard let vault else { cryptoStore.accountIDs = []; return }
        do {
            cryptoStore.accountIDs = Set(try vault.listCryptoAccountIds())
        } catch {
            errorMessage = describe(error)
        }
    }

    func isCrypto(_ accountId: Int64) -> Bool {
        cryptoStore.accountIDs.contains(accountId)
    }

    /// "Neuer Crypto-Bestand …" created the empty depot `id` in the open vault: show and select it.
    /// The tab is shared by all depots: a new holding opens on its positions, where
    /// "Position hinzufügen …" is.
    func cryptoAccountCreated(_ id: Int64) {
        reloadAccounts()
        // one visit: not the new account on the previous depot's tab first
        isNavigatingHistory = true
        sidebarSelection = .account(id)
        depotTab = .positions
        isNavigatingHistory = false
        noteNavigation()
    }

    /// A position was added, changed or removed: the depot view and every total that shows it reload.
    func cryptoChanged() {
        cryptoStore.revision += 1
        reloadAccounts(); reloadHistory()
    }

    /// "Kurse aktualisieren": the EUR prices of every ticker held; the outcome shows as a toast.
    func refreshCryptoPrices() {
        guard let pin = pinVault(), !cryptoStore.refreshing else { return }
        cryptoStore.refreshing = true
        Task {
            // the flag belongs to this vault: a switch resets it (`cryptoHoldingSheets`), and a refresh
            // of the previous vault finishing later must not clear one running in the new vault
            defer { if self.isCurrent(pin) { self.cryptoStore.refreshing = false } }
            do {
                let r = try await pin.runAsync { try await $0.refreshCryptoPrices() }
                self.cryptoPricesLogged()
                guard self.isCurrent(pin) else { return }
                self.cryptoChanged()
                // an unknown ticker and a failed fetch can come together: both are named
                var problems: [String] = []
                if !r.unknown.isEmpty {
                    problems.append(String(localized: "Kein Euro-Kurs für \(r.unknown.joined(separator: ", "))"))
                }
                if let e = r.error { problems.append(String(localized: "Kurse konnten nicht geladen werden: \(e)")) }
                self.toast = problems.isEmpty ? String(localized: "Kurse aktualisiert") : problems.joined(separator: " · ")
            } catch {
                if self.isCurrent(pin) { self.toast = describe(error) }
            }
        }
    }

    /// "Fehlende Kurse nachladen" in the price history of a coin (`key`: `crypto:BTC`): what it did, in words.
    /// `before`: where the last run ended (`continueBefore`); returned as `next` for another click.
    /// nil: cancelled, locked, swapped meanwhile or already running. Cancelling the task ends the load: requests
    /// under way finish unused, no other starts, and what was stored before stays.
    func loadMissingPrices(key: String, before: String? = nil) async -> (text: String, next: String?)? {
        guard !Task.isCancelled, let vault, let pin = pinVault(), !cryptoStore.loadingPrices else { return nil }
        let load = UUID()
        cryptoStore.priceLoad = load
        defer { if cryptoStore.priceLoad == load { cryptoStore.priceLoad = nil } }
        // taken here, so a cancellation before the core gets to start counts too
        let ticket = vault.priceLoadTicket()
        do {
            let r = try await withTaskCancellationHandler {
                try await pin.runAsync { try await $0.loadMissingPrices(key: key, before: before, ticket: ticket) }
            } onCancel: { vault.cancelPriceLoad() }
            cryptoPricesLogged()
            return isCurrent(pin) && !Task.isCancelled ? (Self.summary(r), r.continueBefore) : nil
        } catch {
            cryptoPricesLogged()
            return isCurrent(pin) && !Task.isCancelled ? (describe(error), before) : nil
        }
    }

    static func summary(_ r: MissingPricesLoad) -> String {
        if r.loaded + r.remaining + r.withoutPrice == 0 { return String(localized: "Es fehlen keine Tageskurse.") }
        var parts = [r.loaded == 1 ? String(localized: "1 Tageskurs nachgeladen.")
            : String(localized: "\(r.loaded.formatted()) Tageskurse nachgeladen.")]
        if r.withoutPrice > 0 {
            parts.append(String(localized: "Tage, für die der Kursdienst keinen Euro-Kurs hat: \(r.withoutPrice.formatted())."))
        }
        if let e = r.error { parts.append(String(localized: "Kurse konnten nicht geladen werden: \(e)")) }
        if r.remaining > 0 { parts.append(String(localized: "Noch offene Tage: \(r.remaining.formatted()). Ein weiterer Klick fragt sie ab.")) }
        return parts.joined(separator: " ")
    }

    /// A price fetch wrote to the Abrufprotokoll (the core logs it): an open protocol window reloads.
    func cryptoPricesLogged() {
        syncLogVersion &+= 1
    }

    func deleteCryptoPosition(_ request: CryptoPositionRequest) {
        guard let symbol = request.previousSymbol, let vault else { return }
        do {
            try vault.deleteCryptoPosition(accountId: request.accountId, symbol: symbol)
            cryptoChanged()
        } catch {
            errorMessage = describe(error)
        }
    }
}
