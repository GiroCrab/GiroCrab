# Kategorien prüfen und ordnen (UI-Aufbau)

Diese Seite beschreibt das Blatt „Kategorien prüfen und ordnen“ des Datenbank-Imports (#2260): was es zeigt, was es
nicht tut und welche Regeln für Änderungen gelten. Es gilt für macOS (der Datenbank-Import gibt es nur dort). Linux,
Windows und Android senden keine Änderungen (`category_edits` leer) und zeigen weiter den Hinweis auf nicht eindeutige
Kategorien.

Code: der Hilfstyp `…CategoryTree.swift` (Baum, Konflikte, Änderungen; ohne View-Zustand, Tests in
`…CategoryTreeTests.swift`) und das Blatt `…CategoryTreeEditor.swift` in `GiroCrabApp/Sources/GiroCrabUI/`;
im Core die Vorschau (`categories`, `category_group_paths`) und die Option `category_edits` in `moneymoney_db.rs`.

## Grundprinzip

Die Datenbank kann zwei Kategorien mit demselben Pfad enthalten (etwa „Wohnen › Nebenkosten › Strom“ für die Wohnung
und noch einmal für die Ferienwohnung) oder eine Kategorie mit dem Namen einer Gruppe. Der Import lehnt solche Pfade
ab (#1992), weil eine Buchung, Regel oder Farbe sonst bei der falschen Kategorie landet. Das Blatt löst das vor dem
Import: Jede Kategorie der Datenbank ist eine eigene Zeile (`source_id`), auch Duplikate, und lässt sich einzeln in
eine andere Gruppe verschieben oder umbenennen. Buchungen, Regel, Farbe und Rolle gehen mit.

- Es wird **nichts still umbenannt**: kein automatisches „(2)“. Solange ein Konflikt offen ist, bleibt „Weiter“ im
  Import gesperrt; der Core prüft beim Import erneut und bricht bei einem verbliebenen Konflikt ab.
- Das Blatt ändert nur, wie der Import die Kategorien anlegt. Die Datenbank selbst wird nie geändert.
- Nicht geänderte Kategorien behalten ihren Pfad; nur geänderte gehen als `category_edits` an den Core.

## Einstieg

Im Schritt „Übernahme“, Abschnitt „Daten“, unter dem Schalter „Kategorien und Regeln (N)“: der Knopf
**„Kategorien prüfen und ordnen (N) …“** (N = Kategorien der Datenbank). Rechts daneben rot „Konflikte: K“ oder,
ohne Konflikt, grau „K geändert“. Ist der Schalter aus, verschwindet der Knopf und Änderungen werden nicht gesendet.
Ein mehrdeutiger Pfad, auf dem keine Kategorie der Datenbank liegt (etwa die Umbuchungs-Kategorie, die es im Tresor
zweimal gibt), lässt sich im Blatt nicht lösen; dafür bleibt der bisherige Hinweistext unter dem Abschnitt.

## Blatt

- Kopf mit Titel und einem Satz, was ein Konflikt ist. Darunter das Häkchen **„Nur Konflikte“** und rechts die Zahl
  der Konflikte (grün „Keine Konflikte“, wenn alle gelöst sind).
- Eine Liste mit einer `DisclosureGroup` je Zielgruppe: zuerst **„Oberste Ebene“** (Kategorien ohne Gruppe), dann die
  Gruppen in der Reihenfolge der Datenbank, eine neue Gruppe am Ende. Alle Gruppen sind anfangs offen. Eine Kategorie,
  die in eine andere Gruppe wechselt, erscheint sofort dort.
- Je Kategorie eine Zeile:
  - Symbol: Ordner, bei Konflikt ein rotes Warndreieck (Hilfetext: warum).
  - **Namensfeld** (`TextField`), bei Konflikt in Rot.
  - Picker **„Gruppe / Objekt“**: „Oberste Ebene“, „Gruppen“ (die Gruppen der Datenbank, auch leere, und die
    aktuellen Zielgruppen), „Objekte (Kontogruppen)“ (die Kontogruppen der Datenbank, etwa ein Haus oder eine
    Ferienwohnung, soweit es keine gleichnamige Gruppe gibt) und **„Neue Gruppe …“** (fragt nach dem Namen;
    Untergruppen mit „›“ trennen).
  - Darunter der **Buchungs-Kontext**, damit sich Duplikate auseinanderhalten lassen: „Buchungen: N“, Zeitraum
    (erste – letzte Buchung), „mit Regel“; die Kontogruppen mit der Zahl ihrer Buchungen (ein Konto ohne Gruppe
    unter seinem Namen); „Häufig:“ mit den drei häufigsten Gegenparteien.
- „Fertig“ schließt das Blatt; die Änderungen bleiben im Import-Dialog, auch wenn die Vorschau neu gelesen wird
  (Ordner der Kontoauszüge). Eine andere Datenbank verwirft sie.

## Konflikte

Namen werden wie im Import ohne Rücksicht auf Groß- und Kleinschreibung und ohne Leerzeichen am Rand verglichen.
Eine Kategorie ist ein Konflikt, wenn

1. ihr Name (oder ein Gruppenname davor) leer ist,
2. eine andere Kategorie denselben Zielpfad hat,
3. ihr Zielpfad der Pfad einer Gruppe ist (einer Gruppe der Datenbank oder der Gruppe einer anderen Kategorie), oder
4. die Vorschau ihren Pfad (oder eine Gruppe davor) als mehrdeutig gemeldet hat, ohne dass die Datenbank selbst das
   erklärt (gleichnamige Kategorien im Tresor, wenn dessen Baum bleibt; je nach gewählten Konten, #2133).

Fall 4 kann die App nicht nachrechnen; nach einer Änderung prüft der Core beim Import.

## Datenschutz (Problem melden)

Das Blatt wird mit `.capturableSheet` geöffnet und ist damit im Bild eines Fehlerberichts:

- Kategorie- und Gruppennamen (Namensfeld, Picker, Abschnittstitel): `.sensitive(.labels)`.
- Gegenparteien: `.sensitive()`; Kontogruppen bzw. Kontonamen mit ihren Zahlen: `.sensitive([.personal, .amounts])`.
- Zahlen (Buchungen, Kategorien je Gruppe, Konflikte): `.sensitive(.amounts)`.
- Datumsangaben und feste Beschriftungen bleiben sichtbar. Der Dialog „Neue Gruppe“ ist ein Alert und nicht im Bild.

## Prüfen

`swift run GiroCrabMac --demo-seed --demo-sheet moneymoney-db:categories --screenshot /tmp/c.png` öffnet das Blatt über
dem Schritt „Übernahme“ mit erfundenen Daten (zweimal „Strom“, „Abos“ und „ABOS“); `--redact` zeigt die
Datenschutz-Markierungen.
