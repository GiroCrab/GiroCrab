import SwiftUI

/// The head of every main view on the Mac: where am I, and how does it stand? A name, one figure with
/// its label and at most one more line, which ends with the fetch time if that is on and fits, the same height everywhere. Charts, filters, switches, buttons and
/// figure rows do not belong on it. Design page: `docs/KOPFBAND_UI.md`.
struct ViewBand<Title: View, Value: View, Caption: View, Extra: View>: View {
    @Environment(\.textScale) private var textScale
    #if os(iOS)
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif
    private let title: Title
    private let value: Value
    private let caption: Caption
    private let extra: Extra
    private let fetch: BandFetch?

    init(fetch: BandFetch? = nil, @ViewBuilder title: () -> Title, @ViewBuilder value: () -> Value,
         @ViewBuilder caption: () -> Caption, @ViewBuilder extra: () -> Extra) {
        self.title = title()
        self.value = value()
        self.caption = caption()
        self.extra = extra()
        self.fetch = fetch
    }

    var body: some View {
        #if os(iOS)
        Group {
            if typeSize.isAccessibilitySize {
                if hasNarrowLine {
                    stackedBand(showsFetch: true)
                } else {
                    ViewThatFits(in: .horizontal) {
                        if fetch != nil { stackedBand(showsFetch: true) }
                        stackedBand(showsFetch: false)
                    }
                }
            } else {
                // iPad: the time goes first, before the figure moves below the name; the iPhone gives it another line
                ViewThatFits(in: .horizontal) {
                    if fetch != nil { row(showsFetch: true) }
                    if fetch?.wraps != true { row(showsFetch: false) }
                    if let fetch, !fetch.wraps { stackedBand(showsFetch: true) }
                    stackedBand(showsFetch: fetch?.wraps == true)
                }
            }
        }
        .padding(.horizontal, ViewLayout.sectionInset)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, minHeight: ViewLayout.bandHeight, alignment: .leading)
        .headerBand()
        #else
        ViewThatFits(in: .horizontal) {
            // the time goes first, before the name is cut off or another detail is left out
            if let fetch {
                HStack(alignment: .center, spacing: 24) {
                    twoLineSpace(fetch.title).overlay(alignment: .leading) { heading.lineLimit(2) }
                    figure(alignment: .trailing, showsFetch: true).fixedSize(horizontal: true, vertical: false)
                }
            }
            HStack(alignment: .center, spacing: 16) {
                // the name gives way (second line, then truncation); the figure keeps its size
                heading.lineLimit(2)
                Spacer(minLength: 8)
                figure(alignment: .trailing)
            }
        }
        .padding(.horizontal, ViewLayout.sectionInset)
        .frame(maxWidth: .infinity, minHeight: ViewLayout.bandHeight * textScale)
        .headerBand()
        #endif
    }

    #if os(iOS)
    private func row(showsFetch: Bool) -> some View {
        HStack(alignment: .center, spacing: 12) {
            heading.lineLimit(1).fixedSize(horizontal: true, vertical: false)
            Spacer(minLength: 4)
            figure(alignment: .trailing, showsFetch: showsFetch).fixedSize(horizontal: true, vertical: false)
        }
    }

    private func stackedBand(showsFetch: Bool) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            heading.lineLimit(2)
            figure(alignment: .leading, size: typeSize.isAccessibilitySize ? .largeTitle : .title2, showsFetch: showsFetch)
        }
    }
    #else
    /// Takes the rest of the row and is never narrower than `title` needs on two lines without breaking a word.
    private func twoLineSpace(_ title: String) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(BandFetch.twoLines(title).enumerated()), id: \.offset) { Text(verbatim: $0.element) }
        }
        .appFont(.title2, weight: .semibold)
        .fixedSize()
        .hidden()
        .frame(maxWidth: .infinity, alignment: .leading)
    }
    #endif

    /// iPhone: the line has no room for the time after a total.
    private var hasNarrowLine: Bool {
        #if os(iOS)
        sizeClass == .compact && UIDevice.current.userInterfaceIdiom == .phone
        #else
        false
        #endif
    }

    private var heading: some View {
        title
            .appFont(.title2, weight: .semibold)
            .foregroundStyle(BandText.text)
            .accessibilityAddTraits(.isHeader)
    }

    private func figure(alignment: HorizontalAlignment, size: Font.TextStyle = .largeTitle, showsFetch: Bool = false) -> some View {
        VStack(alignment: alignment, spacing: 2) {
            value
                .appFont(size, weight: .semibold, monospacedDigit: true)
                .foregroundStyle(BandText.text)
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
            Group {
                caption
                if showsFetch, let fetch, !fetch.wraps, hasNarrowLine {
                    extra
                    FetchTimeLabel(fetch: fetch)
                } else if showsFetch, let fetch, !fetch.wraps {
                    HStack(alignment: .firstTextBaseline, spacing: 5) {
                        extra
                        if fetch.follows { Text(verbatim: "·").accessibilityHidden(true) }
                        FetchTimeLabel(fetch: fetch)
                    }
                } else {
                    extra
                }
            }
            .help(showsFetch ? "" : fetch?.tooltip ?? "")
            .appFont(.caption, monospacedDigit: true)
            .foregroundStyle(BandText.secondary)
            .lineLimit(1)
        }
        .layoutPriority(1)
        .environment(\.bandFetch, fetch)
        .environment(\.bandShowsFetch, showsFetch)
    }
}

