# Android-Parität

Stand der Android-App (`GiroCrabAndroid/`, `de.girocrab.app`) gegenüber dem Rust-Kern
(`girocrab-core/`) — was heute läuft, was fehlt und in welcher Reihenfolge es dazukommt.

Die Seite ist der dauerhafte Ort für diesen Plan; die einzelnen Arbeitsblöcke stehen als
übernehmbare Issues im Tracking-Issue **#1431**. Zahlen unten wurden gegen `main` (`9aef2917`,
5.12.2026) erhoben, Android-`versionName` ist 0.1.0; nach Umbauten im Client bitte nachziehen.
Was als Nächstes ansteht, steht unten unter „Nächste Schritte" — in der Reihenfolge, in der es
voneinander abhängt.

Die beiden letzten Schreibpfade aus Stufe 2 liegen als PR vor: Splits **#2656**, Einstellungen
**#2657**. Bis zum Merge ist `main` unverändert; die Zahlen unten beschreiben weiterhin `9aef2917`,
die Zahlen der beiden Zweige stehen bei den Schritten.

## Kurzfassung

Seit dem Sammel-MR #1688 hängt die App am Kern. Sie öffnet einen echten Tresor — ausschließlich
lesend — und zeigt acht Compose-Oberflächen (sieben Screens plus Buchungsdetail) mit Daten aus
`girocrab-core`.

- **Native Schicht.** `GiroCrabAndroid/scripts/build-rust-android.sh` übersetzt den Kern mit
  `cargo-ndk` für `arm64-v8a`, `armeabi-v7a` und `x86_64` und erzeugt die Kotlin-Bindings (UniFFI
  über JNA). `jniLibs` und `generated` werden gebaut, nicht eingecheckt. Die CI ruft dasselbe
  Skript auf und prüft, dass die gebaute APK `.so`-Dateien für alle drei ABIs enthält.
- **Tresor.** Die App legt keinen eigenen Tresor an: Sie spielt eine passwortgeschützte
  **Desktop-Sicherung** ein (SAF-Auswahl), erzeugt dabei einen eigenen 32-Byte-Schlüssel, umhüllt
  ihn AES-GCM im `AndroidKeyStore` und entsperrt über `BiometricPrompt` mit `CryptoObject`.
- **Datenabbildung.** `VaultSnapshotMapper` übersetzt Gruppen, Konten, Buchungen, Kategorien, Tags,
  Holdings und Sachwerte in die App-Modelle. Buchungen liest `BookingsPaging.readAll` in Seiten à 1.000
  ab Offset 0, bis die `totalCount` des Kerns gedeckt ist — mit Deckel bei 100 Seiten (100.000
  Buchungen); darüber zeigt die Liste sichtbar „erste X von Y".
- **Schreibpfade (#1430, Stufe 2).** Bearbeitungen im `Own`-Zustand gehen über den Kern: Kategorie,
  Notiz, Geprüft-Häkchen, Tags einer Buchung sowie Tag- und Kategorieverwaltung
  (`OwnVault.setTransactionCategory` usw.). Danach liest die App den Snapshot neu — sie zeigt nie
  einen Wert, den der Tresor nicht hat; ein abgelehnter Schreibzugriff erscheint als Meldung, und
  die Notiz geht beim Verlassen des Feldes an den Kern (wie im Apple-Client), nicht pro Tastendruck.
  Die Demo-Sicherung (`core.demoSnapshot()`) bleibt der einzige Pfad ohne Kern-Handle.
- **Überweisungen.** Seit #1430 (Teil 4) laufen sie über die Kern-Zustandsmaschine, nicht mehr über
  den Speicherabzug: `begin_transfer` prüft Betrag, IBAN, BIC, Name, Verwendungszwecklänge und
  Ausführungsdatum selbst, danach führt die App `start`/`submit_code`/`poll`/`confirm_payee` aus und
  lädt nach dem Ende neu. `start`, `poll`, `submit_code`, `confirm_payee` und `cancel` sind in den
  Bindings `suspend` und deshalb **nicht** über die Reflection-Schicht erreichbar; `NativeVault`
  gibt die typisierte `TransferSession` als `TransferRun` (eigene Typen in `security/TransferFlow.kt`)
  zurück, und ein schlanker Adapter bildet jeden `TransferStep` ab. Die App kennt damit alle
  Ausgänge: Code/photoTAN/Redirect, Push-Freigabe mit Polling, Namensprüfung (Verification of Payee),
  abgelehnte Echtzeitüberweisung (nichts gesendet, Entwurf bleibt) und „Status unklar" (nicht erneut
  senden, Ende-zu-Ende-Kennung zeigen). Der Demo-Tresor hat keinen Kern und bucht weiter lokal — die
  Zeile danach sagt das auch.
