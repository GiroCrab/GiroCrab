import SwiftUI
#if canImport(AppKit)
import AppKit
#endif

/// The middle of a sheet with 20 pt padding: as tall as its content, and scrolling only where the screen has no room
/// for all of it, so the buttons below stay visible.
struct FittingScrollView<Content: View>: View {
    @ViewBuilder let content: () -> Content
    @State private var contentHeight: CGFloat = 320

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) { content() }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 20) // the sheet's own: large axis labels reach into it
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { contentHeight = $0 }
        }
        .scrollBounceBehavior(.basedOnSize)
        .padding(.horizontal, -20)
        #if os(macOS)
        .frame(height: min(max(contentHeight, 44), cap))
        #else
        .frame(maxHeight: contentHeight)
        #endif
    }

    #if os(macOS)
    /// The screen less the menu bar, the window's title bar, and the title and buttons of the sheet.
    private var cap: CGFloat { max(300, (NSScreen.main?.visibleFrame.height ?? 800) - 210) }
    #endif
}

extension View {
    /// iPhone and iPad: the sheet is larger than its content, which starts at the top instead of the middle. On the Mac
    /// the sheet is as tall as its content.
    @ViewBuilder
    func atTopOfSheet() -> some View {
        #if os(macOS)
        self
        #else
        frame(maxHeight: .infinity, alignment: .top)
        #endif
    }

    /// iPhone and iPad: the text of a menu picker starts where the text around it does, without the inset the system adds.
    @ViewBuilder
    func menuPickerFlushLeft() -> some View {
        #if os(macOS)
        self
        #else
        padding(.leading, -12)
        #endif
    }
}