/// „Abrufzeit“ of an account, a depot or a group (`AppModel.lastFetchText`, `headerSyncText`), the same everywhere.
/// How recently accounts were fetched is personal: hosts leave it out while `.personal` is redacted.
struct FetchTimeLabel: View {
    let fetch: BandFetch

    var body: some View {
        Label { Text(fetch.text) } icon: { Image(systemName: "clock") }
            .appFont(.caption2, monospacedDigit: true)
            .foregroundStyle(BandText.tertiary)
            .accessibilityLabel("Letzter Abruf")
            .accessibilityValue(Text(fetch.text))
            .help(fetch.tooltip)
    }
}

/// The fetch time at the end of a band's one more line.
struct BandFetch {
    let text: String
    let help: String?
    /// The band's title: the time is left out before the title is cut off.
    var title = ""
    /// Something stands before it on the line: a dot separates them.
    var follows = false
    /// iPhone: the line of an account wraps and places the time itself (`BandFetchDetail`).
    var wraps = false

    init?(_ fetch: (text: String, help: String?)?, title: String = "", follows: Bool = false, wraps: Bool = false) {
        guard let fetch else { return nil }
        (text, help) = fetch
        (self.title, self.follows, self.wraps) = (title, follows, wraps)
    }

    /// Also on the rest of the line where the time has no room.
    var tooltip: String { String(localized: "Letzter Abruf: \(help ?? text)") }

    /// `title` on at most two lines, as even as its words allow.
    static func twoLines(_ title: String) -> [String] {
        let words = title.split(separator: " ")
        guard words.count > 1 else { return [title] }
        return (1..<words.count)
            .map { [words[..<$0].joined(separator: " "), words[$0...].joined(separator: " ")] }
            .min { max($0[0].count, $0[1].count) < max($1[0].count, $1[1].count) } ?? [title]
    }
}

extension EnvironmentValues {
    @Entry var bandFetch: BandFetch?
    @Entry var bandShowsFetch = false
}

/// The time as the last detail of a wrapping line; nothing on every other band.
struct BandFetchDetail: View {
    @Environment(\.bandFetch) private var fetch
    @Environment(\.bandShowsFetch) private var isShown

    var body: some View {
        if isShown, let fetch, fetch.wraps {
            HStack(spacing: 5) {
                if fetch.follows { Text(verbatim: "·").accessibilityHidden(true) }
                FetchTimeLabel(fetch: fetch)
            }
        }
    }
}

/// A tooltip of its own on the band's line that also names the time while that has no room.
private struct BandHelp: ViewModifier {
    @Environment(\.bandFetch) private var fetch
    @Environment(\.bandShowsFetch) private var isShown
    let text: String

    func body(content: Content) -> some View {
        content.help([text, isShown ? nil : fetch?.tooltip].compactMap { $0 }.joined(separator: "\n"))
    }
}

extension View {
    func bandHelp(_ text: String) -> some View { modifier(BandHelp(text: text)) }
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
