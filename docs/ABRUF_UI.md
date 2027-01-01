# Abruf-Fenster („Alle abrufen“)

Gilt für macOS und iOS/iPadOS (`GiroCrabUI/SyncRunSheet.swift`, Zustand in `SyncRun.swift`,
Ablauf in `AppModel+Sync.swift`). Linux zeigt den Abruf mehrerer Bankzugänge noch mit
einzelnen Fenstern und der Angabe „Bankzugang 2 von 5“.

## Wann es erscheint

„Alle abrufen“, „Konten abrufen“ einer Gruppe und „Ausgewählte Konten abrufen“ (mehrere Konten
mit ⌘/⇧-Klick, macOS) öffnen das Fenster, sobald mehr als ein
Bankzugang beteiligt ist. Es bleibt für den ganzen Lauf offen. Der Abruf eines einzelnen
Zugangs oder Kontos und die automatischen Abrufe im Hintergrund behalten ihre bisherigen
Fenster und Hinweise.

## Aufbau

- **Kopf:** „Abruf läuft“ mit „noch X von Y“ und einem Fortschrittsbalken über die erledigten
  Zugänge. Am Ende steht dort „Abruf abgeschlossen“ mit „4 abgerufen · 1 übersprungen ·
  1 mit Fehler“. Genannt wird nur, was vorkam.
- **Liste:** Jeder Zugang des Laufs erscheint in der Reihenfolge des Abrufs mit Logo, Name
  (`.sensitive()`) und einer Statuszeile. Sie scrollt, wenn sie mehr Platz braucht, als
  neben der Eingabe frei ist.
- **Eingabe:** Unter der Liste stehen PIN-Abfrage, fehlende Angaben oder TAN/Freigabe des
  laufenden Zugangs. Es sind dieselben Ansichten wie beim Einzelabruf, ohne eigene Angabe
  „Bankzugang X von Y“ und ohne eigenes „Alle abbrechen“. Läuft ein Zugang ohne Eingabe,
  steht dort „<Name> wird abgerufen …“. Am Ende folgt ein Satz zum Ergebnis.
- **Browser-Anmeldungen** (Trade Republic, Portale wie Amazon oder FNZ, eine Bank, die eine
  verlangt) öffnen sich als Fenster über dem Abruf-Fenster. Ihr „Abbrechen“ überspringt den
  Zugang. Als abgerufen zählt er nur, wenn danach ein Abruf lief oder das Browser-Fenster einen
  Import gemeldet hat (`webLoginImportedInSyncRun`, Pflicht für jedes Portal-Fenster); jedes
  andere Schließen ergibt „Browser-Fenster ohne Abruf geschlossen“. Was ein Import ausgelassen
  hat, steht als Hinweis in der Zeile.
- **Fußzeile:** Während des Laufs „Alle abbrechen“ links. Rechts steht „Überspringen“, solange
  keine Eingabe ein eigenes hat. Am Ende steht dort nur „Fertig“ (Standardtaste). Ist alles ohne Fehler, Überspringen und Hinweis abgerufen, schließt sich das Fenster nach 1,5 s von selbst.

## Zustände eines Zugangs

| Zustand | Symbol | Statuszeile |
|---|---|---|
| wartet | leerer Kreis | „Wartet“ |
| läuft | Aktivitätsanzeige | „Wird abgerufen …“, „Wartet auf Freigabe“, „TAN erforderlich“, „Anmeldung erforderlich“, „Angaben fehlen“, „Anmeldung im Browser-Fenster“ |
| fertig | grüner Haken | „12 neue Buchungen“ und, falls vorhanden, was sonst der Hinweis nach dem Abruf sagt (neue Konten, unvollständige Historie, Postbox) |
| übersprungen | Vorspul-Symbol | Grund: „Von Ihnen übersprungen“, „Abruf abgebrochen“, „Wegen Sicherheitssperre übersprungen“, „Während eines Auftrags ist kein Abruf möglich …“, eigener Ablauf (Advanzia), Datei-Import, Bitcoin Core über iCloud |
| Fehler | rotes Kreuz | Fehlermeldung (auswählbar) |

## Fehler, Abbruch, Wiederholen

- Ein Fehler beendet nur seinen Zugang. Die Zeile zeigt ihn, und der Lauf geht ohne Halt mit
  dem nächsten Zugang weiter. Eine Fehlermeldung, die den Lauf anhält, gibt es nicht mehr.
- Fehler, auf die eine Eingabe antwortet (fehlende Angaben, Browser-Anmeldung, abgelaufene
  Trade-Republic-Sitzung), öffnen diese Eingabe im Fenster. Deren „Überspringen“ lässt den
  Zugang aus.
