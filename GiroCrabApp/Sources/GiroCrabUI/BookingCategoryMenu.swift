import SwiftUI
import GiroCrabCore

/// Bookings dragged from the list onto a sidebar category (#366, macOS only:
/// iOS has no drag pasteboard to tell them from accounts). A plain string like
/// `GroupDrag`, so the sidebar's drop zones receive it. Every other `String`
/// or `URL` drop target sees it too and must ignore it. The row drags it as
/// part of `BookingDragItem`, next to the JSON for other apps.
enum BookingDrag {
    static let prefix = "girocrab-bookings:"

    static func payload(_ ids: [Int64]) -> String {
        prefix + ids.map(String.init).joined(separator: ",")
    }

    static func ids(_ s: String) -> [Int64] {
        guard s.hasPrefix(prefix) else { return [] }
        return s.dropFirst(prefix.count).split(separator: ",").compactMap { Int64($0) }
    }

    /// Whether the drag in progress carries bookings.
    static var isDragged: Bool { GroupDrag.draggedString?.hasPrefix(prefix) == true }
}

/// "Kategorie" of the row menu (#366): the category tree to pick from, the
/// search sheet and removal. Acts on the multiple selection when the row is
/// part of it. A view of its own, so the selection and the categories stay out
/// of the day card's dependencies.
struct CategoryAssignMenu: View {
    @Environment(AppModel.self) private var model
    let booking: Booking

    var body: some View {
        let targets = model.categorizeTargets(for: booking)
        let assigned = Set(targets.map(\.categoryId))
        Menu("Kategorie", systemImage: "tag") {
            if targets.count == 1, booking.categoryId == nil, let s = model.listSuggestions[booking.id],
               let category = model.categories.first(where: { $0.id == s.categoryId }) {
                Button("Vorschlag übernehmen: \(category.name)", systemImage: "clock.arrow.circlepath") {
                    model.setCategory(category.id, for: targets)
                }
                Divider()
            }
            CategoryMenuItems(
                nodes: model.categoryTree,
                parent: nil,
                current: assigned.count == 1 ? assigned.first ?? nil : nil,
                pick: { model.setCategory($0, for: targets) },
                create: { parent in
                    model.newCategoryRequest = NewCategoryRequest(parent: parent, bookings: targets)
                }
            )
            Divider()
            Button(targets.count > 1 ? "\(targets.count) Buchungen kategorisieren …" : "Kategorisieren …",
                   systemImage: "magnifyingglass") {
                if !model.selectedBookingIDs.contains(booking.id) { model.selectedBookingID = booking.id }
                model.showCategorizer = true
            }
            Button("Kategorie entfernen", systemImage: "tag.slash") { model.setCategory(nil, for: targets) }
                .disabled(assigned == [nil])
        }
    }
}

/// The category tree as nested menus: a category with sub-categories opens
/// them, a leaf is assigned (as in the inspector's grid). `current` is checked;
/// picking it again changes nothing (it would turn a rule's category manual).
private struct CategoryMenuItems: View {
    let nodes: [CategoryNode]
    let parent: Int64?
    let current: Int64?
    let pick: (Int64) -> Void
    let create: (Int64?) -> Void

    var body: some View {
        ForEach(nodes) { node in
            let label = Label(node.category.name, systemImage: node.category.sfSymbol)
            if let kids = node.children {
                Menu {
                    CategoryMenuItems(nodes: kids, parent: node.id, current: current, pick: pick, create: create)
                } label: { label }
            } else {
                Toggle(isOn: Binding(get: { node.id == current }, set: { if $0 { pick(node.id) } })) { label }
            }
        }
        if !nodes.isEmpty { Divider() }
        Button("Neue Kategorie …", systemImage: "plus") { create(parent) }
    }
}

#if os(macOS)
/// Search text and keyboard cursor of `BookingCategoryPicker`. Choices are category IDs (positive) or
/// one of the two rows above the tree.
struct BookingCategorySearch {
    static let uncategorized: Int64 = -1
    static let suggestion: Int64 = -2

    var query = "" {
        didSet { if query != oldValue { highlighted = nil } }
    }
    private(set) var highlighted: Int64?

