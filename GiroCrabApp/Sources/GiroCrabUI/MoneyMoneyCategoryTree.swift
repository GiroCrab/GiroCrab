import Foundation
import GiroCrabCore

/// The categories of a MoneyMoney database as the import will create them (#2260):
/// each category's target path after the user's edits, the tree by group, the
/// conflicts the import would refuse (#1992) and the `category_edits` for the core.
/// No view state: `MoneyMoneyCategoryTreeEditor` shows and edits it.
struct MoneyMoneyCategoryTree: Equatable {
    /// One category with its target path.
    struct Entry: Identifiable, Equatable {
        let category: MoneyMoneyDbCategory
        /// Group path, outermost first; empty = top level.
        var group: [String]
        var name: String
        var id: Int64 { category.sourceId }
        var path: [String] { group + [name] }
    }

    /// One group of the tree (the top level first) with its categories in database order.
    struct Section: Identifiable, Equatable {
        /// Empty = "Oberste Ebene".
        let group: [String]
        let entries: [Entry]
        var id: String { MoneyMoneyCategoryTree.title(group) }
    }

    private(set) var entries: [Entry]
    /// The database's category groups, including empty ones.
    let groupPaths: [[String]]
    /// Ambiguous paths the preview reported that no category of the database explains
    /// (same name in the vault, transfer category): a category on such a path stays a
    /// conflict until it moves. Those no category has block the import on their own.
    private(set) var externalPaths: [String] = []

    /// `ambiguousPaths`: the preview's (and the chosen accounts') ambiguous paths.
    init(categories: [MoneyMoneyDbCategory], groupPaths: [[String]], ambiguousPaths: [String]) {
        entries = categories.map { Entry(category: $0, group: Array($0.path.dropLast()), name: $0.path.last ?? "") }
        self.groupPaths = groupPaths
        externalPaths = Self.external(ambiguousPaths, categories: entries, groups: groupPaths)
    }

    /// The same edits against other ambiguous paths (another choice of accounts, #2133).
    func with(ambiguousPaths: [String]) -> Self {
        var tree = self
        tree.externalPaths = Self.external(ambiguousPaths, categories: entries, groups: groupPaths)
        return tree
    }

    /// Those of `ambiguousPaths` the database's own tree (before any edit) does not explain.
    private static func external(_ ambiguousPaths: [String], categories: [Entry], groups: [[String]]) -> [String] {
        let own = conflictKeys(paths: categories.map(\.category.path), groups: groups)
        return ambiguousPaths.filter { !own.contains(key(split($0))) }
    }

    /// The same tree for a preview read again: edits of categories still there stay.
    /// Only edited entries carry over: an untouched one takes the fresh path, so a
    /// path changed in the database never turns into an edit.
    func refreshed(categories: [MoneyMoneyDbCategory], groupPaths: [[String]], ambiguousPaths: [String]) -> Self {
        var tree = Self(categories: categories, groupPaths: groupPaths, ambiguousPaths: ambiguousPaths)
        for old in entries where old.path != old.category.path {
            if let i = tree.entries.firstIndex(where: { $0.id == old.id }) {
                tree.entries[i].group = old.group
                tree.entries[i].name = old.name
            }
        }
        return tree
    }

    // MARK: - Editing

    func entry(_ id: Int64) -> Entry? { entries.first { $0.id == id } }

    mutating func setGroup(_ group: [String], for id: Int64) {
        guard let i = entries.firstIndex(where: { $0.id == id }) else { return }
        entries[i].group = group
    }

    mutating func setName(_ name: String, for id: Int64) {
        guard let i = entries.firstIndex(where: { $0.id == id }) else { return }
        entries[i].name = name
    }

    /// Solves every conflict with a new name: the first of equal categories keeps its name, the
    /// others (and one on the path of a group or an ambiguous path of the vault) get "Name (2)",
    /// "Name (3)" … free in their group. Edits made before stay; the user can still change the names.
    mutating func applySuggestions() {
        let external = Set(externalPaths.map { Self.key(Self.split($0)) })
        func clashesWithExternal(_ key: [String]) -> Bool {
            (1...max(key.count, 1)).contains { external.contains(Array(key.prefix($0))) }
        }
        func groupKeys() -> Set<[String]> {
            var keys = Set(groupPaths.map { Self.key(Self.trimmed($0)) })
            for e in entries {
                let p = Self.trimmed(e.path)
                for n in 1..<max(p.count, 1) { keys.insert(Self.key(Array(p.prefix(n)))) }
            }
            return keys
        }
        for i in entries.indices {
            let path = Self.trimmed(entries[i].path)
            let k = Self.key(path)
            let duplicate = entries[..<i].contains { Self.key(Self.trimmed($0.path)) == k }
            guard path.contains("") || duplicate || groupKeys().contains(k) || clashesWithExternal(k) else { continue }
            let base = entries[i].name.trimmingCharacters(in: .whitespacesAndNewlines)
            let name = base.isEmpty ? String(localized: "Kategorie") : base
            let others = Set(entries.indices.filter { $0 != i }.map { Self.key(Self.trimmed(entries[$0].path)) })
            let groups = groupKeys()
            var n = 2
            while true {
                let candidate = Self.trimmed(entries[i].group) + ["\(name) (\(n))"]
                let ck = Self.key(candidate)
                if !others.contains(ck) && !groups.contains(ck) && !clashesWithExternal(ck) {
                    entries[i].name = "\(name) (\(n))"
                    break
                }
                n += 1
            }
        }
    }

