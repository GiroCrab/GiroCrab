import SwiftUI

extension View {
    /// Puts the keyboard focus into this text field when it appears; macOS then selects its text.
    /// For a field macOS does not pick by itself: in a popover, or one that replaces part of an open window.
    /// Not on iOS, where the keyboard would come up over the rest of the form.
    func focusedOnAppear(_ enabled: Bool = true) -> some View {
        #if os(macOS)
        modifier(FocusOnAppear(enabled: enabled))
        #else
        self
        #endif
    }

    /// On the view with the `.alert`: its text field gets the keyboard focus. With keyboard navigation switched
    /// on (System Settings › Keyboard) macOS gives it to „Abbrechen“, and `@FocusState` has no effect in an alert.
    func focusesAlertField(isPresented: Bool) -> some View {
        #if os(macOS)
        modifier(AlertFieldFocus(isPresented: isPresented))
        #else
        self
        #endif
    }
}

#if os(macOS)
private struct FocusOnAppear: ViewModifier {
    let enabled: Bool
    @FocusState private var focused: Bool

    func body(content: Content) -> some View {
        content.focused($focused).onAppear {
            guard enabled else { return }
            // one turn later: the field is not in its window yet
            DispatchQueue.main.async { focused = true }
        }
    }
}

private struct AlertFieldFocus: ViewModifier {
    let isPresented: Bool
    /// Once per alert: coming back from another app leaves the focus where it was.
    @State private var done = false
    /// Tells which window this view is in.
    @State private var anchor = NSView()

    func body(content: Content) -> some View {
        content
            .background(AlertAnchor(view: anchor))
            .onChange(of: isPresented) { done = false }
            .onReceive(NotificationCenter.default.publisher(for: NSWindow.didBecomeKeyNotification)) { note in
                // Only the alert over this view's window: another sheet can be up while the alert still waits for it.
                guard isPresented, !done, let window = note.object as? NSWindow, window.delegate is NSAlert,
                      let parent = window.sheetParent, parent === anchor.window,
                      let field = window.contentView?.firstEditableTextField else { return }
                done = true
                // one turn later: „Umbenennen“ fills in the old name while the alert comes up, and a field that
                // had the focus by then would lose its selection
                DispatchQueue.main.async { window.makeFirstResponder(field) }
            }
    }
}

private struct AlertAnchor: NSViewRepresentable {
    let view: NSView
    func makeNSView(context: Context) -> NSView { view }
    func updateNSView(_ nsView: NSView, context: Context) {}
}

private extension NSView {
    var firstEditableTextField: NSTextField? {
        if let field = self as? NSTextField, field.isEditable { return field }
        return subviews.lazy.compactMap(\.firstEditableTextField).first
    }
}
#endif
