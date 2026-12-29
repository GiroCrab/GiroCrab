import SwiftUI

/// The question before a category replaces a split (#1662): a split booking gets no category of its own.
/// The main window asks it, except while the detail sheet is open (iPhone, narrow iPad window): an alert
/// of the window below would close the sheet, so the sheet asks itself.
struct SplitCategoryQuestion: ViewModifier {
    @Environment(AppModel.self) private var model
    /// Whether this place asks; only one of them may.
    var active = true

    func body(content: Content) -> some View {
        // `presenting`: the alert clears the binding before the button runs, the request comes along
        content.alert("Aufteilung entfernen?",
                      isPresented: Binding(get: { active && model.splitCategoryRequest != nil },
                                           set: { if !$0 { model.splitCategoryRequest = nil } }),
                      presenting: model.splitCategoryRequest) { request in
            Button("Aufteilung entfernen", role: .destructive) { model.confirmSplitCategory(request) }
            Button("Abbrechen", role: .cancel) { model.splitCategoryRequest = nil }
        } message: { r in
            let name = model.categories.first { $0.id == r.categoryID }?.name ?? ""
            if r.hasPartLoanLinks {
                Text(r.bookings.count == 1
                    ? String(format: String(localized: "Die Buchung ist aufgeteilt, ihre Teile haben eigene Kategorien und Darlehenszuordnungen. Mit der Kategorie „%@“ wird die Aufteilung samt Darlehenszuordnung entfernt."), name)
                    : String(format: String(localized: "%lld von %lld Buchungen sind aufgeteilt, ihre Teile haben eigene Kategorien und Darlehenszuordnungen. Mit der Kategorie „%@“ wird ihre Aufteilung samt Darlehenszuordnung entfernt."), r.splitCount, r.bookings.count, name))
            } else {
                Text(r.bookings.count == 1
                    ? String(format: String(localized: "Die Buchung ist aufgeteilt, ihre Teile haben eigene Kategorien. Mit der Kategorie „%@“ wird die Aufteilung entfernt."), name)
                    : String(format: String(localized: "%lld von %lld Buchungen sind aufgeteilt, ihre Teile haben eigene Kategorien. Mit der Kategorie „%@“ wird ihre Aufteilung entfernt."), r.splitCount, r.bookings.count, name))
            }
        }
    }
}