    var isActive: Bool { !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    /// The entries in display order: the whole tree, or while searching those whose path matches.
    func entries(_ rows: [BookingCategoryPicker.Row], uncategorized: String, hasSuggestion: Bool) -> [Int64] {
        guard isActive else { return [Self.uncategorized] + (hasSuggestion ? [Self.suggestion] : []) + rows.map(\.id) }
        return (SplitCategoryFilter.matches(path: uncategorized, query: query) ? [Self.uncategorized] : []) + hits(rows).map(\.id)
    }

    /// The hit that is highlighted without an arrow key: the first name that starts with the text (Return on
    /// "energie" means Energie, not Wohnen & Energie › Miete), else the first hit. "Ohne Kategorie" stands
    /// behind those names, or last when only a later part of it matches: Return would remove the category.
    func best(_ rows: [BookingCategoryPicker.Row], uncategorized: String) -> Int64? {
        guard isActive else { return nil }
        let hits = hits(rows)
        if let named = hits.first(where: { starts($0.category.name) }) { return named.id }
        if starts(uncategorized) { return Self.uncategorized }
        return hits.first?.id ?? (SplitCategoryFilter.matches(path: uncategorized, query: query) ? Self.uncategorized : nil)
    }

    private func hits(_ rows: [BookingCategoryPicker.Row]) -> [BookingCategoryPicker.Row] {
        rows.filter { !$0.isGroup && SplitCategoryFilter.matches(path: $0.category.path, query: query) }
    }

    private func starts(_ name: String) -> Bool {
        let text = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return name.range(of: text, options: [.anchored, .caseInsensitive, .diacriticInsensitive]) != nil
    }

    /// What Return assigns: the row chosen with the arrows or the best hit. Nothing in the untouched tree,
    /// whose first row would remove the category.
    func target(in choices: [Int64], best: Int64?) -> Int64? {
        if let highlighted, choices.contains(highlighted) { return highlighted }
        return best
    }

    /// ↑/↓, in the untouched tree starting at the assigned category.
    mutating func move(by step: Int, in choices: [Int64], best: Int64?, assigned: Int64?) {
        guard let index = (target(in: choices, best: best) ?? assigned).flatMap(choices.firstIndex) else {
            highlighted = step < 0 ? choices.last : choices.first
            return
        }
        highlighted = choices[min(max(index + step, 0), choices.count - 1)]
    }

    /// Esc clears the text first; true when there was none and the popover closes.
    mutating func escape() -> Bool {
        if query.isEmpty { return true }
        query = ""
        return false
    }
}

/// The inline picker displays the sidebar's category order in one scroll view, under a search field.
struct BookingCategoryPicker: View {
    @Environment(AppModel.self) private var model
    @Environment(\.textScale) private var textScale
    @Environment(\.reportRedaction) private var redaction
    @Environment(\.listSelectionPalette) private var selection
    @FocusState private var searchFocused: Bool
    @State private var search = BookingCategorySearch()
    let booking: Booking
    let dismiss: () -> Void

    struct Row: Identifiable {
        let category: GiroCrabCore.Category
        let depth: Int
        let isGroup: Bool
        var id: Int64 { category.id }
    }

    static func rows(for nodes: [CategoryNode], depth: Int = 0) -> [Row] {
        nodes.flatMap { node in
            let row = Row(category: node.category, depth: depth, isGroup: node.children != nil)
            return [row] + rows(for: node.children ?? [], depth: depth + 1)
        }
    }

    private var suggestedCategory: GiroCrabCore.Category? {
        guard booking.categoryId == nil, let suggestion = model.listSuggestions[booking.id] else { return nil }
        return model.categories.first { $0.id == suggestion.categoryId }
    }

