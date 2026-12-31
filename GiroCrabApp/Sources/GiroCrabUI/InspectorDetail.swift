import SwiftUI

/// How much the booking inspector shows (docs/INSPEKTOR_UI.md): „Einfach“ is `SimpleInspector`
/// (head, actions and one-line rows), „Erweitert“ the full inspector with „Anpassen“.
enum InspectorDetail: String, CaseIterable, Identifiable {
    case simple, advanced

    static let defaultsKey = "inspectorDetail"
    var id: String { rawValue }

    /// The setting as a switch: on = Erweitert. The Mac calls it „Ausführliche Infospalte“, iPhone and iPad „Ausführliche Buchungsdetails“.
    static func isAdvanced(_ detail: Binding<InspectorDetail>) -> Binding<Bool> {
        Binding(get: { detail.wrappedValue == .advanced }, set: { detail.wrappedValue = $0 ? .advanced : .simple })
    }

    /// Everyone who has a vault already keeps the full inspector; a new installation starts simple.
    /// Runs once at launch: an answer that is stored is never changed.
    static func migrate(store: UserDefaults = AppDefaults.store, hasData: Bool = AppModel.vaultMayHoldRealData) {
        guard store.object(forKey: defaultsKey) == nil else { return }
        let value = (hasData ? InspectorDetail.advanced : .simple).rawValue
        // a throw-away run decides only for this process
        if VaultKeyManager.isThrowAwayRun { store.register(defaults: [defaultsKey: value]) } else { store.set(value, forKey: defaultsKey) }
    }
}
