#if os(macOS)
import SwiftUI

/// The switch between the two views, in the title bar beside the window buttons: one click, no menu. It names the
/// active view. Rules: docs/ANSICHTEN_UI.md.
struct ViewModeSwitch: View {
    let model: AppModel

    var body: some View {
        HStack(spacing: 4) {
            Toggle(ViewMode.advanced.menuTitle, isOn: Binding(get: { model.viewMode == .advanced }, set: { choose($0) }))
                .toggleStyle(.switch)
                .labelsHidden()
                .controlSize(.mini)
            // as wide as the wider name, so that nothing moves with the view
            ZStack(alignment: .leading) {
                ForEach(ViewMode.allCases) { mode in
                    Text(mode.title).opacity(mode == model.viewMode ? 1 : 0)
                }
            }
            .appFont(.subheadline)
            .foregroundStyle(Theme.text)
            .lineLimit(1)
            .onTapGesture { choose(model.viewMode == .simple) }
            .accessibilityHidden(true) // the switch says it
        }
        .fixedSize()
        .toolbarHelp(model.viewMode.switchHelp)
        .disabled(!model.isUnlocked)
    }

    private func choose(_ advanced: Bool) { model.chooseView(advanced ? .advanced : .simple) }
}
#endif