    // MARK: - Reading

    /// Groups a category can go into: the database's groups and those of the current
    /// target paths (with their parents), in database order, then new ones.
    var groupChoices: [[String]] {
        var seen = Set<[String]>(), out: [[String]] = []
        let all = groupPaths + entries.flatMap { e in (1...max(e.group.count, 1)).map { Array(e.group.prefix($0)) } }
        for g in all.map(Self.trimmed) where !g.isEmpty && !g.contains("") && seen.insert(Self.key(g)).inserted {
            out.append(g)
        }
        return out
    }

    /// Categories whose target path the import would refuse: an empty name, the same path
    /// as another category or a group (ignoring case), or a path the preview found
    /// ambiguous outside the database's tree.
    var conflicts: Set<Int64> {
        let paths = entries.map { Self.trimmed($0.path) }
        let keys = Self.conflictKeys(paths: paths, groups: groupPaths)
        let external = Set(externalPaths.map { Self.key(Self.split($0)) })
        var out = Set<Int64>()
        for (e, path) in zip(entries, paths) {
            let key = Self.key(path)
            let prefixes = (1...path.count).map { Array(key.prefix($0)) }
            if path.contains("") || keys.contains(key) || prefixes.contains(where: external.contains) {
                out.insert(e.id)
            }
        }
        return out
    }

    /// Ambiguous paths of the preview no category of the database was on before any
    /// edit: the editor cannot solve them (the import's old notice names them). A path
    /// a category of the database was on is a conflict of that category (`conflicts`)
    /// and is solved once it moves away.
    var unsolvablePaths: [String] {
        externalPaths.filter { path in
            let key = Self.key(Self.split(path))
            return !entries.contains { Self.key(Self.trimmed($0.category.path)).starts(with: key) }
        }
    }

    /// The import can go on with categories: no conflict left.
    var isResolved: Bool { conflicts.isEmpty && unsolvablePaths.isEmpty }

    /// The tree by target group, the top level first, then in database order.
    /// `keeping`: entries shown even without a conflict (the one being edited).
    func sections(onlyConflicts: Bool = false, keeping: Set<Int64> = []) -> [Section] {
        let conflicts = onlyConflicts ? self.conflicts : []
        var order: [[String]] = [[]], byGroup: [[String]: [Entry]] = [:]
        for e in entries where !onlyConflicts || conflicts.contains(e.id) || keeping.contains(e.id) {
            let g = Self.trimmed(e.group)
            let k = Self.key(g)
            if byGroup[k] == nil, !order.contains(k) { order.append(k) }
            byGroup[k, default: []].append(e)
        }
        return order.compactMap { k in
            guard let list = byGroup[k], let first = list.first else { return nil }
            return Section(group: Self.trimmed(first.group), entries: list)
        }
    }

    /// The new paths for `MoneyMoneyDbImportOptions.categoryEdits`: only changed categories.
    var categoryEdits: [MoneyMoneyDbCategoryEdit] {
        entries.compactMap { e in
            let path = Self.trimmed(e.path)
            return path == e.category.path ? nil : MoneyMoneyDbCategoryEdit(sourceId: e.id, path: path)
        }
    }

    // MARK: - Paths

    /// "Haushalt › Lebensmittel" (the core's notation).
    static func title(_ path: [String]) -> String { path.joined(separator: " › ") }

    /// A typed group path: "Objekt A › Strom" → ["Objekt A", "Strom"].
    static func split(_ text: String) -> [String] {
        text.split(separator: "›", omittingEmptySubsequences: false).map { $0.trimmingCharacters(in: .whitespaces) }
    }

    static func trimmed(_ path: [String]) -> [String] {
        path.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
    }

    /// Names compare ignoring case, as in the import.
    private static func key(_ path: [String]) -> [String] { path.map { $0.lowercased() } }

    /// Paths (lower-cased) named by more than one category, or by a category and a group.
    private static func conflictKeys(paths: [[String]], groups: [[String]]) -> Set<[String]> {
        var count: [[String]: Int] = [:]
        for p in paths { count[key(trimmed(p)), default: 0] += 1 }
        // a group: one of the database, or the parents of a category's path
        var groupKeys = Set(groups.map { key(trimmed($0)) })
        for p in paths where p.count > 1 {
            for n in 1..<p.count { groupKeys.insert(key(trimmed(Array(p.prefix(n))))) }
        }
        return Set(count.filter { $0.value > 1 || groupKeys.contains($0.key) }.keys)
    }
}
