import Foundation
import GiroCrabCore

extension AppModel {
    func openRefundPicker(for booking: Booking) {
        guard booking.splitCount > 0 || booking.amountCents != 0 else { return }
        refundPickerBooking = booking
    }

    /// „Erstattung zuordnen“ on a row of a multiple selection (#3399): the whole selection.
    func openRefundGroup() {
        refundGroupIDs = selectedBookings.map(\.id)
    }

    /// The group's bookings read by id, in the given order: also one the list no longer shows (a
    /// sync moved it out of the period), so the sheet shows exactly what a click assigns.
    func refundGroupBookings(_ ids: [Int64]) async throws -> [Booking]? {
        guard let found = try await vaultOffMain({ try $0.listBookingsByIds(ids: ids) }) else { return nil }
        let byID = Dictionary(found.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        return ids.compactMap { byID[$0] }
    }

    /// Counterparts for bookings assigned together; nil when the vault or the links changed meanwhile.
    func refundGroupCandidates(_ ids: [Int64], query: String) async throws -> [RefundCandidate]? {
        let generation = listGeneration, vaultRevision = vaultRevision, revision = refundRevision
        let rows = try await vaultOffMain { try $0.refundGroupCandidates(transactionIds: ids, query: query, limit: 200) }
        guard !Task.isCancelled, generation == listGeneration, vaultRevision == self.vaultRevision,
              revision == refundRevision else { return nil }
        return rows
    }

    /// Links `candidate` to every booking of the group (`link_refunds`): one undo step removes
    /// exactly the links this call created, never an earlier one.
    func linkRefundGroup(_ ids: [Int64], to candidate: RefundCandidate) async -> RefundGroupLink? {
        guard !refundBusy, let pin = pinVault() else { return nil }
        refundHistoryPending += 1
        refundBusy = true
        defer { refundHistoryPending -= 1; refundBusy = refundHistoryPending > 0 }
        do {
            let (result, links) = try await pin.run { vault in
                let result = try vault.linkRefunds(transactionIds: ids, counterpartId: candidate.transactionId,
                                                   counterpartPart: candidate.part)
                // the links as stored: the core decides which side is the refund, not the
                // candidate's sign as the sheet loaded it
                return (result, result.linked.isEmpty ? [] : try vault.refundLinks(transactionId: candidate.transactionId))
            }
            guard isCurrent(pin) else { return nil }
            guard !result.linked.isEmpty else { return result }
            let created = links.filter { link in
                !link.inactive && (link.refundId == candidate.transactionId && link.refundPart == candidate.part
                    && link.originalPart.isEmpty && result.linked.contains(link.originalId)
                    || link.originalId == candidate.transactionId && link.originalPart == candidate.part
                    && link.refundPart.isEmpty && result.linked.contains(link.refundId))
            }
            // registered in one pass of the run loop: the window's manager (`groupsByEvent`) makes
            // them one undo step, as for a single link
            for link in created {
                registerRefundHistory(RefundHistoryStep(.unlink(RefundEndpointPair(link))), pin: pin)
            }
            windowUndoManager?.setActionName(String(localized: "Erstattung zuordnen"))
            refundUndo = nil
            await refundLinksChanged()
            return result
        } catch {
            if isCurrent(pin) { errorMessage = describe(error) }
            return nil
        }
    }

    func refundSnapshot(for key: RefundLoadKey, booking: Booking) async throws -> RefundSnapshot? {
        let generation = listGeneration
        guard key.vaultRevision == vaultRevision, key.revision == refundRevision, key.bookingID == booking.id else { return nil }
        let accountID = booking.accountId
        let snapshot = try await vaultOffMain { vault -> RefundSnapshot? in
            // the day as stored now: a peer may have moved the booking while the sheet was open
            guard let day = try vault.bookingDate(bookingId: key.bookingID) else { return nil }
            let filter = BookingFilter(accountIds: [accountID], categoryId: nil, includeSubcategories: true,
                uncategorizedOnly: false, search: nil, dateFrom: day, dateTo: day,
                limit: 0, offset: 0, scope: .all, merchantKey: nil, direction: .all, checked: nil, wholeDays: false)
            let rows = try vault.listTransactions(filter: filter).transactions
            guard let booking = rows.first(where: { $0.id == key.bookingID }) else { return nil }
            let parts = try vault.listTransactionSplits(transactionId: key.bookingID)
            let ownPart = key.ownPart.isEmpty ? parts.first { $0.amountCents != 0 }?.uuid ?? "" : key.ownPart
            let amount = parts.isEmpty && ownPart.isEmpty ? booking.amountCents : parts.first { $0.uuid == ownPart }?.amountCents ?? 0
            let links = try vault.refundLinks(transactionId: key.bookingID).filter {
                !$0.inactive && (amount > 0
                    ? $0.refundId == key.bookingID && $0.resolvedRefundPart == ownPart
                    : $0.originalId == key.bookingID && $0.resolvedOriginalPart == ownPart)
            }
            let suggestions = amount == 0 ? [] : try vault.refundSuggestions(transactionId: key.bookingID, ownPart: ownPart)
            let linked = Set(links.map { "\(amount > 0 ? $0.originalId : $0.refundId)|\(amount > 0 ? $0.resolvedOriginalPart ?? "" : $0.resolvedRefundPart ?? "")" })
            let unlinked: (RefundCandidate) -> Bool = { !linked.contains("\($0.transactionId)|\($0.part)") }
            return RefundSnapshot(booking: booking, parts: parts, selectedPart: ownPart, links: links,
                suggestions: Array(suggestions.filter { unlinked($0.candidate) }.prefix(3)),
                counterparts: try Self.refundCounterparts(in: vault, links: links, bookingID: key.bookingID))
        }
        guard !Task.isCancelled, generation == listGeneration, key.vaultRevision == vaultRevision, key.revision == refundRevision else { return nil }
        if let snapshot = snapshot ?? nil { return snapshot }
        if refundPickerBooking?.id == key.bookingID { refundPickerBooking = nil }
        return nil
    }

    func refundCandidates(for key: RefundCandidateKey, snapshot: RefundSnapshot) async throws -> [RefundCandidate]? {
        let generation = listGeneration
        guard key.context.vaultRevision == vaultRevision, key.context.revision == refundRevision,
              key.context.bookingID == snapshot.booking.id, key.context.ownPart == snapshot.selectedPart else { return nil }
        guard snapshot.amount != 0 else { return [] }
        let rows = try await vaultOffMain {
            try $0.refundCandidates(transactionId: key.context.bookingID, ownPart: key.context.ownPart, query: key.query, limit: 200)
        }
        guard !Task.isCancelled, generation == listGeneration, key.context.vaultRevision == vaultRevision,
              key.context.revision == refundRevision else { return nil }
        return rows?.filter { snapshot.isUnlinked($0) }
    }

    func refundCard(for key: RefundLoadKey) async throws -> RefundCardSnapshot? {
        let generation = listGeneration
        guard key.vaultRevision == vaultRevision, key.revision == refundRevision else { return nil }
        let result = try await vaultOffMain { vault in
            let links = try vault.refundLinks(transactionId: key.bookingID).filter { !$0.inactive }
            return RefundCardSnapshot(links: links,
                counterparts: try Self.refundCounterparts(in: vault, links: links, bookingID: key.bookingID))
        }
        guard !Task.isCancelled, generation == listGeneration, key.vaultRevision == vaultRevision, key.revision == refundRevision else { return nil }
        return result
    }

    nonisolated private static func refundCounterparts(in vault: Vault, links: [RefundLink], bookingID: Int64) throws -> [Int64: Booking] {
        let ids = Set(links.map { $0.refundId == bookingID ? $0.originalId : $0.refundId })
        return try refundBookings(in: vault, ids: ids)
    }

    nonisolated private static func refundBookings(in vault: Vault, ids: Set<Int64>) throws -> [Int64: Booking] {
        let dates = Set(try ids.compactMap { try vault.bookingDate(bookingId: $0) })
        var bookings: [Int64: Booking] = [:]
        for date in dates.sorted() {
            let filter = BookingFilter(accountIds: [], categoryId: nil, includeSubcategories: true,
                uncategorizedOnly: false, search: nil, dateFrom: date, dateTo: date,
                limit: 0, offset: 0, scope: .all, merchantKey: nil, direction: .all, checked: nil, wholeDays: false)
            for booking in try vault.listTransactions(filter: filter).transactions where ids.contains(booking.id) {
                bookings[booking.id] = booking
            }
        }
        return bookings
    }

    func linkRefund(_ pair: RefundEndpointPair) async {
        guard !refundBusy, let pin = pinVault() else { return }
        refundHistoryPending += 1
        refundBusy = true
        defer { refundHistoryPending -= 1; refundBusy = refundHistoryPending > 0 }
        do {
            let created = try await pin.run { try $0.linkRefund(refundId: pair.refundID, refundPart: pair.refundPart, originalId: pair.originalID, originalPart: pair.originalPart) }
            // an existing (e.g. a peer's) link gets no undo entry that would unlink it
            guard isCurrent(pin), created else { return }
            registerRefundHistory(RefundHistoryStep(.unlink(pair)), pin: pin)
            windowUndoManager?.setActionName(String(localized: "Erstattung zuordnen"))
            refundUndo = nil
            await refundLinksChanged()
        } catch { if isCurrent(pin) { errorMessage = describe(error) } }
    }

    /// `changedMs`: the `RefundLink.changedMs` shown; a link changed since is not removed.
    func unlinkRefund(_ pair: RefundEndpointPair, changedMs: Int64? = nil) async {
        guard !refundBusy, let pin = pinVault() else { return }
        refundHistoryPending += 1
        refundBusy = true
        defer { refundHistoryPending -= 1; refundBusy = refundHistoryPending > 0 }
        do {
            let token = try await pin.run { try $0.unlinkRefund(refundId: pair.refundID, refundPart: pair.refundPart, originalId: pair.originalID, originalPart: pair.originalPart, expectedChangedMs: changedMs) }
            guard isCurrent(pin) else { return }
            let step = RefundHistoryStep()
            let undo = RefundUndo(pair: pair, token: token, pin: pin)
            step.task = Task { .restore(undo) }
            refundUndo = undo
            refundUndoHistoryStep = step
            registerRefundHistory(step, pin: pin)
            windowUndoManager?.setActionName(String(localized: "Verknüpfung aufheben"))
            await refundLinksChanged()
        } catch { if isCurrent(pin) { errorMessage = describe(error) } }
    }

    func restoreRefund(_ undo: RefundUndo) async {
        guard !refundBusy, isCurrent(undo.pin) else { return }
        refundHistoryPending += 1
        refundBusy = true
        defer { refundHistoryPending -= 1; refundBusy = refundHistoryPending > 0 }
        do {
            let pair = undo.pair
            try await undo.pin.run { try $0.restoreRefund(refundId: pair.refundID, refundPart: pair.refundPart, originalId: pair.originalID, originalPart: pair.originalPart, token: undo.token) }
            guard isCurrent(undo.pin) else { return }
            if refundUndo?.token == undo.token, let step = refundUndoHistoryStep {
                windowUndoManager?.removeAllActions(withTarget: step)
            }
            registerRefundHistory(RefundHistoryStep(.unlink(pair)), pin: undo.pin)
            windowUndoManager?.setActionName(String(localized: "Erstattung zuordnen"))
            refundUndo = nil
            await refundLinksChanged()
        } catch { if isCurrent(undo.pin) { errorMessage = describe(error) } }
    }

    private func registerRefundHistory(_ step: RefundHistoryStep, pin: VaultPin, manager: UndoManager? = nil) {
        guard let manager = manager ?? windowUndoManager else { return }
        manager.registerUndo(withTarget: step) { [step, weak self, weak manager] _ in
            guard let self, self.isCurrent(pin) else { return }
            let inverse = RefundHistoryStep()
            self.registerRefundHistory(inverse, pin: pin, manager: manager)
            let previous = self.refundHistoryTask
            self.refundHistoryPending += 1
            self.refundBusy = true
            inverse.task = Task { @MainActor [weak self] in
                await previous?.value
                guard let self else { return nil }
                defer {
                    self.refundHistoryPending -= 1
                    self.refundBusy = self.refundHistoryPending > 0
                }
                guard let action = await step.task?.value, self.isCurrent(pin) else {
                    manager?.removeAllActions(withTarget: inverse)
                    return nil
                }
                do {
                    let next: RefundHistoryAction
                    switch action {
                    case .unlink(let pair):
                        let token = try await pin.run {
                            try $0.unlinkRefund(refundId: pair.refundID, refundPart: pair.refundPart,
                                originalId: pair.originalID, originalPart: pair.originalPart, expectedChangedMs: nil)
                        }
                        guard self.isCurrent(pin) else { return nil }
                        let undo = RefundUndo(pair: pair, token: token, pin: pin)
                        self.refundUndo = undo
                        self.refundUndoHistoryStep = inverse
                        next = .restore(undo)
                    case .restore(let undo):
                        try await pin.run {
                            try $0.restoreRefund(refundId: undo.pair.refundID, refundPart: undo.pair.refundPart,
                                originalId: undo.pair.originalID, originalPart: undo.pair.originalPart, token: undo.token)
                        }
                        guard self.isCurrent(pin) else { return nil }
                        self.refundUndo = nil
                        next = .unlink(undo.pair)
                    }
                    await self.refundLinksChanged()
                    return next
                } catch {
                    manager?.removeAllActions(withTarget: inverse)
                    if self.isCurrent(pin) { self.errorMessage = describe(error) }
                    return nil
                }
            }
            self.refundHistoryTask = Task { _ = await inverse.task?.value }
        }
    }

    private func refundLinksChanged() async {
        // Links are documentation only (#714) unless refunds are netted in the statistics: then totals,
        // charts and the dashboard follow too; otherwise only the list markers and the refund card change.
        refundRevision &+= 1
        if netRefundsInStats { invalidateTotals(); reloadDashboard() }
        // written off the main thread: the inspector's booking (also one kept outside the list) is read again (#2710)
        refreshHeldBookings()
        startSelectionLoad(keepingShown: true)
        // the refund card shows the new link when the caller's await returns
        await heldReadTask?.value
    }

    /// Einstellungen › Allgemein › Auswertungen „Erstattungen mit der Ursprungsbuchung verrechnen“ (#714). Queued behind
    /// earlier writes of the Settings window (`settingsWriteTask`) and run off the main thread;
    /// every statistic loads again, the shown data stays until then.
    func setNetRefundsInStats(_ on: Bool) async {
        guard let vault else { return }
        netRefundsInStats = on
        // only the newest toggle publishes: an older write finishing later never overwrites it
        netRefundsWriteGeneration &+= 1
        let generation = netRefundsWriteGeneration
        let previous = settingsWriteTask
        let write = Task { @MainActor () async throws -> Bool in
            await previous?.value
            return try await Self.offMain {
                try vault.setNetRefundsInStats(on: on)
                return try vault.netRefundsInStats()
            }
        }
        settingsWriteTask = Task { _ = try? await write.value }
        let stored: Bool?
        var failure: Error?
        do {
            stored = try await write.value
        } catch {
            failure = error
            // the switch shows what is stored, read back after the failed write
            stored = try? await Self.offMain { try vault.netRefundsInStats() }
        }
        guard self.vault === vault, generation == netRefundsWriteGeneration else { return }
        if let stored { netRefundsInStats = stored }
        if let failure { errorMessage = describe(failure) }
        // also after a failure: the write may have committed before the read-back failed
        refundStatsChanged()
    }

    /// Category totals and history, budgets, KPI tiles, cashflow card and dashboard load again.
    private func refundStatsChanged() {
        invalidateTotals()
        reloadDashboard()
        startSelectionLoad(keepingShown: true)
    }

    func prepareRefundDemo(_ name: String) async {
        guard demoActive, let pin = pinVault() else { return }
        do {
            let result = try await pin.run { vault -> (account: Int64, selected: Int64, group: [Int64]) in
                let account = try vault.createOfflineAccount(name: String(localized: "Erstattungen"), kind: .checking, currency: "EUR", openingCents: 0)
                let category = try vault.createCategory(name: String(localized: "Einkäufe"), parentId: nil, sfSymbol: "bag", colorHex: "#4C9A2A")
                let date = String(ISO8601DateFormatter().string(from: Date()).prefix(10))
                func booking(_ amount: Int64, _ purpose: String) throws -> Int64 {
                    try vault.saveManualBooking(accountId: account, bookingId: nil,
                        setup: ManualBookingSetup(bookingDate: date, amountCents: amount, counterparty: "Beispielhandel",
                            purpose: purpose, categoryId: category, note: ""))
                }
                let first = try booking(-1500, String(localized: "Rückgabe"))
                let group = try [booking(-5000, String(localized: "Bestellung")), booking(-3500, String(localized: "Bestellung"))]
                _ = try booking(-4000, String(localized: "Bestellung"))
                _ = try booking(-9000, String(localized: "Bestellung"))
                let negative = try booking(-7500, String(localized: "Einkauf"))
                let refund = try booking(6000, String(localized: "Teilerstattung"))
                try vault.setTransactionSplits(transactionId: refund, splits: [
                    TransactionSplitInput(uuid: nil, categoryId: category, amountCents: 8000, note: String(localized: "Rückzahlung")),
                    TransactionSplitInput(uuid: nil, categoryId: category, amountCents: -2000, note: String(localized: "Neuer Einkauf")),
                ])
                let parts = try vault.listTransactionSplits(transactionId: refund)
                guard let part = parts.first(where: { $0.amountCents > 0 }) else { throw CancellationError() }
                _ = try vault.linkRefund(refundId: refund, refundPart: part.uuid, originalId: first, originalPart: "")
                let second = try booking(2500, String(localized: "Weitere Teilerstattung"))
                _ = try vault.linkRefund(refundId: second, refundPart: "", originalId: negative, originalPart: "")
                return (account, name == "refund-negative" ? negative : refund, group)
            }
            guard demoActive, isCurrent(pin) else { return }
            reloadAccounts()
            sidebarSelection = .account(result.account)
            reloadAll()
            if name == "refund-group" {
                // two orders selected, the sheet for both open (#3399)
                selectedBookingIDs = Set(result.group)
                selectedBookingID = result.group[0]
                refundGroupIDs = result.group
                return
            }
            selectedBookingID = result.selected
            if name != "refund-linked", let row = booking(withID: result.selected) { openRefundPicker(for: row) }
        } catch { if isCurrent(pin), demoActive { errorMessage = describe(error) } }
    }
}
