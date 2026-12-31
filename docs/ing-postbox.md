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
4. „Post-Box jetzt abrufen“ wählen, das speichert die Einstellungen mit. Oder „Speichern“ wählen und den nächsten
   Abruf abwarten. Die Anmeldung in der ING App freigeben.

Danach lädt GiroCrab die Post-Box höchstens einmal pro Woche mit. Jeder Abruf braucht eine eigene Freigabe, zusätzlich
zu der für FinTS. Zuerst ruft GiroCrab Umsätze und Salden per FinTS ab, danach fragt es nach der Freigabe für die
Post-Box. Bleibt sie fünf Minuten aus oder lassen Sie sie aus, fehlen nur die Dokumente.

## Was geladen wird

- Beim ersten Abruf alles, was die Post-Box zeigt (bis zu 10 Jahre), danach nur das Neue mit einer Woche Überlappung.
- Alle Post-Boxen des Zugangs, auch die von Gemeinschaftskonten.
- Gespeicherte Dokumente werden nicht noch einmal geladen. Jeder Download markiert das Dokument bei der Bank als
  gelesen.
- Das Konto ergibt sich aus der IBAN oder Kontonummer in der Zeile, sonst aus dem PDF. Hat der Zugang ein Depot, geht
  ein Wertpapierdokument nur an das Depot, dessen Nummer dort steht; hat er keins, an das eine Konto, das dort genannt
  ist. Nennt die Zeile ein Konto oder das PDF eine Depotnummer, die der Zugang nicht hat, bleibt ein Wertpapierdokument
  ohne Konto, auch in einem Zugang ohne Depot. Ohne eindeutigen Treffer bleibt das Dokument ohne Konto und lässt sich
  von Hand zuordnen (Belege › „Ohne Konto“).

## Grenzen

- Die Freigabe geht nur über die ING App.
- Zeigt die Bank nach der Anmeldung eine Zustimmungsseite, bricht der Abruf ab. GiroCrab bestätigt sie nie. Einmal im
  Browser anmelden, dann erneut abrufen.
- Verteilt die Bank eine lange Liste auf mehrere Seiten, lädt GiroCrab aus dieser Post-Box nichts. Blättern ist noch
  nicht umgesetzt. Dasselbe gilt, wenn GiroCrab keine Zeile erkennt und die Seite nicht sagt, dass sie leer ist. Die
  übrigen Post-Boxen werden geladen, der Abruf warnt und versucht es beim nächsten Mal wieder.
- Lässt sich ein Dokument nicht laden, versucht GiroCrab es bei den nächsten Abrufen erneut. Nach drei Fehlversuchen
  gilt die Post-Box auch ohne dieses Dokument als abgerufen.
- Scheitert die Post-Box, laufen Umsätze und Salden per FinTS trotzdem. Der Grund steht als Warnung am Abruf.

Technik: `girocrab-core/src/connectors/ing_postbox.rs`, Entwurf: [plans/ing-postbox-konzept.md](plans/ing-postbox-konzept.md).
