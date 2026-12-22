import SwiftUI
import GiroCrabCore

/// Copies one ISIN, with a check mark for a moment as the answer. Like every copy of holdings it is off
/// while privacy mode hides the screen (`exportAllowed`).
struct IsinCopyButton: View {
    @Environment(AppModel.self) private var model
    let isin: String
    @State private var copied = false

    var body: some View {
        Button {
            guard model.copyHoldings(isin) else { return }
            copied = true
            Task {
                try? await Task.sleep(for: .seconds(1.2))
                copied = false
            }
        } label: {
            Image(systemName: copied ? "checkmark" : "doc.on.doc")
                .appFont(.caption)
                .foregroundStyle(copied ? Theme.inflow : Theme.secondary)
                #if os(iOS)
                .frame(width: 44, height: 28)   // a finger needs more than the glyph
                #else
                .frame(minWidth: 16)
                #endif
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!model.exportAllowed)
        .help("ISIN kopieren")
        .accessibilityLabel(copied ? Text("Kopiert") : Text("ISIN kopieren"))
    }
}

/// The same as a context menu entry; nothing where there is no ISIN.
struct IsinCopyMenuItem: View {
    @Environment(AppModel.self) private var model
    let isin: String

    var body: some View {
        if !isin.isEmpty {
            Button("ISIN kopieren", systemImage: "number") { model.copyHoldings(isin) }
                .disabled(!model.exportAllowed)
        }
    }
}

/// Copies the ticker symbol stored for the ISIN; nothing where there is none.
struct TickerCopyMenuItem: View {
    @Environment(AppModel.self) private var model
    let isin: String

    var body: some View {
        if let ticker = model.ticker(for: isin) {
            Button("Tickersymbol kopieren", systemImage: "chart.line.uptrend.xyaxis") { model.copyHoldings(ticker) }
                .disabled(!model.exportAllowed)
        }
    }
}

/// The labelled identifier line of an unfolded row: the ISIN with its copy button, else the WKN.
struct IdentifierDetailLine: View {
    let isin: String
    let wkn: String

    var body: some View {
        if !isin.isEmpty || !wkn.isEmpty {
            HStack(spacing: 6) {
                Text(isin.isEmpty ? "WKN" : "ISIN").foregroundStyle(Theme.secondary)
                Spacer(minLength: 12)
                Text(isin.isEmpty ? wkn : isin).sensitive().foregroundStyle(Theme.text)
                if !isin.isEmpty { IsinCopyButton(isin: isin) }
            }
        }
    }
}
