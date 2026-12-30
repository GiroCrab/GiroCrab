# DAB-Abruf (macOS)

Gilt für `GiroCrabUI/DABImport.swift` und den DAB-Zugang in
`ConnectionsUI.swift`. Technische Schnittstelle: [DAB-Connector](dab-connector.md).

## Einstieg und Anmeldung

Der DAB-Zugang öffnet den eigenen Abrufdialog. Beim ersten Schnellabruf werden
Zugangsnummer und Identifier abgefragt; das Speichern im lokalen Schlüsselbund
ist optional und erfordert den datenschutzgeschützten macOS-Schlüsselbund.
Ist dieser nicht verfügbar, bleibt die manuelle Anmeldung ohne Speicherung möglich.
Alternativ kann die Anmeldung direkt auf der Bankseite erfolgen.
Der Schnellabruf zeigt den Anmeldefortschritt und die SecurePlus-Freigabe in einer
kompakten Ansicht der Original-Bankseite. Bei nicht eindeutig erkannten
Bedienelementen oder nicht eindeutig beschrifteten Anmeldefeldern fällt der
Schnellabruf auf die vollständige Bankseite zurück. Das gilt auch für Hinweise
auf Zahlungs- oder Auftragsfreigaben, unbekannte versteckte Formularfelder
oder eine nicht eindeutige Anmelde-Schaltfläche. Zugangsdaten werden erst
nach Prüfung der Anmelde-Schaltfläche in das Formular eingesetzt. Manuell korrigierte oder
nicht nachweislich automatisch abgesendete Zugangsdaten werden nicht für
den nächsten Schnellabruf gespeichert. Die TAN wird im Bankformular eingegeben, nicht in einem GiroCrab-Eingabefeld.

## Abruf und Ergebnis

- „Alle synchronisieren“ ruft Kontoumsätze für die letzten 30 Tage sowie ganze
  Depotbestände ab; deshalb gibt es in den Zugangseinstellungen keinen
  allgemeinen Historienzeitraum für DAB.
- „Auswahl synchronisieren“ übernimmt nur die geöffnete Übersicht mit dem auf
  der Bankseite gewählten Zeitraum.
- Die Depotvorschau zeigt bis zu 100 Positionen; der eigentliche Abruf übernimmt
  weiterhin den gesamten Bestand. Die automatische kompakte Freigabeansicht
  bei manueller Anmeldung wird höchstens fünf Minuten beobachtet; danach
  bleibt die Original-Bankseite verfügbar.
- Fortschritt und Ergebnis erscheinen im Dialog; bereits abgeschlossene Importe
  bleiben bei einem Abbruch erhalten. Auch bei einer während des letzten
  lokalen Abschlusses eintreffenden Sicherheitssperre wird der Bankkontakt
  sofort beendet; der Dialog wartet nur noch auf das bereits begonnene
  lokale Schreibergebnis und meldet es korrekt.
- Der gesamte Zugang gilt erst als aktuell, wenn der vollständige Abruf
  erfolgreich war. Bei einem Teilabruf bleibt ein unvollständiger Sammelabruf
  als solcher erkennbar. Sind sämtliche erfassten Produkte bewusst
  ausgeschlossen und existiert kein aktives bekanntes Konto mehr, wird der
  Zugang übersprungen (kein neuer Aktualisierungszeitpunkt).
- Die gespeicherte Anmeldung kann im Dialog gelöscht werden. Nach einem nicht
  bestätigten automatischen Versuch sind erneute Zugangsdaten oder die manuelle
  Anmeldung erforderlich. Beim manuellen Abruf werden zur Zuordnungsbestätigung
  die letzten vier Stellen einer gespeicherten Zugangsnummer angezeigt, sofern
  die Nummer länger ist. Sind bereits DAB-Konten bekannt, übernimmt jeder
  Sammelabruf nur bekannte Konto- oder Depotnummern. Schnellabruf-Zugangsdaten
  werden erst nach einem vollständig bestätigten Kontoabruf gespeichert. Neue Produkte
  können einzeln nach Bestätigung ihrer angezeigten Endziffern zugeordnet werden;
  bei der Ersteinrichtung ohne bekannte Konten bleibt der Sammelabruf möglich.
- Nach bestätigter Anmeldung werden maximal 20 Minuten lang neue Produkte oder
  Dokumente automatisch aufgerufen. Bereits gespeicherte Teilergebnisse bleiben
  erhalten; ein Zeitlimit gilt nicht als vollständiger Abruf. Ein bereits
  geöffnetes PDF darf sein begrenztes Download-/Speicherfenster abschließen.


## Postmanager

- Der optionale Sammelabruf durchsucht die aktuellen Filter des Postmanagers
  und öffnet ungelesene Dokumente nacheinander. Dokumente können dabei bei der
  Bank als gelesen markiert werden. Der Ex-ante-Filter überspringt passende
  Titel vor dem Öffnen.
- Manuell geöffnete PDFs werden nur nach Bestätigung des ausgewählten Zugangs
  gespeichert; der automatische Abruf verwendet die gespeicherte Dokumentenauswahl.
  Das PDF-Fenster zeigt den Speicherstatus und lässt sich während eines laufenden
  Imports nicht versehentlich schließen. Die PDF-Vorschau enthält sensible Daten.
- Bei unvollständiger Suche oder fehlgeschlagener Übernahme bleibt der
  Dokumentabruf als unvollständig erkennbar, auch wenn Konten erfolgreich
  aktualisiert wurden. Nach einer Unterbrechung zusätzlich gelesene Dokumente
  prüfen.
