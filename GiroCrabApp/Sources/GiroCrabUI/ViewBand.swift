import SwiftUI

/// The head of every main view on the Mac: where am I, and how does it stand? A name, one figure with
/// its label and at most one more line, the same height everywhere. Charts, filters, switches, buttons and
/// figure rows do not belong on it. Design page: `docs/KOPFBAND_UI.md`.
struct ViewBand<Title: View, Value: View, Caption: View, Extra: View>: View {
    @Environment(\.textScale) private var textScale
    #if os(iOS)
    @Environment(\.dynamicTypeSize) private var typeSize
    #endif
    private let title: Title
    private let value: Value
    private let caption: Caption
    private let extra: Extra

    init(@ViewBuilder title: () -> Title, @ViewBuilder value: () -> Value,
         @ViewBuilder caption: () -> Caption, @ViewBuilder extra: () -> Extra) {
        self.title = title()
        self.value = value()
        self.caption = caption()
        self.extra = extra()
    }

    var body: some View {
        #if os(iOS)
        Group {
            if typeSize.isAccessibilitySize {
                stackedBand
            } else {
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .center, spacing: 12) {
                        heading.lineLimit(1).fixedSize(horizontal: true, vertical: false)
                        Spacer(minLength: 4)
                        figure(alignment: .trailing).fixedSize(horizontal: true, vertical: false)
                    }
                    stackedBand
                }
            }
        }
        .padding(.horizontal, ViewLayout.sectionInset)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, minHeight: ViewLayout.bandHeight, alignment: .leading)
        .headerBand()
        #else
        HStack(alignment: .center, spacing: 16) {
            // the name gives way (second line, then truncation); the figure keeps its size
            heading.lineLimit(2)
            Spacer(minLength: 8)
            figure(alignment: .trailing)
        }
        .padding(.horizontal, ViewLayout.sectionInset)
        .frame(maxWidth: .infinity, minHeight: ViewLayout.bandHeight * textScale)
        .headerBand()
        #endif
    }

    #if os(iOS)
    private var stackedBand: some View {
        VStack(alignment: .leading, spacing: 4) {
            heading.lineLimit(2)
            figure(alignment: .leading, size: typeSize.isAccessibilitySize ? .largeTitle : .title2)
        }
    }
    #endif

    private var heading: some View {
        title
            .appFont(.title2, weight: .semibold)
            .foregroundStyle(BandText.text)
            .accessibilityAddTraits(.isHeader)
    }

    private func figure(alignment: HorizontalAlignment, size: Font.TextStyle = .largeTitle) -> some View {
        VStack(alignment: alignment, spacing: 2) {
            value
                .appFont(size, weight: .semibold, monospacedDigit: true)
                .foregroundStyle(BandText.text)
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
            Group {
                caption
                extra
            }
            .appFont(.caption, monospacedDigit: true)
            .foregroundStyle(BandText.secondary)
            .lineLimit(1)
        }
        .layoutPriority(1)
    }
}

/// The band of a view whose figure is plain text: name, amount or count, label and one optional line.
struct PlainViewBand: View {
    let title: Text
    var value: Text?
    var caption: Text?
    var extra: Text?

    var body: some View {
        // every plain band's figure and extra line is money or a quantity
        ViewBand { title } value: { value?.sensitive(.amounts) } caption: { caption } extra: { extra?.sensitive(.amounts) }
    }
}

#if os(iOS)
/// The active view stays visible when the names need a horizontal scroll.
struct MobileScopePicker<Value: Hashable, Label: View>: View {
    @Environment(\.horizontalSizeClass) private var sizeClass
    let title: LocalizedStringKey
    let values: [Value]
    @Binding var selection: Value
    @ViewBuilder var label: (Value) -> Label

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal) {
                HStack(spacing: 4) {
                    ForEach(values, id: \.self) { value in
                        Button { selection = value } label: {
                            label(value)
                                .appFont(.callout, weight: value == selection ? .semibold : nil)
                                .fixedSize()
                                .padding(.horizontal, 10)
                                .mobileTouchTarget()
                                .background(value == selection ? Theme.accent.opacity(0.16) : Theme.neutralTile,
                                            in: RoundedRectangle(cornerRadius: 9))
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(value == selection ? .isSelected : [])
                        .id(value)
                    }
                }
            }
            .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
            .scrollIndicators(.hidden)
            .padding(.vertical, sizeClass == .regular ? 3 : 0)
            .accessibilityLabel(title)
            .onChange(of: selection, initial: true) { _, value in proxy.scrollTo(value) }
        }
    }
}

extension View {
    /// Apply to a control's label so the whole area is tappable.
    func mobileTouchTarget() -> some View {
        frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
    }
}
#endif