- **Offen.** **Bankzugänge als ganze Stufe 3**
  (die Knöpfe „Abrufen"/„Sync" laufen derzeit in leere Lambdas), manuelle Buchungen/Loans/Sachwerte
  (nur Demo), Daueraufträge/Mandate/Kredite über den Kern (3.2b), die Ankündigungen aus der
  signierten Policy-Datei, 3.3 Cursor-Paging, 3.4 Analysesummen und das Lesen des Snapshots
  außerhalb des Main-Threads.
- **Alpha.** Debug-APK als CI-Artefakt; die Release-APK baut derselbe Job nur als
  R8-Smoke-Test und lädt sie nicht hoch. Instrumentierte Tests im Job `android-instrumented`. Das Alpha-Label fällt nach Stufe 2.

## Ist-Stand im Einzelnen

**Native Schicht.** Das Build-Skript baut standardmäßig drei ABIs im Release-Profil; `--debug`,
`--abi`, `--bindings-only` und `--check` decken den Entwicklungsalltag ab. Die Kotlin-Bindings
entstehen aus einem Debug-Build des Hosts, nicht aus der Android-Bibliothek: `profile.release` setzt
`strip = "symbols"`, damit findet `uniffi-bindgen` keine Metadaten in der `.so`. Die Metadaten sind
quellabgeleitet, die Bindings gehören also zur Release-Bibliothek. Gradle liest `src/main/jniLibs`
und `src/main/generated` (`app/build.gradle.kts:38-40`), die ABIs stehen in `abiFilters` (`:17`), JNA
kommt als `aar` (`:63`).

**Schlüssel und Entsperren.** `VaultKeyStore` umhüllt die 32 Byte mit einem AES-GCM-Schlüssel aus
dem `AndroidKeyStore` (`setUserAuthenticationRequired(true)`,
`setInvalidatedByBiometricEnrollment(true)`). `VaultUnlocker` liefert ein `UnlockResult`
(`NoVaultOnDevice`, `KeyInvalidated`, `VaultMissing`, `Unavailable`, `Refused`, `SoftReleased`),
genau einmal je Anfrage; der Prompt ist strikt biometrisch. `VaultMissing` und `KeyInvalidated`
führen zum Import statt in eine Sackgasse. Der Sperrbildschirm fragt also nicht mehr nur Biometrie ab,
sondern schaltet über das `CryptoObject` einen lesbaren Schlüssel frei.

**Import.** Die Auswahl läuft über das Storage Access Framework mit einer eigenen Cachekopie je
Auswahl; ein Abbruch rollt zurück, und es läuft immer nur ein Import — auch über Activity-Neustarts
hinweg. Der umhüllte Schlüssel wird **zuletzt** geschrieben, damit ein abgebrochener Lauf beim
nächsten Start als „nicht eingerichtet" gilt und nicht als „fertig". Ein Null-Byte-Tresor zählt als
fehlend (der Kern würde sonst eine leere Datenbank anlegen). Ein nutzbarer Schlüssel **mit**
Tresordatei wird nie überschrieben.

**Hintergrundwechsel.** `AppUiState.backgroundLocked` sperrt das Fenster, nicht den Tresor:
`VaultUnlocker.releaseSoftLock()` prüft den Schlüssel ohne zweites `open`, `VaultState` bleibt `Own`.

