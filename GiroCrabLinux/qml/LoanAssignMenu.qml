import QtQuick
import QtQuick.Controls

// ManualLoansUI.swift › LoanAssignMenu & SplitPartLoanMenu (#2345): "Darlehen zuordnen" submenu
// for a whole booking or one split part (`part !== null`). An inline picker "Keinem Darlehen" /
// the loans, then "Neues Darlehen …" / "Neues Darlehen aus dieser Buchung …".
AppMenu {
    id: menu
    property var booking: null
    /// Non-null when assigning one part of a split booking (#2345).
    property var part: null
    // Repayments leave the account: offered for outflows, or to undo an existing link (#429).
    readonly property bool available: part ? AppModel.partLoanAssignable(part, booking) : AppModel.loanAssignable(booking)
    title: qsTr("Darlehen zuordnen")
    enabled: available

    // The entries depend on the loans and the booking's link: rebuilt when opened.
    property var dynamicItems: []
    onAboutToShow: rebuild()
    function rebuild() {
        for (const it of dynamicItems) { removeItem(it); it.destroy() }
        dynamicItems = []
        if (!available) return
        const loans = AppModel.assignableLoans
        const current = part
            ? ((part.loan_account_id !== null && part.loan_account_id !== undefined) ? part.loan_account_id : null)
            : ((AppModel.loanLink(booking) || {}).loan_account_id ?? null)
        if (!loans.length && current === null) {
            // Only loans created in GiroCrab (Neues Darlehen) can take bookings; say so (#429).
            const items = [noteItem.createObject(null), separator.createObject(null)]
            items.forEach((it, i) => insertItem(i, it))
            dynamicItems = items
            return
        }
        const items = [pickItem.createObject(null, { text: qsTr("Keinem Darlehen"), loanId: null, checked: current === null })]
        for (const l of loans)
            items.push(pickItem.createObject(null, { text: l.setup.name, loanId: l.account_id, checked: current === l.account_id }))
        items.push(separator.createObject(null))
        items.forEach((it, i) => insertItem(i, it))
        dynamicItems = items
    }
    Component {
        id: pickItem
        AppMenuItem {
            property var loanId: null
            checkable: true
            onTriggered: menu.part ? AppModel.assignPartLoan(loanId, menu.part, menu.booking) : AppModel.assignLoan(loanId, menu.booking)
        }
    }
    Component { id: separator; AppMenuSeparator {} }
    Component { id: noteItem; AppMenuItem { text: qsTr("Keine manuellen Darlehen angelegt"); enabled: false } }

    AppMenuItem {
        text: menu.part ? qsTr("Neues Darlehen …") : qsTr("Neues Darlehen aus dieser Buchung …")
        onTriggered: menu.part ? AppModel.openLoanEditor("create", null, null) : AppModel.openLoanEditorFromBooking(menu.booking)
    }
}
