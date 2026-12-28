# Konto-Einstellungen (UI-Aufbau)

Diese Seite beschreibt den Dialog „Kontoeinstellungen“ (`AccountSettingsView.swift`), der im Kontextmenü eines Kontos
in der Seitenleiste über **Einstellungen …** geöffnet wird. Er gilt für macOS und iPhone/iPad.

## Grundprinzip

Das Kontextmenü hat einen einzigen Eintrag **Einstellungen …** für alles, was die Stammdaten eines Kontos betrifft.
Er ersetzt die früheren Einträge „Konto bearbeiten …“, „Umbenennen …“, „Symbol & Farbe …“, „Kontoart ändern …“,
„Kontoinhaber …“ und „Startsaldo …“. Im Menü bleiben die Aktionen: Kategorie in der Buchungszeile, Verschieben nach,
Alle Buchungen als gelesen markieren, Neue Buchung, Saldo korrigieren, Kontostand kopieren, Belege anzeigen,
Konto archivieren bzw. löschen.

## Dialog

Ein Sheet (`capturableSheet`), aufgebaut wie der frühere Dialog „Konto bearbeiten“: Titel, ein `Form` mit allen Feldern
untereinander, unten **Abbrechen** und **Sichern**. Es gibt keine Seitenleiste und keine Bereiche. Geändert wird erst mit
Sichern. Einzige Ausnahme: **Symbol & Farbe** gilt sofort, wie bisher im Popover; Abbrechen setzt es nicht zurück.

Die Felder von oben nach unten:

