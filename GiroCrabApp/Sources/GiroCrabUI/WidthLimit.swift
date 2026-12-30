import SwiftUI

/// Lays out one view (more are ignored): as wide as its content, up to `width`; a longer text wraps and gets the height for it. `.frame(maxWidth:)` in a view of its
/// ideal size (`.fixedSize()`, like the cards at the pointer) measures the text as one line and cuts off the rest.
struct WidthLimit: Layout {
    let width: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        subviews.first.map { $0.sizeThatFits(limited($0)) } ?? .zero
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first.map { $0.place(at: bounds.origin, proposal: limited($0)) }
    }

    private func limited(_ view: LayoutSubview) -> ProposedViewSize {
        .init(width: min(view.sizeThatFits(.unspecified).width, width), height: nil)
    }
}
