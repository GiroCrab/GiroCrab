import SwiftUI

/// The colour style choice in Einstellungen › Darstellung › Farbstil (design page: `docs/KOPFBAND_UI.md`):
/// the chosen look as one large preview; "Andere Farbstile" unfolds the looks as tiles in a grid (each a preview in
/// the real colours with readable text) when the row has room for at least two columns (Mac, iPad). More looks
/// wrap into further rows, never scroll sideways. Choosing a tile only selects it (the grid stays open for trying looks); only the button folds it again. The state is not stored.
/// Otherwise (iPhone, narrow window) the list with the one large preview below it.
struct ColorLookChooser: View {
    @Binding var look: AppColorLook
    let help: Text
    /// iPhone: always the list.
    let stackControl: Bool
    @Environment(\.textScale) private var scale
    @State private var width: CGFloat = 0
    @State private var expanded: Bool
    /// The look that led the grid when it was unfolded: the order stays put while looks are tried.
    @State private var leading: AppColorLook?

    init(look: Binding<AppColorLook>, startsExpanded: Bool = false, help: Text, stackControl: Bool) {
        _look = look
        self.help = help
        self.stackControl = stackControl
        _expanded = State(initialValue: startsExpanded)
        _leading = State(initialValue: startsExpanded ? look.wrappedValue : nil)
    }

    static let tileMinWidth: CGFloat = 250
    static let spacing: CGFloat = 12

    /// Columns that fit into `width`; 1 means too narrow for tiles (the list is shown).
    static func columns(width: CGFloat, scale: CGFloat = 1) -> Int {
        let tile = tileMinWidth * scale
        return max(1, Int(((width + spacing) / (tile + spacing)).rounded(.down)))
    }

    /// Rows the grid needs for `count` looks in `columns` columns.
    static func rows(count: Int, columns: Int) -> Int { (count + max(1, columns) - 1) / max(1, columns) }

    var body: some View {
        let columns = Self.columns(width: width, scale: scale)
        Group {
            if stackControl || (width > 0 && columns < 2) {
                listAndPreview
            } else {
                SettingsInfoRow("Farbstil", help: help) { toggle }
                if expanded {
                    tiles(columns: max(columns, 2))
                } else {
                    // One grid cell wide, like a tile, in the cell the tile has when unfolded (top right), so
                    // folding changes neither its size nor its place.
                    let cols = max(columns, 2)
                    LazyVGrid(columns: Self.gridColumns(cols), alignment: .leading, spacing: Self.spacing) {
                        ForEach(0..<Self.leadingCells(count: AppColorLook.allCases.count, columns: cols), id: \.self) { _ in
                            Color.clear.frame(height: 1)
                        }
                        VStack(spacing: 5) {
                            ColorLookPreview(look: look)
                            ColorLookCaption(look: look, selected: true)
                        }
                    }
                }
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
    }

    private var listAndPreview: some View {
        Group {
            SettingsInfoRow("Farbstil", help: help, stackControl: stackControl) {
                Picker("Farbstil", selection: $look) {
                    ForEach(AppColorLook.allCases) { Text($0.title).appFont(.body).tag($0) }
                }
            }
            ColorLookPreview(look: look)
        }
    }

    private var toggle: some View {
        Button {
            expanded.toggle()
            leading = expanded ? look : nil
        } label: {
            HStack(spacing: 4) {
                Text("Andere Farbstile").appFont(.body)
                Image(systemName: "chevron.right").imageScale(.small).rotationEffect(.degrees(expanded ? 90 : 0))
            }
        }
        .accessibilityLabel(Text("Andere Farbstile"))
        .accessibilityValue(Text(expanded ? "Ausgeklappt" : "Eingeklappt"))
    }

    static func gridColumns(_ count: Int) -> [GridItem] {
        Array(repeating: GridItem(.flexible(), spacing: spacing, alignment: .top), count: count)
    }

    /// Cells before the chosen look in the first row: it sits in the last column (fewer if there are few looks).
    static func leadingCells(count: Int, columns: Int) -> Int { max(0, min(columns - 1, count - 1)) }

    /// The chosen look in the last column of the first row, the others around it in their order, so the tile
    /// stays where the folded preview was.
    static func ordered(_ looks: [AppColorLook], chosen: AppColorLook, columns: Int) -> [AppColorLook] {
        let others = looks.filter { $0 != chosen }
        let lead = leadingCells(count: looks.count, columns: columns)
        return Array(others.prefix(lead)) + [chosen] + Array(others.dropFirst(lead))
    }

    private func tiles(columns: Int) -> some View {
        LazyVGrid(columns: Self.gridColumns(columns), alignment: .leading, spacing: Self.spacing) {
            ForEach(Self.ordered(AppColorLook.allCases, chosen: leading ?? look, columns: columns)) { option in
                ColorLookTile(look: option, selected: option == look) { look = option }
            }
        }
    }
}

/// One selectable tile: the preview, its name, a clear frame and a check when chosen.
private struct ColorLookTile: View {
    let look: AppColorLook
    let selected: Bool
    let choose: () -> Void

    var body: some View {
        Button(action: choose) {
            VStack(spacing: 5) {
                ColorLookPreview(look: look)
                    .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .stroke(selected ? Color.accentColor : .clear, lineWidth: 3))
                ColorLookCaption(look: look, selected: selected)
            }
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(look.title))
        .accessibilityValue(Text(selected ? "Ausgewählt" : "Nicht ausgewählt"))
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
    }
}

/// Name of a look under its preview, with a check when chosen: under the tiles and under the folded preview.
private struct ColorLookCaption: View {
    let look: AppColorLook
    let selected: Bool

    var body: some View {
        HStack(spacing: 3) {
            Image(systemName: "checkmark.circle.fill").foregroundStyle(Color.accentColor).opacity(selected ? 1 : 0)
            Text(look.title).appFont(.caption, weight: selected ? .semibold : nil)
                .foregroundStyle(Theme.text)
        }
    }
}