    var body: some View {
        let rows = Self.rows(for: model.categoryTree)
        let targets = model.categorizeTargets(for: booking)
        let sharedCategory = targets.allSatisfy { $0.categoryId == booking.categoryId }
        let suggestion = targets.count == 1 ? suggestedCategory : nil
        let entryCount = rows.count + (suggestion == nil ? 1 : 2)
        let assigned = sharedCategory ? booking.categoryId ?? BookingCategorySearch.uncategorized : nil
        let entries = { search.entries($0, uncategorized: model.uncategorizedLabel, hasSuggestion: suggestion != nil) }
        // The key handlers call it again: a key can arrive before the view has drawn the last character.
        let choices = { entries(rows.filter { !$0.isGroup }) }
        let best = { search.best(rows, uncategorized: model.uncategorizedLabel) }
        let target = search.target(in: choices(), best: best())
        VStack(spacing: 0) {
            if targets.count > 1 {
                Text("\(targets.count) Buchungen ausgewählt")
                    .appFont(.caption, weight: .medium)
                    .foregroundStyle(Theme.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(8)
                Divider()
            }
            PillSearchField(placeholder: "Kategorie suchen …", text: $search.query, focused: $searchFocused)
                .sensitive(.categoryNames)
                .onKeyPress(keys: [.downArrow, .upArrow]) { press in
                    search.move(by: press.key == .downArrow ? 1 : -1, in: choices(), best: best(), assigned: assigned)
                    return .handled
                }
                // Return and Enter. Not `.onSubmit`: it does not fire while the field is empty (↓ in the tree).
                .onKeyPress(keys: [.return, "\u{3}"]) { _ in
                    switch search.target(in: choices(), best: best()) {
                    case nil: break
                    case BookingCategorySearch.uncategorized: choose(nil)
                    case BookingCategorySearch.suggestion: choose(suggestion?.id)
                    case let id: choose(id)
                    }
                    return .handled
                }
                .padding(8)
            Divider()
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 2) {
                        ForEach(entries(rows), id: \.self) { id in
                            if id == BookingCategorySearch.uncategorized {
                                Button {
                                    choose(nil)
                                } label: {
                                    option(title: model.uncategorizedLabel, symbol: "questionmark.folder",
                                           color: Theme.warning, selected: assigned == id, highlighted: target == id)
                                }
                            } else if let row = rows.first(where: { $0.id == id }) {
                                categoryRow(row, selected: assigned == id, highlighted: target == id)
                            } else if let category = suggestion {
                                Button {
                                    choose(category.id)
                                } label: {
                                    option(title: String(localized: "Vorschlag übernehmen: \(category.name)"),
                                           symbol: "clock.arrow.circlepath", color: Theme.secondary, highlighted: target == id)
                                }
                                Divider()
                            }
                        }
                        if choices().isEmpty {
                            Text("Keine Treffer")
                                .appFont(.callout)
                                .foregroundStyle(Theme.secondary)
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 16)
                        }
                    }
                    .buttonStyle(.plain)
                    .padding(6)
                }
                // The tree's height also while searching: the popover keeps its size.
                .frame(height: min(360 * textScale, 12 + CGFloat(entryCount) * 26 * textScale))
                .onAppear {
                    DispatchQueue.main.async { searchFocused = true }
                    if let id = booking.categoryId { proxy.scrollTo(id, anchor: .center) }
                }
                .onChange(of: search.highlighted) { _, id in
                    if let id { proxy.scrollTo(id) }
                }
                .onChange(of: search.query) {
                    if search.isActive {
                        if let best = best() { proxy.scrollTo(best, anchor: .center) }
                    } else if let id = booking.categoryId {
                        proxy.scrollTo(id, anchor: .center)
                    }
                }
            }
        }
        .frame(width: 238 * textScale)
        // Here, not on the field: with keyboard navigation a row can have the focus.
        .onKeyPress(.escape) {
            if search.escape() { dismiss() } else { searchFocused = true }
            return .handled
        }
        // VoiceOver does not see the highlight: say its entry after a pause in the keys, unless names are hidden.
        .task(id: target) {
            try? await Task.sleep(for: .milliseconds(300))
            guard !Task.isCancelled, let target, !redaction.contains(.categoryNames) else { return }
            let path = target == BookingCategorySearch.uncategorized ? model.uncategorizedLabel
                : (rows.first { $0.id == target }?.category ?? suggestion)?.path
            if let path { AccessibilityNotification.Announcement(path).post() }
        }
    }

    @ViewBuilder
    private func categoryRow(_ row: Row, selected: Bool, highlighted: Bool) -> some View {
        let category = row.category
        // a hit stands without its branch: the path tells which one it is
        let content = option(title: search.isActive ? category.path : category.name, symbol: category.sfSymbol,
                             color: Color.readable(hex: category.colorHex),
                             selected: selected, highlighted: highlighted, depth: search.isActive ? 0 : row.depth)
        if row.isGroup {
            content.accessibilityAddTraits(.isHeader)
        } else {
            Button { choose(row.id) } label: { content }
        }
    }

    private func option(title: String, symbol: String, color: Color, selected: Bool = false,
                        highlighted: Bool = false, depth: Int = 0) -> some View {
        HStack(spacing: 7) {
            Image(systemName: symbol)
                .foregroundStyle(highlighted ? selection.primary : color)
                .frame(width: 16 * textScale)
                .accessibilityHidden(true)
            Text(title)
                .foregroundStyle(highlighted ? selection.primary : color)
                .sensitive(.categoryNames)
                .lineLimit(search.isActive ? 3 : 1)
                .multilineTextAlignment(.leading)
            Spacer(minLength: 4)
            if selected {
                Image(systemName: "checkmark")
                    .foregroundStyle(highlighted ? selection.primary : Theme.accent)
                    .accessibilityHidden(true)
            }
        }
        .appFont(.callout)
        .padding(.leading, 6 + CGFloat(depth) * 12 * textScale)
        .padding(.trailing, 8)
        .padding(.vertical, 4)
        .background {
            if highlighted { // the keyboard cursor
                RoundedRectangle(cornerRadius: 5).fill(selection.fill)
            } else if selected {
                RoundedRectangle(cornerRadius: 5).fill(Theme.accent.opacity(0.14))
            }
        }
        .contentShape(Rectangle())
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func choose(_ id: Int64?) {
        dismiss()
        model.setCategoryFromPicker(id, for: booking)
    }
}
#endif
