# Android-Parität

Stand der Android-App (`GiroCrabAndroid/`, `de.girocrab.app`) gegenüber dem Rust-Kern
(`girocrab-core/`) — was heute läuft, was fehlt und in welcher Reihenfolge es dazukommt.

Die einzelnen Arbeitsblöcke stehen als übernehmbare Issues im Tracking-Issue **#1431**.
Die [Messwerte](#belege-nachprüfen) beziehen sich auf `main` am 7.12.2026 (`00f7c3c9`,
Android-`versionName` 0.1.0). Ältere Messungen stehen unter [Herkunft](#herkunft).
Was als Nächstes ansteht, steht unten unter „Nächste Schritte" — in der Reihenfolge, in der es
voneinander abhängt.

Am 7.12.2026 waren Empfängervorschläge (#2536), Splits (#2656), Bankzugänge (#2659),
Kategorierollen (#2727) und der einfache Bankabruf (#2660) auf `main`. Android ruft in diesem
Stand **41** Kernmethoden über die Reflection-Schicht auf (plus die typisierten
Transfer-/Sync-Sessions). Die Apple-App nutzt **187** verschiedene `vault.*`-Methoden. Die
Oberflächengröße: iOS zählt 44 Views, Android sieben Screens. Der PR **#2657** (Einstellungen
über den Kern) war in diesem Stand noch nicht enthalten.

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
- **Offen.** Der Rest von Stufe 3 (Quiet-Sync, Abruf je Konto, Zugang ändern, Sonder-Konnektoren),
  manuelle Buchungen/Loans/Sachwerte (nur Demo), das Schreiben von Daueraufträgen/Mandaten/Krediten
  (3.2b), die Ankündigungen aus der signierten Policy-Datei, 3.3 Cursor-Paging, 3.4
  Analysesummen über den Kern (#3148)
  und das Lesen des Snapshots außerhalb des Main-Threads. Der Gesamtvergleich der Oberflächen
  (iOS 44 Views gegen Android 7 Screens) steht unten unter „Funktionelle Lücken gegen iOS".
- **Alpha.** Debug-APK als CI-Artefakt; die Release-APK baut derselbe Job nur als
  R8-Smoke-Test und lädt sie nicht hoch. Instrumentierte Tests im Job `android-instrumented`. Das Alpha-Label und der Alpha-Hinweis im README bleiben, bis Android Feature-Parität mit iOS hat (Lückenblöcke 4.1–4.8, Tracking-Issue #1431).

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
#1429 über #1688; 3.4 als #3148 gefasst).* Build-Skript,
NDK/UniFFI in der CI, CI-Gate gegen APKs ohne `.so`, Keystore-umhüllter Tresorschlüssel,
`openOwnVault()` über die Bindings, Mapper auf `VaultSnapshot`, Import der Desktop-Sicherung.

**Stufe 2 — Schreibpfade.** *Abgeschlossen bis auf den Merge von #2657.* Splits (#2656),
Empfängervorschläge (#2536) und die Rollenauswahl der Kategorien (#931) sind auf `main`; Buchungsfelder,
Tag-/Kategorieverwaltung, Regeln (#2309) und Überweisungen (#2311) gehen über die Kern-API und werden
nach jedem Schreibzugriff neu gelesen (Reload-Disziplin, sichtbare Fehler). Die Einstellungen (#2657)
liegen als Review vor — ihr Merge schließt die Schreibpfade ab, aber Alpha-Label und Alpha-Hinweis
im README bleiben bis zur Feature-Parität mit iOS.

**Stufe 3 — Konten.** *Teilweise auf main.* 3.1 (Zugänge lesen, anlegen, löschen, #2659) und der
einfache Abruf über `begin_sync` samt TAN-Pfaden (#2660) sind gemergt — ein aus dem Desktop
importierter Tresor kann auf Android jetzt echte Zahlen abrufen. Weiter offen, alles über denselben
FFI-Rand, kein eigener Android-Code (der Kern kann es bereits, `girocrab-core/src/connectors/persist.rs`):

1. **Quiet-Sync.** `begin_quiet_sync` — der Abruf im Hintergrund ohne Prompt, den die Apple-App
   beim Start bzw. nach Zeitplan fährt. Ohne ihn fragt Android bei jedem „Abrufen" aktiv nach.
2. **Abruf je Konto.** `begin_account_sync` — ein einzelnes Konto aktualisieren statt dem ganzen
   Tresor.
3. **Zugang ändern.** `update_bank_connection`, PIN-Hinterlegung (`set_connection_pin`,
   `set_connection_session`) — Zugänge bearbeiten, nicht nur neu anlegen.
4. **Sonder-Konnektoren.** Enable Banking (Verbindungs-App-Auswahl, Login-Liste, Application-Check:
   `add_enable_banking_connection`, `list_enable_banking_aspsps`, `list_enable_banking_logins`,
   `check_enable_banking_application`), comdirect Postbox und Zugangswechsel, Trade Republic
   Historie-Reset, Advanzia, BHW-Dokumente, PayPal — die Apple-App deckt die ab. Vom Anlegen
   her bietet Android Trade Republic und PSD2 (Enable Banking) bereits an, und der Dialog bildet
   seine Auswahl auf Connector-Arten ab (Trade Republic/comdirect nach Name, PSD2 auf Enable
   Banking, sonst FinTS — `BankConnectRequest.connector()`); was fehlt, sind die
   konnektorspezifischen Abläufe dahinter, nicht die Einträge in der Anlage.

**Stufe 4 — Rest.** Import/Export, Dokumente, Depot, und die Pflegefunktionen, die iOS rund um die
Listen hat. Unten unter „Funktionelle Lücken gegen iOS" als Blöcke 4.1 bis 4.8 aufgeschlüsselt.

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
   Sparkle-Appcast, iOS an App Store/TestFlight. Das Alpha-Label fällt erst mit der
   Feature-Parität zu iOS (#1431), nicht schon mit Abschluss von Stufe 2.
3. **Stufe 1 nur lesend.** Ja — erst Build-Pipeline, Keystore und Lesepfad stabil, dann Schreibpfade.

## Funktionelle Lücken gegen iOS

Kernaufrufe am 7.12.2026 (`00f7c3c9`): Apple 187 verschiedene
`vault.*`-Methoden, Android 41 über die Reflection-Schicht plus die typisierten
Transfer-/Sync-Sessions; iOS 44 Views, Android 7 Screens. Die Lücken in nutzer-sichtbaren Blöcken —
jeder Block ist ein eigener PR mit CI-Beleg, die Reihenfolge ist Nutzen je Aufwand:

**4.1 Dokumente (Stufe 4, der größte Lücken-Block).** iOS zeigt und verwaltet Dokumente
(`DocumentsView`): Listen, `getDocumentBytes`, Anhang an Buchungen (`attachDocumentToBooking`,
`listDocumentsForBooking`), als gesehen markieren, zu Konten sortieren, Abruf-Einstellungen,
Refund-Verknüpfungen. Android kennt Dokumente nur als `documentCount`-Feld im Mapper.

**4.2 Konten pflegen.** Umbenennen, Archivieren, Farbe, Symbol, IBAN, Notiz, Insgesamt-Einbezug,
Start-/Offenlegungssaldo und Offline-Saldo-Korrektur (`renameAccount`, `setAccount*`,
`correctOfflineBalance`, `createOfflineAccount` ist da). Aus dem Kern: „die App entscheidet nichts
über Geld" gilt, die Felder gehen direkt in den Tresor.

**4.3 Konto-Gruppen.** `listUserGroups`, `createUserGroup`, `setUserGroupParent`,
`setUserGroupColor`, `moveAccountToGroup`, `reorderAccountsInGroup`, `mergeUserGroups` — die
Gruppenliste liest Android bereits, alles darunter fehlt.

**4.4 Zahlarten jenseits der Einzelüberweisung.** Überweisungsvorlagen (`saveTransferTemplate`),
Sammelüberweisung (`beginBatchTransfer`), Lastschrift (`beginDirectDebit`), Dauerauftrag anlegen
(`beginStandingOrder`) — alle vier stehen im Kern, die TAN-Pfade der Überweisungs-Session
kann die App wiederverwenden (#2660 hat die Schiene gelegt).

**4.5 Buchungspflege in die Tiefe.** Buchungstext ändern (`updateTransactionText`),
wiederkehrend markieren/ignorieren/zurücksetzen (`markBookingRecurring`, `ignoreRecurring`,
`resetRecurring`), manuelle Buchungen anlegen (`saveManualBooking`, `deleteManualBooking`),
Checked-Häkchen nach Filter setzen (`setCheckedForFilter`, `setCheckedForIds`).

**4.6 Tags/Kategorien in die Tiefe.** Reihenfolge (`reorderTags`, `reorderCategories`,
`reorderUserGroups`), Tag umbenennen und zusammenführen (`renameTag`, `mergeTagInto`),
Tag-Farben (`setTagColor`), Kategorie-Budgets (`setCategoryBudget`), Vorschläge
(`suggestCategories`).

**4.7 Depot in die Tiefe.** Kursaktualisierung (`refreshAssetPrices`, `assetUnitValueOn`),
Klassifikationen übersteuern (`setAssetClassOverride`, `setInstrumentOverride`),
Security-Transactions (`listSecurityTransactions`), Depot-Historien (`depotValueHistory`,
`depotValuePositions`, `assetItemHistory`, `categoryHistoryByUnit`), Sparpläne
(`depotSavingsPlans`), Sachwerte und Krypto-Positionen pflegen (`createTangibleAccount`,
`deleteCryptoPosition`, `createOfflineLoan`).

**4.8 Sonstiges.** Merchants (Erkennung, Domain, Logos: `merchantHistory`, `setMerchantDomain`,
`fetchLogo`, `merchantRecognitionEnabled`), Sync-Log lesen (`logSync`), Ankündigungen aus der
signierten `policy/announcements.json`, der [Datenbank-Import beim Umstieg](%6Doney%6Doney-umsteiger-und-faq.md)
(Vorschau und Import über den Kern), Dokument-Export
(`exportDocuments`), Merge-Funktionen (`mergeOtherVault`, `mergePeerSnapshot`),
Sprach-Auswahl (`LanguagePromptView`), Kommandopalette und Hilfe/Bugreport — die letzten drei
sind Oberflächen ohne Kern-Bedarf, iOS-only kann für sie eine bewusste Entscheidung sein.

Dazu zwei technische Lücken ohne eigenes Feature: **3.3 Cursor-Paging** (`list_transactions(filter)
-> BookingPage` statt Seiten à 1.000 mit Deckel) und **Snapshot-Lesen außerhalb des Main-Threads**.

**3.4 Analysesummen über den Kern (#3148).** Die Auswertungs-Screens rechnen in Kotlin selbst aus
den Beträgen: Monatssummen nach Vorzeichen (`BookingStreamScreen.kt:113-114`), Cashflow
(`AnalyticsScreen.kt:124-133`), Kategorie- (`:137`) und Tag-Summen (`:154`), Budgetfortschritt nach
der Kategorie der Buchung (`:308`). Deshalb wirken Umbuchungen zwischen eigenen Konten als Einnahme
und Ausgabe, die Rollen der Kategorien (#931) greifen nicht, und Budgets übersehen Splitbuchungen
(Kategorie steht nur an den Teilen). Der Kern liefert die Summen fertig — `selection_flow`,
`cashflow_by_period`, `list_categories_filtered_amount`, `tag_totals`,
`list_category_budget_progress` und `booking_kpi_shares`. Drei Einschränkungen, die der Schritt
fassen muss:
- **Tag-Spalten:** `tag_totals` liefert eine **Netto**-Summe je Tag (`TagTotal.sum_cents`,
  `girocrab-core/src/tags/totals.rs:19-25`); die Android-Karte zeigt Einnahme und Ausgabe
  getrennt (`AnalyticsScreen.kt:159-160`). Zwei richtungsgefilterte Aufrufe klassifizieren
  nach Buchungsbetrag statt Kategorie-Rolle (#931) — für die getrennten Spalten braucht es
  eine rollenbewusste Aggregation (Kern-Erweiterung oder bewusste Netto-Anzeige).
- **Budget-Scope:** die Budget-Karte filtert auf die gewählten Konten
  (`scopeBookings(state)`, `AnalyticsScreen.kt:84`), `list_category_budget_progress`
  (`planning.rs:172-185`) kennt keinen Konto-Scope und summiert den ganzen Tresor — hier
  braucht der Kern eine scope-bewusste Abfrage, „keine Kern-Änderung" stimmt für Budgets
  so nicht.
- **Demo-Modus:** `demoSnapshot()` liefert einen Speicher-Snapshot ohne `Vault`-Handle
  (`CoreBridge.kt`); die Kernaufrufe brauchen ein Handle. Die Demo-Auswertung behält
  daher ihre eigene Rechnung, oder der Demo-Tresor bekommt einen Kern — bis dahin
  zweigleisig fahren, wie bei den Schreibpfaden (Demo bucht lokal).
In denselben Zug gehören die Kategorie-Wahl an einer Splitbuchung (Nachfrage statt
Fehlermeldung, `replace_split_with_category`) und das Split-Bild in der Liste:
`Booking.shown_cents` (`BookingStreamScreen.kt:605`) setzt der Kern nur, wenn die Query
weniger Teile behält als die Buchung hat (`bookings.rs:2413`) — die Kategorie-Ansicht braucht
also die **kategoriegefilterte** Kern-Query, nicht den ungefilterten Snapshot, und fällt nur
auf `amount_cents` zurück, wenn `shown_cents` nicht gesetzt ist. Und der Budget-Editor
speichert heute nur in eine lokale Map (`AnalyticsScreen.kt:345-351`); damit die Karte
bestandene Budgets zeigt, geht das Speichern über `set_category_budget`
(`planning.rs:148`) mit anschließendem Neuladen.
Vorher-Fassung des Plans: iOS rechnet die Summen
ebenfalls teils selbst — Android liegt bei Umbuchungen/Rollen/Splits aber daneben, der Schritt ist
also nicht Stilkorrektur, sondern falsche Zahlen.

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
Signatur pro exportierter Funktion (**135 `#[uniffi::export]`-Blöcke** in `00f7c3c9`, rund 400 Signaturen), die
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
- **Stufe 1c — Datenabbildung** (5 Aufgaben): erledigt bis auf 3.2b, 3.3 und 3.4 (3.4 als
  #3148 gefasst). → Issue #1429
- **Stufe 2 — Schreibpfade** (4 Aufgaben): umgesetzt — Buchungsfelder, Tag-/Kategorieverwaltung,
  Regeln und Überweisungen laufen über den Kern, Splits (#2656) und Einstellungen (#2657) liegen
  als PR vor, ebenso die Rollenauswahl der Kategorien (#931): `category_role_choices` liefert die
  beschrifteten Einträge, `set_category_role` schreibt die Wahl (dieselbe Wahl erneut schreibt
  nichts, sonst gälte eine nie gewählte Rolle als gewählt). → Issue #1430
- **Abschluss Stufe 1/2:**
  - [x] `SECURITY.md` nennt Android mit Schlüsselablage (Keystore) und Import.
  - [ ] Alpha-Hinweis im README entfernen — **erst bei Feature-Parität mit iOS** (alle
        Lückenblöcke 4.1–4.8 aus #1431 sind umgesetzt), nicht schon nach dem Merge von
        #2656/#2657. Bis dahin bleibt der Hinweis als ehrliche Erwartung stehen.
  - [ ] Diese Seite nach dem Merge von #2656/#2657 auf den dann aktuellen Stand ziehen.
        (#2656 ist gemergt; die 7.12.-Nachträge oben sind der erste Teil davon.)

## Nächste Schritte

In dieser Reihenfolge; jeder Schritt ist ein eigener PR mit CI-Beleg, keiner braucht den vorherigen
zwingend, aber die Reihenfolge ist die mit dem meisten Nutzen je Aufwand. Der Tracking-Issue #1431
trägt das Label `post-1.0` — die Blöcke ab 4 warten nach dem Feature-Freeze, die kleinen Schritte
vor ihnen sind Bugfix-Größe und können, wenn Maintainer sie vornutzen wollen, früher dran.

1. **#2657 abschließen.** Einstellungen über den Kern — der letzte Schreibpfad von Stufe 2.
   Beide Review-Befunde sind umgesetzt (Anzeige-Randfall über Änderungszähler, Produkt-ID-Reload
   nach gescheitertem Bank-Insert); offen sind die Bestätigung der Runde, ein instrumentierter
   Neulauf (der letzte brach an einem Maven-Netzwerkfehler) und der Merge. Damit ist Stufe 2
   abgeschlossen — Alpha-Label und README-Hinweis bleiben bis zur Feature-Parität mit iOS (#1431).
2. **Quiet-Sync und Abruf je Konto (Stufe 3).** `begin_quiet_sync` und `begin_account_sync`
   anbinden — dieselbe Sync-Session-Maschine wie #2660, wiederverwendbare TAN-/Prompt-Pfade,
   danach neu lesen. Quiet-Sync braucht zusätzlich die Android-Bausteine für „im Hintergrund
   ohne Prompt" (WorkManager + verlängerter Zeitraum), das ist der einzige echte Android-Anteil.
3. **Zugang ändern (Stufe 3).** `update_bank_connection`, PIN-/Session-Hinterlegung — bescheidener
   Umfang, aber erst damit ist „Zugänge verwalten" nicht mehr nur „anlegen und löschen".
4. **Cursor-Paging (3.3).** Der Kern liefert `list_transactions(filter) -> BookingPage`
   (`girocrab-core/src/vault/bookings.rs:1456`), und die App liest dort schon seitenweise über
   `offset` und `limit` **als Felder des Filters** in Blöcken à 1.000 ab Offset 0, bis die
   `totalCount` des Kerns gedeckt ist (`BookingsPaging.readAll`, Deckel
   `MAX_PAGES = 100` ⇒ 100.000 Buchungen; darüber meldet die Liste den Rest als fehlend).
   Wichtig: `BookingPage` trägt **keinen Cursor** (nur `transactions`, Summen und `totalCount`),
   der aktuelle Weg ist also kein Cursor-Paging und der Wechsel auf dieselbe API kann den Deckel
   auch nicht aufheben. Der Plan braucht zuerst eine echte Cursor-API im Kern (z. B. ein
   `cursor`-Feld oder ein `list_transactions_page`, das die nächste Seite samt Cursor liefert)
   und in der App das blattweise Weiterlesen bis zur leeren Seite; erst dann entfällt der
   `MAX_PAGES`-Deckel und der Speicherbedarf wird planbar. Grenze bleiben muss trotzdem der
   Speicher: `BookingsPaging.readAll` hält jede gelesene Seite in einer Liste und
   `NativeVault.snapshot()` überreicht alle Zeilen an den Mapper — ohne Deckel wächst der
   Verbrauch mit dem Tresor. Der Schritt braucht daher auch eine begrenzte Lade- oder
   Haltestrategie (z. B. seitenweise Verarbeiten statt Gesamtsnapshot), sonst tauscht der
   Plan nur den harten Deckel gegen unbegrenztes Wachstum.
5. **Analysesummen über den Kern (3.4, #3148).** Die Auswertungs-Screens holen die Summen aus
   `selection_flow`, `cashflow_by_period`, `list_categories_filtered_amount`, `tag_totals`,
   `list_category_budget_progress` und `booking_kpi_shares` statt eigener Vorzeichen-Rechnung in
   Kotlin; dazu Kategorie-Wahl an Splitbuchungen (`replace_split_with_category`, Nachfrage statt
   Fehlermeldung), die kategoriegefilterte Kern-Query für `Booking.shown_cents` in der Liste und
   der Budget-Schreibpfad über `set_category_budget` mit Neuladen. Der Kotlin-Teil ist
   Bugfix-Größe (heute stehen falsche Zahlen dastehen); **zwei Kern-Erweiterungen** gehören
   dazu — die rollenbewusste Tag-Aggregation (Einnahme/Ausgabe getrennt, `tag_totals` liefert
   nur Netto) und der Konto-Scope für `list_category_budget_progress` — und der Demo-Modus
   behält bis auf Weiteres seine eigene Rechnung (kein `Vault`-Handle). Details unter
   „Funktionelle Lücken gegen iOS" › 3.4.
6. **Snapshot-Lesen aus dem Hintergrund (technische Lücke).** `snapshot()` läuft noch im
   Main-Thread; der eigene Schritt muss die Zustellung mitbauen (Dispatcher-Wechsel, kein
   Feature).
7. **Blöcke 4.1–4.8 aus „Funktionelle Lücken gegen iOS"**, in der Reihenfolge Nutzen je Aufwand:
   4.2 (Konten pflegen) und 4.4 (Vorlagen/Sammel/Lastschrift/Dauerauftrag) haben die beste
   Balance aus Nutzen und geringem Risiko, weil die Kern-Methoden stehen und die TAN-Schiene aus
   #2660 wiederverwendet wird. 4.1 (Dokumente) ist der größte Block und braucht eigene
   Oberflächen — erst danach anfangen, wenn die Pflegeblöcke sitzen.
8. **Danach:** Alpha-APK signiert ausliefern (#2349), damit Obtainium aktualisieren kann.
   Unabhängig von der Parität; kann jederzeit vorgezogen werden.

## Belege nachprüfen

Im Projektstamm ausführen. Git liest den Commit `00f7c3c9` direkt aus der lokalen Historie,
ohne den Arbeitsstand zu wechseln. Die Methodenzahlen erfassen unterschiedliche Namen
in direkten `vault.*(`-Aufrufen und in Aufrufen der Reflection-Helfer mit einem Namen
als erstem Argument. Die typisierten Sitzungsaufrufe zählen nicht mit.

```sh
rev=00f7c3c9
# 135 Exportattribute, ohne die Erwähnung im Kommentar in ffi.rs
git grep -hE '^[[:space:]]*#\[uniffi::export\]' "$rev" -- girocrab-core/src | wc -l

# 187 verschiedene Swift-Aufrufe
git grep -hoE '\bvault\.[a-zA-Z]+\(' "$rev" -- GiroCrabApp/Sources | LC_ALL=C sort -u | wc -l

# 41 Android-Methoden, auch wenn der Name erst in der nächsten Zeile steht
python3 - "$rev" <<'EOF'
import re, subprocess, sys
path = "GiroCrabAndroid/app/src/main/java/de/girocrab/app/security/NativeVault.kt"
s = subprocess.check_output(["git", "show", f"{sys.argv[1]}:{path}"]).decode("utf-8")
names = re.findall(r'\bcall(?:With|NoArgs)?\(\s*"([A-Za-z0-9_]+)"', s)
print(len(set(names)))
EOF

# 211 instrumentierte Tests
git grep -hE '^[[:space:]]*@Test\b' "$rev" -- GiroCrabAndroid/app/src/androidTest | wc -l
```

Diese Build-Prüfungen beziehen sich auf den lokalen Arbeitsstand.

```sh
# Native Schicht: Skript vorhanden, CI baut drei ABIs und prüft sie in der APK
ls GiroCrabAndroid/scripts/build-rust-android.sh
GiroCrabAndroid/scripts/build-rust-android.sh --check      # ohne NDK: erwarteter Fehlschlag
unzip -l GiroCrabAndroid/app/build/outputs/apk/debug/app-debug.apk | grep -c 'lib/.*/libgirocrab_core.so'   # 3

# CI-Gate gegen APKs ohne native Bibliothek
grep -n 'test "\$count" -eq 3' .github/workflows/android.yml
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

Nachtrag 7.12.2026: #2536, #2656, #2659 und #2660 sind gemergt (dr-prinz, 6.12.); dieser Stand
beschreibt `main` (`00f7c3c9`). Nachgezählt: 187 `vault.*`-Methoden in Swift (vorher 184),
41 Kernmethoden auf Android (vorher 32), 44 iOS-Views gegen 7
Android-Screens. Sync-Reste und Konnektor-Sonderwege sind in Stufe 3 als vier Punkte
aufgeschlüsselt, der Stufenplan trägt die Lücken des Rests als „Funktionelle Lücken gegen iOS"
(Blöcke 4.1 bis 4.8). Herausgearbeitet durch den Funktionsvergleich iOS↔Android gegen den
gesamten `GiroCrabApp/Sources`-Baum; die Zahlen stammen aus Werkzeugausgaben gegen den
gemergten Code.
