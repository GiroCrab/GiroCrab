#if os(macOS)
import AppKit
import SwiftUI

/// When the detail column's width is held back: while a divider of the window's split view is
/// dragged with the mouse (not while the window itself is resized, not for toggles). The column
/// keeps the width it had when the drag began and takes the new one on release: laying out the
/// booking list and the charts at every mouse step took ~200 ms (GitHub #2914).
struct SplitDragGate: Equatable {
    private(set) var frozenWidth: CGFloat?

    /// A resize step of the split view. `liveWidth` is the column's width before it.
    mutating func resizeStep(liveWidth: CGFloat, mouseDown: Bool, windowResizing: Bool) {
        guard mouseDown, !windowResizing else { frozenWidth = nil; return }
        if frozenWidth == nil, liveWidth > 0 { frozenWidth = liveWidth }
    }

    /// Timer tick during the drag: the release of the mouse ends the freeze.
    mutating func poll(mouseDown: Bool) {
        if !mouseDown { frozenWidth = nil }
    }
}

@MainActor @Observable
private final class SplitDragState {
    var gate = SplitDragGate()
    @ObservationIgnored var liveWidth: CGFloat = 0
}

extension View {
    /// Draws the content at a fixed width while a split view divider is dragged (see `SplitDragGate`).
    /// The content sits in an overlay, so the frozen width does not push back on the split view.
    func freezesWidthWhileDraggingDivider() -> some View {
        modifier(SplitDragFreeze())
    }
}

private struct SplitDragFreeze: ViewModifier {
    @State private var state = SplitDragState()

    func body(content: Content) -> some View {
        Color.clear
            .overlay(alignment: .leading) { content.frame(width: state.gate.frozenWidth) }
            .clipped()
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width in
                if state.gate.frozenWidth == nil { state.liveWidth = width }
            }
            .background(SplitDragWatcher(state: state))
    }
}

private struct SplitDragWatcher: NSViewRepresentable {
    let state: SplitDragState

    func makeNSView(context: Context) -> WatcherView { WatcherView(state: state) }
    func updateNSView(_ view: WatcherView, context: Context) {}

    final class WatcherView: NSView {
        private let state: SplitDragState
        private var token: NSObjectProtocol?
        private var timer: Timer?

        init(state: SplitDragState) {
            self.state = state
            super.init(frame: .zero)
        }

        @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let token { NotificationCenter.default.removeObserver(token) }
            token = nil
            guard let window else { return }
            token = NotificationCenter.default.addObserver(forName: NSSplitView.willResizeSubviewsNotification, object: nil, queue: .main) { [weak self, weak window] note in
                guard let self, let window, (note.object as? NSSplitView)?.window === window else { return }
                MainActor.assumeIsolated { self.resizeStep(in: window) }
            }
        }

        @MainActor private func resizeStep(in window: NSWindow) {
            state.gate.resizeStep(liveWidth: state.liveWidth, mouseDown: NSEvent.pressedMouseButtons & 1 != 0,
                                  windowResizing: window.inLiveResize)
            guard state.gate.frozenWidth != nil, timer == nil else { return }
            // the divider drag runs in AppKit's tracking loop: a timer in the common modes still fires
            let t = Timer(timeInterval: 0.05, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated {
                    guard let self else { return }
                    self.state.gate.poll(mouseDown: NSEvent.pressedMouseButtons & 1 != 0)
                    if self.state.gate.frozenWidth == nil { self.timer?.invalidate(); self.timer = nil }
                }
            }
            RunLoop.main.add(t, forMode: .common)
            timer = t
        }

        deinit {
            if let token { NotificationCenter.default.removeObserver(token) }
            timer?.invalidate()
        }
    }
}
#endif
