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

struct BackToolbarButton: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Button { model.goBack() } label: { Label("Zurück", systemImage: "chevron.backward") }
            .disabled(!model.canGoBack)
            // the iPhone's system back button is also called „Zurück“ (UI tests tell them apart by this)
            .accessibilityIdentifier("navigation.back")
            .toolbarHelp(String(localized: "Zurück zur vorherigen Ansicht"))
    }
}

struct ForwardToolbarButton: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Button { model.goForward() } label: { Label("Vor", systemImage: "chevron.forward") }
            .disabled(!model.canGoForward)
            .accessibilityIdentifier("navigation.forward")
            .toolbarHelp(String(localized: "Vor zur nächsten Ansicht"))
    }
}

/// On: the header in full; off: its one-line form. The same setting as Ansicht › Kopfbereich minimieren.
struct HeaderToolbarToggle: View {
    @Environment(AppModel.self) private var model
    @AppStorage(ViewLayout.compactHeaderKey) private var compactHeader = false

    var body: some View {
        // animated like the chevron in the header
        Toggle(isOn: Binding(get: { !compactHeader }, set: { shown in
            withAnimation(Motion.animation(.easeInOut(duration: 0.25))) { compactHeader = !shown }
        })) {
            Label("Kopfbereich", systemImage: "rectangle.topthird.inset.filled")
        }
        .disabled(!model.hasMinimizableHeader)
        .toolbarHelp(compactHeader ? String(localized: "Kopfbereich einblenden") : String(localized: "Kopfbereich minimieren"))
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

extension View {
    func toolbarHelp(_ title: String) -> some View {
        #if os(macOS)
        background(ToolbarHelpRegion(title: title))
        #else
        help(title)
        #endif
    }
}

#if os(macOS)
/// The AppKit tracking region is outside the disabled control and leaves its clicks and focus alone.
private struct ToolbarHelpRegion: NSViewRepresentable {
    let title: String

    final class Region: NSView {
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }

    func makeNSView(context: Context) -> NSView { Region() }

    func updateNSView(_ view: NSView, context: Context) {
        view.toolTip = title
    }
}
#endif
