import SwiftUI
#if os(macOS)
import AppKit
#endif

/// ‹ › and the header switch at the leading edge of the toolbar (macOS and iPad; iPhone keeps the system
/// back button). Design page: `docs/SYMBOLLEISTE_UI.md`.
struct NavigationToolbar: ToolbarContent {
    var body: some ToolbarContent {
        ToolbarItemGroup(placement: Self.placement) {
            BackToolbarButton()
            ForwardToolbarButton()
        }
        #if os(macOS)
        // its own capsule next to the arrows (Liquid Glass)
        if #available(macOS 26, *) { ToolbarSpacer(.fixed, placement: Self.placement) }
        #endif
        ToolbarItem(placement: Self.placement) { HeaderToolbarToggle() }
    }

    private static var placement: ToolbarItemPlacement {
        #if os(macOS)
        .navigation
        #else
        .topBarLeading
        #endif
    }
}

private struct BackToolbarButton: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Button { model.goBack() } label: { Label("Zurück", systemImage: "chevron.backward") }
            .help("Zurück zur vorherigen Ansicht")
            .disabled(!model.canGoBack)
    }
}

private struct ForwardToolbarButton: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Button { model.goForward() } label: { Label("Vor", systemImage: "chevron.forward") }
            .help("Vor zur nächsten Ansicht")
            .disabled(!model.canGoForward)
    }
}

/// On: the header in full; off: its one-line form. The same setting as Ansicht › Kopfbereich minimieren.
private struct HeaderToolbarToggle: View {
    @Environment(AppModel.self) private var model
    @AppStorage(ViewLayout.compactHeaderKey) private var compactHeader = false

    var body: some View {
        // animated like the chevron in the header
        Toggle(isOn: Binding(get: { !compactHeader }, set: { shown in
            withAnimation(Motion.animation(.easeInOut(duration: 0.25))) { compactHeader = !shown }
        })) {
            Label("Kopfbereich", systemImage: "rectangle.topthird.inset.filled")
        }
        .help(compactHeader ? String(localized: "Kopfbereich einblenden") : String(localized: "Kopfbereich minimieren"))
        .disabled(!model.hasMinimizableHeader)
    }
}

/// „Zurück“ (⌘[) and „Vor“ (⌘]) of the menu bar (Ansicht).
struct NavigationMenuItems: View {
    let model: AppModel

    var body: some View {
        Button("Zurück") { perform { model.goBack() } }
            .keyboardShortcut("[", modifiers: .command)
            .disabled(!model.canGoBack)
        Button("Vor") { perform { model.goForward() } }
            .keyboardShortcut("]", modifiers: .command)
            .disabled(!model.canGoForward)
    }

    private func perform(_ step: () -> Void) {
        #if os(macOS)
        // not while a sheet is open: the view under it must not change
        if NSApp.mainWindow?.attachedSheet != nil { return }
        #endif
        step()
    }
}
