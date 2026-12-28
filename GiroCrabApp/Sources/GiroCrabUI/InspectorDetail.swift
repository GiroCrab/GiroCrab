import SwiftUI

/// How much the booking inspector shows (docs/INSPEKTOR_UI.md): „Einfach“ is `SimpleInspector`
/// (head, actions and one-line rows), „Erweitert“ the full inspector with „Anpassen“.
enum InspectorDetail: String, CaseIterable, Identifiable {
    case simple, advanced

    static let defaultsKey = "inspectorDetail"
    var id: String { rawValue }

    var title: String {
        switch self {
        case .simple: String(localized: "Einfach")
        case .advanced: String(localized: "Erweitert")
        }
    }

    /// The setting as a switch: on = Erweitert. The Mac calls it „Ausführliche Infospalte“.
    static func isAdvanced(_ detail: Binding<InspectorDetail>) -> Binding<Bool> {
        Binding(get: { detail.wrappedValue == .advanced }, set: { detail.wrappedValue = $0 ? .advanced : .simple })
    }

    /// Everyone who has a vault already keeps the full inspector; a new installation starts simple.
    /// Runs once at launch: an answer that is stored is never changed.
    static func migrate(store: UserDefaults = AppDefaults.store, hasData: Bool = AppModel.vaultMayHoldRealData) {
        guard store.object(forKey: defaultsKey) == nil else { return }
        store.set((hasData ? InspectorDetail.advanced : .simple).rawValue, forKey: defaultsKey)
    }
}
