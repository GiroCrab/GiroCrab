import SwiftUI
import GiroCrabCore

// Deleting bookings by hand (GitHub #2502), e.g. duplicates after an import: from the
// booking's context menu and the Buchung menu, for one booking or the whole selection.
// The core deletes softly (`Vault::delete_bookings`): the rows stay deleted on other
// devices and a later fetch does not bring them back. There is no undo, so the
// question names the count and points to a backup first.

extension AppModel {
    /// What a context menu click on `clicked` deletes: the selection when it holds the
    /// booking, else the booking alone (as "Umsätze exportieren …").
    func bookingsToDelete(clicked: Booking) -> [Booking.ID] {
        isMultiSelection && selectedBookingIDs.contains(clicked.id)
            ? selectedBookingIDs.sorted() : [clicked.id]
    }

    func askDeleteBookings(clicked: Booking) {
        bookingsToDelete = bookingsToDelete(clicked: clicked)
    }

    /// Buchung › "Buchung löschen …".
    func askDeleteSelectedBookings() {
        bookingsToDelete = selectedBookingIDs.sorted()
    }

    /// The row to select once `ids` are gone, so the list stays where it was (#3627): the
    /// next one below the selected booking, else the one above. Nil when the selected
    /// booking stays, or in „Neue Umsätze“, which selects nothing unasked (auto review).
    func selectionAfterDeleting(_ ids: [Booking.ID]) -> Booking.ID? {
        guard shownSelection != .newBookings, let selected = selectedBookingID, ids.contains(selected) else { return nil }
        let list = visibleBookings
        guard let index = list.firstIndex(where: { $0.id == selected }) else { return nil }
        let gone = Set(ids)
        return list[index...].first { !gone.contains($0.id) }?.id
            ?? list[..<index].last { !gone.contains($0.id) }?.id
    }

    /// The answer "Löschen": deletes off the main thread (a large selection recomputes
    /// balances), then reloads everything a booking shows up in.
    func deleteBookings(_ ids: [Booking.ID]) async {
        guard !ids.isEmpty else { return }
        let neighbour = selectionAfterDeleting(ids)
        let (selected, shown) = (selectedBookingID, shownSelection)
        let deleted: UInt32
        do {
            guard let n = try await vaultOffMain({ try $0.deleteBookings(bookingIds: ids) }) else { return }
            deleted = n
        } catch {
            errorMessage = describe(error)
            return
        }
        selectedBookingIDs.subtract(ids)
        // a click or view switch while the core deleted wins over the neighbour
        if let neighbour, selectedBookingID == selected, shownSelection == shown { selectedBookingID = neighbour }
        offlineStore.noteChange()
        toast = deleted == 1
            ? String(localized: "Buchung gelöscht")
            : String(localized: "\(Int(deleted)) Buchungen gelöscht")
        reloadAccounts(); reloadBookings(); reloadHistory(); reloadCategories()
    }
}

extension View {
    /// The question before `AppModel.deleteBookings`, driven by `model.bookingsToDelete`.
    func bookingDeletionAlert(_ model: AppModel) -> some View {
        modifier(BookingDeletionAlert(model: model))
    }
}

private struct BookingDeletionAlert: ViewModifier {
    let model: AppModel

    func body(content: Content) -> some View {
        let count = model.bookingsToDelete.count
        // The ids travel with the alert (`presenting:`): dismissing it may clear
        // `model.bookingsToDelete` before the button's action runs.
        content.alert(count > 1 ? String(localized: "\(count) Buchungen löschen?") : String(localized: "Buchung löschen?"),
                      isPresented: Binding(get: { !model.bookingsToDelete.isEmpty },
                                           set: { if !$0 { model.bookingsToDelete = [] } }),
                      presenting: model.bookingsToDelete) { ids in
            Button("Löschen", role: .destructive) {
                model.bookingsToDelete = []
                Task { await model.deleteBookings(ids) }
            }
            Button("Abbrechen", role: .cancel) { model.bookingsToDelete = [] }
        } message: { _ in
            Text("Gelöschte Buchungen verschwinden auch auf Ihren anderen Geräten. Buchungen, die Ihre Bank liefert, kommen beim nächsten Abruf wieder; importierte und selbst angelegte bleiben gelöscht. Das lässt sich nicht widerrufen. Legen Sie vorher eine Sicherung an: Einstellungen › Sicherheit › „Tresor sichern …“.")
        }
    }
}
