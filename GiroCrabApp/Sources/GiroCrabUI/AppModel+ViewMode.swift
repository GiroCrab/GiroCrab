#if os(macOS)
import SwiftUI

extension AppModel {
    /// A new installation starts in „Einfach“. Demo starts by launch option do not, so that pictures are reproducible.
    func startSimpleIfNew() {
        let stored = Bundle.main.bundleIdentifier.flatMap(AppDefaults.store.persistentDomain(forName:))
        let isNew = !VaultKeyManager.isThrowAwayRun && !options.demoSeed && !Self.runningUnitTests
            && ViewSets.isNewInstallation(stored: stored, hasVault: Self.vaultMayHoldRealData)
        if isNew || options.demoNewUser { ViewSets().startSimple() }
    }

    /// At launch, before anything reads the values, and after „App zurücksetzen“.
    func prepareViewSets() {
        ViewSets().finishInterruptedSwitch()
        if let mode = options.demoViewMode { ViewSets().switchTo(mode) }
        reloadViewSet()
    }

    /// Shows the other saved view. Selection, filters and data stay as they are.
    func switchView(to mode: ViewMode) {
        guard mode != viewMode else { return }
        // everything at once, nothing slides
        withTransaction(Transaction(animation: nil)) {
            ViewSets().switchTo(mode)
            reloadViewSet()
        }
    }

    /// The user's own switch, from the menu or „Ansicht anpassen“. Not while a sheet is open: the page under it must
    /// not change.
    func chooseView(_ mode: ViewMode) {
        if NSApp?.windows.contains(where: { $0.attachedSheet != nil }) == true { return }
        switchView(to: mode)
    }

    /// „Auf Standard zurücksetzen …“: one tab of „Ansicht anpassen“ or (nil) all of the active view. The other view,
    /// selection and filters stay.
    func restoreViewStandard(_ tab: ViewTab? = nil) {
        withTransaction(Transaction(animation: nil)) {
            ViewOption.restore(tab, to: viewMode.template)
            reloadViewSet()
        }
    }

    /// „Einfach“: a compact list does not unfold the selected booking beside the inspector, which shows the same.
    func inspectorReplacesRowDetails(shown: Bool) -> Bool {
        viewMode.template == .simple && shown && showsBookingInspector
    }

    /// The values of the active view that live in memory; the others are read through `@AppStorage`.
    /// Assigned only when they differ: each assignment writes, and a default must not become a stored choice.
    private func reloadViewSet() {
        let active = ViewSets().active
        if active != viewMode { viewMode = active }
        let hidden = SidebarPart.loadHidden(), accounts = AccountSidebarMode.loadChoice()
        if hidden != hiddenSidebarParts { hiddenSidebarParts = hidden }
        let collapsed = AppDefaults.store.bool(forKey: SidebarPart.categoriesCollapsedKey)
        if collapsed != categoriesCollapsed { categoriesCollapsed = collapsed }
        let tagsFolded = Self.loadTagsCollapsed()
        if tagsFolded != tagsCollapsed { tagsCollapsed = tagsFolded }
        if accounts != accountViewChoice { accountViewChoice = accounts }
        ToolbarLayoutStore.shared.reload()
        BookingHeaderLayoutStore.shared.reload()
    }
}
#endif
