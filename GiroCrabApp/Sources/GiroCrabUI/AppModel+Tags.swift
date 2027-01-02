import Foundation
import SwiftUI
import GiroCrabCore

extension AppModel {
    // MARK: - Tags (#228)

    /// Colours a new tag gets in turn (the user can change it later).
    static let tagPalette = ["#2E86DE", "#27AE60", "#E67E22", "#8E44AD", "#C0392B", "#16A085", "#D4AC0D", "#7F8C8D"]

    /// The tag list with booking counts: one indexed aggregate, cheap enough for the main thread.
    /// Every write of tags calls it, so the sums in the sidebar are read again.
    func reloadTags() {
        tagsRevision &+= 1
        guard let vault else { tags = []; return }
        runCore { tags = try vault.listTags() }
        // a deleted or merged tag leaves the list filters, first those that the next selection brings back
        let live = Set(tags.map(\.id))
        parkedAccountFilters.tags = parkedAccountFilters.tags.only(live)
        globalCategoryFilters.tags = globalCategoryFilters.tags.only(live)
        if let left = merchantFocusReturn?.tags { merchantFocusReturn?.tags = left.only(live) }
        if tagFilter != tagFilter.only(live) { tagFilter = tagFilter.only(live) }
        // and the sidebar's selection
        if case .tag(let id) = sidebarSelection, !live.contains(id) {
            showAllAccountsBeforeReload()  // should the reload below fail
            sidebarSelection = .allAccounts
        }
    }

    // MARK: - Tags in the sidebar

    /// nil: the sidebar shows no tag.
    var tagSumsRequest: TagSumsRequest? {
        guard isUnlocked, !tags.isEmpty, !tagsCollapsed, showsInSidebar(.tags) else { return nil }
        let query = tagSumsQuery
        let filter = BookingFilter(
            accountIds: query.filter.accounts, categoryId: nil, includeSubcategories: true, uncategorizedOnly: false,
            search: nil, dateFrom: query.from, dateTo: query.to, limit: 0, offset: 0, scope: scope,
            merchantKey: nil, direction: query.filter.direction, checked: query.filter.checked, wholeDays: false,
            amountMinCents: query.filter.amount.minCents, amountMaxCents: query.filter.amount.maxCents)
        return TagSumsRequest(filter: filter, tagsRevision: tagsRevision, revision: refundRevision, vaultRevision: vaultRevision,
                              totalsVersion: totalsVersion)
    }

    /// Reads the sums off the main thread (one pass over the bookings); the old ones stay until then.
    func loadTagSums() async {
        guard let request = tagSumsRequest, request != tagSumsLoaded else { return }
        await loadTagSums(request)
    }

    func loadTagSums(_ request: TagSumsRequest) async {
        let read: [TagTotal]?
        do { read = try await vaultOffMain { try $0.tagTotals(filter: request.filter) } } catch {
            // no sums instead of the ones of other filters
            if !Task.isCancelled, request == tagSumsRequest { (tagSums, tagSumsLoaded) = ([:], nil) }
            return
        }
        guard let rows = read, !Task.isCancelled, request == tagSumsRequest else { return }
        tagSumsLoaded = request
        let sums = Dictionary(rows.compactMap { row in row.tagId.map { ($0, row) } }, uniquingKeysWith: { a, _ in a })
        if sums != tagSums { tagSums = sums }
        let currency = sumCurrency(forAccounts: request.filter.accountIds)
        if currency != tagSumsCurrency { tagSumsCurrency = currency }
    }

    var isTagSelected: Bool { if case .tag = sidebarSelection { true } else { false } }

    /// The list of a tag holds other bookings after the tags of one changed. What stays of a multiple selection stays
    /// selected; a single booking that lost the tag stays in the inspector, where the next tag may follow.
    private func reloadListOfTag() {
        guard isTagSelected else { return }
        // whether it leaves the list depends on every filter, for a split booking part by part
        if !isMultiSelection, let b = selectedBooking { keepSticky(b) }
        if selectionLoadTask != nil { startSelectionLoad() } else { reloadScopeBookings() }
    }

    // MARK: - Tag filter of the booking list (#228, part 3)

