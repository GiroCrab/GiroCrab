# Einstellungen › Banken (UI-Aufbau)

Diese Seite beschreibt den Reiter **Einstellungen › Banken** (`BankConnectionsSettings` in `SettingsView.swift`): was er
zeigt, was seine Zeilen und Dialoge tun und welche Regeln gelten. Er gilt für macOS. Ein **Bankzugang** ist ein Login bei
einer Bank, einem Broker oder einem Zahlungsdienst; er trägt ein oder mehrere Konten. Das einzelne Konto (Name, Gruppe,
Archiv) beschreibt `KONTO_EINSTELLUNGEN_UI.md`.

## Aufbau

Von oben nach unten, ein gruppiertes Formular:

| Abschnitt | Inhalt |
| --- | --- |
| Hinweis (nur in der Demo) | Im Demo-Tresor: „Bankzugänge werden hier nur simuliert“ mit „Eigenen Tresor öffnen“. Mit eigenem Tresor: neue Zugänge entstehen dort, die App wechselt automatisch |
| Verbundene Banken | Je Bankzugang eine Zeile, siehe unten. Ohne Zugang: „Noch keine Bank hinzugefügt.“ |
| Bank hinzufügen | „Bank suchen und hinzufügen …“ öffnet den Assistenten, darunter ein Satz, wonach man suchen kann (Bankname, BLZ, IBAN) |
| FinTS-Registrierung | Welche FinTS-Produktregistrierung gilt, siehe unten |

## Verbundene Banken

Eine Zeile je Bankzugang: Kachel (Kürzel in der Farbe des Verfahrens, bei bekannten Zugängen das Logo, siehe „Logos“), Name,
darunter Verfahren und Login-Name, rechts der Zeitpunkt des letzten Abrufs (relativ) und drei Knöpfe. Ein Klick auf die
Zeile öffnet wie der erste Knopf die Bearbeiten-Seite.

| Knopf | Wirkung |
| --- | --- |
| Bearbeiten / Details | Öffnet `ConnectionEditSheet`: alles, was zu diesem Login gespeichert ist. Die Abschnitte hängen vom Verfahren ab (zum Beispiel Zugang, Abrufweg, Postbox, Online-Archiv, Abruf, Umsätze, Kontenauswahl, Status) |
| Jetzt abrufen | Ruft alle Konten dieses Zugangs ab (`requestFullSync`), auch wenn ein früherer Abruf eines einzelnen Kontos mit einem Fehler endete. Gesperrt, wenn die Bankrichtlinie den Zugang nicht zulässt; der Hilfetext nennt den Grund |
| Bankzugang entfernen … | Fragt nach. Entfernt werden alle Konten des Zugangs samt Buchungen, Belegen und gespeicherten Zugangsdaten aus dem Tresor; das lässt sich nicht widerrufen |

Name und Login-Name sind im Bug-Report-Bild verdeckt (`.sensitive()`), der Login-Name wird maskiert.

## Bank hinzufügen

Der Assistent (`AddBankSheet`, `AddBankAssistant.swift`) hat drei Schritte: **Bank** (Suche nach Name, BLZ oder IBAN,
Ergebnisse gruppiert danach, wie die Bank angebunden wird), **Zugang** (die Art der Anbindung, wenn die Bank mehrere
bietet, und der Login) und **Einrichten**, nur wenn GiroCrab noch etwas einmalig braucht (eine FinTS-Produktregistrierung,
eine Enable-Banking-Anwendung). „Hinzufügen“ schließt den Assistenten; der erste Abruf (PIN, TAN, Zustimmung der Bank)
läuft danach in seinem eigenen Blatt, nicht in einem Blatt über einem Blatt.

## Logos

Dieser Reiter hat keinen eigenen Logo-Schalter. Ist unter **Einstellungen › Darstellung › Logos** ein Anbieter gewählt, zeigt
die Kachel eines bekannten Bankzugangs (Broker, Direktbank, Zahlungsdienst) sein Logo statt des Kürzels. Die Zuordnung zählt
hier nur den Konnektor: ein allgemeiner FinTS-Zugang wie die Volksbank nennt sein Institut nicht und behält die Kachel. Regeln,
Erkennung und Abgrenzung zu den Händler-Logos stehen in `LOGOS_UI.md`.

## Erster Abruf

Unter **Zeitraum beim ersten Abruf** lässt sich die Historie für neue Bankzugänge einstellen. Bei **Maximum** bestimmt die Bank, wie weit der Abruf zurückreicht. Für mehr als 90 Tage kann eine TAN nötig sein.

## FinTS-Registrierung

Welche FinTS-Produktregistrierung für alle FinTS-Banken gilt. Ist die von GiroCrab eingebaute aktiv, steht dort „Offizielle
FinTS-Produktregistrierung von GiroCrab aktiv“. Fehlt sie (selbst gebaute oder Entwickler-Builds), erscheint
`OwnProductIDField` für die eigene Registrierungsnummer: sie wirkt wie jede andere Einstellung mit Return oder beim Verlassen
des Feldes, ohne eigenen Knopf, und bleibt verdeckt. Ein Hinweis nennt, dass die App-Version keine FinTS-Registrierung enthält.
Server-Adresse und Schlüssel der anderen Verfahren (eigene API-Anwendungen, etwa für comdirect oder
PayPal) werden je Bank in der Bearbeiten-Seite gepflegt; sie liegen nur im verschlüsselten Tresor.
