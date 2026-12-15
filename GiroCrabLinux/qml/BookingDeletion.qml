pragma Singleton
import QtQuick

// BookingDeletion.swift (GitHub #2502): deleting bookings by hand, e.g. duplicates after an
// import: from the booking's context menu and the Buchung menu, for one booking or the whole
// selection. The core deletes softly (`delete_bookings`): the rows stay deleted on other devices
// and a later fetch does not bring them back. There is no undo, so the question names the count
// and points to a backup first. The question: Main.qml.
QtObject {
    id: deletion

    /// Waiting for the answer of "Buchung löschen …"; empty: no question.
    property var pending: []
    property int runs: 0

    function sortedSelection() { return Object.keys(AppModel.selectedBookingIDs).map(Number).sort((a, b) => a - b) }

    /// What a context menu click on `clicked` deletes: the selection when it holds the booking,
    /// else the booking alone (as "Umsätze exportieren …").
    function idsFor(clicked) {
        return AppModel.isMultiSelection && AppModel.selectedBookingIDs[clicked.id] ? sortedSelection() : [clicked.id]
    }
    function ask(clicked) { pending = idsFor(clicked) }
    /// Buchung › "Buchung löschen …".
    function askSelected() { pending = sortedSelection() }

    /// The answer "Löschen": deletes off the GUI thread (a large selection recomputes balances;
    /// the demo vault answers at once), then reloads everything a booking shows up in. Each run
    /// its own channel: a second deletion must not supersede one still running.
    function remove(ids) {
        if (!ids.length) return
        AppModel.loadOffMain("deleteBookings" + (++runs), () => [["delete_bookings", { booking_ids: ids }]], r => {
            const kept = Object.assign({}, AppModel.selectedBookingIDs)
            for (const id of ids) delete kept[id]
            if (ids.indexOf(AppModel.selectedBookingID) >= 0) AppModel.selectedBookingID = null
            AppModel.selectedBookingIDs = kept
            const n = r[0]
            AppModel.toast = n === 1 ? qsTr("Buchung gelöscht") : qsTr("%1 Buchungen gelöscht").arg(n)
            OfflineAccounts.reloadAfterManualChange()
        })
    }
}
