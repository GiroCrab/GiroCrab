import SwiftUI

/// The one drawing of the app's pies (DESIGN.md › Kreisdiagramme): shares of a ring. Legend and card belong to the
/// view around it, which shares `hovered` and `spot` with the ring (`sliceHover`, `hoverCardHost`).
struct PieRing: View {
    struct Slice: Equatable {
        let id: String
        let cents: Int64
        let color: Color
    }

    let slices: [Slice]
    /// Share of the radius that stays free in the middle.
    var hole = 0.55
    /// Stands out while the pointer is over nothing.
    var selected: String?
    @Binding var hovered: String?
    @Binding var spot: HoverCardSpot?
    /// What a click on a slice does; false: this slice opens nothing.
    var tap: ((String) -> Bool)?
    /// Without a pointer a tap on a slice that opens nothing shows its card.
    #if os(iOS)
    var cardOnTap = true
    #else
    var cardOnTap = false
    #endif
    @Environment(\.privacyModeRedaction) private var privacyMode
    /// A mouse or trackpad is over the ring, also on the iPad: its click finds the card open already.
    @State private var isHovering = false

    var body: some View {
        let arcs = Arc.arcs(slices, hole: hole), active = hovered ?? selected
        GeometryReader { geo in
            Canvas { context, size in
                // a layer of its own: the gaps are cut out of the slices, not out of what lies behind
                context.drawLayer { layer in
                    for arc in arcs {
                        let isLit = active == nil || active == arc.id
                        layer.fill(arc.path(in: size), with: .color(arc.color.opacity(isLit ? 1 : 0.35)), style: FillStyle(eoFill: true))
                    }
                    layer.blendMode = .destinationOut
                    for arc in arcs { layer.stroke(arc.path(in: size), with: .color(.black), lineWidth: 1.5) }
                }
            }
            .contentShape(Rectangle())
            // the pointer in the host's coordinates, for the card; the slice is looked up in the ring's own
            .onContinuousHover(coordinateSpace: .named(HoverCardSpace.name)) { phase in
                guard case .active(let point) = phase else { isHovering = false; return report(nil) }
                if !isHovering { isHovering = true }
                let origin = geo.frame(in: .named(HoverCardSpace.name)).origin
                report(Arc.at(CGPoint(x: point.x - origin.x, y: point.y - origin.y), in: geo.size, arcs)?.id, at: point)
            }
            .onTapGesture { point in
                let origin = geo.frame(in: .named(HoverCardSpace.name)).origin
                tapped(Arc.at(point, in: geo.size, arcs)?.id, at: CGPoint(x: origin.x + point.x, y: origin.y + point.y), underPointer: isHovering)
            }
        }
        // the card stands where the pointer was: not over another size, other data or a pie that comes back
        .onGeometryChange(for: CGSize.self) { $0.size } action: { _ in report(nil) }
        .onChange(of: slices) { report(nil) }
        // hidden, the ring takes no tap that would put the card away
        .onChange(of: privacyMode) { report(nil) }
        .onDisappear { report(nil) }
    }

    /// Opens the slice, or shows its card; a second tap puts the card away.
    func tapped(_ id: String?, at point: CGPoint, underPointer: Bool = false) {
        if let id, tap?(id) == true { return }
        if cardOnTap { report(id == hovered && !underPointer ? nil : id, at: point) }
    }

    private func report(_ id: String?, at point: CGPoint = .zero) {
        if hovered != id { hovered = id }
        let new = id.map { HoverCardSpot(id: $0, point: point) }
        if spot != new { spot = new }
    }
}

extension PieRing {
    /// Where a slice is drawn. Pure geometry.
    struct Arc {
        let id: String
        let color: Color
        /// Shares of the full circle, clockwise from twelve o'clock.
        let from: Double, to: Double
        /// Share of the radius that stays free in the middle.
        let hole: Double

        static func arcs(_ slices: [Slice], hole: Double) -> [Arc] {
            let slices = slices.filter { $0.cents > 0 }
            let total = slices.reduce(0) { $0 + Double($1.cents) }
            var end = 0.0
            return slices.map { slice in
                let from = end
                end += Double(slice.cents) / total
                return Arc(id: slice.id, color: slice.color, from: from, to: end, hole: hole)
            }
        }

        static func at(_ point: CGPoint, in size: CGSize, _ arcs: [Arc]) -> Arc? {
            let dx = point.x - size.width / 2, dy = point.y - size.height / 2, radius = min(size.width, size.height) / 2
            guard radius > 0 else { return nil }
            let distance = hypot(dx, dy) / radius, turn = atan2(dx, -dy) / (2 * .pi), share = turn < 0 ? turn + 1 : turn
            return arcs.first { distance >= $0.hole && distance <= 1 && share >= $0.from && share < $0.to }
                // rounding can leave the last end just below a full turn
                ?? arcs.last { distance >= $0.hole && distance <= 1 && share >= $0.from }
        }

        /// Filled with the even-odd rule.
        func path(in size: CGSize) -> Path {
            let radius = min(size.width, size.height) / 2, center = CGPoint(x: size.width / 2, y: size.height / 2)
            var path = Path()
            if to - from > 0.9999 {
                // a whole circle has no edge at twelve o'clock
                for share in [hole, 1] {
                    path.addEllipse(in: CGRect(x: center.x - radius * share, y: center.y - radius * share, width: 2 * radius * share, height: 2 * radius * share))
                }
                return path
            }
            let start = Angle.degrees(from * 360 - 90), end = Angle.degrees(to * 360 - 90)
            path.addArc(center: center, radius: radius, startAngle: start, endAngle: end, clockwise: false)
            path.addArc(center: center, radius: radius * hole, startAngle: end, endAngle: start, clockwise: true)
            path.closeSubpath()
            return path
        }
    }
}
