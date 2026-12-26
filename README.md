<p align="center">
  <img src="docs/assets/app-icon.png" alt="GiroCrab – App-Icon" width="112" height="112">
</p>

<h1 align="center">GiroCrab</h1>

<p align="center"><b>🇩🇪 <a href="#-deutsch">Deutsch</a> · 🇬🇧 <a href="#-english">English</a> · 🌐 <a href="https://girocrab.de">girocrab.de</a> · ☕ <a href="#-projekt-unterstützen-freiwillige-zuwendung">Unterstützen / Tip</a></b></p>

<h3 align="center">Die freie, native Banking-App für Mac, iPhone &amp; iPad.</h3>

<p align="center">FinTS 3.0 · PSD2 · SEPA · Datenimport — 100&nbsp;% lokal verschlüsselt, kostenlos, Daten bleiben auf deinem Gerät.</p>

<p align="center">
  <a href="https://github.com/GiroCrab/GiroCrab/releases/latest/download/GiroCrab-macOS-arm64.dmg"><img src="docs/assets/download-macos.svg" alt="Für macOS laden – v0.9.4 · Apple Silicon (.dmg)" width="260" height="56"></a>
  &nbsp;
  <a href="https://testflight.apple.com/join/KBmvKVpT"><img src="docs/assets/download-ios.svg" alt="iOS &amp; iPadOS App – kostenlos via Apple TestFlight" width="260" height="56"></a>
</p>

<p align="center"><sub>✓ Offiziell von Apple notarisiert · ✓ Automatische Updates · ✓ Version v0.9.4</sub></p>

<p align="center">
  <a href="https://github.com/GiroCrab/GiroCrab/releases/latest/download/girocrab-windows-x86_64-setup.exe"><img src="docs/assets/download-windows-alpha.svg" alt="Für Windows laden (Alpha – Frühe Vorschau)" width="260" height="56"></a>
  &nbsp;
  <a href="https://github.com/GiroCrab/GiroCrab/releases/latest/download/GiroCrab-Android-alpha.apk"><img src="docs/assets/download-android-alpha.svg" alt="Für Android laden (Alpha – Frühe Vorschau)" width="260" height="56"></a>
  &nbsp;
  <a href="https://github.com/GiroCrab/GiroCrab/releases/latest"><img src="docs/assets/download-linux-alpha.svg" alt="Für Linux laden (.deb &amp; .flatpak – Releases)" width="260" height="56"></a>
</p>
<p align="center"><sub>🧪 <strong>Linux, Windows &amp; Android (frühes Alpha-Stadium):</strong> Vorab-Builds (.deb / .flatpak / APK / EXE) zum Ausprobieren (idealerweise im Demo-Modus) – noch nicht auf dem Stand von macOS &amp; iOS.</sub></p>
<p align="center">
  <a href="https://github.com/GiroCrab/GiroCrab/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/GiroCrab/GiroCrab?label=release&color=2ea44f"></a>
  <a href="https://github.com/GiroCrab/GiroCrab/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/GiroCrab/GiroCrab/total?color=007AFF"></a>
  <a href="https://github.com/GiroCrab/GiroCrab/stargazers"><img alt="Stars" src="https://img.shields.io/github/stars/GiroCrab/GiroCrab?style=flat"></a>
  <a href="https://paypal.me/aprinz"><img alt="Unterstützen via PayPal" src="https://img.shields.io/badge/unterst%C3%BCtzen-PayPal-00457C?style=flat&logo=paypal&logoColor=white"></a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/overview-dark.png">
    <img src="docs/screenshots/overview.png" alt="GiroCrab – Übersicht mit Konten, Salden und Buchungen (fiktive Demo-Daten)" width="900">
  </picture>
</p>

<p align="center"><sub>⭐ Gefällt dir GiroCrab? Ein <a href="https://github.com/GiroCrab/GiroCrab/stargazers">Stern auf GitHub</a> hilft dem Projekt – und wer mag, spendiert einen <a href="https://paypal.me/aprinz">☕ Kaffee via PayPal</a> (freiwillig, ohne Gegenleistung). · <i>Enjoying GiroCrab? Leave a star or <a href="https://paypal.me/aprinz">buy a coffee via PayPal</a>.</i></sub></p>

---

## 🇩🇪 Deutsch

**Open-Source-Online-Banking für Mac, iPhone und iPad: lokal, verschlüsselt, ohne Server und ohne Tracking.**

GiroCrab ruft Konten, Karten und Depots direkt bei deinen Banken ab, sortiert die Buchungen in Kategorien und
führt Überweisungen aus. Alle Daten liegen in einem verschlüsselten Tresor auf deinem Gerät.
Die App ist frei (GPLv3) und ein junges Community-Projekt: Die Bankenabdeckung wächst noch. Für Linux, Windows und Android gibt es
frühe Alpha-Versionen.

