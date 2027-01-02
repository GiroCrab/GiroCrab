# MT940-Buchungen beim Einzelabruf prüfen

Für [#1834](https://github.com/GiroCrab/GiroCrab/issues/1834) lässt sich prüfen, mit welchem Kennzeichen eine Bank eine Buchung liefert und welches Vorzeichen der Parser daraus liest. Die Diagnose ist standardmäßig aus. Sie verändert weder die Buchungen noch den Abrufzeitraum.

## Einmaliger Test auf dem Mac

Voraussetzung ist eine Mac-Fassung mit dieser Diagnose und einem eingerichteten FinTS-Zugang. GiroCrab vollständig beenden. Im Terminal unter zsh den folgenden Block starten. Die verdeckte Eingabe erfolgt erst nach der Aufforderung, damit die Suchwerte nicht in der Shell-Historie stehen.

```zsh
(
  printf 'Buchungstag und Centbeträge eingeben: '
  IFS= read -rs probe || exit 1
  printf '\n'
  GIROCRAB_DEPOT_DEBUG=1 GIROCRAB_MT940_PROBE="$probe" \
    /Applications/GiroCrab.app/Contents/MacOS/GiroCrabMac
)
```

Beispiel mit erfundenen Daten für 7,43 € und 8,04 € am 31.12.2024

```text
2024-12-31:743,804
```

Den **Buchungstag** verwenden. Nach dem Doppelpunkt folgen ein bis acht verschiedene positive Centbeträge ohne Vorzeichen und Leerzeichen. Beide Vorzeichen werden erfasst. Die Werte stehen während des Testlaufs in der Prozessumgebung. Diese nicht weitergeben.

1. In der Seitenleiste nur das betroffene Euro-Konto abrufen. Die Zusatzdiagnose greift bei MT940 (`HIKAZ`) für genau das ausgewählte Konto. Sie bleibt bei Gesamtabrufen und anderen Formaten aus.
2. GiroCrab anschließend beenden. Beim normalen Start ohne die Variablen ist die Diagnose wieder aus.
3. Nur die neuen Zeilen dieses Laufs in `$TMPDIR/girocrab-depot-debug.log` mit `fints HIKAZ probe=` ansehen. Das Protokoll kann ältere Einträge enthalten. Der vorangestellte Tag ist der Logtag.

## Ergebnis lesen

```text
fints HIKAZ probe=1 entries=2 1x[C ref=NONREF details=no sign=positive] 1x[D ref=NONREF details=yes sign=negative]
fints HIKAZ probe=2 entries=0
```

- `probe` nummeriert die Suchbeträge in Eingabereihenfolge. `invalid` bedeutet, dass der gesamte Filter verworfen wurde.
- `entries` zählt alle passenden, lesbaren Zeilen. Gleiche Merkmale stehen mit ihrer Anzahl zusammen. Null Treffer gelten nur für die gerade gelieferte Antwort.
- `C`, `D`, `RC` oder `RD` ist das Kennzeichen im Feld `:61:`. `sign` ist das tatsächlich geparste Vorzeichen. `ref` unterscheidet leere Referenzen, Platzhalter und sonstige Referenzen. `details=yes` bedeutet, dass ein Feld `:86:` folgt, auch wenn es leer ist.

Für eine Rückmeldung reichen die geprüften Diagnosezeilen ohne Logdatum. Keine Suchwerte, Kontoauszüge, Rohantworten oder vollständigen Protokolle veröffentlichen. Aus `NONREF` allein lässt sich nicht ableiten, ob eine Buchung eine Belastung, Gutschrift oder die Aufhebung einer Vormerkung ist.