- „Erneut versuchen“ steht bei Fehlern und bei Zugängen, die die Nutzerin oder der Nutzer
  übersprungen hat. Während des Laufs reiht es den Zugang hinten ein, nach dem Ende startet
  es ihn sofort. Das Fenster läuft dann weiter.
- Was ein Fehler zusätzlich anbietet (eine andere FinTS-Registrierung, die eigene eintragen),
  erscheint nach dem Ende in der Zeile. Ein Klick schließt das Fenster und führt es aus.
- „Alle abbrechen“ beendet den laufenden Abruf und markiert alle offenen Zugänge als
  „Abruf abgebrochen“. Das Fenster bleibt mit dem Ergebnis stehen. Ein „Erneut versuchen“
  startet erst, wenn der Bankdialog des abgebrochenen Zugangs beendet ist. Ein Zugang, der
  gerade noch auf die Prüfung der Sicherheitssperre wartete, startet danach nicht mehr.
- Zusatzaktionen eines Fehlers behalten keine eingegebene PIN; ein erneuter Versuch fragt sie
  wie gewohnt ab, sofern sie nicht gespeichert ist.
- Eine Sicherheitssperre für einen Zugang überspringt ihn, eine Sperre für alle überspringt
  alle offenen Zugänge. Den Grund nennt die Zeile.
- Das Sperren des Tresors schließt das Fenster sofort.
- Das Fenster lässt sich vor dem Ende nicht schließen, weder per Esc noch per Wischgeste.
- Automatische Abrufe ruhen, solange der Lauf nicht zu Ende ist. Zeigt das Fenster nur noch das
  Ergebnis, laufen sie wieder und ändern die Liste nicht. „Erneut versuchen“ und Zusatzaktionen
  warten, bis ein gerade laufender automatischer Abruf fertig und sein Bankdialog beendet ist.
  „Alle abbrechen“ beendet auch ihn.