[Installation](#installation) · [Funktionen](#funktionen) · [Bank verbinden](#bank-verbinden) · [Unterstützte Banken](#unterstützte-banken--schnittstellen) · [Datenschutz](#datenschutz-und-sicherheit) · [Selbst bauen](#selbst-bauen) · [Rechtliches](#rechtlicher-hinweis--haftungsausschluss-zag--psd2) · [Screenshots](#-screenshots)

<!-- Nur die aktuelle Version. Ältere Abschnitte (DE + EN) beim Release nach docs/release-notes.md verschieben. -->
### ✨ Neu in v0.9.4

- 🔐 **Android & Release (#3213, #3227, #3197, #3174):** Die Alpha-APK enthält wieder die eingebaute FinTS-Produktregistrierung. Der Android-Job des Release-Workflows prüft sie an der dort gebauten Debug-APK und bricht ab, wenn sie fehlt; die ausgelieferte, lokal signierte Alpha-APK durchläuft diese Prüfung nicht. Die APK trägt die Version aus dem letzten `v*`-Tag (Obtainium erkennt Updates) und ist mit einem festen Signaturschlüssel signiert, sodass Updates über die installierte Version funktionieren.
- 🏦 **Banken & Abruf (#2379, #3154, #3199, #3170):** norisbank-Postfach im Browserfenster mit Downloads in den Tresor (Linux), comdirect zeigt den Empfänger von Lastschriften über die REST-API, PIN oder Secret eines Zugangs werden nur gespeichert, wenn der Tresor es annimmt, HTML-Tags aus den Hinweisen der Empfängerprüfung entfernt.
- 💸 **Überweisungen (#3171, #3172, #3173, #3169):** Erklärung zum TAN-Abgleich von Betrag und IBAN-Ende unter macOS, Linux und Windows; die Anzeige beim Übermitteln einer Überweisung kehrt ins Hauptfenster zurück; AutoFill überschreibt den Verwendungszweck nicht mehr mit dem Benutzernamen.
- 🐧 **Linux (#2986, #3116, #1784, #2502, #3053, #1124):** Kontoinformationen der Kopfleiste ein- und ausblenden, das ausgewählte Konto aus Kopfleiste, Menü und Palette abrufen, Trading 212 wie am Mac einrichten, Buchungen löschen (auch mehrere) und eine neue Kategorie direkt im Kategorisieren-Dialog anlegen.
- 🖥️ **macOS & Windows (#3164, #3157, #3163, #3147, #2773):** Kompakte Buchungszeilen bleiben bei Mehrfachauswahl eingeklappt, Mehrfachauswahl beim Drucken von Umsätzen, Salden in der Seitenleiste umbrechen erst bei Platzmangel; Windows zeigt Aufteilungen und gefilterte Teilbeträge, schützt Aufteilungen beim Kategorisieren und lädt die Summen der gesamten Ansicht aus dem Kern; Tags je Teil einer Splitbuchung.
- 📥 **Import, Kern & Portal (#3166, #3167, #3168, #3098, #3088, #3210, #3220, #3090):** Datenbank-Import mit PDF-Bilanz im Ergebnis, Vorschlägen für Kategorie-Konflikte und Fortschritt der PDF-Prüfung; Startsaldo mit Datum im Druck- und PDF-Bericht; Steuer auf die Vorabpauschale wird als Investition erkannt; SQLite-Seitencache je offenem Tresor auf 16 MiB und Betrag/Währung im Datumsindex beschleunigen große Tresore; der Datenspeicher gelöschter Logins wird nicht mehr parallel entfernt.

Ältere Versionen: [docs/release-notes.md](docs/release-notes.md#-deutsch)

### Installation

Aktuelle Version: **v0.9.4**

| Gerät | Voraussetzung | Installation |
|---|---|---|
| **Mac** | macOS 15+, Apple Silicon | [`GiroCrab-macOS-arm64.dmg`](https://github.com/GiroCrab/GiroCrab/releases/latest/download/GiroCrab-macOS-arm64.dmg) öffnen und die App nach „Programme“ ziehen, oder per [Homebrew](docs/homebrew.md). Von Apple notarisiert, aktualisiert sich selbst. |
| **iPhone, iPad** | iOS / iPadOS 18+ | [Beta über TestFlight](https://testflight.apple.com/join/KBmvKVpT) |
| **Linux** (Alpha) | amd64 oder arm64 | `.deb` oder `.flatpak` aus dem [neuesten Release](https://github.com/GiroCrab/GiroCrab/releases/latest), siehe [GiroCrabLinux](GiroCrabLinux/README.md) |
| **Windows** (Alpha) | Windows 10/11, x64 | [Installer](https://github.com/GiroCrab/GiroCrab/releases/latest/download/girocrab-windows-x86_64-setup.exe) oder portable ZIP, siehe [docs/windows.md](docs/windows.md) |
| **Android** (Alpha) | – | [APK](https://github.com/GiroCrab/GiroCrab/releases/latest/download/GiroCrab-Android-alpha.apk) von Hand oder [über Obtainium](docs/android-installation.md) |

Die Alpha-Versionen sind noch nicht auf dem Stand von macOS und iOS. Probiere sie am besten im Demo-Modus aus.
Für Intel-Macs gibt es keine fertige App, dort hilft nur [selbst bauen](#selbst-bauen).

### Funktionen

Der Umfang gilt für macOS und iOS; einzelne Funktionen gibt es nur auf dem Mac.

**Konten und Buchungen**

- 🏦 **Umsätze, Salden und Depots** über FinTS 3.0 / HBCI, PSD2, offizielle Schnittstellen und Bankportale ([Liste](#unterstützte-banken--schnittstellen)).
- 🏷️ **Kategorien, Regeln und Tags**; Händler werden lokal erkannt. Privatpersonen erhalten nur neutrale Initialen.
- ✅ **Schnell durchsehen:** Buchungen mit der Leertaste als geprüft markieren, Notizen per Doppelklick bearbeiten, per Rechtsklick alle Buchungen eines Empfängers zeigen.
- 📈 **Vermögen:** Nettovermögen, Sparpläne, Sachwerte und Darlehen mit Tilgungsfortschritt.
- 📤 **Export**, u. a. als CAMT.053-Kontoauszug.

**Zahlungen**

- 💸 **Überweisung und Echtzeitüberweisung** per FinTS mit IBAN- und Empfängerprüfung (VoP), pushTAN, SecureGo plus und chipTAN/photoTAN.
- 📄 **Rechnung statt Abtippen:** PDF auf das Überweisungsfenster ziehen oder Text einfügen (`⇧⌘V`). GiroCrab liest ZUGFeRD / Factur-X, GiroCode und PDF-Text. „Neue Überweisung aus Buchung …“ füllt das Formular aus einer alten Buchung vor.
- 📑 **Sammelüberweisung** mit einer TAN und CSV-Import, wenn die Bank das per FinTS anbietet (nicht als Echtzeitüberweisung).
- 🗓️ **Geplant:** Terminüberweisungen ansehen, Daueraufträge anlegen, ändern und löschen.
- 🧾 **Lastschriften:** Mandate und Gläubiger-ID verwalten, Einzüge als pain.008-Datei erzeugen oder per FinTS einreichen, Rücklastschriften erkennen.

**Geräte**

- ☁️ **Abgleich zwischen Mac, iPhone und iPad** über iCloud Drive oder einen eigenen Ordner (z. B. Syncthing, Nextcloud). Standardmäßig aus, übertragen werden nur verschlüsselte Kopien ([so funktioniert es](docs/SYNC_ABGLEICH.md)).
- 🌐 **Deutsch und Englisch**, Hell- und Dunkelmodus nach Systemeinstellung.

### Bank verbinden

1. **Ablage › Bank hinzufügen …** wählen und die Bank suchen.
   - **FinTS** (z. B. Sparkassen, Volksbanken, DKB, ING, comdirect, Consorsbank): mit Online-Banking-Kennung und PIN anmelden.
   - **Eigene Anbindung** (z. B. Trade Republic, Scalable Capital, bunq, PayPal): mit den Zugangsdaten oder dem API-Schlüssel des Anbieters anmelden.
   - **PSD2** (z. B. N26, C24, Revolut): einmalig einen eigenen, kostenlosen Zugang bei Enable Banking einrichten. [Interaktive Anleitung](https://girocrab.de/girocrab_psd2_anleitung.html) · [Anleitung als Text](docs/enable-banking-setup.md)
2. Die Freigabe in der App deiner Bank bestätigen. GiroCrab legt die gefundenen Konten an.
3. Mit `⌘R` rufst du später alle Konten ab.

**Läuft das über einen Drittanbieter?** Bei FinTS und den eigenen Anbindungen spricht dein Gerät direkt mit der Bank.
Nur PSD2 läuft über Enable Banking, weil Banken dafür ein Zertifikat verlangen, das eine Open-Source-App nicht mitliefern kann.
Hat eine Bank keine passende Schnittstelle, nutzt GiroCrab die Schnittstellen ihrer App oder Website oder liest das Bankportal
in einem eingebauten Browserfenster. Diese inoffiziellen Wege können jederzeit ausfallen.

### Vorhandene Daten übernehmen

GiroCrab übernimmt Umsätze, Kategorien und Notizen aus unterstützten Exportdateien sowie aus einer verschlüsselten
`.sqlite`-Datenbank, die nur gelesen wird. Vor dem Import zeigt eine Vorschau, was erkannt wurde. Bankzugänge richtest du danach separat ein.

<!-- TODO(Andreas): bitte prüfen: Screenshot des Import-Assistenten ohne Fremdmarke neu aufnehmen (alte Import-Screenshots entfernt) -->

- **Kategorien** (`Haushalt\Lebensmittel`) bleiben als Baum erhalten.
- **Keine doppelten Buchungen:** Ein erneuter Import oder später abgerufene, überlappende Tage werden erkannt. Vorhandene Buchungen werden um Kategorie und Notiz ergänzt.
- **Datenbank-Import:** Ein bereits verwendetes Zielkonto musst du ausdrücklich auswählen, ein gelöschtes kann neu angelegt werden. Ein erneuter Import kann bei sicher zugeordneten Buchungen auch Verwendungszweck und Buchungstext aktualisieren; deine eigenen Textkorrekturen haben Vorrang.

### Unterstützte Banken & Schnittstellen

<!-- sync:connectors:start -->
**Browser-Portal (inoffiziell):** [Advanzia Bank](docs/advanzia-connector.md), [AirPlus Corporate Card](docs/airplus-connector.md), Amazon Bestellungen, [Amazon Visa (Web-Portal)](docs/amazon-visa-connector.md), American Express (Web-Portal), [AXA Mitarbeiter Shareplan](docs/axashareplan-connector.md), [Berghaus & Cie (Weindepot)](docs/berghauscie-connector.md), Edenred, [EquatePlus](docs/equateplus-connector.md), [LBS Süd (Bausparen)](docs/lbs-sued-connector.md), [norisbank (Postfach, inoffiziell)](docs/norisbank-postfach.md), [quirion](docs/quirion-connector.md), [Raisin / WeltSparen](docs/raisin-connector.md), [Schwäbisch Hall (Bausparen)](docs/schwaebisch-hall-connector.md), [Sharinbox (Société Générale)](docs/sharinbox-connector.md), [Union Investment](docs/unioninvestment-connector.md)

**FinTS 3.0:** 1822direkt, [Consorsbank](docs/consorsbank-connector.md), FinTS-Banken (BLZ + URL), [flatex (flatexDEGIRO Bank)](docs/flatex-connector.md), ING, [Miles & More Kreditkarte (Deutsche Bank)](docs/miles-and-more-connector.md), [norisbank](docs/norisbank-postfach.md), Volksbank Kassel Göttingen

**Direkt-API (inoffiziell):** [Alte Leipziger (Bausparen)](docs/alte-leipziger-connector.md), [Ayvens Bank](docs/ayvens-bank-connector.md), BHW Bausparkasse, [BW-Bank Kreditkarte (Kartenservice online)](docs/bwbank-connector.md), [Consorsbank (Online-Archiv, inoffiziell)](docs/consorsbank-connector.md), [easybank (ehem. Barclays)](docs/easybank-connector.md), FFB (FIL Fondsbank), Finpension, [FNZ Bank](docs/fnz-connector.md), Ford Money, [Go & Grow](docs/goandgrow-connector.md), Hanseatic Bank, [ING (Post-Box, inoffiziell)](docs/ing-postbox.md), [Monefit SmartSaver](docs/monefit-connector.md), Opel Direktbank, [Scalable Capital](docs/scalable-capital-connector.md), [Trade Republic](docs/trade-republic-connector.md), [Uberspace](docs/uberspace-connector.md), [Volkswagen Bank](docs/volkswagen-bank-connector.md)

**Offizielle API:** [Bitcoin Core](docs/bitcoin-core-connector.md), Bitcoin-Wallet (xpub/ypub/zpub), [Bitpanda](docs/bitpanda-connector.md), bunq, comdirect, [Ethereum-Adressen](docs/ethereum-connector.md), Interactive Brokers (IBKR), [Kontist](docs/kontist-connector.md), PayPal, Trading 212

**PSD2 (Enable Banking):** [Amazon Visa](docs/amazon-visa-connector.md), American Express, Bank Norwegian, C24, ING Business, N26, PayPal (DE), Revolut, Weitere Banken per PSD2 (Enable Banking)

Weitere deutsche Banken mit FinTS 3.0 (PIN/TAN) lassen sich über BLZ und FinTS-URL anbinden (2.410 Institute im [FinTS-Verzeichnis](girocrab-core/data/fints_directory.tsv), u. a. Sparkassen, Volksbanken/VR-Banken, DKB, Deutsche Bank, Postbank); europäische PSD2-Banken über Enable Banking mit einer eigenen, kostenlosen Anwendung.

Zugangsarten, Stärken/Einschränkungen und bankzentrierte Funktionsmatrix: [docs/connectors.md](docs/connectors.md).
<!-- sync:connectors:end -->

Neue Bank anbinden: [`connectors/template.rs`](girocrab-core/src/connectors/template.rs) und [CONTRIBUTING.md](CONTRIBUTING.md).

### Bankpatenschaften

Hilf als freiwilliger [Bank-Tester oder Adapter-Maintainer](docs/bank-community.md) mit – auch ohne Programmierkenntnisse. Die [Betreuungsübersicht](docs/bank-coverage.md) zeigt, wo Unterstützung gesucht wird.

### 🔗 Zusammenspiel mit anderen Apps

- **Buchungen in andere Apps ziehen (macOS):** Eine oder mehrere Buchungen lassen sich aus der Liste in andere Programme ziehen; sie tragen alle Angaben der Buchung als JSON mit, dazu die Belege, die an ihr hängen (Format: [docs/booking-drag.md](docs/booking-drag.md)). Die Belegverwaltung [Receipts Space](https://receipts-app.com/) legt daraus Einträge an, mit Beleg oder als Platzhalter, dem nur noch der Beleg fehlt.
- **Lokale Schnittstelle (macOS, Linux, Windows):** Unter „Einstellungen → Analyse“ kannst du Konten und Buchungsfelder für lokale Programme und MCP-Clients freigeben. Der Zugriff ist standardmäßig aus und benötigt einen Zugangsschlüssel. Änderungen brauchen eine eigene Freigabe ([Anleitung](docs/local-api.md)).

### Datenschutz und Sicherheit

- **Verschlüsselter Tresor:** SQLCipher (AES-256) mit zufälligem Schlüssel. Er liegt im Schlüsselbund des Systems und verlässt das Gerät nur, wenn du ihn selbst teilst oder den Abgleich einschaltest.
- **PIN und TAN:** Eine PIN wird nur gespeichert, wenn du es willst, und dann im Tresor (also auch in dessen verschlüsselten Kopien und Sicherungen). TANs bleiben im Arbeitsspeicher.
- **Keine Telemetrie.** Händler-Logos lädt GiroCrab erst nach deiner Zustimmung aus dem Netz. Den Goldpreis fragt es nur ab, wenn du Gold als Sachwert führst, ohne Mengen oder persönliche Daten.
- **Sicherheitssperre:** Gefährdet eine Version den Bankzugang, kann der Herausgeber sie per signierter Datei sperren. Sie kontaktiert dann bis zum Update keine Bank mehr; Lesen und Exportieren gehen weiter ([Details](docs/banking-policy.md)).

Alle Einzelheiten und der Meldeweg für Sicherheitslücken stehen in [SECURITY.md](SECURITY.md). **Bitte nie echte Bankdaten oder Zugangsdaten in Issues posten.**

### Selbst bauen

Voraussetzungen: macOS 15+, Xcode 16+ und [rustup](https://rustup.rs).

```bash
./build-xcframework.sh          # Rust-Kern + Swift-Bindings
cargo run -- --demo-seed        # App mit erfundenen Demo-Daten starten
cargo test -p girocrab-core     # Tests
```

- **iPhone / iPad:** `GiroCrabApp/Xcode/GiroCrab.xcodeproj` in Xcode öffnen, unter *Signing & Capabilities* dein Team wählen und auf dem Gerät installieren. Mit einer persönlichen Apple-ID signierte Apps laufen nur begrenzte Zeit.
- **Intel-Mac:** `rustup target add x86_64-apple-darwin`, in `build-xcframework.sh` das Ziel `aarch64-apple-darwin` durch `x86_64-apple-darwin` ersetzen (`TARGETS`, `MAC_LIB`), dann `./build-xcframework.sh --no-sim` und `swift build` in `GiroCrabApp/`.
- **FinTS:** Offizielle Releases enthalten GiroCrabs Produkt-ID der Deutschen Kreditwirtschaft, selbst gebaute Versionen nicht. Dort trägst du eine eigene ID ein ([docs/fints-registrierung.md](docs/fints-registrierung.md)).
- **Linux, Windows:** [GiroCrabLinux/README.md](GiroCrabLinux/README.md), [docs/windows.md](docs/windows.md).

**Aufbau:** Der Rust-Kern `girocrab-core` enthält Tresor, Regeln, Händler-Erkennung und Bank-Anbindungen.
Darauf sitzen die nativen Oberflächen: `GiroCrabApp` (SwiftUI, macOS und iOS), `GiroCrabLinux` (Qt/QML), `GiroCrabWindows` (Slint) und `GiroCrabAndroid` (Jetpack Compose).

**Mitmachen:** Lies [CONTRIBUTING.md](CONTRIBUTING.md) und lass dir ein Issue zuweisen, **bevor** du anfängst (Kleinstkorrekturen ausgenommen).

### Rechtlicher Hinweis / Haftungsausschluss (ZAG / PSD2)

GiroCrab ist ein **kostenloses, nicht-kommerzielles Open-Source-Werkzeug zur ausschließlich eigenen Nutzung** (selbst gehostete Software).
Es ist **kein Zahlungsauslösedienst und kein Kontoinformationsdienst im Sinne des ZAG bzw. der Richtlinie (EU) 2015/2366 (PSD2)**
und wird auch nicht als solcher angeboten.

- **Rein lokal:** Alle Verbindungen laufen ausschließlich direkt zwischen **Ihrem Gerät** und **Ihrer Bank** – mit **Ihren** Zugangsdaten,
  **Ihrer** FinTS-Produktregistrierung und **Ihren** API-Schlüsseln. Die Entwickler betreiben **keinen** Server; Konto-, Buchungs- oder
  Zugangsdaten gelangen **zu keinem Zeitpunkt** an die Entwickler. Die optionale iCloud-Synchronisation nutzt ausschließlich Ihren
  eigenen iCloud-Drive-Speicher (verschlüsselter Snapshot; den Schlüssel teilen Sie per Zwischenablage oder auf Wunsch über den iCloud-Schlüsselbund, siehe [Abgleich](docs/SYNC_ABGLEICH.md)).
- **Nutzung auf eigenes Risiko, ohne Gewährleistung** (siehe GPLv3). Das gilt insbesondere für **SEPA-Überweisungen** – prüfen Sie
  Empfänger, IBAN und Betrag vor jeder Freigabe selbst – sowie für **inoffizielle Schnittstellen** (z. B. Trade Republic), die
  jederzeit ausfallen können und gegen Nutzungsbedingungen des Anbieters verstoßen können.
- Wer GiroCrab **für Dritte** betreibt, braucht ggf. eine BaFin-Erlaubnis – das ist nicht der vorgesehene Einsatzzweck.
- Keine Anlageberatung; ISIN/WKN-Angaben sind Referenzdaten ohne Gewähr. Marken gehören ihren Inhabern und dienen nur der Wiedererkennung.

<sub>Genannte Marken von Banken und Zahlungsdiensten gehören ihren jeweiligen Inhabern. GiroCrab ist unabhängig von diesen Anbietern.</sub>

---

## 🇬🇧 English

**Open-source online banking for Mac, iPhone and iPad: local, encrypted, no server and no tracking.**

GiroCrab fetches accounts, cards and portfolios directly from your banks, sorts bookings into categories and
sends transfers. All data stays in an encrypted vault on your device.
The app is free (GPLv3) and a young community project: bank coverage is still growing. Early alpha versions are available for Linux,
Windows and Android.

[Installation](#installation-1) · [Features](#features) · [Connect a bank](#connect-a-bank) · [Supported banks](#supported-banks--interfaces) · [Privacy](#privacy-and-security) · [Build it yourself](#build-it-yourself) · [Legal](#legal-notice--disclaimer-psd2--zag) · [Screenshots](#-screenshots)

### ✨ What's new in v0.9.4

- 🔐 **Android & release (#3213, #3227, #3197, #3174):** The alpha APK again carries the built-in FinTS product registration. The release workflow's Android job verifies it on the debug APK it builds and aborts if it is missing; the shipped, locally signed alpha APK does not go through that check. The APK takes its version from the last `v*` tag (Obtainium detects updates) and is signed with a fixed key so updates over the installed version work.
- 🏦 **Banks & fetching (#2379, #3154, #3199, #3170):** norisbank mailbox in a browser window with downloads into the vault (Linux), comdirect shows the payee of direct debits via the REST API, a login's PIN or secret is only stored if the vault accepts it, HTML tags removed from recipient-check hints.
- 💸 **Transfers (#3171, #3172, #3173, #3169):** Explanation of the TAN comparison of amount and IBAN ending on macOS, Linux and Windows; the display returns to the main window when a transfer is submitted; AutoFill no longer overwrites the reference with the username.
- 🐧 **Linux (#2986, #3116, #1784, #2502, #3053, #1124):** Show and hide header account information, fetch the selected account from header, menu and palette, set up Trading 212 as on the Mac, delete transactions (several at once) and create a new category right in the categorise dialog.
- 🖥️ **macOS & Windows (#3164, #3157, #3163, #3147, #2773):** Compact booking rows stay collapsed during multi-select, multi-select when printing transactions, sidebar balances wrap only when space runs short; Windows shows splits and filtered partial amounts, protects splits while categorising and loads whole-view totals from the core; tags per part of a split transaction.
- 📥 **Import, core & portal (#3166, #3167, #3168, #3098, #3088, #3210, #3220, #3090):** Database import with PDF balance in the result, category conflict suggestions and PDF check progress; opening balance with date in print and PDF report; tax on the advance lump sum recognised as an investment; a 16 MiB SQLite page cache per open vault and amount/currency in the date index speed up large vaults; the data store of deleted logins is no longer removed in parallel.

Older versions: [docs/release-notes.md](docs/release-notes.md#-english)

### Installation

Current version: **v0.9.4**

| Device | Requires | How to install |
|---|---|---|
| **Mac** | macOS 15+, Apple Silicon | Open [`GiroCrab-macOS-arm64.dmg`](https://github.com/GiroCrab/GiroCrab/releases/latest/download/GiroCrab-macOS-arm64.dmg) and drag the app to Applications, or use [Homebrew](docs/homebrew.md). Notarized by Apple, updates itself. |
| **iPhone, iPad** | iOS / iPadOS 18+ | [Beta via TestFlight](https://testflight.apple.com/join/KBmvKVpT) |
| **Linux** (alpha) | amd64 or arm64 | `.deb` or `.flatpak` from the [latest release](https://github.com/GiroCrab/GiroCrab/releases/latest), see [GiroCrabLinux (German)](GiroCrabLinux/README.md) |
| **Windows** (alpha) | Windows 10/11, x64 | [Installer](https://github.com/GiroCrab/GiroCrab/releases/latest/download/girocrab-windows-x86_64-setup.exe) or portable ZIP, see [docs/windows.md (German)](docs/windows.md) |
| **Android** (alpha) | – | [APK](https://github.com/GiroCrab/GiroCrab/releases/latest/download/GiroCrab-Android-alpha.apk) by hand or [via Obtainium](docs/android-installation.md#-english) |

The alpha versions are not yet on par with macOS and iOS and are best tried in demo mode.
There is no ready-made app for Intel Macs; you can [build it yourself](#build-it-yourself).

### Features

This list describes macOS and iOS; some features are Mac-only.

**Accounts and bookings**

- 🏦 **Transactions, balances and portfolios** via FinTS 3.0 / HBCI, PSD2, official APIs and bank portals ([list](#supported-banks--interfaces)).
- 🏷️ **Categories, rules and tags**; merchants are recognised locally. Private individuals only get neutral initials.
- ✅ **Quick review:** mark bookings as checked with the space bar, edit notes with a double-click, right-click to show all bookings of a counterparty.
- 📈 **Wealth:** net worth, savings plans, tangible assets and loans with repayment progress.
- 📤 **Export**, including CAMT.053 statements.

**Payments**

- 💸 **Transfers and instant transfers** via FinTS with IBAN check and Verification of Payee (VoP), pushTAN, SecureGo plus and chipTAN/photoTAN.
- 📄 **No retyping of invoices:** drop a PDF onto the transfer window or paste text (`⇧⌘V`). GiroCrab reads ZUGFeRD / Factur-X, EPC QR codes and PDF text. You can also pre-fill a transfer from an earlier booking.
- 📑 **Batch transfers** with one TAN and CSV import where the bank offers them via FinTS (not as instant transfers).
- 🗓️ **Planned:** view scheduled transfers; create, edit and delete standing orders.
- 🧾 **Direct debits:** manage mandates and the creditor ID, create collections as pain.008 files or submit them via FinTS, detect returned debits.

**Devices**

- ☁️ **Sync between Mac, iPhone and iPad** through iCloud Drive or a folder of your own (e.g. Syncthing, Nextcloud). Off by default; only encrypted copies are transferred ([how it works, in German](docs/SYNC_ABGLEICH.md)).
- 🌐 **German and English**, light and dark mode following the system.

### Connect a bank

1. Choose **File › Add Bank…** and search for your bank.
   - **FinTS** (e.g. Sparkassen, Volksbanken, DKB, ING, comdirect, Consorsbank): sign in with your online banking ID and PIN.
   - **Dedicated connector** (e.g. Trade Republic, Scalable Capital, bunq, PayPal): sign in with the provider's credentials or API key.
   - **PSD2** (e.g. N26, C24, Revolut): set up your own free Enable Banking access once. Guides in German: [interactive](https://girocrab.de/girocrab_psd2_anleitung.html) · [text](docs/enable-banking-setup.md)
2. Confirm the request in your bank's app. GiroCrab creates the accounts it finds.
3. Later, `⌘R` fetches all accounts.

**Is a third party involved?** With FinTS and the dedicated connectors, your device talks directly to the bank.
Only PSD2 goes through Enable Banking, because banks require a certificate that an open-source app cannot ship.
Where a bank has no suitable interface, GiroCrab uses the interfaces of its app or website, or reads the bank portal in a built-in
browser window. These unofficial routes can break at any time.

### Importing existing data

GiroCrab imports transactions, categories and notes from supported export files and from an encrypted `.sqlite` database,
which is only read. A preview shows what was recognised before anything is imported. Bank connections are set up separately afterwards.

- **Categories** (`Household\Groceries`) are kept as a tree.
- **No duplicate bookings:** a repeated import or overlapping days fetched later are recognised. Existing bookings are enriched with category and note.
- **Database import:** a target account already in use has to be selected explicitly; a deleted one can be created again. For bookings matched with certainty, a repeated import can also update purpose and booking text; your own text corrections take precedence.

### Supported Banks & Interfaces

<!-- sync:connectors:start -->
**Browser portal (unofficial):** [Advanzia Bank](docs/advanzia-connector.md), [AirPlus Corporate Card](docs/airplus-connector.md), Amazon orders, [Amazon Visa (web portal)](docs/amazon-visa-connector.md), American Express (web portal), [AXA Mitarbeiter Shareplan](docs/axashareplan-connector.md), [Berghaus & Cie (Weindepot)](docs/berghauscie-connector.md), Edenred, [EquatePlus](docs/equateplus-connector.md), [LBS Süd (Bausparen)](docs/lbs-sued-connector.md), [norisbank (post box, unofficial)](docs/norisbank-postfach.md), [quirion](docs/quirion-connector.md), [Raisin / WeltSparen](docs/raisin-connector.md), [Schwäbisch Hall (Bausparen)](docs/schwaebisch-hall-connector.md), [Sharinbox (Société Générale)](docs/sharinbox-connector.md), [Union Investment](docs/unioninvestment-connector.md)

**FinTS 3.0:** 1822direkt, [Consorsbank](docs/consorsbank-connector.md), FinTS banks (bank code + URL), [flatex (flatexDEGIRO Bank)](docs/flatex-connector.md), ING, [Miles & More Kreditkarte (Deutsche Bank)](docs/miles-and-more-connector.md), [norisbank](docs/norisbank-postfach.md), Volksbank Kassel Göttingen

**Direct API (unofficial):** [Alte Leipziger (Bausparen)](docs/alte-leipziger-connector.md), [Ayvens Bank](docs/ayvens-bank-connector.md), BHW Bausparkasse, [BW-Bank Kreditkarte (Kartenservice online)](docs/bwbank-connector.md), [Consorsbank (Online-Archiv, unofficial)](docs/consorsbank-connector.md), [easybank (ehem. Barclays)](docs/easybank-connector.md), FFB (FIL Fondsbank), Finpension, [FNZ Bank](docs/fnz-connector.md), Ford Money, [Go & Grow](docs/goandgrow-connector.md), Hanseatic Bank, [ING (Post-Box, unofficial)](docs/ing-postbox.md), [Monefit SmartSaver](docs/monefit-connector.md), Opel Direktbank, [Scalable Capital](docs/scalable-capital-connector.md), [Trade Republic](docs/trade-republic-connector.md), [Uberspace](docs/uberspace-connector.md), [Volkswagen Bank](docs/volkswagen-bank-connector.md)

**Official API:** [Bitcoin Core](docs/bitcoin-core-connector.md), Bitcoin-Wallet (xpub/ypub/zpub), [Bitpanda](docs/bitpanda-connector.md), bunq, comdirect, [Ethereum-Adressen](docs/ethereum-connector.md), Interactive Brokers (IBKR), [Kontist](docs/kontist-connector.md), PayPal, Trading 212

**PSD2 (Enable Banking):** [Amazon Visa](docs/amazon-visa-connector.md), American Express, Bank Norwegian, C24, ING Business, More banks via PSD2 (Enable Banking), N26, PayPal (DE), Revolut

Further German banks with FinTS 3.0 (PIN/TAN) can be connected via bank code and FinTS URL (2,410 institutions in the [FinTS directory](girocrab-core/data/fints_directory.tsv), e.g. Sparkassen, Volksbanken, DKB, Deutsche Bank, Postbank); European PSD2 banks via Enable Banking with your own free application.

Access types, trade-offs and bank-centric feature matrix: [docs/connectors.md](docs/connectors.md).
<!-- sync:connectors:end -->

Adding a bank: [`connectors/template.rs`](girocrab-core/src/connectors/template.rs) and [CONTRIBUTING.md](CONTRIBUTING.md).

### Bank Community

Volunteer as a [bank tester or connector maintainer](docs/bank-community.md) – no coding required for testers. See the [community coverage](docs/bank-coverage.md) for open roles.

### 🔗 Working with other apps

- **Drag bookings into other apps (macOS):** One or more bookings can be dragged from the list into other programs; they carry all of the booking's details as JSON, together with the receipts attached to it (format: [docs/booking-drag.md](docs/booking-drag.md)). The receipt manager [Receipts Space](https://receipts-app.com/) turns them into entries, with the receipt or as a placeholder that only lacks it.
- **Local interface (macOS, Linux, Windows):** In Settings → Analysis, choose which accounts and transaction fields to share with local programs and MCP clients. Access is off by default and requires an access key. Changes require separate permission ([guide in German](docs/local-api.md)).

### Privacy and security

- **Encrypted vault:** SQLCipher (AES-256) with a random key. The key is kept in the system keychain and leaves the device only if you share it yourself or turn on sync.
- **PIN and TAN:** a PIN is stored only if you want it to be, and then inside the vault (and so also in its encrypted copies and backups). TANs stay in memory.
- **No telemetry.** Merchant logos are loaded from the network only after you agree. The gold price is requested only if you track gold as a tangible asset, without quantities or personal data.
- **Security lock:** if a version endangers bank access, the publisher can block it with a signed file. It then stops contacting banks until it is updated; reading and exporting keep working ([details](docs/banking-policy.md)).

Full details and how to report a vulnerability: [SECURITY.md](SECURITY.md#english). **Never post real bank data or credentials in issues.**

### Build it yourself

Requirements: macOS 15+, Xcode 16+ and [rustup](https://rustup.rs).

```bash
./build-xcframework.sh          # Rust core + Swift bindings
cargo run -- --demo-seed        # launch the app with fictional demo data
cargo test -p girocrab-core     # tests
```

- **iPhone / iPad:** open `GiroCrabApp/Xcode/GiroCrab.xcodeproj` in Xcode, choose your team under *Signing & Capabilities* and install on your device. Apps signed with a personal Apple ID expire after a limited time.
- **Intel Mac:** run `rustup target add x86_64-apple-darwin`, replace `aarch64-apple-darwin` with `x86_64-apple-darwin` in `build-xcframework.sh` (`TARGETS`, `MAC_LIB`), then `./build-xcframework.sh --no-sim` and `swift build` in `GiroCrabApp/`.
- **FinTS:** official releases include GiroCrab's product ID registered with the Deutsche Kreditwirtschaft, self-built versions do not. There you enter an ID of your own ([docs/fints-registrierung.md, in German](docs/fints-registrierung.md)).
- **Linux, Windows:** [GiroCrabLinux/README.md](GiroCrabLinux/README.md), [docs/windows.md](docs/windows.md) (both in German).

**Structure:** the Rust core `girocrab-core` contains the vault, rules, merchant recognition and bank connectors.
The native apps sit on top: `GiroCrabApp` (SwiftUI, macOS and iOS), `GiroCrabLinux` (Qt/QML), `GiroCrabWindows` (Slint) and `GiroCrabAndroid` (Jetpack Compose).

**Contributing:** read [CONTRIBUTING.md](CONTRIBUTING.md) and ask to be assigned to an issue **before** you start (tiny fixes excepted).

### Legal notice / Disclaimer (PSD2 / ZAG)

GiroCrab is a **free, non-commercial open-source tool for your own personal use only** (self-hosted software).
It is **not a payment initiation service and not an account information service within the meaning of the German ZAG / PSD2
(Directive (EU) 2015/2366)** and is not offered as one.

- **Strictly local:** all connections run directly between **your device** and **your bank**, using **your** credentials,
  **your** FinTS product registration and **your** API keys. The authors operate **no** server, and no account, booking or
  credential data **ever** reaches the authors. Optional iCloud sync uses only your own iCloud Drive storage (encrypted snapshot; you share the key via the clipboard or, if you turn it on, through iCloud Keychain, see [sync (German)](docs/SYNC_ABGLEICH.md)).
- **Use at your own risk, without warranty** (see GPLv3). This applies in particular to **SEPA transfers** – always verify
  recipient, IBAN and amount yourself before authorising – and to **unofficial interfaces** (e.g. Trade Republic), which can
  break at any time and may violate the provider's terms of service.
- Operating GiroCrab **for third parties** may require BaFin authorisation and is not the intended use.
- Not investment advice; ISIN/WKN data is reference information without guarantee. Trademarks belong to their owners and are used for identification only.

<sub>Names of banks and payment services are trademarks of their respective owners. GiroCrab is independent of these providers.</sub>

---

## 📸 Screenshots

*Alle Bilder zeigen erfundene Demo-Daten. / All images show fictional demo data.*

<p align="center"><img src="docs/screenshots/workflow-demo.gif" alt="Animierter Rundgang: Übersicht, Alltag &amp; Konsum, Sparpläne, Dunkelmodus / Animated tour: overview, everyday spending, savings plans, dark mode" width="900"></p>

| Darlehen mit Tilgungsbalken / Loan with repayment bar | Inspektor mit Händler-Logo / Inspector with merchant logo |
|---|---|
| <img src="docs/screenshots/loan-progress.png" alt="Immobilien-Darlehen, 27 % getilgt / Mortgage, 27% repaid"> | <img src="docs/screenshots/analytics-or-inspector.png" alt="Inspektor mit EnBW-Buchung / Inspector showing an EnBW booking"> |

| Überweisung mit IBAN-Prüfung / Transfer with IBAN check |
|---|
| <img src="docs/screenshots/sepa-transfer.png" alt="Neue Überweisung an Stadtwerke München, IBAN geprüft / New transfer, IBAN validated" width="560"> |

| iPhone: Vermögen / Wealth | iPhone: Buchungen / Transactions |
|---|---|
| <img src="docs/screenshots/ios-overview.png" alt="GiroCrab auf dem iPhone: Vermögen / GiroCrab on iPhone: wealth" width="300"> | <img src="docs/screenshots/ios-transactions.png" alt="GiroCrab auf dem iPhone: Buchungen / GiroCrab on iPhone: transactions" width="300"> |

## 🤖 KI-Transparenz / AI Transparency

DE: GiroCrab entsteht in hybrider Mensch-KI-Entwicklung und ist Living Lab des Forschungsprojekts *„AI-enabled Transparency of AI Use in Software Creation Processes“*. Jeder PR bekommt automatisch eine **AI Provenance & Transparency Card**. Echte Finanzdaten kommen nie in Prompts.

EN: Every PR automatically gets an AI provenance card. Real financial data never goes into prompts.

→ **[docs/ai-transparency.md](docs/ai-transparency.md)**

## 🤝 Contributors / Mitwirkende

Danke an alle, die GiroCrab voranbringen! / Thanks to everyone who helps move GiroCrab forward!

- **[@24unix](https://github.com/24unix)** — Direct database import (#11), search-expression rules (#60), Dark Mode (#2), DE/EN localisation (#4), key-unlock UX hint (#6), privacy opt-in for online merchant logos (#38), iCloud sync architecture (#10), Dock badge for unchecked bookings (#173), auto-review delay (#176), account/group icon & colour popover (#183) and Enable Banking business banks (#164).
- **[@jacboy](https://github.com/jacboy)** — User-defined account groups with conflict-free iCloud sync & UI (#39, #40), SEPA Instant transfers with explicit fallback & OutcomeUnknown safety (#29), Verification of Payee / VoP (#30), bunq personal API key connector (#12), Consorsbank FinTS preset & product ID masking (#28), inline note editing (#41), the Apple-HIG wizards for the import assistant (#181) and Add bank (#184), comdirect/bunq pending bookings (#186, #187), the project-notice feed (#185), the banking-policy security lock (#127) and release-integrity monitoring (#129).
- **[@nochsoeiner](https://github.com/nochsoeiner)** — FinTS securities holdings via HKWPD / MT535 (#23), interactive balance chart with hover readout & click-to-jump (#20), period-aware KPI tiles (#19), account & category markers in the booking stream (#26), and DKB FinTS URL preset fix (#25).
- **[@sebastianmattar](https://github.com/sebastianmattar)** — Depot balances & securities positions import (#51), Trade Republic 8-digit bank code recognition (#52), category assignment without waiting time (#159), paged booking list (#141), logo loading off the main thread (#151) and Swift tests in CI (#163).
- **[@martinhering](https://github.com/martinhering)** — Scalable Capital connector supporting Baader Bank and Scalable broker GraphQL with 2FA (#54).
- **[@andre68723](https://github.com/andre68723)** — FNZ Bank balances, depot values and PDF inbox (#104), smooth booking scope selection (#63) and a reducible main window height on macOS (#62).
- **[@HansWurst90](https://github.com/HansWurst90)** — Build script cleanup (#14) and testing & feedback on data and depot imports.

## License / Lizenz

<p>
  <a href="https://github.com/GiroCrab/GiroCrab/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/GiroCrab/GiroCrab/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="License: GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue">
  <img alt="Rust" src="https://img.shields.io/badge/core-Rust-orange">
  <img alt="Swift" src="https://img.shields.io/badge/app-SwiftUI-F05138">
  <img alt="Platforms: macOS 15+, iOS 18+, Apple Silicon" src="https://img.shields.io/badge/macOS%2015%2B%20%C2%B7%20iOS%2018%2B%20%C2%B7%20Apple%20Silicon-lightgrey">
  <img alt="PRs welcome" src="https://img.shields.io/badge/PRs-welcome-brightgreen">
</p>

GPL-3.0-or-later, see [LICENSE](LICENSE).

📄 **Open-Source-Lizenzen / Third-Party Notices:** Eine Übersicht aller im Rust-Kern verwendeten Open-Source-Bibliotheken und ihrer Lizenzen befindet sich in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## ☕ Projekt unterstützen (Freiwillige Zuwendung)

**GiroCrab** ist ein freies Open-Source-Projekt. Wenn dir die App im Alltag hilft und du die Weiterentwicklung mit einer kleinen **freiwilligen Zuwendung** (ohne Gegenleistung) für die Kaffeekasse unterstützen möchtest:

[![PayPal](https://img.shields.io/badge/PayPal-Freiwillige%20Zuwendung-00457C?style=for-the-badge&logo=paypal&logoColor=white)](https://paypal.me/aprinz)

*English:* If you enjoy using GiroCrab and would like to support its development with a **voluntary contribution / tip** (no consideration expected): **[paypal.me/aprinz](https://paypal.me/aprinz)**
