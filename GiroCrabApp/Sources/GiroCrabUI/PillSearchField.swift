import SwiftUI

/// Rounded search/entry field: magnifier, plain text field, clear button, capsule background.
/// `.textFieldStyle(.roundedBorder)` draws a square box on macOS; this keeps panes consistent.
/// `.onSubmit` / `.onKeyPress` / `.sensitive()` on the field reach the text field inside.
struct PillSearchField: View {
    let placeholder: LocalizedStringKey
    @Binding var text: String
    var focused: FocusState<Bool>.Binding?
    /// Coloured edge instead of the plain border (e.g. a warning while typing).
    var edge: Color?

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(Theme.tertiary)
                .accessibilityHidden(true)
            field
                .textFieldStyle(.plain)
                #if os(iOS)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                #endif
            if !text.isEmpty {
                Button {
                    text = ""
                } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(Theme.tertiary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Suche löschen")
            }
        }
        .appFont(.callout)
        .padding(.horizontal, 10)
        .padding(.vertical, 5)
        .background(Theme.systemSurface, in: Capsule())
        .overlay {
            Capsule().strokeBorder(edge ?? Theme.border, lineWidth: 1)
        }
        // keeps the edge clear of clipping in lists and scroll views
        .padding(1)
    }

    @ViewBuilder private var field: some View {
        if let focused {
            TextField(placeholder, text: $text).focused(focused)
        } else {
            TextField(placeholder, text: $text)
        }
    }
}