| Feld | Inhalt |
| --- | --- |
| Kontoname | Knopf mit Symbol öffnet das Popover „Symbol & Farbe“, daneben der Name |
| Kontoinhaber | Textfeld |
| Kontoart | Auswahl; nicht bei Offline-Konten, die sind immer Bargeld |
| Startsaldo | Betrag mit Währung; nur wenn der Kontostand aus den Buchungen berechnet wird und das Konto nicht aufgelöst ist. Darunter „Stichtag und Kalibrierung …“ |
| Kontonummer, IBAN, Bank | Je eine Zeile mit Beschriftung links, nur Anzeige, nur wenn vorhanden (kommen von der Bank bzw. vom Import); jeder Wert lässt sich einzeln markieren und kopieren |
| IBAN (eintragbar) | Statt der Anzeigezeile ein Eingabefeld, wenn die Bank keine IBAN liefert (z. B. Verrechnungskonto von Trade Republic) und die im Formular gewählte Kontoart Geld empfangen kann (nicht bei Depot, Bargeld, Bestellkonto, Zahlungsdienst; eine schon eingetragene IBAN bleibt bei jeder Kontoart bearbeitbar, damit sie sich wieder entfernen lässt). Sichern übernimmt die IBAN vor den übrigen Feldern: lehnt der Kern sie ab (z. B. weil ein anderes Konto sie trägt), bleibt nichts gespeichert und das Blatt offen. Haken bzw. Kreuz für die Prüfsumme, darunter der Hinweis, dass das Konto mit IBAN bei Umbuchungen als Ziel zur Wahl steht; Sichern bleibt bei ungültiger IBAN gesperrt. Eine IBAN der Bank bleibt Anzeige. Wird per iCloud abgeglichen, die neuere Änderung gilt (#2607) |
| Bank in der Seitenleiste | Auswahl „Standard“ (Bankname), „Eigener Name“ (darunter ein Textfeld, Platzhalter der Bankname) oder „Ausblenden“; bestimmt nur die Zeile unter dem Kontonamen in der Seitenleiste (in der Dichte „Kompakt“ nur bei gleichnamigen Konten sichtbar), Abrufe ändern sie nicht; wird per iCloud abgeglichen, die neuere Änderung gilt (#1467). Die Zeile „Bank“ trägt bei Konten mit Bankzugang den Zusatz „(vom Bankzugang)“, Einstellungen › Banken nennt unter „Anzeigename“, wie viele Konten des Zugangs eine eigene Wahl haben |
| Beanspruchten Kreditrahmen anzeigen | Für Advanzia und Amazon Visa je Kreditkarte separat, bei neuen Karten standardmäßig aus. Bereits angebundene Amazon-Visa-Karten übernehmen einmalig die bisherige Auswahl aus „Darstellung“. Zeigt bei aktuellem Bankabruf die Differenz aus Kreditlimit und bankgemeldeter Verfügbarkeit in Kontokopf, Seitenleiste, aktuellen Summen und im heutigen Saldoverlauf. Die Einstellung greift nach „Sichern“. Nach der Wiederherstellung eines Tresors kann sie je Karte neu gewählt werden. |
| Konto-Notiz | Beschriftung in der linken Spalte, Editor rechts. Die Anzeige unter dem Kontonamen ist auf die Kontoansicht beschränkt (#1971). Beim iCloud-Abgleich gilt die neuere Änderung (#980). |
| Das Konto wurde aufgelöst (archivieren) | Archiviert bzw. reaktiviert das Konto. Ist das Toggle an (auch ungesichert), erscheint die Schaltfläche **Konto löschen …** (rote Schrift) unten links, auf Höhe von Abbrechen und Sichern |

- **Das Konto wurde aufgelöst (archivieren)** (`setAccountArchived`) wird beim Speichern als Letztes ausgeführt, weil es alles neu lädt.
  „Konto archivieren …“ im Menü bleibt daneben bestehen.
- **Konto löschen …** (#1436) erscheint nur, solange das Toggle an ist; abgewählt verschwindet sie wieder. Sie sitzt
  in der Knopfzeile und nimmt keine Formularzeile ein: wechselt die Höhe des Sheets beim Umlegen, zeichnet macOS kurz einen
  schwarzen Balken über den oberen Rand. Der Klick öffnet
  die Rückfrage `AccountDeletionPrompt`, dieselbe wie im Kontextmenü der Seitenleiste (Kontoname, Zahl der Buchungen,
  Hinweis auf Belege, Depotpositionen und den Bankzugang beim letzten Konto). Erst **Löschen** löscht, **Abbrechen** ändert
  nichts. Das Löschen wirkt sofort und ohne Sichern; andere ungesicherte Eingaben im Dialog gehen verloren (die Rückfrage sagt „unwiderruflich“, ein eigener Hinweistext unter der Schaltfläche entfällt). Der Kern löscht
  nur gespeichert archivierte Konten, deshalb ruft `AppModel.deleteAccount(_:archiveFirst: true)` intern
  `setAccountArchived(true)` und `deleteAccount` nacheinander auf (das Archivieren ist in der Oberfläche nicht sichtbar;
  schlägt das Löschen fehl, bleibt das Konto archiviert). Danach schließt der Dialog, die Auswahl wechselt auf „Alle Konten“.
  Die Rückfrage ist ein System-Dialog und wird nie in Problemberichten abgebildet, daher braucht sie kein `.sensitive()`.
- **Kontenauswahl nach dem Löschen:** Bei einer Bankverbindung mit weiteren Konten steht der gelöschte
  Eintrag zunächst auf **Aus**. Bestätigt ein vollständiger Abruf, dass die Bank dieses Konto nicht mehr
  anbietet, verschwindet es aus der Auswahl. Beim erneuten Einschalten legt der nächste Abruf ein frisches
  Konto mit den aktuellen Daten der Bank an. Die gelöschte lokale Historie bleibt gelöscht.
- **Startsaldo:** Leeres Feld entfernt den Startsaldo, sonst wird der Betrag mit dem bisherigen Stichtag gespeichert.
  „Stichtag und Kalibrierung …“ schließt den Dialog und öffnet das bisherige Startsaldo-Sheet (`OpeningBalanceSheet`)
  mit Stichtag, Kalibrieren und Vorschau; nicht gesicherte Eingaben im Dialog gehen dabei verloren.
- Eigene Felder für Bankleitzahl, BIC, Anschrift des Kontoinhabers und benutzerdefinierte Felder gibt es noch nicht
  (dafür wäre ein neuer Schema-Schritt in `girocrab-core` nötig).

## Regeln für Änderungen

- Neue Stammdaten eines Kontos kommen als Zeile in den Dialog, nicht als neuer Menüeintrag.
- Personenbezogene Werte tragen `.sensitive()`, Beträge `.sensitive(.amounts)` (siehe `CLAUDE.md`, „Sensitive UI“).
- Popover und Sheets laufen über `capturablePopover` / `capturableSheet`.
- Breiten, die Text halten, gehen über `macFrame`.
