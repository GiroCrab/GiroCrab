# Terminüberweisung ändern und löschen

Diese Seite beschreibt das Blatt `ScheduledTransferSheet` für eine bestehende Terminüberweisung: was es zeigt,
was es nicht tut und welche Regeln für Änderungen gelten. Es gilt für macOS und iPhone/iPad; die Einbindung in
`RootView` nutzt `.capturableSheet`. Geöffnet wird das Blatt über `editScheduledTransfer` bzw.
`deleteScheduledTransfer` in `AppModel+ScheduledTransfers.swift`; die Einstiegsaktionen unter „Geplant“ gehören
nicht zum Blatt selbst.

## Aufbau

Das Blatt hat oben den Titel „Terminüberweisung ändern“, „Änderung prüfen“ oder „Terminüberweisung löschen“.
Ändern zeigt zuerst das Formular, dann die schreibgeschützte Prüfansicht; Löschen beginnt direkt in der Prüfansicht.

- **Formular:** „Von Konto“ mit Kontoname und formatierter IBAN, „Empfänger“, „IBAN“ mit Prüfsummenhinweis,
  „BIC“ optional mit Formatprüfung, „Betrag“ in Euro, „Verwendungszweck“ (bis 140 Zeichen, mehrzeilig wie im
  Dauerauftragsformular) und „Ausführung“ ab morgen. „Weiter“ ist erst aktiv, wenn der Entwurf gültig ist.
- **Prüfansicht:** Betrag, Konto, Empfänger, IBAN, bei nicht leerem Wert der getrimmte BIC und, wenn vorhanden,
  der Verwendungszweck sowie das Ausführungsdatum. Der BIC wird genau so angezeigt, wie `ScheduledDraft.request()`
  ihn als `recipientBic` sendet. Beim Löschen warnt das Blatt, dass der Auftrag bei der Bank gelöscht und nicht
  ausgeführt wird. Ohne gespeicherte PIN fragt eine Eingabe sie ab und speichert sie nicht.
- **Aktionen:** „Abbrechen“ schließt das Blatt; in der Änderungs-Prüfansicht führt „Zurück“ ins Formular.
  Primäre Aktion ist „Weiter“ bzw. „Jetzt mit TAN freigeben“; beim Löschen steht die rote Aktion
  „Terminüberweisung löschen“ nicht als Standardtaste. Während eines laufenden Auftrags sind die Aktionen gesperrt.
- **Layout:** Auf iPhone/iPad scrollt die Prüfansicht bei großer Schrift; in Bedienungshilfen-Schriftgrößen stehen
  die Aktionen untereinander. Auf dem Mac hat das Blatt die Breite eines normalen Formularblatts (560 pt).

## Status, Fehler und Datenschutz

Unter dem Inhalt erscheinen `transferError`, `OrderRefusalLine()` und während des Starts `OrderStartWaitingLine()`.
Ein Abbruch der TAN-Freigabe meldet, dass nichts gesendet wurde und die Terminüberweisung unverändert bleibt.
Ist der Ausgang eines gestarteten Auftrags unklar, warnt `RootView` mit einem Alert, zuerst die
Terminüberweisung im Online-Banking zu prüfen. Der Text nennt außerdem die Bank.

Kontoname, Empfänger, IBAN, BIC und Verwendungszweck tragen `.sensitive()`, Beträge `.sensitive(.amounts)`.
Die Oberfläche liest keine Kontodaten zusätzlich; alle Angaben kommen aus dem geladenen `ScheduledDraft` und den
bereits vorhandenen Konten. Das Blatt sendet nichts selbst, sondern ruft `startScheduledTransfer()` auf; die
gemeinsamen Auftrags- und Abbruchpfade liegen in `AppModel+Transfer.swift` und `AppModel+Sync.swift`.