    /// Ticks or unticks a tag (several tags = bookings carrying all of them); ends „Ohne Tag“.
    func toggleTagFilter(_ id: Int64) {
        var f = tagFilter
        f.untagged = false
        if !f.tagIDs.insert(id).inserted { f.tagIDs.remove(id) }
        tagFilter = f
    }

    /// Only bookings without any tag, or back to all.
    func toggleUntaggedFilter() {
        tagFilter = tagFilter.untagged ? BookingTagFilter() : BookingTagFilter(untagged: true)
    }

    func clearTagFilter() { tagFilter = BookingTagFilter() }

    /// The rules that add the tag `id` (#580), in rule order; for „Tags verwalten“.
    func rules(addingTag id: Int64) -> [Rule] {
        rules.filter { $0.tagIds.contains(id) }
    }

    /// Rule list (#580): per active rule that adds tags, its matching bookings that
    /// carry all of its tags (off the main thread, ~35 ms on 40k bookings).
    func loadRuleTagCounts() async -> [Int64: UInt32]? {
        guard let rows = try? await vaultOffMain({ try $0.ruleTagCounts() }) else { return nil }
        return Dictionary(rows.map { ($0.ruleId, $0.bookingCount) }, uniquingKeysWith: { a, _ in a })
    }

    /// The header offers the tag filter once tags exist (or a filter is still on);
    /// not in „Neue Umsätze“, which ignores the list filters.
    var showsTagFilter: Bool {
        shownSelection != .newBookings && (!tags.isEmpty || tagFilter.isActive)
    }

    /// Label of the header's tag button. Never names a tag (the header is part of
    /// bug report screenshots), only how many are ticked.
    var tagFilterTitle: String {
        if tagFilter.untagged { return String(localized: "Ohne Tag") }
        if tagFilter.tagIDs.isEmpty { return String(localized: "Tags") }
        return String(localized: "Tags: \(tagFilter.tagIDs.count)")
    }

    /// The tag filter as the printout header names it; nil = none.
    var tagFilterNote: String? {
        if tagFilter.untagged { return String(localized: "Ohne Tag") }
        let names = tags.filter { tagFilter.tagIDs.contains($0.id) }.map(\.name)
        return names.isEmpty ? nil : String(localized: "Tags: \(names.joined(separator: ", "))")
    }

    /// Bookings and sum per tag (`tagID` nil = untagged) for the list's current filter without its
    /// tag choice: what ticking each tag would show, in the list of a tag among its bookings. An aggregate over the whole filter (~80 ms on
    /// 31k bookings), so off the main thread; nil when the vault is locked or was swapped.
    func loadTagTotals() async -> [Int64?: TagChoiceTotal]? {
        let filter = currentFilter
        let listed = sumCurrency(forAccounts: filter.accountIds), lead = tagSumCurrency(filter)
        let within: Int64? = if case .tag(let id) = sidebarSelection { id } else { nil }
        guard let rows = try? await vaultOffMain({ vault in
            try within.map { try vault.tagTotalsWithin(filter: filter, tagId: $0) } ?? vault.tagTotals(filter: filter)
        }) else { return nil }
        return Dictionary(rows.map { ($0.tagId, TagChoiceTotal($0, listed: listed, lead: lead)) }, uniquingKeysWith: { a, _ in a })
    }

    /// „Tags verwalten“: the tag's bookings per account, most first (off the main thread).
    func loadTagAccountCounts(_ tagID: Int64) async -> [TagAccountCount]? {
        try? await vaultOffMain { try $0.tagAccountCounts(tagId: tagID) }
    }

    /// „Tags verwalten“ › bookings per account: closes the sheet and lists every booking of
    /// the account with this tag (all dates and statuses, no search), as the count promised.
    func showBookings(ofTag tagID: Int64, account accountID: Int64) {
        // (leaving a merchant list restores its filters, so that goes first)
        if merchantFocus != nil { leaveMerchantFocus() }
        leaveOpenedGroups(of: .account(accountID))
        let filter = {
            self.tagFilter = BookingTagFilter(tagIDs: [tagID])
            self.statusFilter = .all
            self.directionFilter = .all
            if !self.searchText.isEmpty { self.searchText = "" }
        }
        // filters before the selection: their reloads still run on the old one. Categories and tags have filters of
        // their own, which would keep these; the account gets its own back when they are left.
        let hasOwnFilters = Self.isCategoryView(sidebarSelection)
        if !hasOwnFilters { filter() }
        interactiveSidebarSelection = .account(accountID)
        if hasOwnFilters { filter() }
        if period != .all { interactivePeriod = .all }
        showTagManager = false
    }

