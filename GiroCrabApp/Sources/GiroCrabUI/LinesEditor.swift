import SwiftUI
#if os(macOS)
import AppKit
#endif

/// Left-aligned field of a fixed number of lines where Return adds a line. A `TextEditor`, because a
/// vertical `TextField` with the rounded bezel stays one line high on macOS. Longer text scrolls.
struct LinesEditor: View {
    let label: LocalizedStringKey
    var prompt: LocalizedStringKey? = nil
    /// Visible height.
    let lines: Int
    /// The value. With `typed` it stays one line: what the rest of the app and the bank see.
    @Binding var text: String
    /// What was typed, with its line breaks; the sheet keeps it across its steps.
    var typed: Binding<String>? = nil
    /// Most lines the value takes (`nil` = no limit).
    var maxLines: Int? = nil
    var maxLength: Int? = nil
    /// Returns true if it used Return itself (a highlighted suggestion).
    var takeReturn: (() -> Bool)? = nil
    @Environment(\.textScale) private var textScale

    #if os(macOS)
    private var height: CGFloat { CGFloat(17 * lines + 12) }
    private let promptInsets = EdgeInsets(top: 6, leading: 6, bottom: 0, trailing: 0)
    #else
    private var height: CGFloat { CGFloat(22 * lines + 16) }
    private let promptInsets = EdgeInsets(top: 8, leading: 5, bottom: 0, trailing: 0)
    #endif

    static func oneLine(_ text: String) -> String {
        text.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline).joined(separator: " ")
    }

    /// `value` with no more than `maxLines` lines: further breaks become spaces, keeping empty
    /// lines (as on Android, `editPurpose`).
    static func folded(_ value: String, maxLines: Int?) -> String {
        guard let maxLines, maxLines > 0 else { return value }
        let parts = value.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline)
        guard parts.count > maxLines else { return value }
        let rest = parts.dropFirst(maxLines - 1).map(String.init).joined(separator: " ")
        return (parts.prefix(maxLines - 1).map(String.init) + [rest]).joined(separator: "\n")
    }

    /// The text to take for an edit: lines are folded, and an edit that would grow the text past
    /// `maxLength` is refused, keeping `current`. Shortening an imported over-long value is allowed
    /// step by step, as in `editPurpose` on Android.
    static func edited(current: String, typed: String, maxLines: Int?, maxLength: Int?) -> String {
        let value = folded(typed, maxLines: maxLines)
        if let maxLength, value.count > maxLength, value.count >= current.count { return current }
        return value
    }

    private var isFull: Bool {
        guard let maxLines else { return false }
        return shown.wrappedValue.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline).count >= maxLines
    }

    private var shown: Binding<String> {
        guard let typed else { return $text }
        return Binding(
            // a value set from elsewhere (picked, pasted, filled in) replaces what was typed
            get: { Self.oneLine(typed.wrappedValue) == text ? typed.wrappedValue : text },
            set: { new in
                let current = Self.oneLine(typed.wrappedValue) == text ? typed.wrappedValue : text
                let value = Self.edited(current: current, typed: new, maxLines: maxLines, maxLength: maxLength)
                typed.wrappedValue = value
                text = Self.oneLine(value)
            })
    }

    var body: some View {
        TextEditor(text: shown)
            .appFont(.body)
            .multilineTextAlignment(.leading) // the form would align it to the right
            .scrollContentBackground(.hidden)
            .accessibilityLabel(label)
            .onKeyPress(.return) { takeReturn?() == true || isFull ? .handled : .ignored }
            // pasted text and the on-screen keyboard: corrected after the editor has taken it
            .onChange(of: shown.wrappedValue) { _, new in
                let value = Self.folded(new, maxLines: maxLines)
                if value != new { shown.wrappedValue = value }
            }
            #if os(macOS)
            // Tab and Shift-Tab move on as in a text field
            .onKeyPress(keys: [.tab, KeyEquivalent("\u{19}")]) { press in
                if press.modifiers.contains(.shift) {
                    NSApp.keyWindow?.selectPreviousKeyView(nil)
                } else {
                    NSApp.keyWindow?.selectNextKeyView(nil)
                }
                return .handled
            }
            .padding(.vertical, 6)
            .padding(.horizontal, 1)
            #endif
            .frame(height: height * textScale)
            .overlay(alignment: .topLeading) {
                if let prompt, shown.wrappedValue.isEmpty {
                    Text(prompt).appFont(.body).foregroundStyle(Theme.tertiary)
                        .padding(promptInsets)
                        .allowsHitTesting(false)
                }
            }
            #if os(macOS)
            .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Color(nsColor: .separatorColor)))
            #endif
    }
}
