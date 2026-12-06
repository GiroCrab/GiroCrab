import Foundation
import GiroCrabCore

/// Warum eine Buchung als Umbuchung zählt — als Satz, den die Oberfläche zeigt (#2211).
///
/// Der Kern entscheidet `Booking.flow` **und** den Grund (`Booking.transferReason`), weil er
/// Kategorie-Rollen, eigene IBANs, Kartenabrechnungen und Zahlungsdienst-Paare kennt. Die App
/// leitet daraus nichts mehr selbst ab: sonst erklärt sie dieselbe Buchung anders als Android,
/// Windows und Linux, und genau das beschreibt #2211.
///
/// Die Sätze entsprechen der Liste in Androids `TransferBanner`
/// (`GiroCrabAndroid/.../BookingDetailSheet.kt`), damit dieselbe Buchung überall gleich begründet
/// wird. Ein neuer Grund im Kern ist hier ein Compilerfehler statt eines stillen Fehlens.
///
/// - Parameters:
///   - cause: der Grund des Kerns; er liegt genau dann vor, wenn `flow == .transfer`.
///   - ownAccountName: Name des eigenen Kontos hinter der Gegenkonto-IBAN, falls bekannt.
/// - Returns: der übersetzte Satz für die Anzeige.
func transferCauseText(_ cause: TransferReason, ownAccountName: String?) -> String {
    switch cause {
    case .ownAccount:
        if let name = ownAccountName?.trimmingCharacters(in: .whitespacesAndNewlines), !name.isEmpty {
            return String(localized: "Gegenkonto „\(name)“ gehört zu Ihren eigenen Konten.")
        }
        return String(localized: "Umbuchung erkannt: Die Gegenkonto-IBAN gehört zu einem eigenen Konto.")
    case .neutralCategory:
        return String(localized: "Umbuchung erkannt: Die Kategorie der Buchung zählt nicht als Einnahme oder Ausgabe.")
    case .cardSettlement:
        return String(localized: "Umbuchung erkannt: Der Betrag gleicht eine Kreditkartenabrechnung aus.")
    case .paymentServicePair:
        return String(localized: "Umbuchung erkannt: Übertrag zwischen Ihrem Konto und einem Zahlungsdienst.")
    case .loanOutsideView:
        return String(localized: "Umbuchung erkannt: Die Buchung gehört zu einem ausgeblendeten Darlehen.")
    case .textHint:
        return String(localized: "Umbuchung erkannt: Der Buchungstext deutet auf eine Übertragung zwischen eigenen Konten oder eine Abrechnung hin.")
    }
}