    /// Longest tag name the core accepts (characters, after collapsing spaces).
    static let maxTagNameLength = 64

    /// A name as the core stores it: inner runs of spaces collapsed, trimmed.
    static func cleanTagName(_ name: String) -> String {
        name.split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }

    /// The core's key for "the same name" (case-insensitive, spaces collapsed).
    static func tagKey(_ name: String) -> String { cleanTagName(name).lowercased() }

    /// Looser than `tagKey`: only letters and digits, without case and accents, so
    /// „test 1“, „test-1“, „test_1“ and „Test1“ meet („Urlaub 2025“ / „2026“ don't).
    static func tagLookAlikeKey(_ name: String) -> String {
        String(name.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
            .unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) })
    }

    /// What Return in a tag field will do with `text` (shown below the field while typing).
    static func tagEntryIntent(_ text: String, tags: [GiroCrabCore.Tag], carried: Set<Int64>) -> TagEntryIntent {
        let name = cleanTagName(text)
        if name.isEmpty { return .none }
        if name.unicodeScalars.count > maxTagNameLength { return .tooLong }
        let key = tagKey(name)
        if let known = tags.first(where: { tagKey($0.name) == key }) {
            return carried.contains(known.id) ? .already(known.name) : .add(known.id, known.name)
        }
        let loose = tagLookAlikeKey(name)
        if !loose.isEmpty, let alike = tags.first(where: { tagLookAlikeKey($0.name) == loose }) {
            return .similar(new: name, existingID: alike.id, existing: alike.name)
        }
        return .create(name)
    }

    /// The live tag of that name, created (with the next palette colour) if there is none.
    func tag(named name: String) -> GiroCrabCore.Tag? {
        guard let vault else { return nil }
        let trimmed = Self.cleanTagName(name)
        guard !trimmed.isEmpty else { return nil }
        if let known = tags.first(where: { Self.tagKey($0.name) == Self.tagKey(trimmed) }) {
            return known
        }
        do {
            let color = Self.tagPalette[tags.count % Self.tagPalette.count]
            let t = try vault.createTag(name: trimmed, colorHex: color)
            reloadTags()
            return t
        } catch {
            errorMessage = describe(error)
            return nil
        }
    }

    /// Tags that some or all of `bookings` carry, in tag list order.
    func tagUsage(of bookings: [Booking]) -> [(tag: BookingTag, all: Bool)] {
        var byID: [Int64: BookingTag] = [:]
        for b in bookings { for t in b.tags { byID[t.id] = t } }
        return byID.values
            .sorted { tagRank($0) < tagRank($1) }
            .map { ($0, Self.carriesTag($0.id, bookings)) }
    }

    /// Adds the tag named `name` (created if new) to `bookings`. The core creates a new tag only
    /// when one of them can carry it (#2773).
    func addTag(named name: String, to bookings: [Booking]) {
        let trimmed = Self.cleanTagName(name)
        guard !trimmed.isEmpty else { return }
        let color = Self.tagPalette[tags.count % Self.tagPalette.count]
        applyTagChange(on: bookings.map(\.id), adding: true) { vault, ids in
            try vault.addTagNamedToBookings(bookingIds: ids, name: trimmed, colorHex: color)
        }
    }

    func addTag(_ tagID: Int64, to bookingIDs: [Int64]) {
        changeTag(tagID, on: bookingIDs, adding: true)
    }

    func removeTag(_ tagID: Int64, from bookingIDs: [Int64]) {
        changeTag(tagID, on: bookingIDs, adding: false)
    }

    /// Whether every one of `bookings` that can take a tag carries this one. A split booking's tags are
    /// on its parts (#2773): it counts only when nothing but split bookings is there.
    static func carriesTag(_ tagID: Int64, _ bookings: [Booking]) -> Bool {
        let onlySplit = bookings.allSatisfy { $0.splitCount > 0 }
        for b in bookings where onlySplit || b.splitCount == 0 {
            guard b.tags.contains(where: { $0.id == tagID }) else { return false }
        }
        return !bookings.isEmpty
    }

    /// Context menu: removes the tag when `carriesTag`, otherwise adds it to the rest. Split bookings
    /// stay in the request: the core leaves them out and the toast says so.
    func toggleTag(_ tagID: Int64, on bookings: [Booking]) {
        changeTag(tagID, on: bookings.map(\.id), adding: !Self.carriesTag(tagID, bookings))
    }

    /// Select the booking and put the cursor into the tag field of its inspector card
    /// (of the multiple-selection card when the booking is part of one).
    func editTags(for booking: Booking) {
        #if os(macOS)
        AppDefaults.store.set(true, forKey: ViewLayout.inspectorKey)
        #endif
        // a multiple selection that contains the booking stays (its card has the field)
        if !selectedBookingIDs.contains(booking.id) { selectedBookingID = booking.id }
        pendingTagFocus = booking.id
    }

    private func changeTag(_ tagID: Int64, on bookingIDs: [Int64], adding: Bool) {
        applyTagChange(on: bookingIDs, adding: adding) { vault, ids in
            adding
                ? try vault.addTagToBookings(bookingIds: ids, tagId: tagID)
                : try vault.removeTagFromBookings(bookingIds: ids, tagId: tagID)
        }
    }

    /// The write is one small transaction; the rows show the change at once
    /// (no list reload), the tag counts follow from `reloadTags`. The core leaves split
    /// bookings out and names them (#2773), the toast says so. Undo reverts exactly the
    /// bookings that changed.
    private func applyTagChange(on bookingIDs: [Int64], adding: Bool,
                                _ write: (Vault, [Int64]) throws -> TagChange) {
        guard let vault, !bookingIDs.isEmpty else { return }
        let change: TagChange
        do {
            change = try rereadingHeld { try write(vault, bookingIDs) }
        } catch {
            errorMessage = describe(error)
            reloadBookings(); reloadTags()
            return
        }
        if !change.skippedSplit.isEmpty {
            showToast(Self.splitSkippedNotice(skipped: change.skippedSplit.count, total: bookingIDs.count), notice: true)
        }
        let changed = change.changed
        guard let tagID = change.tagId, !changed.isEmpty else { return }
        // a tag the change created is in the list before the rows show it
        reloadTags()
        showTag(tagID, on: Set(changed), adding: adding)
        reloadListOfTag()
        if let um = windowUndoManager {
            um.registerUndo(withTarget: self) { m in m.changeTag(tagID, on: changed, adding: !adding) }
            um.setActionName(adding ? String(localized: "Tag hinzufügen") : String(localized: "Tag entfernen"))
        }
    }

    /// Optimistic update of the loaded rows and of the inspector's booking, whose read after the
    /// write runs off the main thread (#2710).
    private func showTag(_ tagID: Int64, on ids: Set<Booking.ID>, adding: Bool) {
        guard let t = tags.first(where: { $0.id == tagID }) else { reloadBookings(); return }
        let tag = BookingTag(id: t.id, name: t.name, colorHex: t.colorHex)
        func patch(_ b: inout Booking) {
            b.tags.removeAll { $0.id == tagID }
            if adding {
                b.tags.append(tag)
                b.tags.sort { tagRank($0) < tagRank($1) }
            }
        }
        patchLoadedRows(ids, patch)
    }

    // MARK: Split bookings (#2773): a split booking carries its tags on its parts

    /// The tags part `uuid` of booking `bookingID` has now (`set_part_tags` replaces them all):
    /// from the inspector's held copy, else the row, else the vault (undo after the list changed).
    private func currentTagIDs(ofPart uuid: String, in bookingID: Int64, _ vault: Vault) throws -> [Int64]? {
        func tags(_ b: Booking?) -> [Int64]? { b?.parts.first { $0.uuid == uuid }?.tags.map(\.id) }
        return try tags(heldBookings[bookingID]) ?? tags(booking(withID: bookingID))
            ?? tags(vault.listBookingsByIds(ids: [bookingID]).first)
    }

    /// The toast when a change for whole bookings left `skipped` of `total` split bookings out.
    static func splitSkippedNotice(skipped: Int, total: Int) -> String {
        if total == 1 {
            return String(localized: "Nicht geändert: Bei Splitbuchungen gehören Tags an die Teile.")
        }
        if skipped == 1 { return String(localized: "1 aufgeteilte Buchung übersprungen: Ihre Teile haben eigene Tags.") }
        return String(localized: "\(skipped) aufgeteilte Buchungen übersprungen: Ihre Teile haben eigene Tags.")
    }

    /// Adds the tag named `name` (created if new) to part `part` of `booking`.
    func addPartTag(named name: String, to part: BookingPart, of booking: Booking) {
        guard let t = tag(named: name) else { return }
        changePartTag(t.id, part: part.uuid, of: booking.id, adding: true)
    }

    func removePartTag(_ tagID: Int64, from part: BookingPart, of booking: Booking) {
        changePartTag(tagID, part: part.uuid, of: booking.id, adding: false)
    }

    /// Undo reverses this one tag, like `changeTag`: other tags the part got or lost since
    /// (a merge in „Tags verwalten“, a sync) stay as they are.
    private func changePartTag(_ tagID: Int64, part uuid: String, of bookingID: Int64, adding: Bool) {
        guard let vault else { return }
        let tagIDs: [Int64]
        do {
            let ids = try currentTagIDs(ofPart: uuid, in: bookingID, vault) ?? []
            guard ids.contains(tagID) != adding else { return }
            tagIDs = adding ? ids + [tagID] : ids.filter { $0 != tagID }
            try rereadingHeld { try vault.setPartTags(bookingId: bookingID, partUuid: uuid, tagIds: tagIDs) }
        } catch {
            errorMessage = describe(error)
            reloadBookings(); reloadTags()
            return
        }
        showPartTags(tagIDs, part: uuid, of: bookingID)
        reloadTags()
        reloadListOfTag()
        if let um = windowUndoManager {
            um.registerUndo(withTarget: self) { m in m.changePartTag(tagID, part: uuid, of: bookingID, adding: !adding) }
            um.setActionName(adding ? String(localized: "Tag hinzufügen") : String(localized: "Tag entfernen"))
        }
    }

    /// Optimistic update of the part in the loaded rows and the inspector's booking, and of the
    /// booking's tags (those of all its parts), taken from a copy that lists every part: the
    /// held one (the inspector edits it) or the row. A row under a category filter lists only
    /// some parts; without a complete copy, or with a tag the list doesn't know yet, the list
    /// is read again instead.
    private func showPartTags(_ tagIDs: [Int64], part uuid: String, of bookingID: Int64) {
        let named = Dictionary(tags.map { ($0.id, BookingTag(id: $0.id, name: $0.name, colorHex: $0.colorHex)) },
                               uniquingKeysWith: { a, _ in a })
        let partTags = tagIDs.compactMap { named[$0] }.sorted { tagRank($0) < tagRank($1) }
        guard partTags.count == tagIDs.count,
              var whole = heldBookings[bookingID] ?? booking(withID: bookingID),
              whole.parts.count >= Int(whole.splitCount),
              let i = whole.parts.firstIndex(where: { $0.uuid == uuid })
        else {
            reloadBookings()
            return
        }
        whole.parts[i].tags = partTags
        var seen = Set<Int64>()
        let union = whole.parts.flatMap(\.tags)
            .filter { seen.insert($0.id).inserted }
            .sorted { tagRank($0) < tagRank($1) }
        patchLoadedRows([bookingID]) { b in
            if let j = b.parts.firstIndex(where: { $0.uuid == uuid }) { b.parts[j].tags = partTags }
            b.tags = union
        }
    }

    // MARK: Tag management window (#228, part 2b)

    /// What „Umbenennen“ would do with `text` for tag `id` (hint below the field).
    static func tagRenameIntent(_ text: String, tags: [GiroCrabCore.Tag], renaming id: Int64) -> TagRenameIntent {
        let name = cleanTagName(text)
        if name.isEmpty { return .empty }
        if name.unicodeScalars.count > maxTagNameLength { return .tooLong }
        let current = tags.first { $0.id == id }
        if current?.name == name { return .unchanged }
        let key = tagKey(name)
        if let other = tags.first(where: { $0.id != id && tagKey($0.name) == key }) { return .taken(other.name) }
        let loose = tagLookAlikeKey(name)
        if current.map({ tagKey($0.name) }) != key, !loose.isEmpty,
           let alike = tags.first(where: { $0.id != id && tagLookAlikeKey($0.name) == loose }) {
            return .similar(new: name, existing: alike.name)
        }
        return .rename(name)
    }

    /// Tags without bookings that no rule adds („Ungenutzte entfernen“, #4049).
    var unusedTags: [GiroCrabCore.Tag] {
        tags.filter { $0.bookingCount == 0 && rules(addingTag: $0.id).isEmpty }
    }

    /// A new tag from the window; nil when the name is empty or taken (the sheet says so first).
    @discardableResult
    func createTag(named name: String) -> GiroCrabCore.Tag? {
        guard case .create = Self.tagEntryIntent(name, tags: tags, carried: []) else {
            if case .similar = Self.tagEntryIntent(name, tags: tags, carried: []) { return tag(named: name) }
            return nil
        }
        return tag(named: name)
    }

    @discardableResult
    func renameTag(_ id: Int64, to name: String) -> Bool {
        guard let vault else { return false }
        do { _ = try vault.renameTag(id: id, name: Self.cleanTagName(name)) } catch {
            errorMessage = describe(error)
            return false
        }
        afterTagEdit()
        return true
    }

    func setTagColor(_ id: Int64, hex: String) {
        guard let vault else { return }
        runCore { try vault.setTagColor(id: id, colorHex: hex) }
        afterTagEdit()
    }

    /// Drag in the window: the new order of all tags.
    /// The tag sheet's arrangement for the tags there now: `pending` without the
    /// tags gone since, the tags new since then after it (in their stored order).
    static func tagOrder(_ pending: [Int64], tags: [GiroCrabCore.Tag]) -> [Int64] {
        let live = Set(tags.map(\.id)), listed = Set(pending)
        return pending.filter(live.contains) + tags.map(\.id).filter { !listed.contains($0) }
    }

    /// „Sortieren › Nach Name“.
    static func tagIDsByName(_ tags: [GiroCrabCore.Tag]) -> [Int64] {
        tags.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }.map(\.id)
    }

    /// „Sortieren › Meiste / Wenigste Buchungen zuerst“; equal counts by name.
    static func tagIDsByBookings(_ tags: [GiroCrabCore.Tag], mostFirst: Bool) -> [Int64] {
        tags.sorted { a, b in
            if a.bookingCount != b.bookingCount { return mostFirst ? a.bookingCount > b.bookingCount : a.bookingCount < b.bookingCount }
            return a.name.localizedStandardCompare(b.name) == .orderedAscending
        }.map(\.id)
    }

    /// The tags as the tag sheet shows them: with its unsaved names and colours.
    static func tagsDrafted(_ tags: [GiroCrabCore.Tag], _ draft: TagDraft) -> [GiroCrabCore.Tag] {
        guard !draft.renames.isEmpty || !draft.colors.isEmpty else { return tags }
        return tags.map { t in
            var t = t
            if let name = draft.renames[t.id] { t.name = name }
            if let hex = draft.colors[t.id] { t.colorHex = hex }
            return t
        }
    }

    /// Stores the tag sheet's draft (on dismissing it) and clears it.
    func applyTagDraft() {
        let draft = tagDraft
        tagDraft = TagDraft()
        guard !draft.isEmpty, let vault else { return }
        if !draft.renames.isEmpty { applyTagRenames(draft.renames) }
        let live = Dictionary(tags.map { ($0.id, $0.colorHex) }, uniquingKeysWith: { a, _ in a })
        let colors = draft.colors.filter { live[$0.key] != nil && live[$0.key] != $0.value }
        if !colors.isEmpty {
            runCore { for (id, hex) in colors { try vault.setTagColor(id: id, colorHex: hex) } }
            afterTagEdit()
        }
        if let order = draft.order { applyTagOrder(order) }
    }

    /// Stores the names the tag sheet gave (on closing it). The core refuses a
    /// name another tag still has, so a rename waits until its name is free;
    /// names that only swap places go through a temporary name. A name held by
    /// a tag outside the sheet's changes (synced in meanwhile) is reported.
    @discardableResult
    func applyTagRenames(_ renames: [Int64: String]) -> Bool {
        guard let vault else { return false }
        var names = Dictionary(tags.map { ($0.id, $0.name) }, uniquingKeysWith: { a, _ in a })
        var pending: [Int64: String] = [:]
        for (id, name) in renames {
            let clean = Self.cleanTagName(name)
            if let stored = names[id], stored != clean, !clean.isEmpty { pending[id] = clean }
        }
        var ok = true
        func rename(_ id: Int64, _ name: String) {
            do {
                _ = try vault.renameTag(id: id, name: name)
                names[id] = name
            } catch {
                errorMessage = describe(error)
                ok = false
            }
        }
        func blockers(_ id: Int64) -> [Int64] {
            let key = Self.tagKey(pending[id] ?? "")
            return names.filter { $0.key != id && Self.tagKey($0.value) == key }.map(\.key)
        }
        while !pending.isEmpty {
            let ids = pending.keys.sorted()
            if let id = ids.first(where: { blockers($0).isEmpty }) {
                rename(id, pending[id] ?? "")
                pending[id] = nil
            } else if let id = ids.first(where: { blockers($0).allSatisfy { pending[$0] != nil } }) {
                // a swap: park the tag that blocks this one under a free name
                let parked = blockers(id)[0]
                rename(parked, "~\(parked)-\(UUID().uuidString.prefix(8))")
                if !ok { pending[parked] = nil }
            } else if let id = ids.first {
                rename(id, pending[id] ?? "") // refused by the core: reports the clash
                pending[id] = nil
            }
        }
        afterTagEdit()
        return ok
    }

    /// Stores the order the tag sheet arranged (on closing it).
    func applyTagOrder(_ ids: [Int64]) {
        reorderTags(Self.tagOrder(ids, tags: tags))
    }

    private func reorderTags(_ ids: [Int64]) {
        guard let vault, ids != tags.map(\.id) else { return }
        runCore { try vault.reorderTags(ids: ids) }
        afterTagEdit()
    }

    /// Deletes the tags; they drop off every booking (asked for beforehand, no undo:
    /// the core never revives a deleted tag, so other devices don't bring it back).
    func deleteTags(_ ids: Set<Int64>) {
        guard let vault, !ids.isEmpty else { return }
        runCore { for id in ids { try vault.deleteTag(id: id) } }
        afterTagEdit()
    }

    /// Every booking of `sources` carries `target` afterwards; the sources are gone.
    func mergeTags(_ sources: Set<Int64>, into target: Int64) {
        guard let vault else { return }
        runCore {
            for s in sources where s != target {
                try vault.mergeTagInto(source: s, target: target)
                if sidebarSelection == .tag(s) {
                    showBeforeReload(.tag(target))  // should the reload below fail
                    sidebarSelection = .tag(target)
                }
            }
        }
        afterTagEdit()
    }

    /// Deletes the tags the dialog showed, except those in use by now (#4049); returns these.
    func removeUnusedTags(_ shown: [Int64]) -> Set<Int64> {
        guard let vault, !shown.isEmpty else { return [] }
        var kept: Set<Int64> = []
        runCore { kept = Set(try vault.deleteUnusedTags(ids: shown)) }
        afterTagEdit()
        return kept
    }

    /// Names, colours and order show in the rows and the inspector: reload them (`reloadBookings`
    /// reads the inspector's booking too).
    private func afterTagEdit() {
        reloadTags()
        reloadBookings()
    }

    /// Position in the tag list (the core's order), unknown tags last.
    private func tagRank(_ t: BookingTag) -> Int {
        tags.firstIndex { $0.id == t.id } ?? Int.max
    }
}
