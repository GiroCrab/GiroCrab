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
#endif
