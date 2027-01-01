#if os(iOS)
import SwiftUI

/// App-wide entries of the ⋯ menu (iPhone, iPad): Privatmodus, Ansicht anpassen, Einstellungen, Tresor sperren, Demo/Tresor.
/// Design page: `docs/APP_MENU_UI.md`. One source for the booking list's menu (`MainToolbar`) and `AppMenuToolbar`, so the entries are the same
/// in every main view and in the sidebar (#2094).
struct AppMenuItems: View {
    @Environment(AppModel.self) private var model
    @AppStorage(PrivacyMode.enabledKey) private var privacyMode = false

    var body: some View {
        Toggle(isOn: $privacyMode) { Label("Privatmodus", systemImage: "eye.slash") }
        Button { model.openViewCustomize() } label: { Label("Ansicht anpassen …", systemImage: "slider.horizontal.3") }
        Button { model.showSettings = true } label: { Label("Einstellungen", systemImage: "gearshape") }
        if model.hasOwnVault {
            Button { model.lock(freeingSpace: true) } label: { Label("Tresor sperren", systemImage: "lock") }
        }
        if model.demoActive && (model.hasOwnVault || AppModel.vaultMayHoldRealData) {
            Button { model.showOwnVault() } label: { Label(AppModel.vaultMayHoldRealData ? "Zurück zum eigenen Tresor" : "Eigenes Konto anlegen", systemImage: "lock.open") }
        } else if !model.demoActive {
            Button { model.showDemo() } label: { Label("Demo-Daten-Vorschau starten", systemImage: "theatermasks") }
        }
    }
}

/// ⋯ „Mehr“ with only the app-wide entries, for the views whose toolbar has no booking actions
/// (sidebar, Vermögen, Belege, Geplant, …). The booking list and the asset account keep `MainToolbar`.
struct AppMenuToolbar: ViewModifier {
    var inSidebar = false

    func body(content: Content) -> some View {
        content.toolbar {
            ToolbarItem(placement: .primaryAction) {
                Menu {
                    if inSidebar { HiddenPagesMenu() }
                    AppMenuItems()
                } label: { Label("Mehr", systemImage: "ellipsis") }
            }
        }
    }
}

/// `AppMenuToolbar` for every column except the booking list (which has `MainToolbar`).
struct ColumnAppMenu: ViewModifier {
    let column: MainColumn

    func body(content: Content) -> some View {
        if column == .bookings { content } else { content.modifier(AppMenuToolbar()) }
    }
}

/// iPad menu bar and keyboard: „Einstellungen …“ (⌘,), Privatmodus and „Tresor sperren“ as on the Mac.
struct AppMenuCommands: Commands {
    let model: AppModel
    @AppStorage(PrivacyMode.enabledKey) private var privacyMode = false

    var body: some Commands {
        CommandGroup(after: .sidebar) { NavigationMenuItems(model: model) }
        CommandGroup(replacing: .appSettings) {
            Button("Einstellungen …") { model.showSettings = true }
                .keyboardShortcut(",", modifiers: .command)
            Toggle("Privatmodus", isOn: $privacyMode)
                .keyboardShortcut("h", modifiers: [.command, .shift])
            Button("Tresor sperren") { model.lock(freeingSpace: true) }
                .keyboardShortcut("l", modifiers: [.command, .control])
                .disabled(!model.hasOwnVault)
        }
    }
}

extension View {
    @ViewBuilder
    func mobileToolbarSearch(text: Binding<String>, prompt: LocalizedStringKey) -> some View {
        if #available(iOS 26, *) {
            self
                .searchable(text: text, placement: .toolbar, prompt: prompt)
                .searchToolbarBehavior(.minimize)
                .toolbar { DefaultToolbarItem(kind: .search, placement: .topBarTrailing) }
        } else {
            searchable(text: text, placement: .navigationBarDrawer(displayMode: .always), prompt: prompt)
        }
    }
}
#endif
