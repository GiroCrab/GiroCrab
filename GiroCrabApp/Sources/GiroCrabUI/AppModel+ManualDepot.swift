import SwiftUI
import GiroCrabCore

// Depot positions kept by hand (#867): AppModel side, see ManualDepotUI.swift.

extension AppModel {
    func reloadManualDepots() {
        guard let vault else { manualStore.accountIDs = []; return }
        do {
            manualStore.accountIDs = Set(try vault.listManualDepotIds())
        } catch {
            errorMessage = describe(error)
        }
    }

    func isManualDepot(_ accountId: Int64) -> Bool {
        manualStore.accountIDs.contains(accountId)
    }

    /// "Neuer Depot-Bestand …" created the empty depot `id` in the open vault: show and select it.
    func manualDepotCreated(_ id: Int64) {
        reloadAccounts()
        depotTab = .positions
        sidebarSelection = .account(id)
    }

    /// A position was added, changed or removed: the depot view and every total that shows it reload.
    func manualChanged() {
        manualStore.revision += 1
        reloadAccounts(); reloadHistory()
    }

    /// "Kurse übernehmen": every position is valued with the price the connected depot
    /// holding the same ISIN last reported. Nothing is fetched; the outcome shows as a toast.
    func refreshManualPrices() {
        guard let pin = pinVault(), !manualStore.refreshing else { return }
        manualStore.refreshing = true
        Task {
            // the flag belongs to this vault: a switch resets it (`manualDepotSheets`)
            defer { if self.isCurrent(pin) { self.manualStore.refreshing = false } }
            do {
                let updated = try await pin.run { try $0.refreshManualPrices() }
                guard self.isCurrent(pin) else { return }
                self.manualChanged()
                self.toast = updated > 0
                    ? String(localized: "Kurse übernommen (\(updated))")
                    : String(localized: "Kein Depot dieses Tresors hat diese Wertpapiere.")
            } catch {
                if self.isCurrent(pin) { self.toast = describe(error) }
            }
        }
    }

    func deleteManualPosition(_ request: ManualPositionRequest) {
        guard let isin = request.previousIsin, let vault else { return }
        do {
            try vault.deleteManualPosition(accountId: request.accountId, isin: isin)
            manualChanged()
        } catch {
            errorMessage = describe(error)
        }
    }
}