- Automatische Abrufe holen alle fälligen Zugänge direkt nacheinander, ohne Fenster (#1997). Ein
  Fehler oder eine verlangte Freigabe beendet nur den einen Zugang. Ein selbst gestarteter Abruf
  kommt als Nächster dran, die übrigen fälligen Zugänge folgen dann beim nächsten Durchgang
  (alle 15 Minuten).
- „Abruf unterbrechen“ in einem Auftragsformular beendet den Lauf und nimmt das Fenster weg. Ist das
  Formular zu und der Ausgang des Auftrags gelesen, kommt es wieder und holt nur die Zugänge, die noch
  fehlen. Ein Abruf, den der Nutzer selbst startet oder abbricht, oder das Sperren des Tresors verwirft
  diese Wiederholung. Ein Abruf, den die App von sich aus startet (nach einem neuen Dauerauftrag oder
  Bankzugang), tut das nicht.

## Ein weiterer Abruf, während schon einer läuft

Es läuft immer nur ein Abruf, denn alle teilen sich ein TAN-Fenster (#4388). Das gilt für jeden
Weg: Einstellungen, „Speichern & abrufen“, Seitenleiste, neuer Bankzugang, „Neu verbinden“.

- Ein weiterer Zugang wartet, bis der laufende fertig ist. Ein Hinweis sagt es: „<Name> wird
  abgerufen, sobald der laufende Abruf fertig ist.“ Nach seiner PIN wird erst gefragt, wenn er
  an der Reihe ist.
- Läuft „Alle abrufen“, kommt er ans Ende der Liste und steht dort als „Wartet“. Einen Zugang,
  der im Lauf noch wartet oder schon abgerufen ist, holt der Lauf nur einmal. Einen
  übersprungenen oder fehlgeschlagenen holt er am Ende noch einmal. „Alle abbrechen“ beendet
  auch diese Wünsche.
- „Alle abrufen“ beginnt nicht, solange ein einzelner Abruf läuft, nach seiner PIN fragt oder
  ein weiterer wartet.
- Klicks, während GiroCrab noch die Sicherheitssperre prüft, gelten in ihrer Reihenfolge. „Alle abrufen“ nimmt
  Zugänge mit, die kurz davor oder danach einzeln angeklickt wurden. Wird der Lauf abgelehnt, weil inzwischen ein
  Auftragsformular offen ist, kommen die davor angeklickten trotzdem. Kommt etwas davor, das der Lauf nicht
  mitbringt (Kontoauszüge, Postbox, ein einzelnes Konto, ein ausgenommener Zugang), beginnt kein Lauf: Seine Zugänge
  folgen einzeln, ohne Abruf-Fenster und ohne „Alle abbrechen“: „Abbrechen“ beendet nur den Abruf, der gerade läuft,
  und der nächste folgt. Kontoauszüge und Postbox, die erst nach „Alle abrufen“ angeklickt wurden,
  entfallen, wenn der Lauf ihren Zugang enthält.
  Advanzia ist davon ausgenommen: Seine Kontoauszüge beginnen neben den anderen Abrufen, auch neben einem Lauf. Ein Klick
  auf den Advanzia-Zugang während der Prüfung beginnt neben dem Lauf, wartet aber auf einen einzelnen Abruf. Fragt
  Advanzia etwas, ersetzt das Fenster dafür das des Laufs, bis es geschlossen ist. Läuft der
  Lauf beim Klick schon, kommt der Zugang in dessen Fenster und wird dort übersprungen („bitte einzeln abrufen“).
  Der Klick auf den Zugang ersetzt den auf seine Kontoauszüge, gleich in welcher Reihenfolge, und bringt sie für die
  letzten 24 Monate mit.
  Es gibt nur einen Advanzia-Abruf zugleich. Von Klicks für zwei Advanzia-Zugänge während der Prüfung bleibt einer,
  ohne Hinweis auf den anderen: von zwei ganzen Zugängen der zuletzt angeklickte, von zweimal Kontoauszügen die zuerst
  angeklickten, sonst der ganze Zugang.
- Außerhalb eines Laufs können mehrere warten. Sie folgen in der Reihenfolge der Klicks, auch
  Umsätze und Kontoauszüge desselben Zugangs. Derselbe Knopf zweimal zählt einmal. Die PIN im
  offenen Fenster gilt nur für den Abruf, der nach ihr gefragt hat.
  „Abbrechen“ beendet nur den Abruf, dessen Fenster offen ist. Der nächste kommt, sobald
  die Sitzung bei der Bank beendet ist, nach einem Fehler, sobald die Meldung geschlossen ist.
  „Eigene Registrierung eintragen …“ in dieser Meldung beendet auch die wartenden Abrufe.
- „Erneut versuchen“ holt dasselbe noch einmal: auch Kontoauszüge, Postbox oder ein einzelnes Konto.
  Im Fenster eines beendeten Laufs beginnt der Lauf nicht neu, solange ein solcher Wunsch wartet, ein
  einzelner Abruf nach seiner PIN fragt oder die Sitzung eines abgebrochenen noch schließt: Der Zugang
  kommt einzeln danach, und der Hinweis von oben sagt es.
- Ein zweiter Klick auf den Zugang, der gerade abgerufen wird, startet keinen zweiten Abruf.
- Eine TAN, eine Statusabfrage, „TAN auslassen“ und „Abbrechen“ gehen nur an den Abruf, der
  gefragt hat. Jede neue Frage beginnt mit einem leeren Feld.
- Advanzia hat ein eigenes Fenster und eine eigene Anmeldung: Andere Abrufe warten nicht darauf.
  „Anmelden & Abrufen“ in den Einstellungen eines Portals öffnet dessen Browser-Fenster ohne zu warten.

### Während eines Auftrags

- „Abruf unterbrechen“ hält auch die wartenden Abrufe an. Neben dem Auftrag startet keiner von ihnen. Danach
  kommen alle in derselben Reihenfolge zurück, jeder mit dem, wofür er angefordert war. Was inzwischen
  gelöscht wurde, entfällt.
- Ausnahme: Startet die Nutzerin oder der Nutzer vorher selbst einen Abruf oder bricht einen ab, entfällt die
  ganze Wiederholung, auch für die Zugänge, die nur gewartet haben.
- Nach einem Lauf kommen zuerst dessen offene Zugänge. Was außerhalb des Laufs wartete, kommt einzeln, sobald
  das Fenster des Laufs geschlossen ist.
- Der Auftrag lässt sich erst freigeben, wenn die Sitzung des unterbrochenen Abrufs beendet ist, und auch die
  eines davor abgebrochenen. Nach dem Sperren des Tresors gilt das nicht.

## Was es ersetzt

Pro Zugang gibt es keinen Hinweis (Toast) mehr. Auch der Sammelhinweis „Übersprungen: …“
am Ende entfällt. VoiceOver liest am Ende die Zusammenfassung vor. Die Kontenauswahl für
neue, doppelt gelieferte Konten erscheint erst nach „Fertig“.

## Datenschutz (Problem melden)

Das Fenster ist ein `.capturableSheet`. Namen der Zugänge und Detailzeilen (sie können
Kontonamen nennen) tragen `.sensitive()`, die Zahl neuer Buchungen `.sensitive(.amounts)`.
Status, Fehlermeldungen und Logos bleiben sichtbar.

## Prüfen

```
swift run GiroCrabMac --demo-seed --demo-sheet sync-run --screenshot /tmp/abruf.png
swift run GiroCrabMac --demo-seed --demo-sheet sync-run-done --screenshot /tmp/abruf-ende.png
swift run GiroCrabMac --demo-seed --demo-sync --redact --screenshot /tmp/abruf-tan.png
```
