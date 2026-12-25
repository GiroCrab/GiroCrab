# ING: Dokumente aus der Post-Box (#1465)

Die ING bietet Kontoauszüge nicht per FinTS an (`HKEKA`, `HKEKP` und `HKKAA` fehlen). Umsätze und Salden kommen
weiter per FinTS, die PDF-Dokumente aus der Post-Box des Online-Bankings. Diese Schnittstelle ist **inoffiziell**: Die
Bank kann ihre Seiten jederzeit ändern, und die Nutzung kann gegen ihre Bedingungen verstoßen. Der Abruf ist deshalb
standardmäßig ausgeschaltet.

## Einschalten

1. Die ING per FinTS einrichten (BLZ 50010517).
2. In den Einstellungen dieses Bankzugangs zuerst „Dokumente abrufen“ einschalten. Solange das aus ist, sind
   der Schalter „Post-Box abrufen“ und der Abrufknopf gesperrt.
3. Unter „Post-Box“ den Schalter „Post-Box abrufen“ einschalten.
4. „Post-Box jetzt abrufen“ wählen oder den nächsten Abruf abwarten. Die Anmeldung in der ING App freigeben.

Danach lädt GiroCrab die Post-Box höchstens einmal pro Woche mit. Jeder Abruf braucht eine eigene Freigabe, zusätzlich
zu der für FinTS.

## Was geladen wird

- Beim ersten Abruf alles, was die Post-Box zeigt (bis zu 10 Jahre), danach nur das Neue mit einer Woche Überlappung.
- Alle Post-Boxen des Zugangs, auch die von Gemeinschaftskonten.
- Gespeicherte Dokumente werden nicht noch einmal geladen. Jeder Download markiert das Dokument bei der Bank als
  gelesen.
- Das Konto ergibt sich aus der IBAN oder Kontonummer in der Zeile, sonst aus dem PDF. Bei Wertpapierdokumenten kann
  GiroCrab auch das einzige Depot des Zugangs zuordnen, wenn Zeile und PDF keines nennen; bitte diese Zuordnung prüfen.
  Ohne eindeutigen Treffer bleibt das Dokument ohne Konto und lässt sich von Hand zuordnen.

## Grenzen

- Die Freigabe geht nur über die ING App.
- Zeigt die Bank nach der Anmeldung eine Zustimmungsseite, bricht der Abruf ab. GiroCrab bestätigt sie nie. Einmal im
  Browser anmelden, dann erneut abrufen.
- Verteilt die Bank eine lange Liste auf mehrere Seiten, bricht der Abruf ab, statt Dokumente auszulassen. Blättern ist
  noch nicht umgesetzt. Dasselbe gilt, wenn GiroCrab keine Zeile erkennt und die Seite nicht sagt, dass sie leer ist.
- Lässt sich ein Dokument nicht laden, versucht GiroCrab es bei den nächsten Abrufen erneut. Nach drei Fehlversuchen
  gilt die Post-Box auch ohne dieses Dokument als abgerufen.
- Scheitert die Post-Box, laufen Umsätze und Salden per FinTS trotzdem. Der Grund steht als Warnung am Abruf.

Technik: `girocrab-core/src/connectors/ing_postbox.rs`, Entwurf: [plans/ing-postbox-konzept.md](plans/ing-postbox-konzept.md).
