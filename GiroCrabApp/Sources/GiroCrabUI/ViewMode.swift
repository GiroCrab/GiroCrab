#if os(macOS)
import SwiftUI

/// What a view starts with. Presets and screens ask for this, never for the view itself.
enum ViewTemplate { case simple, advanced }

/// The two saved views of the Mac app (docs/ANSICHTEN_UI.md). They differ only in what they show: selection,
/// filters, colours and everything that changes lists or sums belong to both.
enum ViewMode: String, CaseIterable, Identifiable {
    case simple, advanced

    static let shortcut = KeyboardShortcut("e", modifiers: [.command, .option])

    var id: String { rawValue }

    /// The only place with the name; sentences insert it.
    var title: String {
        switch self {
        case .simple: String(localized: "Einfach")
        case .advanced: String(localized: "Erweitert")
        }
    }

    var menuTitle: String { String(localized: "Ansicht „\(title)“") }

    var switchHelp: String {
        let other: ViewMode = self == .simple ? .advanced : .simple
        return String(localized: "Ansicht „\(title)“ ist aktiv. Klicken zeigt „\(other.title)“ (⌥⌘E).")
    }

    var template: ViewTemplate {
        switch self {
        case .simple: .simple
        case .advanced: .advanced
        }
    }
}

/// Keeps one set of values per view. The usual keys always hold the active view, so everything that reads them (also
/// an older app version) needs to know nothing of this; switching swaps their values against the other set.
struct ViewSets {
    static let activeKey = "view.active"
    static let setsKey = "view.sets"
    /// Set while the values are swapped: a switch cut off by a crash is finished at the next launch.
    static let pendingKey = "view.switchingTo"
    /// In a saved set: it knows which sections are folded. Sets from before (#4115) do not.
    static let sectionsKey = "view.sections"

    var defaults: UserDefaults = AppDefaults.store

    /// Whether GiroCrab never ran here. Every start leaves something in the app's settings (the inspector's level of
    /// detail, window frames), so whoever has any keeps „Erweitert“, also without a vault of their own.
    static func isNewInstallation(stored: [String: Any]?, hasVault: Bool) -> Bool { !hasVault && stored?.isEmpty ?? true }

    /// Without a stored choice the app looks as it always did.
    var active: ViewMode { defaults.string(forKey: Self.activeKey).flatMap(ViewMode.init) ?? .advanced }

    /// At launch, before anything reads the keys.
    func finishInterruptedSwitch() {
        if let pending = defaults.string(forKey: Self.pendingKey).flatMap(ViewMode.init) { load(pending) }
    }

    /// For a new installation and after „App zurücksetzen“. A stored choice stays.
    func startSimple() {
        if defaults.object(forKey: Self.activeKey) == nil { load(.simple) }
    }

    func switchTo(_ mode: ViewMode) {
        guard mode != active else { return }
        var sets = savedSets
        var values = Dictionary(uniqueKeysWithValues: ViewOption.all.compactMap { option in
            defaults.object(forKey: option.key).map { (option.key, $0) }
        })
        values[Self.sectionsKey] = true
        sets[active.rawValue] = values
        defaults.set(sets, forKey: Self.setsKey)
        load(mode)
    }

    private var savedSets: [String: Any] { defaults.dictionary(forKey: Self.setsKey) ?? [:] }

    private func load(_ mode: ViewMode) {
        defaults.set(mode.rawValue, forKey: Self.pendingKey)
        if let saved = savedSets[mode.rawValue] as? [String: Any] {
            // an older set leaves the sections as they are: both views shared them
            for option in ViewOption.all where option.pages != .none || saved[Self.sectionsKey] != nil {
                option.store(saved[option.key], in: defaults)
            }
        } else {
            ViewOption.restore(to: mode.template, in: defaults)
        }
        defaults.set(mode.rawValue, forKey: Self.activeKey)
        defaults.removeObject(forKey: Self.pendingKey)
    }
}

/// Both views with a checkmark; ⌥⌘E belongs to the one it leads to.
struct ViewModeMenuItems: View {
    let model: AppModel

    var body: some View {
        ForEach(ViewMode.allCases) { mode in
            Toggle(mode.menuTitle, isOn: Binding(get: { model.viewMode == mode }, set: { _ in model.chooseView(mode) }))
                .keyboardShortcut(model.viewMode == mode ? nil : ViewMode.shortcut)
        }
    }
}
#endif
