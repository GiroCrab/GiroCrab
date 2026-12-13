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

    /// "Fehlende Kurse nachladen": loads the daily prices of the gaps of a crypto depot; the outcome
    /// shows as a toast. nil: locked, swapped meanwhile or failed.
    func backfillCryptoHistory(accountId: Int64) async -> CryptoBackfill? {
        guard let pin = pinVault() else { return nil }
        do {
            let r = try await pin.runAsync { try await $0.backfillCryptoHistory(accountId: accountId) }
            cryptoPricesLogged()
            guard isCurrent(pin) else { return nil }
            cryptoChanged()
            var parts = [String(localized: "Kurse für \(Int(r.filledDays)) Tage nachgeladen")]
            if r.remainingDays > 0 { parts.append(String(localized: "\(Int(r.remainingDays)) Tage noch offen")) }
            if !r.unknown.isEmpty { parts.append(String(localized: "Kein Euro-Kurs für \(r.unknown.joined(separator: ", "))")) }
            if let e = r.error { parts.append(String(localized: "Kurse konnten nicht geladen werden: \(e)")) }
            toast = parts.joined(separator: " · ")
            return r
        } catch {
            cryptoPricesLogged()
            if isCurrent(pin) { toast = describe(error) }
            return nil
        }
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
