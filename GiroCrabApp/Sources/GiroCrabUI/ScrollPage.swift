import SwiftUI

/// The vertical scroll view of a whole page. Blocks inside it choose between two layouts by `GeometryProxy.steadyPageWidth`.
enum ScrollPage {
    static let space = "scroll-page"

    /// What a scroll bar takes from the width: 0 on iOS and with overlaid scroll bars. A view that reads it in its body
    /// follows a change of the system setting.
    @MainActor static var barWidth: CGFloat {
        #if os(macOS)
        ScrollBarSetting.shared.width
        #else
        0
        #endif
    }
}

extension GeometryProxy {
    /// Width of a block that fills its `ScrollPage` between equal side margins, always with room for the scroll bar,
    /// shown or not. If the choice between a taller and a lower layout followed the block's own width, the bar could
    /// come and go with it, and the window would lay itself out forever.
    /// Without a `ScrollPage` around it or a bar that takes up width: the block's own width.
    func steadyPageWidth(barWidth: CGFloat) -> CGFloat {
        guard barWidth > 0, let page = bounds(of: .named(ScrollPage.space))?.width else { return size.width }
        let block = frame(in: .named(ScrollPage.space))
        // the margin on the side without the bar
        let margin = min(block.minX, page - block.maxX)
        return page - 2 * margin - barWidth
    }
}

#if os(macOS)
@MainActor @Observable
private final class ScrollBarSetting {
    static let shared = ScrollBarSetting()
    private var changes = 0

    var width: CGFloat {
        _ = changes
        return BookingStreamView.scrollerWidth
    }

    private init() {
        NotificationCenter.default.addObserver(forName: NSScroller.preferredScrollerStyleDidChangeNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.changes += 1 }
        }
    }
}
#endif