**Tresor-Handle.** Seit #1880 bleibt der geöffnete `OwnVault` für die entsperrte Sitzung im
`AppViewModel` — wie `ownVault` im Apple-Client. `lock()` und das Ende des ViewModels schließen ihn,
der Hintergrundwechsel nicht; eine zweite Übernahme (Import nach dem Entsperren) schließt den
vorherigen Handle. Damit sind `applyRules`, `saveRule`, `previewRule` und seitenweises
`listTransactions` am Kern erreichbar — und seit Teil 2 auch `save_rule`, `apply_rules`,
`apply_rule`, `preview_rule` und `delete_rule` in den Typen des Kerns (`CoreRule`). Seit Teil 3
(#1880) benutzt auch der Regel-Editor diese Aufrufe: Speichern ist `save_rule` + `apply_rule` +
Reload, Löschen `delete_rule` + Reload, die Vorschau ist `preview_rule` (höchstens 200 Treffer) —
einen Matcher in Kotlin gibt es nicht mehr, ebenso wenig die Optionen, die der Kern nicht kennt
(`RuleField.Amount`, `Contains`/`Equals`/`StartsWith`). Weil der Handle
offen bleibt, läuft vor dem
Datei-Export ein `Vault::checkpoint()`: ohne ihn fehlten der Kopie die Frames, die noch im WAL
stehen. Der Schlüssel bleibt damit so lange im Speicher wie die Sitzung — `Zeroizing` wischt beim
Schließen, `mlock` gibt es nicht.

**Datenabbildung.** `VaultSnapshot` hat zwölf Listen; gefüllt werden heute sieben: Gruppen, Konten,
Buchungen, Kategorien, Tags, Holdings und Sachwerte. Die restlichen vier (Regeln, Daueraufträge,
Mandate, Kredite) gehören zu 3.2b; Ankündigungen stammen nicht aus dem Tresor, sondern aus der
signierten `policy/announcements.json` und werden im Own-Snapshot noch nicht geladen. `bookingsTotal` kommt aus `page.totalCount`, die
Seite ist bewusst auf 1.000 begrenzt und ohne `wholeDays`, damit der Kern sie nicht über die Grenze
hinaus verlängert. Holdings übernehmen die Währung ihres Kontos als Kurslabel, die Kostenbasis
ergibt sich aus Wert minus Gewinn, gerundet wird auf Cent; Sachwerte tragen ihr Konto, damit das
Vermögen sie nicht doppelt zählt. `includeInTotal`, Notizen, Tags, `documentCount` und `isTransfer`
werden übernommen. Kategorisierung, Regelanwendung, Saldenhistorie und Suche bleiben im Kern — der
Mapper entscheidet nichts über Geld. Die Empfängervorschläge des Überweisungsformulars rechnet die
App auf `main` noch selbst (`PaymentsScreen.kt`, Filterung nach Name). Mit #2536 (in Review) fallen
sie weg: dann liefert der Kern sie je geöffnetem Tresor (`known_recipients`), sortiert und ohne die
Einträge, die er ausblenden soll.

**Schreibpfade.** Buchungsfelder (Kategorie, Notiz, Geprüft-Häkchen, Tags), Tags, Kategorien,
Regeln und Splits gehen über den Kern und werden nach jedem Schreibzugriff neu gelesen; ein
Fehlschlag erscheint als Meldung (Snackbar, im Detailblatt als Banner über dem Inhalt).
Überweisungen laufen über die Kern-Zustandsmaschine (siehe oben) und buchen im Kern. Einstellungen
liegen im Tresor (`set_setting`/`list_settings`) und werden beim Öffnen gelesen; Geheimnisse trägt
die Liste nicht, `get_setting` gibt sie einzeln her. Beides steckt in den PRs #2656 (Splits) und
#2657 (Einstellungen) und gilt nach dem Merge. Manuelle Buchungen, Loans und Sachwerte mutieren
weiterhin nur den Snapshot im Speicher — und **der nächste Schreibzugriff auf den Kern ersetzt den
Snapshot**, solche Änderungen verschwinden also beim nächsten über den Kern gespeicherten Edit.

## Stufenplan

Vier Stufen statt „Android wie macOS" als ein Ziel. Jede Stufe ist für sich benutzbar.

**Stufe 1 — native Schicht und Lesepfad.** *Erledigt bis auf 3.2b, 3.3 und 3.4 (#1427, #1428,
#1429 über #1688).* Build-Skript,
NDK/UniFFI in der CI, CI-Gate gegen APKs ohne `.so`, Keystore-umhüllter Tresorschlüssel,
`openOwnVault()` über die Bindings, Mapper auf `VaultSnapshot`, Import der Desktop-Sicherung.

**Stufe 2 — Schreibpfade.** *Sechs von sechs Pfaden umgesetzt — Splits (#2656) und Einstellungen
(#2657) in Review (#1430), dazu die Rollenauswahl der Kategorien (#931).* Buchungsfelder,
Tag-/Kategorieverwaltung, Regeln (#2309) und Überweisungen (#2311) gehen über die Kern-API und werden
nach jedem Schreibzugriff neu gelesen (Reload-Disziplin, sichtbare Fehler). Splits und Einstellungen
gehen ebenfalls über den Kern, sobald #2656 und #2657 gemergt sind. Eine Kategorie trägt seit ADR 0003
eine Rolle für die Auswertungen; die App zeigt die vom Kern beschriftete Auswahl und schreibt nur, wenn
sich die Wahl ändert. Ergebnis: die Alpha-Kennzeichnung fällt.

**Stufe 3 — Konten.** *Offen — und der größte Block.*
Bankzugänge über die bestehenden Konnektoren in `girocrab-core/src/connectors/` (FinTS, comdirect,
Trade Republic, Enable Banking, PayPal, Portal-Importer), alles über denselben FFI-Rand — kein eigener
Android-Code. Der Kern kann es bereits (`begin_sync`, `begin_quiet_sync`, `begin_account_sync` in
`girocrab-core/src/connectors/persist.rs`); die App ruft keine dieser Methoden auf. Ein aus dem
Desktop importierter Tresor zeigt auf Android also echte Konten und Buchungen — was fehlt, ist der
**Abruf** neuer Zahlen bei der Bank. Die Aufgaben 3.1 bis 3.4 gehören dagegen zu Stufe 1c
(Issue #1429) und stehen dort.

**Stufe 4 — Rest.** Import/Export, Dokumente, Daueraufträge, Depot.

Nicht vorgesehen: lokale Schnittstelle (Unix-Socket) und MCP-Adapter. Beides ist heute eine
macOS-Funktion (`docs/local-api.md`: „Nur auf dem Mac") und der MCP-Adapter hängt an genau diesem
Socket; für Android ist beides nicht geplant. Technisch ginge ein `LocalServerSocket`, aber ein
zweiter, abweichender Zugang neben dem Desktop wäre eine eigene Schnittstelle mit eigenem
Berechtigungsmodell — das ist eine Produktentscheidung, keine Grenze der Plattform.

## Entschieden

Die drei offenen Fragen aus dem ersten Entwurf sind beantwortet (Antwort des Maintainers im
geschlossenen PR #1375):

1. **Ablage.** Kein Top-Level-`openspec/`-Baum im Repo. Der Plan steht als diese Seite unter
   `docs/`, die Arbeitsblöcke als Issues (siehe `CONTRIBUTING.md` › „Größere Vorhaben &
   Vorab-Spezifikation").
2. **Release-Zug.** Android bleibt in Stufe 1–2 ein eigenes Alpha-APK-Artefakt; macOS hängt am
   Sparkle-Appcast, iOS an App Store/TestFlight. Das Alpha-Label fällt nach Abschluss von Stufe 2.
3. **Stufe 1 nur lesend.** Ja — erst Build-Pipeline, Keystore und Lesepfad stabil, dann Schreibpfade.

## Offene Entscheidungen

**Wiederherstellung für einen auf dem Gerät angelegten Tresor.** Der Import deckt nur Tresore, deren
Schlüssel auf dem Desktop liegt; Android legt keinen eigenen an. Für einen rein mobilen Tresor braucht
es entweder eine beim Einrichten erzeugte Schlüsselkopie, die der Nutzer außerhalb der App verwahrt,
oder die ausdrückliche Ansage „keine Wiederherstellung". Bis dahin darf keine Fehlermeldung einen
Import anbieten, den es nicht gibt.

**Keystore-Invalidierung.** Zwei getrennte Auslöser: `setInvalidatedByBiometricEnrollment(true)`
verwirft den Schlüssel bei **neuer Biometrie** (weiterer Finger, neues Gesicht).
`setUserAuthenticationRequired(true)` bindet ihn an die Gerätesperre: ein **normaler PIN-/Muster-Wechsel
mit der alten PIN** überträgt die User-SID und lässt den Schlüssel nutzbar; unbrauchbar wird er, wenn
die Sperre **ohne die alte PIN** gesetzt oder entfernt wird — Werksreset, Entfernen der
Bildschirmsperre, administratives *untrusted enroll* (AOSP, *Authentication* › Enrollment). Beides ist
gewollt, kostet den Nutzer aber den Schlüssel und damit einen erneuten Import der Desktop-Sicherung.

## Design-Entscheidungen

**Bindings: UniFFI + JNA, kein handgeschriebenes JNI.** Ein handgeschriebener JNI-Rand bräuchte eine
Signatur pro exportierter Funktion (heute **133 `#[uniffi::export]`-Blöcke**, rund 400 Signaturen), die
bei jeder Kern-Änderung mitdriftet. Also `uniffi-bindgen generate --language kotlin` als Build-Schritt.
Verworfen: JNI von Hand, Kotlin-Multiplatform-Ersatz für den Kern (verdoppelt die Geschäftslogik).

**Ein Build-Skript, ein Name.** `app/build.gradle.kts:39` nennt `src/main/jniLibs`, das Skript füllt
genau diesen Pfad; die CI ruft dasselbe Skript auf, damit lokaler und CI-Build nicht auseinanderlaufen.

**Schlüssel: Keystore-umhüllt, Biometrie über `CryptoObject`.** Der 32-Byte-Tresorschlüssel wird mit
einem AES-GCM-Schlüssel aus dem `AndroidKeyStore` umhüllt, der umhüllte Wert liegt in `filesDir`.
Entsperrt wird über `BiometricPrompt` mit `CryptoObject` — ohne Krypto-Freigabe gibt es keinen lesbaren
Schlüssel. Verworfen: `EncryptedSharedPreferences` (abgekündigt, kein Auth-Binding), Klartext in
`filesDir`, Schlüsselableitung aus einem Nutzerpasswort (zweites Geheimnis neben der Gerätesperre).

**Snapshot für die Ansicht, Kern für die Logik.** `VaultSnapshot` bleibt das einzige Format der
Oberfläche; Kategorisierung, Regelanwendung, Saldenhistorie und Suche bleiben im Kern. Sonst entsteht
eine zweite Wahrheit, die zwischen Desktop und Android auseinanderläuft.

## Risiken

- **R8 und JNA.** `buildTypes.release` hat `isMinifyEnabled = true`. UniFFI-Bindings und
  `com.sun.jna` müssen in `proguard-rules.pro` gehalten werden, sonst bricht nur der Release-Build —
  und erst zur Laufzeit beim ersten `Vault`-Aufruf. Deshalb baut die CI zusätzlich die Release-APK als
  Smoke-Test.
- **APK-Größe.** Drei ABIs plus vendortes OpenSSL plus JNA ergeben eine Debug-APK von **88 MB**
  (Artefakt 47,8 MB gepackt). Für die Alpha akzeptabel, für eine Play-Auslieferung ein App Bundle mit
  Splits.
- **Threading.** Öffnen und Abfragen laufen im Kern über eine tokio-Runtime. Das Lesen des Snapshots
  läuft noch im Main-Thread — der eigene Schritt, der die Main-Zustellung mitbauen muss.
- **Keystore-Invalidierung.** Siehe „Offene Entscheidungen": Der Schlüssel geht bei neuer Biometrie und
  bei einer ohne alte PIN geänderten Sperre verloren; der Weg zurück ist der Import der Sicherung.

## Aufgaben

Die 23 Aufgaben standen mit Belegkriterium in vier übernehmbaren Blöcken; Stand heute:

- **Stufe 1a — native Schicht** (5 Aufgaben): erledigt. → Issue #1427
- **Stufe 1b — Tresor und Schlüssel** (6 Aufgaben): erledigt. → Issue #1428
- **Stufe 1c — Datenabbildung** (5 Aufgaben): erledigt bis auf 3.2b, 3.3 und 3.4. → Issue #1429
- **Stufe 2 — Schreibpfade** (4 Aufgaben): umgesetzt — Buchungsfelder, Tag-/Kategorieverwaltung,
  Regeln und Überweisungen laufen über den Kern, Splits (#2656) und Einstellungen (#2657) liegen
  als PR vor, ebenso die Rollenauswahl der Kategorien (#931): `category_role_choices` liefert die
  beschrifteten Einträge, `set_category_role` schreibt die Wahl (dieselbe Wahl erneut schreibt
  nichts, sonst gälte eine nie gewählte Rolle als gewählt). → Issue #1430
- **Abschluss Stufe 1/2:**
  - [x] `SECURITY.md` nennt Android mit Schlüsselablage (Keystore) und Import.
  - [ ] Alpha-Hinweis im README entfernen — nach dem Merge von #2656 und #2657.
  - [ ] Diese Seite nach dem Merge von #2656/#2657 auf den dann aktuellen Stand ziehen.

## Nächste Schritte

In dieser Reihenfolge; jeder Schritt ist ein eigener PR mit CI-Beleg, keiner braucht den vorherigen
zwingend, aber die Reihenfolge ist die mit dem meisten Nutzen je Aufwand.

1. **Splits über den Kern (#1430) — umgesetzt, PR #2656.** `AppViewModel.setSplits` schrieb
   `editBooking { it.copy(splits = …) }`, also nur in den Speicherabzug; der nächste Kern-Schreibzugriff
   löscht das wieder. Der Kern hat den Pfad (`set_transaction_splits`,
   `girocrab-core/src/planning.rs:228`), die Apple-App nutzt ihn (`PlanningUI.swift`), und
   `listTransactionSplits` liefert die Teile zurück. Dazu: Teile nach jedem Schreibzugriff neu lesen,
   Fehler sichtbar machen, ein instrumentierter Test für „Splits überleben den nächsten Kern-Schreibzugriff".
   Der Zweig hat 174 instrumentierte Tests (drei mehr) und 34 über Reflexion erreichbare Kernmethoden
   (zwei mehr: `setTransactionSplits`, `listTransactionSplits`); CI grün.
2. **Einstellungen über den Kern (#1430) — umgesetzt, PR #2657.** Kein `setSetting`/`getSetting` im Android-Client; der Kern
   bietet `set_setting`, `get_setting` und `list_settings` (`girocrab-core/src/vault/settings.rs:386`),
   die Apple-App nutzt sie. Danach fallen die letzten beiden Pfade vom Speicherabzug weg — und die
   Alpha-Kennzeichnung kann fallen. Der Zweig hat 179 instrumentierte Tests (acht mehr) und 38
   über Reflexion erreichbare Kernmethoden (sechs mehr: `listSettings`, `getSetting`, `setSetting`,
   `fintsProductIdMode`, `setFintsProductIdMode`, `fintsProductIdSource`); CI grün.
   Wichtig beim Lesen: `list_settings` liefert die **wirksame** Einstellung, also den gespeicherten
   Wert oder den Standard des Kerns — ein leerer Wert löscht die Zeile und stellt den Standard
   wieder her.
3. **Bankzugänge (Stufe 3).** Schritt 3.1 (Zugänge lesen, anlegen, löschen) liegt als PR #2659 vor;
   der Abruf ist Schritt 3.2 und der größere Teil. Dafür `begin_sync`, `begin_quiet_sync` und
   `begin_account_sync` anbinden, die
   vorhandenen Prompt-/TAN-Pfade der Überweisungs-Session wiederverwenden, Fehler sichtbar machen und
   nach dem Lauf neu lesen. Solange das fehlt, sind „Abrufen" und „Sync" Attrappen — bis dahin sind sie
   besser ausgeblendet als ins Leere zeigend.
4. **3.3 Cursor-Paging (#1429).** Der Kern liefert `list_transactions(filter) -> BookingPage`
   (`girocrab-core/src/vault/bookings.rs:1456`); die App liest den Snapshot in Seiten à 1.000 ab
   Offset 0, bis die `totalCount` des Kerns gedeckt ist (`BookingsPaging.readAll`, Deckel
   `MAX_PAGES = 100` ⇒ 100.000 Buchungen; darüber meldet die Liste den Rest als fehlend). Offen ist
   damit nicht „mehr lesen", sondern der Wechsel auf die Cursor-Seite des Kerns, der den Deckel
   überflüssig macht und den Speicherbedarf planbar.
5. **Rest aus 1c und 4.** 3.2b (Daueraufträge, Mandate und Kredite **schreiben**: gelesen werden
   alle drei längst über den Kern — `listStandingOrders`, `listMandates`, `listManualLoans` —, aber
   kein Android-Aufruf schreibt sie, und Kredite anlegen/ändern mutiert weiter nur den Speicher), 3.4
   (Analysesummen — die Apple-App rechnet sie ebenfalls selbst; ob der Punkt noch gewollt ist, ist eine
   Entscheidung, kein Defekt), Lesen des Snapshots außerhalb des Main-Threads, Ankündigungen aus der
   signierten Policy-Datei, manuelle Buchungen/Loans/Sachwerte.
6. **Danach:** Alpha-APK signiert ausliefern (#2349), damit Obtainium aktualisieren kann.
   Unabhängig von der Parität.

## Belege nachprüfen

```sh
# 133 Blöcke; ein Block auf einem impl exportiert alle seine pub fn
grep -rho '#\[uniffi::export\]' girocrab-core/src | wc -l

# Native Schicht: Skript vorhanden, CI baut drei ABIs und prüft sie in der APK
ls GiroCrabAndroid/scripts/build-rust-android.sh
GiroCrabAndroid/scripts/build-rust-android.sh --check      # ohne NDK: erwarteter Fehlschlag
unzip -l GiroCrabAndroid/app/build/outputs/apk/debug/app-debug.apk | grep -c 'lib/.*/libgirocrab_core.so'   # 3

# CI-Gate gegen APKs ohne native Bibliothek
grep -n 'test "\$count" -eq 3' .github/workflows/android.yml

# Wie viele Kernmethoden die Oberflächen nutzen
git grep -hoE '\bvault\.[a-zA-Z]+\(' -- GiroCrabApp/Sources | sort -u | wc -l   # 184 (Swift)
# Achtung: der Methodenname steht nicht immer in derselben Zeile wie `callWith(`.
# Deshalb über einen Parser zählen (32 auf `main`) statt über grep:
python3 - <<'EOF'
import re, pathlib
s = pathlib.Path("GiroCrabAndroid/app/src/main/java/de/girocrab/app/security/NativeVault.kt").read_text()
names = set()
for m in re.finditer(r'call(?:With|NoArgs)?\(', s):
    lit = re.search(r'"([A-Za-z0-9_]+)"', s[m.end():m.end() + 240])
    if lit:
        names.add(lit.group(1))
print(len(names))   # 32 (Android, Reflexion)
EOF

# Wie viele instrumentierte Tests es gibt
grep -rh '@Test' GiroCrabAndroid/app/src/androidTest | wc -l                       # 171
# nach dem Merge von #2656 und #2657: 182; die Zweige einzeln: 174 (#2656), 179 (#2657)
```

## Herkunft

Der Plan entstand als OpenSpec-Baum in PR #1375 (geschlossen, weil reine Planungsbäume nicht ins Repo
gehören) und liegt hier in der von den Maintainern gewünschten Form: Prosa unter `docs/`, Arbeitsblöcke
als Issues. Erstellt mit Unterstützung eines KI-Agenten (Hermes, Nous Research) auf Basis der Antwort
des Maintainers; der Ist-Stand wurde aus dem Code gelesen, nicht aus dem Changelog. Diesen Stand hat
nach dem Merge von #1688 derselbe Agent aus dem gemergten Code nachgezogen.

Stand 5.12.2026: Zahlen gegen `9aef2917` neu erhoben (133 Export-Blöcke, 184 `vault.*`-Methoden in
Swift, 32 Kernmethoden auf Android, 171 instrumentierte `@Test`-Methoden), „Nächste Schritte" ergänzt.
Die Zahlen stammen aus Werkzeugausgaben, nicht aus dem Changelog.

Nachtrag 6.12.2026: die Schritte 1 und 2 aus „Nächste Schritte" sind als #2656 und #2657 gebaut
(182 Tests und 40 Kernmethoden nach beiden Merges, gemessen auf den Zweigen); Stufe 2 ist damit
vollständig umgesetzt, offen ist nur noch der Merge.
