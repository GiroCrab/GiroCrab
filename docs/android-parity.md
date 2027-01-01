# Android-Parität

Stand der Android-App (`GiroCrabAndroid/`, `de.girocrab.app`) gegenüber dem Rust-Kern
(`girocrab-core/`) und der Apple-Referenz — was heute läuft, was fehlt und was als
Nächstes dran ist.

Die Arbeitsblöcke stehen als Issues im Tracking-Issue **#1431**. Die Messwerte in
dieser Seite beziehen sich auf `main` `e23307ec` (29.12.2026, Android-`versionName`
0.1.0) und wurden direkt aus dem gemergten Code erhoben.

## Kurzfassung

Android hängt seit #1688 am Kern. Die Stufen 1 bis 3 sind bis auf bewusste
Entscheidungen umgesetzt, und die meisten Blöcke aus Stufe 4 ebenfalls:

- **Native Schicht:** NDK/UniFFI-Bau für `arm64-v8a`, `armeabi-v7a` und `x86_64`,
  Debug-APK als CI-Artefakt. JVM-Unit-Tests laufen im CI-Job `android-apk` (der auch die instrumentierten Tests kompiliert), instrumentierte Tests im Job
  `android-instrumented` (bei PRs, die nur den Core ändern, erst nach dem Merge auf `main`).
