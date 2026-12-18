import SwiftUI

/// Grouped look of the booking inspector (docs/INSPEKTOR_UI.md): every section is a rounded
/// group on the inspector's base surface, like the lists in System Settings. In the layout
/// editor (its own boxes) the sections stay flat.
private struct InspectorGroupedKey: EnvironmentKey {
    static let defaultValue = true
}

extension EnvironmentValues {
    /// false: sections draw without their own group surface (layout editor).
    var inspectorGrouped: Bool {
        get { self[InspectorGroupedKey.self] }
        set { self[InspectorGroupedKey.self] = newValue }
    }
}

extension ViewLayout {
    /// Gap between the groups and their distance to the inspector edge.
    static let inspectorGroupGap: CGFloat = 12
    #if os(macOS)
    static let inspectorGroupInset: CGFloat = 12
    #else
    static let inspectorGroupInset: CGFloat = 8   // plus the 4 pt of the scroll content
    #endif
}

private struct InspectorGroupBackground: ViewModifier {
    @Environment(\.inspectorGrouped) private var grouped

    func body(content: Content) -> some View {
        if grouped {
            content
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
                .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(InspectorGroupSurface.fill))
                .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .strokeBorder(Theme.systemSeparator.opacity(0.7), lineWidth: 0.5))
                .padding(.horizontal, ViewLayout.inspectorGroupInset)
                .padding(.vertical, ViewLayout.inspectorGroupGap / 2)
        } else {
            content.flatSection()
        }
    }
}

/// Surfaces of the groups: the Mac's control background on a slightly darker pane, the
/// iOS grouped-list colours on the sheet.
enum InspectorGroupSurface {
    #if os(macOS)
    static let fill = Theme.systemSurface
    #else
    static let fill = Color(uiColor: .secondarySystemGroupedBackground)
    #endif
}

extension View {
    /// One inspector section as a group (macOS) or a flat section (iOS, layout editor).
    func inspectorGroup() -> some View { modifier(InspectorGroupBackground()) }

    /// The group only when `on`; otherwise the content as it is.
    @ViewBuilder func inspectorGroup(if on: Bool) -> some View {
        if on { inspectorGroup() } else { self }
    }
}

/// Label on the left, value on the right; a long value wraps below the label (`stacked`).
/// Rows of one group are separated by `InspectorRowDivider`.
struct InspectorValueRow<Value: View>: View {
    let label: LocalizedStringKey
    var stacked = false
    @ViewBuilder let value: Value

    init(_ label: LocalizedStringKey, stacked: Bool = false, @ViewBuilder value: () -> Value) {
        self.label = label
        self.stacked = stacked
        self.value = value()
    }

    var body: some View {
        Group {
            if stacked {
                VStack(alignment: .leading, spacing: 2) {
                    Text(label).foregroundStyle(Theme.secondary)
                    value.foregroundStyle(Theme.text)
                }
            } else {
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Text(label).foregroundStyle(Theme.secondary).layoutPriority(1)
                    Spacer(minLength: 0)
                    value.foregroundStyle(Theme.text).multilineTextAlignment(.trailing)
                }
            }
        }
        .appFont(.callout)
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, 5)
        .accessibilityElement(children: .combine)
    }
}

/// Hairline between two rows of a group.
struct InspectorRowDivider: View {
    var body: some View { Divider().opacity(0.6) }
}
