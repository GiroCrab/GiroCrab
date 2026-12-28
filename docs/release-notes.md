# Frühere Versionen / Previous versions

[Deutsch](#-deutsch) · [English](#-english)

Die Neuerungen der aktuellen Version stehen in der [README](../README.md). / What's new in the current version is in the [README](../README.md).

## 🇩🇪 Deutsch

### ✨ Neu in v0.9.4

- 🔐 **Android & Release (#3213, #3227, #3197, #3174):** Die Alpha-APK enthält wieder die eingebaute FinTS-Produktregistrierung. Der Android-Job des Release-Workflows prüft sie an der dort gebauten Debug-APK und bricht ab, wenn sie fehlt; die ausgelieferte, lokal signierte Alpha-APK durchläuft diese Prüfung nicht. Die APK trägt die Version aus dem letzten `v*`-Tag (Obtainium erkennt Updates) und ist mit einem festen Signaturschlüssel signiert, sodass Updates über die installierte Version funktionieren.
- 🏦 **Banken & Abruf (#2379, #3154, #3199, #3170):** norisbank-Postfach im Browserfenster mit Downloads in den Tresor (Linux), comdirect zeigt den Empfänger von Lastschriften über die REST-API, PIN oder Secret eines Zugangs werden nur gespeichert, wenn der Tresor es annimmt, HTML-Tags aus den Hinweisen der Empfängerprüfung entfernt.
- 💸 **Überweisungen (#3171, #3172, #3173, #3169):** Erklärung zum TAN-Abgleich von Betrag und IBAN-Ende unter macOS, Linux und Windows; die Anzeige beim Übermitteln einer Überweisung kehrt ins Hauptfenster zurück; AutoFill überschreibt den Verwendungszweck nicht mehr mit dem Benutzernamen.
- 🐧 **Linux (#2986, #3116, #1784, #2502, #3053, #1124):** Kontoinformationen der Kopfleiste ein- und ausblenden, das ausgewählte Konto aus Kopfleiste, Menü und Palette abrufen, Trading 212 wie am Mac einrichten, Buchungen löschen (auch mehrere) und eine neue Kategorie direkt im Kategorisieren-Dialog anlegen.
- 🖥️ **macOS & Windows (#3164, #3157, #3163, #3147, #2773):** Kompakte Buchungszeilen bleiben bei Mehrfachauswahl eingeklappt, Mehrfachauswahl beim Drucken von Umsätzen, Salden in der Seitenleiste umbrechen erst bei Platzmangel; Windows zeigt Aufteilungen und gefilterte Teilbeträge, schützt Aufteilungen beim Kategorisieren und lädt die Summen der gesamten Ansicht aus dem Kern; Tags je Teil einer Splitbuchung.
- 📥 **Import, Kern & Portal (#3166, #3167, #3168, #3098, #3088, #3210, #3220, #3090):** Datenbank-Import mit PDF-Bilanz im Ergebnis, Vorschlägen für Kategorie-Konflikte und Fortschritt der PDF-Prüfung; Startsaldo mit Datum im Druck- und PDF-Bericht; Steuer auf die Vorabpauschale wird als Investition erkannt; SQLite-Seitencache je offenem Tresor auf 16 MiB und Betrag/Währung im Datumsindex beschleunigen große Tresore; der Datenspeicher gelöschter Logins wird nicht mehr parallel entfernt.

### ✨ Neu in v0.9.3

- 🗑️ **Buchungen & Import (#2502, #2741, #3053, #3103, #3068, #3014):** Buchungen lassen sich löschen, auch mehrere auf einmal; im Kategorisieren-Dialog kann eine neue Kategorie direkt angelegt werden. Der Datenbank-Import zeigt abweichend übernommene Buchungen, und CSV-Importe erkennen weitere Exportformate sowie die IBAN im Kopfblock.
- 🏦 **Banken & Konnektoren (#1784, #2633, #3086, #3112, #3002):** Trading 212 über die offizielle REST-API, Sparkasse-e-Postfach als Fallback beim Kontoauszug-Abruf, Kreditkartenabrechnungen werden am Buchungspaar erkannt (auch bei der comdirect-Visa), Bank-Logos für DKB, Revolut und weitere Banken.
- 📈 **Depot & Vermögen (#3070, #3096, #2927, #3023):** Ausschüttungen im Depot und unter Vermögen › Wertpapiere, Depot-Ansichten mit Einstandskurs, ISIN-Suche und Sortierung, Tagesveränderung der Scalable-Positionen aus dem Tageskurs sowie Sondertilgungen im Tilgungsplan-Rechner.
- 🖥️ **macOS & iOS:** Vor/Zurück-Navigation, Kopfbereich-Schalter und eigenständige Filterzeile, verfügbarer Kreditkartenbetrag in der Kopfzeile, Abruf des ausgewählten Kontos aus der Buchungsliste (#3116), Salden und Summen im Druck- und PDF-Bericht je Währung (#3098) sowie Splitbuchungen im Bericht (#1662).
- 🐧 **Linux, Windows & Android (#2400, #2047, #2614, #2272, #1968):** Umsätze aus der Seitenleiste exportieren mit neuen CSV-Optionen, TAN-Verfahren je FinTS-Zugang wählen, Bank-Logos in der Seitenleiste, Cashflow-Balken mit Buchungen und Mehrfachauswahl in Belege & Postbox (Linux).

### ✨ Neu in v0.9.2

- 🧾 **Splitbuchungen (#1662):** Teile einer Splitbuchung erscheinen in Liste und Details und zählen in Kategoriesummen, Tags, Sparplan-Übersicht und lokaler Schnittstelle nach den Kategorien ihrer Teile.
- 🏦 **Banken & Konnektoren (#2084, #2364, #2336, #2399, #2379, #2244):** BW-Bank-Kreditkarte über den Kartenservice, Raisin / WeltSparen als Portal-Anbindung, automatische Saveback-Gutschrift bei Trade Republic, Wertpapierumsätze und Ausschüttungen bei Scalable, norisbank-Postfach-Downloads sowie gespeicherte AirPlus-Anmeldedaten. Europäische PSD2-Banken lassen sich ohne eigene Zugangsdaten in der Banksuche finden.
- 🔧 **FinTS & Abruf (#2276, #2280, #2326, #2343, #2278, #2283, #2382):** Stabilere TAN-Anmeldung, klare Meldung, wenn eine Bank keine Kontoauszüge per FinTS anbietet, Kartensaldo auch bei 0, keine verlorenen ING-Buchungen bei wiederverwendeter camt-Referenz, sauberer Wechsel MT940 → camt und kein Einmal-Code mehr beim automatischen Abruf von Ayvens und BHW.
- 🖥️ **macOS & iOS:** Überarbeitete Buchungsliste mit Zeilenfarben und Kategorie-Etikett, neue Seitenleiste und Inspektor, wählbare Farbe des Kopfbereichs, Kreditlimit und verfügbarer Betrag bei Karten (#1143), Cashflow-Balken mit Buchungsdetails sowie Schutz des Tresors vor parallelem Öffnen.
- 🐧 **Linux, Windows & Android (#1140, #1632, #578, #761, #1846, #1430, #1880):** Linux mit Abrufintervall je Bankzugang, Vermögen nach Liquiditätsgrad und Wertverlauf der Depots; PayPal-Zugangsdaten je Verbindung auf allen Plattformen; Android-Regeln, Schreibpfade und Überweisungen laufen über den gemeinsamen Kern. Die Windows-, Linux- und Android-Pakete hängen wieder vollständig am Release.

### ✨ Neu in v0.9.1

- 🏦 **Neue Konnektoren, Advanzia-PDFs & Sachwerte (#1977, #2066, #2231, #2237):** Neuer Konnektor für die **Ayvens Bank** (ehem. LeasePlan Bank), automatischer & manueller **PDF-Kontoauszugsabruf für Advanzia** (macOS & Linux), optionale **Depot-Logos** für ETFs, Fonds & Aktien (macOS) sowie Sachwerte für **Silber, Platin und Palladium**.
- 🛒 **Bestellkonten, Abos & Dubletten (#1471, #1872, #2045, #1498, #2121, #1086):** Eigene Kontoart „Bestellkonto“ mit Nachweiskacheln ohne Doppelzählung in den Gesamtsummen, **Abos & Verträge** mit Vertragsfeldern und Umbenennen, Werkzeug zum Finden und Zusammenführen möglicher **Doppelbuchungen** (inkl. MT940/CAMT-Wechsel), durchgängige **Kategorie-Rollen** (#2207, #2210, #2218, #2227, #2238) sowie Core-Basis zum Verlinken von Belegen.
- 🔧 **FinTS, Sync & Import-Korrekturen (#2165, #2223, #2217, #2175, #2204, #2006, #2203, #2239, #2173):** FinTS-Umsätze je Konto ab eigenem Starttermin und kontoweiser Abgleich von Karten-Vormerkungen, erweiterte Dauerauftrag-Rhythmen, Sync für Kontoart/Eigentümer/Kreditbetrag und kollidierende Depot-Beobachtungen, sichere Zielwahl und Namensprüfung beim Datenbank-/CSV-Import sowie AirPlus-Import-Protokollierung.
- ⚡ **Performance & UI auf macOS/iOS (#2145, #1739, #2233, #2046, #2161):** Hintergrund-Reload nach jedem Abruf ohne Blockieren des Haupt-Threads, eigener Abrufzeitpunkt im Kontostand-Kopf nach Einzelabruf, bessere Lesbarkeit bei großer Schrift (Kontoübersicht & Neue Umsätze) sowie Mindestversion **macOS 15 / iOS 18**.
- 🐧 **Linux, Windows, Android & SBOM (#2143, #2144, #2208, #2182, #2151, #2209, #2235, #2240, #2234, #2213, #2193, #2184, #2198):** Seitenweises Nachladen & flüssiges Scrollen der Buchungsliste, schnellere Einstellungen, Union-Investment-Anmeldung und abgesichertes Drucken unter Linux; offenes Tresor-Handle & Dezimalpunkt-Fix (`12.50` → `12,50 €`) auf Android; ausführlicheres Windows-Protokoll sowie automatische **CycloneDX-SBOM** am Release.

### ✨ Neu in v0.9.0

- **Import stabilisiert:** Eigene Kategorien und Regeln bleiben beim Datenbank-Import erhalten (`#1992`), namenlose Buchungen gleichen Betrags am selben Tag gehen beim Import von CSV-Umsatzexporten (Prüfung auf bereits vorhandene Buchungen) nicht mehr verloren (`#1995`).
- **Debitkarten & FinTS/Konnektoren:** Karten mit Kartenumsatz-Abruf wie *Mastercard direkt* werden als Debitkarte behandelt (`#967`), Festgeld-Konten bei FordMoney sauber erfasst (`#1766`) und Zeitstempel/Fehlerkontext bei der VW Bank verbessert (`#1081`).
- **Android-Snapshot:** Mandate und Daueraufträge aus dem Rust-Core werden in den Android-Snapshot übernommen (`#1429`).

### ✨ Neu in v0.8.8

- 🔐 **Enable Banking & iCloud-Schlüsselbund (#962, #1590):** Eigene Enable-Banking-Anwendung pro Bankzugang über den iCloud-Schlüsselbund synchronisieren, Konflikte beim Speichern gezielt auflösen und zuverlässiges Zurücksetzen/Sperren ohne Datenverlust.
- ₿ **Bitcoin Core & neue Kontoarten (#1592, #1630, #1454, #1620, #1631):** Eigene Bitcoin-Core-Wallet als Depot anbinden, neue Kontoarten **Bausparen** und **Festgeld**, nach Kontoart gruppierte Übersichten im Vermögens- und Kontobereich sowie Überweisungslinks (`girocrab://transfer`, #1575).
- 🧾 **Belegabgleich, Händlererkennung & Regeln (#1511, #1373, #1505, #1604, #1671):** Bankbelege automatisch nach Inhalt mit Buchungen verknüpfen und neu einsortieren, manuell gelöste Verknüpfungen bewahren, eigene Händler & Regeln mit Anwendungsbereich/Tags pflegen sowie Regeleditor im eigenen Fenster.
- 🏦 **FinTS, Überweisungen & plattformübergreifende Verbesserungen (#1513, #1563, #1570, #1607):** Tagesgeld-Umbuchungen (`HKCUM`), Banknamen zur IBAN in Zahlungsformularen, lückenlose Montagsbuchungen ohne Bis-Datum, individuelle Abrufintervalle je Zugang sowie erweiterter CSV-Export, Lesestatus für Belege unter Windows und Android-Keystore-Integration.

### ✨ Neu in v0.8.7

- 🏦 **Neue Banken & Amex-Kontoauszüge (#1168, #1435, #1440, #1451, #1456, #1416):** Native Konnektoren für **Hanseatic Bank** (Kreditkarten, Tages-/Festgeld, SparBrief & Postbox-PDFs), **BHW Bausparkasse** (Bausparverträge, Baudarlehen & Postfach-PDFs) und **Kontist**-Geschäftskonten, automatischer & manueller **PDF-Kontoauszugsabruf für American Express** im Portal-Fenster, **C24, N26 und Bank Norwegian** verifiziert in der Banken-Matrix sowie aktualisierte FinTS-Adresse für **1822direkt**.
- 🧮 **Kontoschalter für Gesamtsummen & Kontoeinstellungen (#1100, #1445, #1455):** Einzelne Konten lassen sich gezielt aus Gesamtsummen, Cashflow und Vermögen ausschließen (mit iCloud-Sync-Stempel; Amazon-Bestellkonten starten ausgeschlossen), aufgelöste Konten direkt in den Kontoeinstellungen löschen und Konten mit negativem Startsaldo ohne gesperrten „Sichern“-Button bearbeiten.
- 💸 **Empfängerliste, Buchungsnotizen & FinTS-Überweisungen (#1129, #1130, #1441, #1088, #1419):** Bekannte Empfänger verwalten/ausblenden, direktes Notiz-Symbol an Buchungen mit Hover-Vorschau, sofortige FinTS-Überweisungen ohne unerlaubtes Ausführungsdatum sowie `HISPAS`-SEPA-Formaterkennung (`pain.001.001.09`).
- 🐧 **Linux-Release-Pakete & Android Native-Build (#1150, #1151, #1458, #1384, #1423, #1443):** EquatePlus-Anmeldung & Beleg-Download, Hintergrund-Sync inkl. sauberem Dialog-Abbruch bei „Alle abrufen“, Privatmodus, Breeze-Icons, direkte `.deb`- & `.flatpak`-Pakete am GitHub-Release sowie CI-geprüfter nativer Rust-/UniFFI-Build unter Android.
- 🛠️ **iPadOS FinTS-Registrierung, Amex-Saldo & Zeitraumwechsel (#1449, #1446, #1444, #1379):** Eingebaute FinTS-Produktregistrierung jetzt fest verifiziert im iOS/iPadOS-TestFlight-Build (Build 24 unter Version `0.7.5`), korrekter `0,00 €`-Saldo bei bezahlter Amex-Abrechnung, synchroner Kopfbereich beim Zeitraumwechsel und erweiterter Code-Integritäts-Linter (`forbid(unsafe_code)`).

### ✨ Neu in v0.8.6

- 🔍 **Natürliche Suche & Beleg-Filter:** Buchungen über natürliche Suchbegriffe finden und gezielt nach Belegen filtern.
- 🏦 **Banken, Echtzeitüberweisung & Import-Korrekturen:** Consorsbank-Archiv, FFB-Postfach-PDFs (#1105) & FFB-Depot-Zusammenführung (#1103), Ford-Money-/Opel-Steuerabgleich (#1102), Ford-Money-Freigabe (#1101), Advanzia-Wiederanlegen (#1115), Trade-Republic-Verrechnungskonto beim Import (#1114), PayPal-Fremdwährungen (#1110) & Enable-Banking-Währungsanzeige (#1034), offene Reservierungen (#1111), ING Business im Bankverzeichnis (#974) sowie Echtzeitüberweisung-Statusrückmeldung `3045` (#1121).
- 🔐 **Sicherheit & FinTS-Registrierung:** In offiziellen Builds wird ausschließlich GiroCrabs offizielle FinTS-Produktregistrierung genutzt (#1092), Connector-Zustände im Speicher geschützt (#1094) und die Schlüsselbund-Prüfung korrigiert (#1084).
- 📱 **iOS / TestFlight – v0.8.6 unter der Haube (Build 22 unter Version 0.7.5):** Damit Updates ohne Review-Wartezeit sofort bei euch landen, erscheint der komplette **v0.8.6-Funktionsumfang** auf iOS direkt als Build 22 unter Version `0.7.5`.

### ✨ Neu in v0.8.5

- 🔐 **Schlüsselbund- & iCloud-Übernahme:** Verbesserte Wiederherstellung und Übernahme bestehender Tresorschlüssel auf macOS und iOS sowie klarerer Hinweis im Demo-Modus.
- 🏦 **Banken & Konten:** Korrekturen bei Enable Banking (u. a. Spuerkeess), überarbeitete Kontoseiten in den Mobile-Apps und stabilere Kategorie-/Konten-Navigation auf Windows.
- 📱 **iOS / TestFlight – v0.8.5 unter der Haube (Build 22 unter Version 0.7.5):** Damit Updates ohne Review-Wartezeit sofort bei euch landen, erscheint der komplette **v0.8.5-Funktionsumfang** auf iOS direkt als Build 22 unter Version `0.7.5`.
- 🧪 **Windows & Android (Alpha-Vorschau):** Erstmals hängen automatische Alpha-Installer für Windows und Android zum Ausprobieren direkt am Release.

### ✨ Neu in v0.8.0
- 🏦 **Integrierte FinTS-Produktregistrierung:** Offizielle FinTS-Produktregistrierungs-ID ist direkt im Release hinterlegt – der manuelle Eintrag entfällt.
- 🛡️ **Automatisches Tresor-Backup & Wiederherstellung:** Vor Migrationen und sensiblen Operationen legt GiroCrab automatisch verschlüsselte Sicherheits-Backups des Tresors an.
- 📈 **EquatePlus, IBKR-Einzelwährungen & C24-Kategorien (#750, #720, #625, #626, #763, #678):** Neuer Connector für EquatePlus (Mitarbeiteraktien & PDF-Belege), automatisches Archivieren abgewählter Konten, native Originalwährungen je IBKR-Depotposition (mit Retry-Logik), C24-Kategorien-Import sowie sprachunabhängige eigene Kategorien und Gruppen.
- ⚡ **Massive Performance-Sprünge (#754, #759, #760):** `ListCache` für Buchungslisten und Händlerhistorie (~20–30× schneller), einmalig kompilierte `LazyLock`-Regex beim Import (~1.000× schneller bei großen Dateien) und gezieltes `apply_rules_to` nach iCloud-Merges.
- 🏷️ **Tags filtern & auswerten, Analysen & Serien (#228, #777, #731, #755, #615, #756, #725, #753, #659):** Cashflow-Karte folgt der Kontoauswahl in der Seitenleiste, wiederkehrende Buchungen trennen bekannte Händler hinter derselben IBAN, und „Geprüft“ wirkt auf die gesamte Mehrfachauswahl.
- 📱 **iOS / TestFlight – v0.8.0 unter der Haube (Build-Nummer zählt!):** Unsere Community-Entwicklung liefert neue Features aktuell schneller aus, als Apples Versions-Review für neue Release-Zweige hinterherkommt. Damit Updates ohne Review-Wartezeit sofort bei euch landen, erscheint der komplette **v0.8.0-Funktionsumfang** (inkl. Tresor-Schema v27 für nahtlosen iCloud-Sync mit macOS v0.8.0) auf iOS direkt als neuer **Build unter Version 0.7.5**.
- 🪟 **Neu & Experimentell – GiroCrab für Windows (`GiroCrabWindows/`):** Erste frühe Windows-Preview auf Basis desselben `girocrab-core`! **Wir suchen Tester & Rust-/Windows-Entwickler** – probiere es aus, melde Feedback in den Issues (`windows`) oder gestalte die Windows-Oberfläche direkt per PR mit!

### ✨ Neu in v0.7.5
- **FinTS-Daueraufträge (#496):** Daueraufträge direkt per FinTS mit TAN-Freigabe anlegen, ändern und löschen (macOS & iOS, inkl. Anlage aus bestehenden Buchungen).
- **C24-Pockets & Gegenkonten (#523):** Eigene Unterkonten/Pockets werden bei Umbuchungen direkt in der Buchungszeile und Detailkarte angezeigt.
- **Kontoansicht & Listen-Komfort (#336, #512, #538):** Konto-Notizen erscheinen direkt im Kopfbereich, der Kategorie-Chip lässt sich pro Konto ausblenden und leere Scrollleisten entfallen.
- **Budgets & Zuordnung (#544, #541, #540):** Monatsbudgets lassen sich unabhängig von Auswertungen einblenden, kategorisierte Einnahmen zählen trotz Umbuchungstext und der Abrufweg-Wechsel erzeugt keine doppelten Konten mehr.

### ✨ Neu in v0.7.0

- 🐧 **Nativer Linux-Port (`GiroCrabLinux/`, #389, #419):** vollständige Qt-6/QML-Desktop-App auf demselben `girocrab-core` – inkl. Secret Service, QtWebEngine, PDF-Belegen, OCR, GiroCode sowie `.deb`- und Flatpak-Paketen.
- 📊 **Grafische Vermögensübersicht (#348, #415):** neue Seitenleisten-Ansicht „Vermögen“ mit Nettovermögen, Donut-Charts, Cash-Verlauf und gruppierten Karten für Vermögenswerte und Verbindlichkeiten; dazu „Neue Umsätze“ mit Kontenkarten für ungeprüfte Buchungen.
- 🏦 **Neue Banken & Verbesserungen bei Brokern:** Consorsbank (FinTS), easybank (Kreditkarte, PDF-Abrechnungen), Sachwerte wie Gold, Immobilien und Fahrzeuge, Scalable-Capital-Rundungs- und Depotübertrags-Fix (#411), FNZ/ebase-Portal mit Wertpapierumsätzen (#314) und Enable-Banking-Setup-Hinweise (#344).
- 🛒 **Amazon-Produktlinks & Inspector-Komfort (#354, #299, #295, #412, #407):** klickbare Artikel-Links (ASIN) im Buchungsdetail, Händlerhistorie getrennt nach „Dieses Konto / Alle Konten“, Kontogruppen-Sortierung bei Belegen und Regeln sowie klare Hinweise bei Splitbuchungen.
- ☁️ **iCloud-Drive-Ordner „GiroCrab“ (#437):** der Ordner ersetzt den Altordner, vorhandene Daten werden kopiert; dazu Enable-Banking-Zugang über den iCloud-Schlüsselbund teilen (#356).
- 🛡️ **Weiteres:** In-App-Fehlerbericht mit automatischer Schwärzung (#301), einstellbare Schriftgröße (#343), App zurücksetzen (#241), Budgets bearbeiten und ausblenden (#430) sowie Sicherheits-Updates für Abhängigkeiten (RUSTSEC-2023-0071, -2026-0387, -2026-0502).

**Highlights aus v0.6.2:**

- 🧮 **Startsaldo für Konten mit berechnetem Saldo (#212, #227):** Ein Startsaldo lässt sich mit optionalem Stichtag festlegen und per „Kalibrieren“ aus dem letzten Kontostand ableiten; der Datenbank-Import übernimmt ihn. Entfernen setzt den Saldo auf die reine Umsatzsumme zurück.
- 🗄️ **Versionierte Schema-Migrationen mit Downgrade-Schutz (#206, #232):** Tresore werden in nummerierten Schritten migriert; ein Tresor aus einer neueren Version wird nicht geöffnet. Diese Version hebt Tresore auf **Schema 10** – vor dem Testen eine Sicherungskopie anlegen, falls v0.6.1 den Tresor wieder öffnen soll.
- 🖱️ **Drag & Drop in der Seitenleiste mit Einfügelinie (#230)**, dazu eindeutige PSD-Bankennamen im FinTS-Verzeichnis (#145) und ein Kopieren-Menü auf iOS (Konto- und Depotpositionen).

**Highlights aus v0.6.1:**

- 📲 **iOS & iPadOS jetzt via Apple TestFlight:** Die iOS-App kann ab sofort direkt per **[TestFlight-Einladung](https://testflight.apple.com/join/KBmvKVpT)** auf iPhone und iPad installiert und automatisch aktualisiert werden – kein eigener Xcode-Build mehr nötig.
- 💿 **macOS-Installer als `.dmg` + Sparkle Auto-Updates:** Offiziell von Apple signiertes und notarisiertes Disk-Image (`GiroCrab-macOS-arm64.dmg`) inklusive integrierter Update-Funktion über Sparkle.
- ⚡ **Kategorie-Zuweisung in `< 1 ms` (#159):** Optimistisches UI-Update und neue SQLite-Covering-Indizes sorgen selbst bei Tresoren mit über 30.000 Buchungen für verzögerungsfreies Kategorisieren.
- ✅ **Buchungen automatisch als geprüft markieren (#176):** Neue Option unter *Einstellungen › Allgemein › Buchungen* – nach wählbarer Verzögerung oder nur manuell.
- 🔴 **macOS Dock-Badge (#173) & farbige Konto-Icons (#175):** Optionale Anzeige der Anzahl ungeprüfter Buchungen im Dock; Konto-Symbole in der Seitenleiste erscheinen in ihrer Kontofarbe. Dazu das gemeinsame **Icon-&-Farbe-Popover** für Konten und Gruppen (#183).
- 🧙 **Neue Assistenten nach Apple HIG:** *Import-Assistent* mit Salden-Abgleich (#181) und *Bank hinzufügen* (#184).
- 🏦 **Enable Banking (PSD2) & Multi-Währungs-Konten (#164):** Finom-Geschäftskonten und Multi-Währungs-Wallets mit geteilter IBAN; Vormerkungen bei comdirect (#186) und bunq (#187).
- 📣 **Projektmitteilungen (#185):** ruhiger, signierter Hinweis-Feed – ohne Release, ohne Tracking.

**Highlights aus v0.4.0 – v0.5.5:**

- 🗄️ **Direkter Datenbank-Import:** eine verschlüsselte `.sqlite`-Datenbank (inkl. Konten, Kategorienbaum, Notizen, Depot-Beständen und PDF-Kontoauszügen) wird **nur lesend** geöffnet und übernommen.
- 📁 **Eigene Kontogruppen & Untergruppen:** frei sortierbar, mit iCloud-Synchronisation und Summenzeile.
- ☁️ **Optionaler Tresor-Abgleich** zwischen Macs und iOS-Geräten per verschlüsseltem SQLCipher-Snapshot-Merge — über iCloud Drive oder einen eigenen Ordner (z. B. Syncthing, Nextcloud, WebDAV).
- 🔒 **Händler-Logos nur per Opt-in (#38):** Online-Logos sind standardmäßig **aus**; ohne Zustimmung unter *Einstellungen → Händler-Logos* bleibt alles zu 100 % lokal.

## 🇬🇧 English

### ✨ What's new in v0.9.4

- 🔐 **Android & release (#3213, #3227, #3197, #3174):** The alpha APK again carries the built-in FinTS product registration. The release workflow's Android job verifies it on the debug APK it builds and aborts if it is missing; the shipped, locally signed alpha APK does not go through that check. The APK takes its version from the last `v*` tag (Obtainium detects updates) and is signed with a fixed key so updates over the installed version work.
- 🏦 **Banks & fetching (#2379, #3154, #3199, #3170):** norisbank mailbox in a browser window with downloads into the vault (Linux), comdirect shows the payee of direct debits via the REST API, a login's PIN or secret is only stored if the vault accepts it, HTML tags removed from recipient-check hints.
- 💸 **Transfers (#3171, #3172, #3173, #3169):** Explanation of the TAN comparison of amount and IBAN ending on macOS, Linux and Windows; the display returns to the main window when a transfer is submitted; AutoFill no longer overwrites the reference with the username.
- 🐧 **Linux (#2986, #3116, #1784, #2502, #3053, #1124):** Show and hide header account information, fetch the selected account from header, menu and palette, set up Trading 212 as on the Mac, delete transactions (several at once) and create a new category right in the categorise dialog.
- 🖥️ **macOS & Windows (#3164, #3157, #3163, #3147, #2773):** Compact booking rows stay collapsed during multi-select, multi-select when printing transactions, sidebar balances wrap only when space runs short; Windows shows splits and filtered partial amounts, protects splits while categorising and loads whole-view totals from the core; tags per part of a split transaction.
- 📥 **Import, core & portal (#3166, #3167, #3168, #3098, #3088, #3210, #3220, #3090):** Database import with PDF balance in the result, category conflict suggestions and PDF check progress; opening balance with date in print and PDF report; tax on the advance lump sum recognised as an investment; a 16 MiB SQLite page cache per open vault and amount/currency in the date index speed up large vaults; the data store of deleted logins is no longer removed in parallel.

### ✨ What's new in v0.9.3

- 🗑️ **Transactions & import (#2502, #2741, #3053, #3103, #3068, #3014):** Transactions can be deleted, several at once; a new category can be created right in the categorise dialog. The database import shows transactions taken over differently, and CSV imports recognise more export formats as well as the IBAN in a header block.
- 🏦 **Banks & connectors (#1784, #2633, #3086, #3112, #3002):** Trading 212 via the official REST API, Sparkasse e-mailbox as a fallback when fetching statements, card statements are recognised from the booking pair (including the comdirect Visa), bank logos for DKB, Revolut and more banks.
- 📈 **Portfolio & wealth (#3070, #3096, #2927, #3023):** Distributions in the portfolio and under Wealth › Securities, portfolio views with cost price, ISIN search and sorting, daily change of Scalable positions from the daily price, and extra repayments in the repayment-plan calculator.
- 🖥️ **macOS & iOS:** Back/forward navigation, header toggle and a standalone filter row, available card amount in the header, fetching the selected account from the booking list (#3116), balances and totals in the print and PDF report per currency (#3098) and split transactions in the report (#1662).
- 🐧 **Linux, Windows & Android (#2400, #2047, #2614, #2272, #1968):** Export transactions from the sidebar with new CSV options, choose the TAN method per FinTS login, bank logos in the sidebar, cashflow bars with bookings and multi-select in Receipts & Mailbox (Linux).

### ✨ What's new in v0.9.2

- 🧾 **Split transactions (#1662):** The parts of a split transaction appear in the list and details and count towards category totals, tags, the savings-plan overview and the local API by the categories of their parts.
- 🏦 **Banks & connectors (#2084, #2364, #2336, #2399, #2379, #2244):** BW-Bank credit card via the card service, Raisin / WeltSparen as a portal connection, automatic Saveback credits for Trade Republic, securities transactions and distributions for Scalable, norisbank mailbox downloads, and stored AirPlus login data. European PSD2 banks can be found in the bank search without own credentials.
- 🔧 **FinTS & fetching (#2276, #2280, #2326, #2343, #2278, #2283, #2382):** More reliable TAN login, a clear message when a bank offers no statements via FinTS, card balance taken over even at 0, no lost ING bookings with a reused camt reference, clean MT940 → camt transition, and no more one-time code on automatic fetches for Ayvens and BHW.
- 🖥️ **macOS & iOS:** Reworked booking list with row colours and category label, new sidebar and inspector, selectable header colour, credit limit and available amount for cards (#1143), cashflow bars with booking details, and protection of the vault against being opened twice in parallel.
- 🐧 **Linux, Windows & Android (#1140, #1632, #578, #761, #1846, #1430, #1880):** Linux gains a fetch interval per bank login, wealth grouped by liquidity and portfolio value history; PayPal credentials per connection on all platforms; Android rules, write paths and transfers go through the shared core. The Windows, Linux and Android packages are attached to the release again.

### ✨ What's new in v0.9.1

- 🏦 **New Connectors, Advanzia PDFs & Precious Metals (#1977, #2066, #2231, #2237):** New connector for **Ayvens Bank** (formerly LeasePlan Bank), automatic & on-demand **Advanzia PDF statements** (macOS & Linux), optional **portfolio position logos** for ETFs, funds & stocks (macOS), and tangible-asset support for **silver, platinum, and palladium**.
- 🛒 **Order Accounts, Subscriptions & Duplicates (#1471, #1872, #2045, #1498, #2121, #1086):** Dedicated “Order” account type with evidence tiles excluded from overall totals, **Subscriptions & Contracts** with contract fields and renaming, tool to detect and merge **duplicate bookings** (incl. MT940/CAMT transitions), end-to-end **category roles** (#2207, #2210, #2218, #2227, #2238), and core support for linking external documents.
- 🔧 **FinTS, Sync & Import Fixes (#2165, #2223, #2217, #2175, #2204, #2006, #2203, #2239, #2173):** Per-account FinTS start dates and card-hold reconciliation, extended standing-order intervals, cross-device sync for account type/owner/loan principal and conflicting depot observations, safer target selection and name checks on database/CSV imports, plus AirPlus import logging.
- ⚡ **Performance & UI on macOS/iOS (#2145, #1739, #2233, #2046, #2161):** Background reload after every fetch without blocking the main thread, per-account fetch timestamp in the balance header, improved large-text accessibility (account header & new transactions), and minimum version bumped to **macOS 15 / iOS 18**.
- 🐧 **Linux, Windows, Android & SBOM (#2143, #2144, #2208, #2182, #2151, #2209, #2235, #2240, #2234, #2213, #2193, #2184, #2198):** Paged booking list & smooth scrolling, faster Settings, Union Investment login fix, and hardened printing/privacy checks on Linux; persistent unlocked vault handle & decimal-point transfer fix (`12.50` → `€12.50`) on Android; richer Windows fetch logs; and automated **CycloneDX SBOM** release assets.

### ✨ What's new in v0.9.0

- **Safer imports:** Custom categories and rules are preserved during database imports (`#1992`), and unnamed transactions with identical amounts on the same day are no longer dropped when importing CSV transaction exports (duplicate matching) (`#1995`).
- **Debit cards & connectors:** Card accounts with statement/card-turnover feeds such as *Mastercard direkt* are handled as debit cards (`#967`), FordMoney fixed-term accounts are supported (`#1766`), and Volkswagen Bank timestamps/error context are refined (`#1081`).
- **Android snapshot:** Core mandates and standing orders are mapped into the Android snapshot (`#1429`).

### ✨ What's new in v0.8.8

- 🔐 **Enable Banking & iCloud Keychain (#962, #1590):** Sync per-connection Enable Banking applications via iCloud Keychain, resolve conflicts cleanly on save, and harden lock/reset handling.
- ₿ **Bitcoin Core & New Account Types (#1592, #1630, #1454, #1620, #1631):** Track self-hosted **Bitcoin Core** wallets in Net Worth, add **Building Savings** (*Bausparen*) and **Fixed-Term Deposit** (*Festgeld*) account types, group accounts and cash by type, and support `girocrab://transfer` payment links (#1575).
- 🧾 **Document Matching, Merchant Rules & Categorization (#1511, #1373, #1505, #1604, #1671):** Automatically match and re-sort bank documents by content while preserving manual unlinks, configure custom merchant patterns, scoped rules with tags, and a dedicated macOS Rule Editor window.
- 🏦 **FinTS, Transfers & Cross-Platform Improvements (#1513, #1563, #1570, #1607):** Savings-to-reference transfers (`HKCUM`), IBAN bank-name hints, complete Monday statement fetches, per-connection polling intervals, expanded Windows CSV export and document read status, plus Android Keystore support.

### ✨ What's new in v0.8.7

- 🏦 **New Banks & Amex PDF Statements (#1168, #1435, #1440, #1451, #1456, #1416):** Native connectors for **Hanseatic Bank** (credit cards, savings & Postbox PDFs), **BHW Bausparkasse** (home savings, loans & mailbox PDFs), and **Kontist** business accounts, automatic & on-demand **American Express PDF statement downloads** in the portal sheet, verified **C24, N26, and Bank Norwegian** matrix entries, plus updated FinTS endpoint for **1822direkt**.
- 🧮 **Per-Account Totals Switch & Account Settings (#1100, #1445, #1455):** Exclude individual accounts from overall totals, cashflow, and net worth (synced across devices; Amazon Orders accounts start excluded by default), delete archived accounts directly from Account Settings, and save accounts with negative opening balances cleanly.
- 💸 **Recipient Management, Booking Notes & FinTS Transfers (#1129, #1130, #1441, #1088, #1419):** Manage/hide saved transfer recipients, jump straight to booking notes via the new list indicator, send immediate FinTS transfers without rejected execution dates, and detect `pain.001.001.09` from `HISPAS`.
- 🐧 **Linux Release Packages & Android Native Layer (#1150, #1151, #1458, #1384, #1423, #1443):** EquatePlus sign-in & PDFs, auto-sync with clean dialog cancellation during "Retrieve All", full privacy redaction, Breeze fallback icons, prebuilt `.deb` & `.flatpak` release assets, and CI-verified multi-ABI Rust/UniFFI builds on Android.
- 🛠️ **iPadOS FinTS Registration, Amex €0 Balance & Period Sync (#1449, #1446, #1444, #1379):** Verified built-in FinTS product registration inside the iOS/iPadOS TestFlight archive (Build 24 under version `0.7.5`), accurate `€0.00` Amex balance after paid statements, aligned headers during period switches, and workspace-wide `forbid(unsafe_code)` obfuscation checks.

### ✨ What's new in v0.8.6

- 🔍 **Natural Search & Document Filters:** Find bookings using natural-language queries and filter directly by attached documents.
- 🏦 **Bank, Instant Transfer & Import Fixes:** Consorsbank archive support, FFB mailbox PDFs (#1105) & FFB depot twin folding (#1103), Ford Money / Opel tax-line matching (#1102), Ford Money approval polling (#1101), Advanzia account re-add fix (#1115), Trade Republic clearing account adoption (#1114), PayPal foreign-currency bookings (#1110) & Enable Banking currency display (#1034), pending reservation retention (#1111), ING Business in bank search (#974), and instant transfer `3045` handover handling (#1121).
- 🔐 **Security & FinTS Registration:** Official releases always use GiroCrab's built-in FinTS product registration (#1092), harden in-memory connector state (#1094), and fix read-only keychain checks (#1084).
- 📱 **iOS / TestFlight – Full v0.8.6 under the hood (Build 22 under version 0.7.5):** To deliver updates without Apple review delays, the complete **v0.8.6 feature set** ships on iOS as Build 22 under version `0.7.5`.

### ✨ What's new in v0.8.5

- 🔐 **Keychain & iCloud Key Adoption:** Improved recovery and adoption of existing vault keys on macOS and iOS, plus clearer demo-mode persistence hints.
- 🏦 **Banks & Accounts:** Enable Banking fixes (including Spuerkeess), refined mobile account views, and improved category/account navigation on Windows.
- 📱 **iOS / TestFlight – Full v0.8.5 under the hood (Build 22 under version 0.7.5):** To deliver updates without Apple review delays, the complete **v0.8.5 feature set** ships on iOS as Build 22 under version `0.7.5`.
- 🧪 **Windows & Android (Alpha Preview):** Experimental alpha builds for Windows and Android are now attached directly to the release for early testing.

### ✨ What's new in v0.8.0
- 🏦 **Built-in FinTS Product Registration:** Official FinTS product registration ID is now bundled out of the box in release builds – no manual setup required.
- 🛡️ **Automatic Vault Backup & Restore:** GiroCrab now automatically creates encrypted safety backups of your vault before migrations and critical operations.
- 📈 **EquatePlus, IBKR Native Currencies & C24 Categories (#750, #720, #625, #626, #763, #678):** New EquatePlus connector (employee equity plans & PDF statements), automatic archiving of deselected accounts, native currency display per IBKR depot position (plus retry backoff), C24 category import, and custom categories/groups preserved across language changes.
- ⚡ **Major Performance Gains (#754, #759, #760):** `ListCache` for booking lists and merchant history (~20–30× faster), pre-compiled `LazyLock` regexes across importers (~1,000× faster on large imports), and targeted `apply_rules_to` after iCloud merges.
- 🏷️ **Tag Filtering & Analytics, Recurring & Multi-Select (#228, #777, #731, #755, #615, #756, #725, #753, #659):** Cashflow card follows sidebar account selection, recurring detection separates known merchants sharing an IBAN, and “Reviewed” applies to the full multi-selection.
- 📱 **iOS / TestFlight – Full v0.8.0 under the hood (watch the Build number!):** Community development is currently moving faster than Apple's review cycle for new marketing version trains. To deliver updates without review delays, the complete **v0.8.0 feature set** (including vault schema v27 for seamless iCloud sync with macOS v0.8.0) ships on iOS immediately as a new **Build under version 0.7.5**.
- 🪟 **New & Experimental – GiroCrab for Windows (`GiroCrabWindows/`):** Very early Windows preview powered by the exact same `girocrab-core`! **Looking for testers & Rust/Windows contributors** – take it for a spin, share feedback via issues (`windows`), or jump in with PRs!

### ✨ What's new in v0.7.5
- **FinTS Standing Orders (#496):** Create, edit, and delete standing orders via FinTS with TAN approval on macOS and iOS (including creating from existing bookings).
- **C24 Pockets & Counter-Accounts (#523):** Own sub-accounts/pockets are shown directly in the booking row and detail card for internal transfers.
- **Account Header & List Polish (#336, #512, #538):** Account notes appear directly in the header, the category chip can be toggled per account, and unnecessary scrollbars are hidden.
- **Budgets & Classification (#544, #541, #540):** Monthly budgets work independently of analytics, categorized income counts even with transfer wording, and switching fetch methods no longer duplicates accounts.

### ✨ What's new in v0.7.0

- 🐧 **Native Linux port (`GiroCrabLinux/`, #389, #419):** a full Qt 6/QML desktop app on the same `girocrab-core` – including Secret Service, QtWebEngine, PDF receipts, OCR, GiroCode, and `.deb` and Flatpak packages.
- 📊 **Graphical net-worth overview (#348, #415):** new sidebar view “Net worth” with net worth, donut charts, cash history and grouped cards for assets and liabilities; plus “New transactions” with account cards for unreviewed bookings.
- 🏦 **New banks & broker improvements:** Consorsbank (FinTS), easybank (credit card, PDF statements), tangible assets such as gold, real estate and vehicles, Scalable Capital rounding and depot-transfer fix (#411), FNZ/ebase portal with security transactions (#314) and Enable Banking setup hints (#344).
- 🛒 **Amazon product links & inspector comfort (#354, #299, #295, #412, #407):** clickable item links (ASIN) in the booking detail, merchant history split into “This account / All accounts”, account-group ordering for receipts and rules, and clear hints for split bookings.
- ☁️ **iCloud Drive folder “GiroCrab” (#437):** it replaces the legacy folder, existing data is copied; also sharing the Enable Banking application via iCloud Keychain (#356).
- 🛡️ **More:** in-app bug report with automatic redaction (#301), adjustable text size (#343), reset app (#241), edit and hide budgets (#430), plus dependency security updates (RUSTSEC-2023-0071, -2026-0387, -2026-0502).

**Highlights from v0.6.2:**

- 🧮 **Opening balance for accounts with a computed balance (#212, #227):** set an opening balance with an optional cut-off date and derive it from the latest statement balance with “Calibrate”; the database import picks it up. Removing it falls back to the plain sum of the bookings.
- 🗄️ **Versioned schema migrations with downgrade protection (#206, #232):** vaults migrate in numbered steps; a vault written by a newer version is refused. This version upgrades vaults to **schema 10** – make a backup copy first if you may want to open the vault in v0.6.1 again.
- 🖱️ **Drag & drop in the sidebar with an insertion line (#230)**, unambiguous PSD bank names in the FinTS directory (#145) and a copy menu on iOS (account and depot positions).

**Highlights from v0.6.1:**

- 📲 **iOS & iPadOS via Apple TestFlight:** install and auto-update the iOS app on iPhone and iPad through the **[TestFlight invitation](https://testflight.apple.com/join/KBmvKVpT)** – no Xcode build needed any more.
- 💿 **macOS installer as `.dmg` + Sparkle auto-updates:** a disk image signed and notarized by Apple (`GiroCrab-macOS-arm64.dmg`) with built-in updates via Sparkle.
- ⚡ **Category assignment in `< 1 ms` (#159):** optimistic UI update and new SQLite covering indexes keep categorising instant even with 30,000+ bookings.
- ✅ **Mark bookings as reviewed automatically (#176):** new option under *Settings › General › Bookings* – after a configurable delay or manual only.
- 🔴 **macOS Dock badge (#173) & coloured account icons (#175):** optional count of unchecked bookings in the Dock; sidebar account symbols show their account colour. Plus the shared **icon & colour popover** for accounts and groups (#183).
- 🧙 **New Apple-HIG wizards:** *Import assistant* with balance reconciliation (#181) and *Add bank* (#184).
- 🏦 **Enable Banking (PSD2) & multi-currency (#164):** Finom business accounts and multi-currency wallets sharing one IBAN; pending bookings for comdirect (#186) and bunq (#187).
- 📣 **Project notices (#185):** a calm, signed notice feed – no release needed, no tracking.

**Highlights v0.4.0 – v0.5.5:**

- 🗄️ **Direct database import:** an encrypted `.sqlite` database (accounts, category tree, notes, depot holdings, PDF statements) is opened **read-only**.
- 📁 **Custom account groups & subgroups:** freely sortable, synced via iCloud, with a totals row.
- ☁️ **Optional vault sync** between Macs and iOS devices via an encrypted SQLCipher snapshot merge — through iCloud Drive or a folder of your own (e.g. Syncthing, Nextcloud, WebDAV).
- 🔒 **Merchant logos opt-in only (#38):** online logos are **off** by default; without opt-in everything stays 100 % local.