- **Tresor:** eigener Tresor mit AndroidKeyStore-geschütztem Schlüssel, Pflicht-Dialog
  zur Schlüsselkopie (#3465), Import der Desktop-Sicherung, Export über `write_backup`,
  Tresorverwaltung über `vault_manager` (#3743) und Kaltstart auf dem Biometrie-Gate
  (#3673).
- **Schreibpfade:** Stammdaten, Notizen, Farben, Archiv, Salden, Offline-Buchungen,
  Kategorien, Tags, Regeln, Splits, Vorlagen, Sammelüberweisung, Lastschrift,
  Dauerauftrag, Sprache, Zusammenführen und Ankündigungen laufen über den Kern und
  laden danach den Snapshot neu.
- **Analyse und Buchungsliste:** Kern-Aggregate (`cashflowByPeriod`,
  `listCategoriesFilteredAmount`, `tagTotals`, Budgetfortschritt, KPI-Shares) und
  Keyset-Cursor-Paging (#3878) sind angebunden.
- **Dokumente:** Liste, Suche, Filter, Vorschau, Anhänge, Konto-/Buchungszuordnung,
  Import und Löschen sind vorhanden.

### Was noch fehlt

| Block | Stand 29.12.2026 |
|---|---|
| **4.1 Dokumente** | teilweise — Export in einen gewählten Ordner und die Abruf-Einstellungen je Konto fehlen noch |
| **4.7 Depot in die Tiefe** | offen — Detailansicht/Historie/Sparpläne/Sicherheitsgeschäfte in PR **#3688**; Kursaktualisierung, Overrides, Sachwert-/Krypto-Pflege und Asset-Historien fehlen |
| **3.2b Kredite/Darlehen** | teilweise — Anlegen, Bearbeiten und Löschen manueller Darlehen in PR **#4259**; Daueraufträge, Mandate und Lastschriften sind bereits angebunden |
| **4.8 Sonstiges** | weitgehend — Händler-Historie, Logos/Domain, Sync-Log, Merge, Sprachwahl und Ankündigungen sind da; Dokument-Export fehlt, Kommandopalette/Hilfe sind iOS-Oberflächen ohne Android-Entsprechung |
| **3.4 Analyse-Rest** | Kernanbindung abgeschlossen; der letzte UI-Fallback bei fehlender Kernantwort liegt in PR **#3968** |
| **#3927 Vermögen** | Schritt 1 (echter Depotverlauf, #3940) gemergt; die Vermögensseiten und der Gesamtverlauf folgen als Schritt 2 |
| **#3032 Biometrie** | Entscheidung über einen zweiten Faktor offen; WorkManager wartet darauf |
| **#3996** | auf `main` durch #4028 behoben; Issue ist noch offen und kann nach Abnahme geschlossen werden |

Das Alpha-Label bleibt, bis die verbleibenden Blöcke 4.1–4.8 auf `main` sind.

## Was heute umgesetzt ist

**Native Schicht.** `GiroCrabAndroid/scripts/build-rust-android.sh` baut den Kern mit
`cargo-ndk` für drei ABIs und erzeugt die Kotlin-Bindings. Die CI prüft, dass die APK
`.so`-Dateien für alle drei ABIs enthält; die instrumentierten Tests laufen im selben
Workflow.

**Tresor und Schlüssel.** Der lokale Anlege-Weg (`VaultUnlocker.setup`) erzeugt den
Schlüssel und legt den Tresor über `open` mit Starterkategorien an. Der 32-Byte-Schlüssel
wird AES-GCM im AndroidKeyStore umhüllt; der Pflicht-Dialog sichert die Kopie, der
Import über `importKey` holt sie nach Keystore-Invalidierung zurück. Die
Desktop-Sicherung wird über SAF eingelesen und über `restorePreview` (Rückfrage) und
`restoreConfirmedBackup` beziehungsweise die RAH-10-Rückfrage wiederhergestellt. Benannte Tresore werden über `listVaults`,
`createVault`, `deleteVault` und den Exportweg verwaltet (#3743, #1472).

**Datenabbildung und Schreibpfade.** `VaultSnapshotMapper` bildet Gruppen, Konten,
Buchungen, Kategorien, Tags, Regeln, Daueraufträge, Mandate, Holdings, Darlehen und
Sachwerte aus dem Kern ab. Buchungen lesen mit `BookingsPaging.readAll` über den
Keyset-Cursor des Kerns; der alte 100-Seiten-Deckel ist entfallen. Alle Schreibpfade
laufen über die Kern-API und lesen danach den Snapshot neu; die Demo-Sicherung bleibt
der einzige Pfad ohne Kern-Handle.

**Konten und Gruppen.** Stammdaten, Inhaber, IBAN, Farbe, Art, Archiv, Notiz,
Insgesamt-Einbezug, Eröffnungssaldo und Offline-Korrektur sind angebunden (#3584–#3586);
Konto-Gruppen lassen sich anlegen, umbenennen, verschachteln, einfärben, sortieren,
zuordnen und zusammenführen (#3599).

**Zahlungen.** Überweisungen laufen über die Kern-Zustandsmaschine mit TAN-,
Foto-TAN-, Redirect-, Push- und Namensprüfungswegen. Vorlagen, Sammelüberweisung,
Lastschrift und Dauerauftrag sind angebunden. Geplante Zahlungen, Mandate und
Daueraufträge werden aus dem Kern gelesen und angezeigt.

**Analyse und Buchungsliste.** Die Auswertungsseite und der Monatskopf/die
Top-Kategorien der Buchungsliste nutzen die Kernaggregate; die Kategorie-Wahl auf
Splitbuchungen läuft über `replace_split_with_category`. Die Mehrfachauswahl mit
KPI-Leiste und die Tag-Summen sind gemergt. Der Demo-Modus rechnet weiter lokal, weil
ihm das `Vault`-Handle fehlt.

**Dokumente.** `DocumentsScreen` nutzt `listAllDocuments`, `getDocumentBytes`,
`markDocumentsSeen`, `attachDocumentToAccount`, `attachDocumentToBooking`,
`linkDocument`, `setDocumentAccount` und `deleteDocument`. Die Suche und die Filter
für ungelesen/ohne Buchung werden über den Kern gefiltert. Es fehlen noch der Export
in einen vom Nutzer gewählten Ordner und die Abruf-Einstellungen je Konto.

**Depot und Sachwerte.** Holdings, Depot-Werte und der echte Depotverlauf
(`depotValueHistory`) werden gelesen; die erfundene Kurve ist durch #3940 ersetzt.
Sachwerte werden gelesen und im Demo-Tresor lokal bearbeitet. Die Tiefe (Detailansicht,
Sparpläne, Sicherheitsgeschäfte, Kursaktualisierung, Overrides und Pflege der
Sachwert-/Krypto-Positionen) steht noch aus; PR #3688 liefert einen Teil davon.

**Synchronisation und Sonstiges.** Zugänge lesen/anlegen/ändern, PIN-Verwaltung,
`beginSync`, `beginQuietSync`, `beginAccountSync`, der Stillabgleich im iOS-Zeitplan,
Sync-Log, Händler-Historie, Händler-Domain/-Logo, Zusammenführen von Tresoren,
Sprachwahl und signierte Ankündigungen sind angebunden.

## Stufenplan

| Stufe | Inhalt | Stand |
|---|---|---|
| 1 | native Schicht, Tresor, Datenabbildung | umgesetzt; Rest nur in 3.2b (Darlehen, PR #4259) |
| 2 | Schreibpfade | umgesetzt (#1430) |
| 3 | Konten, Sync, TAN, Sonder-Konnektoren | im Wesentlichen umgesetzt; WorkManager/#3032 und einzelne Sonder-Konnektoren offen |
| 4 | Dokumente, Depot, Pflegefunktionen | 4.2, 4.3, 4.4, 4.5, 4.6 und große Teile von 4.8 umgesetzt; 4.1-Rest und 4.7 offen |

Nicht vorgesehen: lokaler Unix-Socket und MCP-Adapter; beides ist eine
macOS-Funktion und für Android nicht geplant.

## Funktionelle Lücken gegen iOS (Detail)

### 4.1 Dokumente

Vorhanden: Liste mit Kernfilter, Vorschau über `getDocumentBytes`, Markieren als
gelesen/ungelesen, Anhängen an Buchungen oder Konten, Zuordnung aufheben, Import über
SAF und Löschen. Offen: Export der gespeicherten Belege in einen gewählten Ordner
(Kern: `exportDocuments`) sowie die Einstellungen für den automatischen Dokumentabruf
je Konto. Ein reiner Link-Beleg hat keine Datei und wird beim Export übersprungen.

### 4.2 Konten pflegen — umgesetzt

`renameAccount`, `setAccountOwner`, `setAccountIban`, `setAccountIncludeInTotal`,
`setAccountNote`, `setAccountColor`, `setAccountKind`, `setAccountArchived`,
`setAccountOpeningBalance` und `correctOfflineBalance` sind angebunden.

### 4.3 Konto-Gruppen — umgesetzt

Anlegen, Umbenennen, Eltern/Farbe setzen, Konto zuordnen, umsortieren und
zusammenführen laufen über den Kern (#3599).

### 4.4 Zahlungsarten — umgesetzt

Vorlagen (`saveTransferTemplate`/`deleteTransferTemplate`), Sammelüberweisung
(`beginBatchTransfer`), Lastschrift (`beginDirectDebit`) und Dauerauftrag
(`beginStandingOrder`) sind angebunden; die TAN-Schiene aus #2660 wird verwendet.

### 4.5 Buchungspflege — umgesetzt

Buchungstext, Notiz, Geprüft-Häkchen, manuelle Buchungen, wiederkehrend ignorieren/
zurücksetzen, als wiederkehrend markieren (`markBookingRecurring`) und
Kategorie-Vorschläge sind angebunden.

### 4.6 Tags/Kategorien — umgesetzt

Reihenfolge, Umbenennen, Zusammenführen, Farben, Budgets und Vorschläge laufen über
die Kern-API.

### 4.7 Depot und Sachwerte in die Tiefe — offen

Vorhanden: Holdings, Depotwerte, echter Depotverlauf und Sachwertliste. Offen:

- Detailansicht mit Positionshistorie, Sparplänen und Sicherheitsgeschäften
  (PR **#3688**)
- Kursaktualisierung (`refreshAssetPrices`) und Asset-Historien (`assetItemHistory`)
- Klassifikations-Overrides (`setAssetClassOverride`, `setInstrumentOverride`)
- Anlegen/Löschen von Sachwertkonten und Positionen sowie Krypto-Positionen
  (`createTangibleAccount`, `saveAssetItem`, `deleteAssetItem`, `deleteCryptoPosition`)
- manuelle Darlehen bearbeiten/löschen (PR **#4259**)

### 4.8 Sonstiges — weitgehend

Umgesetzt: Händler-Historie, Domain und Online-Logos, Sync-Log, Merge von Tresoren
(`mergeOtherVault`, `mergePeerSnapshot`), Sprachwahl, Ankündigungen, CSV-/XML-/CAMT-/
MT940-Import und Tabellen-Import. Offen bleibt der Dokument-Export (siehe 4.1).
Kommandopalette und Hilfe/Bugreport sind iOS-Oberflächen ohne Kernbedarf; eine
bewusste Android-Lücke ist möglich.

### Technische Punkte

- **3.3 Cursor-Paging:** umgesetzt (#3878); `BookingsPaging` folgt `nextCursor`, bis
  der Kern `null`, eine leere oder eine wiederholte Seite liefert.
- **3.4 Analyse-Rest:** Monatskopf und Top-Kategorien kommen aus dem Kern. Der letzte
  Fallback bei fehlender Kernantwort wird in PR **#3968** behandelt.
- **Vermögen (#3927):** Schritt 1, der echte Depotverlauf, ist über #3940 gemergt.
  Schritt 2 (Seiten Alles/Cash/Wertpapiere/Sachwerte und Gesamtverlauf über
  `wealthHistory`/`assetItemsHistory`) ist noch offen.
- **Biometrie (#3032):** Der Schlüssel hängt am AndroidKeyStore mit
  `AUTH_BIOMETRIC_STRONG`; eine zweite app-eigene Umhüllung als Fallback ist eine
  offene Sicherheitsentscheidung. Daran hängt auch WorkManager als OS-Trigger.

## Nächste Schritte

1. **#3688** (Depot-Detail, Sparpläne, Sicherheitsgeschäfte) und **#3968**
   (Analyse-Fallback) wie vorgeschlagen mergen lassen.
2. **#4259** (manuelle Darlehen anlegen/bearbeiten/löschen) prüfen und mergen.
3. **4.7-Rest:** Kursaktualisierung, Overrides, Asset-Historien und Sachwert-/Krypto-
   Pflege in Android anbinden.
4. **4.1-Rest:** Dokument-Export über einen gewählten Ordner und Abruf-Einstellungen.
5. **#3927 Schritt 2:** Vermögensseiten und Gesamtverlauf.
6. **#3032:** Entscheidung zum zweiten Faktor; danach WorkManager prüfen.
7. **#3996** nach Abnahme schließen; **#3758** (Material-3-RFC) nach Review der
   umgesetzten Änderungen schließen.
8. Signiertes Alpha-APK für Obtainium ausliefern (#2349), unabhängig von der
   Feature-Parität.

## Belege nachprüfen

Die Zahlen erfassen verschiedene Methodennamen in direkten `vault.*(`-Aufrufen und in
den Reflection-Aufrufen von `NativeVault.kt`; typisierte Sitzungsaufrufe wie
`TransferRun`/`SyncRun` zählen nicht mit.

```sh
rev=e23307ec

# 164 #[uniffi::export]-Attribute im Kern
git grep -hE '^[[:space:]]*#\[uniffi::export\]' "$rev" -- girocrab-core/src | wc -l

# 223 verschiedene vault.*-Methoden in der Apple-App
git grep -hoE '\bvault\.[a-zA-Z]+\(' "$rev" -- GiroCrabApp/Sources | LC_ALL=C sort -u | wc -l

# 140 Reflection-Methoden in NativeVault.kt
python3 - "$rev" <<'EOF'
import re, subprocess, sys
path = "GiroCrabAndroid/app/src/main/java/de/girocrab/app/security/NativeVault.kt"
s = subprocess.check_output(["git", "show", f"{sys.argv[1]}:{path}"]).decode("utf-8")
names = re.findall(r'\bcall(?:With|NoArgs)?\(\s*"([A-Za-z0-9_]+)"', s)
print(len(set(names)))
EOF

# 512 instrumentierte @Test-Marker in androidTest
git grep -hE '^[[:space:]]*@Test\b' "$rev" -- GiroCrabAndroid/app/src/androidTest | wc -l
```

Die @Test-Zahl ist die Zahl der Quelltextmarker; parametrisierte Fälle können im Lauf
höher zählen. Für die native Schicht gilt `GiroCrabAndroid/scripts/build-rust-android.sh --check`
und das CI-Gate in `.github/workflows/android.yml`.

## Herkunft

Der Plan entstand als OpenSpec-Baum in PR #1375 und liegt seitdem als diese Seite
unter `docs/`. Die Chronik der Zwischenstände (5.12. bis 25.12.2026) steht in der
Git-Historie dieser Datei. Der Stand 29.12.2026 wurde aus dem gemergten `main`
(`e23307ec`) und den GitHub-Status der genannten PRs neu erhoben; die Zahlen stammen
aus den Kommandos oben, nicht aus dem Changelog. Formuliert mit Hermes Agent
(Nous Research); die Merge-Entscheidung liegt beim Maintainer.
