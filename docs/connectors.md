# Unterstützte Banken & Schnittstellen / Supported Banks & Interfaces

GiroCrab talks to banks, brokers and card providers through **five distinct access types**. The two **generic standards** (FinTS 3.0 and PSD2) cover thousands of institutions without needing a dedicated connector per bank; for providers without a usable standard, GiroCrab ships **dedicated connectors**.


[Bankpatenschaften / Bank Community](bank-community.md) · [Community Coverage](bank-coverage.md). Betreuung und technische Verifikation sind getrennt.

## Access types & trade-offs

| Access type | Official? | How it works | Typical features | Strengths | Shortcomings |
|---|---|---|---|---|---|
| **FinTS 3.0** | Yes (DE standard) | Direct connection via bank code / IBAN + online banking PIN/TAN ([`fints_directory.tsv`](../girocrab-core/data/fints_directory.tsv)) | Transactions, balances, securities, transfers, standing orders, direct debits, PDFs | Direct with no third party, widest feature set, included in "Sync all" | German FinTS banks only; exact features & history window depend on the individual bank's BPD/UPD |
| **PSD2 (Enable Banking)** | Yes (EU standard) | Regulated PSD2/XS2A API via your own free Enable Banking application ([setup guide](enable-banking-setup.md)) | Transactions, balances | Stable, European coverage, included in "Sync all", consent typically valid 90–180 days | Read-only (no transfers, securities or PDF statements); requires one-time Enable Banking setup |
| **Official API** | Yes (provider API) | Documented REST, GraphQL, Flex or local RPC interface directly from your device | Provider-dependent (transactions, balances, some with securities, activity, PDFs, transfers) | Officially supported, direct, included in "Sync all" | Usually requires creating your own API key/client; feature set varies by provider |
| **Direct API (unofficial)** | No | Headless Rust client talking directly to internal web/app APIs or HTML pages | Transactions, balances, often securities, activity & PDFs (read-only) | Direct data retrieval without a browser window (some providers still use a browser for initial auth or fallback, e.g. Scalable Capital, FNZ), included in "Sync all" | Can break when the provider changes its site, may violate ToS; read-only; some require frequent 2FA or have short history |
| **Browser portal (unofficial)** | No | Login inside an embedded browser window; GiroCrab reads the portal data/PDFs loaded there | Transactions, balances, securities, PDF post box (read-only) | Works with complex logins/CAPTCHAs without API keys | Interactive (off by default in "Sync all"; opt-in for eligible browser-login connections — excludes Advanzia and manual post-box downloads like norisbank Postfach), fragile against portal changes, read-only, platform-dependent |

## Generic standards vs. dedicated connectors

- **FinTS 3.0 (`FinTsGeneric` + `fints_directory.tsv` / `fints_presets.rs`):** Every FinTS bank uses the same `FinTsConnector` (`girocrab-core/src/connectors/fints/`). All supported institutions live in [`girocrab-core/data/fints_directory.tsv`](../girocrab-core/data/fints_directory.tsv) (searchable directly on GitHub or via `Ctrl+F`), plus pinned overrides for `flatex` and `comdirect` in [`fints_directory.rs`](../girocrab-core/src/connectors/fints_directory.rs). Generic FinTS banks are **not** listed individually in the matrix below by default because FinTS capabilities vary per bank. Once someone **live-tests a bank with a real account** (or adds a bank-specific quirk / unofficial postbox add-on like Consorsbank Online-Archiv or norisbank Postfach), record its verified capabilities in `docs/<bank>-connector.md`, register it in `CONNECTOR_DOCS` (`scripts/sync_docs.py`), add a `kind: None` row in `BANK_MATRIX` (`girocrab-core/src/connectors/catalog.rs`), and run `python3 scripts/sync_docs.py notes .` (plus `readme . --version <vX.Y.Z>` to update the tables). Do not create a new `ConnectorKind` for a FinTS bank.
- **PSD2 / Enable Banking (`EnableBanking` + `psd2_directory.tsv` / `psd2_catalog()`):** European PSD2 banks share one connector; curated/verified banks appear as `kind: None` rows in `BANK_MATRIX`.
- **Dedicated connectors (`ConnectorKind`):** Used for Official APIs (`comdirect`, `bunq`, `PayPal`, `IBKR`, `Kontist`, `Trading 212`, `Bitcoin Core`, `Bitcoin-Wallet`), Unofficial Direct APIs (`Trade Republic`, `Scalable Capital` — uses `scalable-cli`'s GraphQL API with its OAuth client ID — `FNZ Bank`, `Hanseatic Bank`, `easybank`, `Volkswagen Bank`, `FFB`, `BHW`, …), and Unofficial Browser Portals (`Advanzia`, `EquatePlus`, `quirion`, `Raisin`, `Union Investment`, …).
- **Hybrid / multi-path banks:** Banks with two access paths (e.g. Consorsbank FinTS + Online-Archiv, norisbank FinTS + Postfach, Amex / Amazon Visa Web-Portal + optional Enable Banking, PayPal REST + Enable Banking) share the same bank name prefix so their rows sit side by side in the alphabetical table below.

---

Die Tabellen unten werden aus dem Konnektor-Katalog erzeugt (`scripts/sync_docs.py`), bitte nicht von Hand ändern – the tables below are generated from the connector catalog, please do not edit by hand.

<!-- sync:connector-details:start -->
## 🇩🇪 Deutsch

| Bank | Zugangsart | Umsätze | Salden | Depot | Depot-Aktivitäten | Überweisung | Dauerauftrag | PDF/Postfach | Status |
|---|---|---|---|---|---|---|---|---|---|
| FinTS-Banken (BLZ + URL) | FinTS 3.0 | ✓ | ✓ | ✓ | – | ✓ | ✓ | ✓ | ✅ Verifiziert |
| Weitere Banken per PSD2 (Enable Banking) | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | ⚠️ Mit Einschränkungen |
| 1822direkt | FinTS 3.0 | ✓ | ✓ | ✓ | – | – | – | ✓ | ✅ Verifiziert |
| [Advanzia Bank](advanzia-connector.md) | Browser-Portal (inoffiziell) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Test gesucht [#177](https://github.com/GiroCrab/GiroCrab/issues/177) [#960](https://github.com/GiroCrab/GiroCrab/issues/960) [#1975](https://github.com/GiroCrab/GiroCrab/issues/1975) |
| [AirPlus Corporate Card](airplus-connector.md) | Browser-Portal (inoffiziell) | ✓ | ✓ | – | – | – | – | – | 🧪 Test gesucht |
| [Alte Leipziger (Bausparen)](alte-leipziger-connector.md) | Direkt-API (inoffiziell) | ✓ | ✓ | – | – | – | – | ✓ | ✅ Verifiziert |
| Amazon Bestellungen | Browser-Portal (inoffiziell) | ✓ | – | – | – | – | – | – | 🧪 Test gesucht |
| [Amazon Visa](amazon-visa-connector.md) | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | ✅ Verifiziert |
| [Amazon Visa (Web-Portal)](amazon-visa-connector.md) | Browser-Portal (inoffiziell) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Test gesucht |
| American Express | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | ✅ Verifiziert |
| American Express (Web-Portal) | Browser-Portal (inoffiziell) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Test gesucht |
| [AXA Mitarbeiter Shareplan](axashareplan-connector.md) | Browser-Portal (inoffiziell) | – | ✓ | ✓ | – | – | – | – | 🧪 Test gesucht |
| [Ayvens Bank](ayvens-bank-connector.md) | Direkt-API (inoffiziell) | ✓ | ✓ | – | – | – | – | – | 🧪 Test gesucht |
| Bank Norwegian | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | ✅ Verifiziert |
| [Berghaus & Cie (Weindepot)](berghauscie-connector.md) | Browser-Portal (inoffiziell) | – | ✓ | ✓ | – | – | – | – | 🧪 Test gesucht |
| BHW Bausparkasse | Direkt-API (inoffiziell) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Test gesucht |
| [Bitcoin Core](bitcoin-core-connector.md) | Offizielle API | – | ✓ | ✓ | – | – | – | – | 🧪 Test gesucht |
| Bitcoin-Wallet (xpub/ypub/zpub) | Offizielle API | – | ✓ | ✓ | ✓ | – | – | – | 🧪 Test gesucht |
| [Bitpanda](bitpanda-connector.md) | Offizielle API | ✓ | ✓ | ✓ | – | – | – | – | 🧪 Test gesucht |
| bunq | Offizielle API | ✓ | ✓ | – | – | ✓ | – | ✓ | ✅ Verifiziert |
| [BW-Bank Kreditkarte (Kartenservice online)](bwbank-connector.md) | Direkt-API (inoffiziell) | ✓ | ✓ | – | – | – | – | – | 🧪 Test gesucht [#2084](https://github.com/GiroCrab/GiroCrab/issues/2084) |
| C24 | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | ✅ Verifiziert |
| C24 (Web-Banking, inoffiziell) | Direkt-API (inoffiziell) | – | – | – | – | – | – | ✓ | 🧪 Test gesucht |
| comdirect | Offizielle API | ✓ | ✓ | ✓ | ✓ | – | – | ✓ | ✅ Verifiziert |
| [Commerzbank Firmenkartenportal (Business/Corporate Card)](commerzbank-firmenkarten-connector.md) | Browser-Portal (inoffiziell) | ✓ | ✓ | – | – | – | – | – | 🧪 Test gesucht |
| [Consorsbank](consorsbank-connector.md) | FinTS 3.0 | ✓ | ✓ | ✓ | – | – | – | – | ✅ Verifiziert |
| [Consorsbank (Online-Archiv, inoffiziell)](consorsbank-connector.md) | Direkt-API (inoffiziell) | – | – | – | – | – | – | ✓ | ✅ Verifiziert |
| [DAB BNP Paribas](dab-connector.md) | Browser-Portal (inoffiziell) | ✓ | ✓ | ✓ | – | – | – | – | 🧪 Test gesucht |
| [easybank (ehem. Barclays)](easybank-connector.md) | Direkt-API (inoffiziell) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Test gesucht |
| Edenred | Browser-Portal (inoffiziell) | ✓ | ✓ | – | – | – | – | – | 🧪 Test gesucht |
| [EquatePlus](equateplus-connector.md) | Browser-Portal (inoffiziell) | – | ✓ | ✓ | – | – | – | – | 🧪 Test gesucht |
| [Ethereum-Adressen](ethereum-connector.md) | Offizielle API | – | ✓ | ✓ | – | – | – | – | 🧪 Test gesucht |
| FFB (FIL Fondsbank) | Direkt-API (inoffiziell) | ✓ | ✓ | ✓ | ✓ | – | – | ✓ | 🧪 Test gesucht |
| Finpension | Direkt-API (inoffiziell) | ✓ | ✓ | ✓ | – | – | – | – | 🧪 Test gesucht [#300](https://github.com/GiroCrab/GiroCrab/issues/300) [#1068](https://github.com/GiroCrab/GiroCrab/issues/1068) |
| [flatex (flatexDEGIRO Bank)](flatex-connector.md) | FinTS 3.0 | ✓ | ✓ | ✓ | – | – | – | – | ✅ Verifiziert |
| [FNZ Bank](fnz-connector.md) | Direkt-API (inoffiziell) | ✓ | ✓ | ✓ | ✓ | – | – | ✓ | ✅ Verifiziert |
| Ford Money | Direkt-API (inoffiziell) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Test gesucht |
| [Go & Grow](goandgrow-connector.md) | Direkt-API (inoffiziell) | ✓ | ✓ | – | – | – | – | – | ✅ Verifiziert |
| Hanseatic Bank | Direkt-API (inoffiziell) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Test gesucht |
| ING | FinTS 3.0 | ✓ | ✓ | – | – | – | – | – | 🧪 Test gesucht [#313](https://github.com/GiroCrab/GiroCrab/issues/313) |
| [ING (Post-Box, inoffiziell)](ing-postbox.md) | Direkt-API (inoffiziell) | – | – | – | – | – | – | ✓ | 🧪 Test gesucht [#1465](https://github.com/GiroCrab/GiroCrab/issues/1465) |
| ING Business | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | 🧪 Test gesucht [#721](https://github.com/GiroCrab/GiroCrab/issues/721) |
| Interactive Brokers (IBKR) | Offizielle API | ✓ | ✓ | ✓ | ✓ | – | – | – | 🧪 Test gesucht |
| [Kontist](kontist-connector.md) | Offizielle API | ✓ | ✓ | – | – | – | – | – | ✅ Verifiziert |
| [LBS Süd (Bausparen)](lbs-sued-connector.md) | Browser-Portal (inoffiziell) | ✓ | ✓ | – | – | – | – | – | 🧪 Test gesucht |
| [Miles & More Kreditkarte (Deutsche Bank)](miles-and-more-connector.md) | FinTS 3.0 | ✓ | ✓ | – | – | – | – | – | ✅ Verifiziert |
| [Monefit SmartSaver](monefit-connector.md) | Direkt-API (inoffiziell) | ✓ | ✓ | – | – | – | – | – | 🧪 Test gesucht |
| N26 | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | ✅ Verifiziert |
| [norisbank](norisbank-postfach.md) | FinTS 3.0 | ✓ | ✓ | – | – | – | – | – | 🧪 Test gesucht |
| [norisbank (Postfach, inoffiziell)](norisbank-postfach.md) | Browser-Portal (inoffiziell) | – | – | – | – | – | – | ✓ | ✅ Verifiziert |
| Opel Direktbank | Direkt-API (inoffiziell) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Test gesucht |
| PayPal | Offizielle API | ✓ | ✓ | – | – | – | – | – | ⚠️ Mit Einschränkungen [#156](https://github.com/GiroCrab/GiroCrab/issues/156) |
| PayPal (DE) | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | ✅ Verifiziert |
| [quirion](quirion-connector.md) | Browser-Portal (inoffiziell) | ✓ | ✓ | ✓ | ✓ | – | – | ✓ | ✅ Verifiziert |
| [Raisin / WeltSparen](raisin-connector.md) | Browser-Portal (inoffiziell) | ✓ | ✓ | ✓ | – | – | – | – | 🧪 Test gesucht [#2364](https://github.com/GiroCrab/GiroCrab/issues/2364) |
| Revolut | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | 🧪 Test gesucht [#289](https://github.com/GiroCrab/GiroCrab/issues/289) |
| [Scalable Capital](scalable-capital-connector.md) | Direkt-API (inoffiziell) | ✓ | ✓ | ✓ | ✓ | – | – | ✓ | 🧪 Test gesucht [#45](https://github.com/GiroCrab/GiroCrab/issues/45) [#4543](https://github.com/GiroCrab/GiroCrab/issues/4543) |
| [Schwäbisch Hall (Bausparen)](schwaebisch-hall-connector.md) | Browser-Portal (inoffiziell) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Test gesucht [#290](https://github.com/GiroCrab/GiroCrab/issues/290) |
| [Sharinbox (Société Générale)](sharinbox-connector.md) | Browser-Portal (inoffiziell) | – | ✓ | ✓ | – | – | – | ✓ | 🧪 Test gesucht |
| [Trade Republic](trade-republic-connector.md) | Direkt-API (inoffiziell) | ✓ | ✓ | ✓ | ✓ | – | – | ✓ | ⚠️ Mit Einschränkungen |
| Trading 212 | Offizielle API | ✓ | ✓ | ✓ | ✓ | – | – | – | 🧪 Test gesucht [#1784](https://github.com/GiroCrab/GiroCrab/issues/1784) |
| [Uberspace](uberspace-connector.md) | Direkt-API (inoffiziell) | ✓ | ✓ | – | – | – | – | – | ✅ Verifiziert |
| [Union Investment](unioninvestment-connector.md) | Browser-Portal (inoffiziell) | – | ✓ | ✓ | – | – | – | ✓ | 🧪 Test gesucht |
| Volksbank Kassel Göttingen | FinTS 3.0 | ✓ | ✓ | ✓ | – | ✓ | ✓ | ✓ | ✅ Verifiziert |
| [Volkswagen Bank](volkswagen-bank-connector.md) | Direkt-API (inoffiziell) | ✓ | ✓ | – | – | – | – | ✓ | ⚠️ Mit Einschränkungen |

Weitere deutsche Banken mit FinTS 3.0 (PIN/TAN) lassen sich über BLZ und FinTS-URL anbinden (2.410 Institute im [FinTS-Verzeichnis](../girocrab-core/data/fints_directory.tsv), u. a. Sparkassen, Volksbanken/VR-Banken, DKB, Deutsche Bank, Postbank); europäische PSD2-Banken über Enable Banking mit einer eigenen, kostenlosen Anwendung.

✅ mit echten Konten getestet · 🧪 implementiert, Rückmeldungen aus der Praxis willkommen (Issue verlinkt) · ⚠️ bekannte Einschränkungen · ✓ umgesetzt · – nicht umgesetzt. Bei FinTS hängen Depot, Überweisung, Dauerauftrag und PDF-Kontoauszüge vom Angebot der jeweiligen Bank ab. Depot: Positionen; Depot-Aktivitäten: Käufe, Verkäufe und Ausschüttungen als eigene Einträge. Anlageklasse und Instrument ermittelt GiroCrab für jedes Depot selbst, einige Konnektoren übernehmen sie von der Bank.

## 🇬🇧 English

| Bank | Access type | Transactions | Balances | Securities | Securities activity | Transfers | Standing orders | PDF/post box | Status |
|---|---|---|---|---|---|---|---|---|---|
| FinTS banks (bank code + URL) | FinTS 3.0 | ✓ | ✓ | ✓ | – | ✓ | ✓ | ✓ | ✅ Verified |
| More banks via PSD2 (Enable Banking) | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | ⚠️ Limited |
| 1822direkt | FinTS 3.0 | ✓ | ✓ | ✓ | – | – | – | ✓ | ✅ Verified |
| [Advanzia Bank](advanzia-connector.md) | Browser portal (unofficial) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Testing wanted [#177](https://github.com/GiroCrab/GiroCrab/issues/177) [#960](https://github.com/GiroCrab/GiroCrab/issues/960) [#1975](https://github.com/GiroCrab/GiroCrab/issues/1975) |
| [AirPlus Corporate Card](airplus-connector.md) | Browser portal (unofficial) | ✓ | ✓ | – | – | – | – | – | 🧪 Testing wanted |
| [Alte Leipziger (Bausparen)](alte-leipziger-connector.md) | Direct API (unofficial) | ✓ | ✓ | – | – | – | – | ✓ | ✅ Verified |
| Amazon orders | Browser portal (unofficial) | ✓ | – | – | – | – | – | – | 🧪 Testing wanted |
| [Amazon Visa](amazon-visa-connector.md) | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | ✅ Verified |
| [Amazon Visa (web portal)](amazon-visa-connector.md) | Browser portal (unofficial) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Testing wanted |
| American Express | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | ✅ Verified |
| American Express (web portal) | Browser portal (unofficial) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Testing wanted |
| [AXA Mitarbeiter Shareplan](axashareplan-connector.md) | Browser portal (unofficial) | – | ✓ | ✓ | – | – | – | – | 🧪 Testing wanted |
| [Ayvens Bank](ayvens-bank-connector.md) | Direct API (unofficial) | ✓ | ✓ | – | – | – | – | – | 🧪 Testing wanted |
| Bank Norwegian | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | ✅ Verified |
| [Berghaus & Cie (Weindepot)](berghauscie-connector.md) | Browser portal (unofficial) | – | ✓ | ✓ | – | – | – | – | 🧪 Testing wanted |
| BHW Bausparkasse | Direct API (unofficial) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Testing wanted |
| [Bitcoin Core](bitcoin-core-connector.md) | Official API | – | ✓ | ✓ | – | – | – | – | 🧪 Testing wanted |
| Bitcoin-Wallet (xpub/ypub/zpub) | Official API | – | ✓ | ✓ | ✓ | – | – | – | 🧪 Testing wanted |
| [Bitpanda](bitpanda-connector.md) | Official API | ✓ | ✓ | ✓ | – | – | – | – | 🧪 Testing wanted |
| bunq | Official API | ✓ | ✓ | – | – | ✓ | – | ✓ | ✅ Verified |
| [BW-Bank Kreditkarte (Kartenservice online)](bwbank-connector.md) | Direct API (unofficial) | ✓ | ✓ | – | – | – | – | – | 🧪 Testing wanted [#2084](https://github.com/GiroCrab/GiroCrab/issues/2084) |
| C24 | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | ✅ Verified |
| C24 (Web-Banking, unofficial) | Direct API (unofficial) | – | – | – | – | – | – | ✓ | 🧪 Testing wanted |
| comdirect | Official API | ✓ | ✓ | ✓ | ✓ | – | – | ✓ | ✅ Verified |
| [Commerzbank Firmenkartenportal (Business/Corporate Card)](commerzbank-firmenkarten-connector.md) | Browser portal (unofficial) | ✓ | ✓ | – | – | – | – | – | 🧪 Testing wanted |
| [Consorsbank](consorsbank-connector.md) | FinTS 3.0 | ✓ | ✓ | ✓ | – | – | – | – | ✅ Verified |
| [Consorsbank (Online-Archiv, unofficial)](consorsbank-connector.md) | Direct API (unofficial) | – | – | – | – | – | – | ✓ | ✅ Verified |
| [DAB BNP Paribas](dab-connector.md) | Browser portal (unofficial) | ✓ | ✓ | ✓ | – | – | – | – | 🧪 Testing wanted |
| [easybank (ehem. Barclays)](easybank-connector.md) | Direct API (unofficial) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Testing wanted |
| Edenred | Browser portal (unofficial) | ✓ | ✓ | – | – | – | – | – | 🧪 Testing wanted |
| [EquatePlus](equateplus-connector.md) | Browser portal (unofficial) | – | ✓ | ✓ | – | – | – | – | 🧪 Testing wanted |
| [Ethereum-Adressen](ethereum-connector.md) | Official API | – | ✓ | ✓ | – | – | – | – | 🧪 Testing wanted |
| FFB (FIL Fondsbank) | Direct API (unofficial) | ✓ | ✓ | ✓ | ✓ | – | – | ✓ | 🧪 Testing wanted |
| Finpension | Direct API (unofficial) | ✓ | ✓ | ✓ | – | – | – | – | 🧪 Testing wanted [#300](https://github.com/GiroCrab/GiroCrab/issues/300) [#1068](https://github.com/GiroCrab/GiroCrab/issues/1068) |
| [flatex (flatexDEGIRO Bank)](flatex-connector.md) | FinTS 3.0 | ✓ | ✓ | ✓ | – | – | – | – | ✅ Verified |
| [FNZ Bank](fnz-connector.md) | Direct API (unofficial) | ✓ | ✓ | ✓ | ✓ | – | – | ✓ | ✅ Verified |
| Ford Money | Direct API (unofficial) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Testing wanted |
| [Go & Grow](goandgrow-connector.md) | Direct API (unofficial) | ✓ | ✓ | – | – | – | – | – | ✅ Verified |
| Hanseatic Bank | Direct API (unofficial) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Testing wanted |
| ING | FinTS 3.0 | ✓ | ✓ | – | – | – | – | – | 🧪 Testing wanted [#313](https://github.com/GiroCrab/GiroCrab/issues/313) |
| [ING (Post-Box, unofficial)](ing-postbox.md) | Direct API (unofficial) | – | – | – | – | – | – | ✓ | 🧪 Testing wanted [#1465](https://github.com/GiroCrab/GiroCrab/issues/1465) |
| ING Business | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | 🧪 Testing wanted [#721](https://github.com/GiroCrab/GiroCrab/issues/721) |
| Interactive Brokers (IBKR) | Official API | ✓ | ✓ | ✓ | ✓ | – | – | – | 🧪 Testing wanted |
| [Kontist](kontist-connector.md) | Official API | ✓ | ✓ | – | – | – | – | – | ✅ Verified |
| [LBS Süd (Bausparen)](lbs-sued-connector.md) | Browser portal (unofficial) | ✓ | ✓ | – | – | – | – | – | 🧪 Testing wanted |
| [Miles & More Kreditkarte (Deutsche Bank)](miles-and-more-connector.md) | FinTS 3.0 | ✓ | ✓ | – | – | – | – | – | ✅ Verified |
| [Monefit SmartSaver](monefit-connector.md) | Direct API (unofficial) | ✓ | ✓ | – | – | – | – | – | 🧪 Testing wanted |
| N26 | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | ✅ Verified |
| [norisbank](norisbank-postfach.md) | FinTS 3.0 | ✓ | ✓ | – | – | – | – | – | 🧪 Testing wanted |
| [norisbank (post box, unofficial)](norisbank-postfach.md) | Browser portal (unofficial) | – | – | – | – | – | – | ✓ | ✅ Verified |
| Opel Direktbank | Direct API (unofficial) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Testing wanted |
| PayPal | Official API | ✓ | ✓ | – | – | – | – | – | ⚠️ Limited [#156](https://github.com/GiroCrab/GiroCrab/issues/156) |
| PayPal (DE) | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | ✅ Verified |
| [quirion](quirion-connector.md) | Browser portal (unofficial) | ✓ | ✓ | ✓ | ✓ | – | – | ✓ | ✅ Verified |
| [Raisin / WeltSparen](raisin-connector.md) | Browser portal (unofficial) | ✓ | ✓ | ✓ | – | – | – | – | 🧪 Testing wanted [#2364](https://github.com/GiroCrab/GiroCrab/issues/2364) |
| Revolut | PSD2 (Enable Banking) | ✓ | ✓ | – | – | – | – | – | 🧪 Testing wanted [#289](https://github.com/GiroCrab/GiroCrab/issues/289) |
| [Scalable Capital](scalable-capital-connector.md) | Direct API (unofficial) | ✓ | ✓ | ✓ | ✓ | – | – | ✓ | 🧪 Testing wanted [#45](https://github.com/GiroCrab/GiroCrab/issues/45) [#4543](https://github.com/GiroCrab/GiroCrab/issues/4543) |
| [Schwäbisch Hall (Bausparen)](schwaebisch-hall-connector.md) | Browser portal (unofficial) | ✓ | ✓ | – | – | – | – | ✓ | 🧪 Testing wanted [#290](https://github.com/GiroCrab/GiroCrab/issues/290) |
| [Sharinbox (Société Générale)](sharinbox-connector.md) | Browser portal (unofficial) | – | ✓ | ✓ | – | – | – | ✓ | 🧪 Testing wanted |
| [Trade Republic](trade-republic-connector.md) | Direct API (unofficial) | ✓ | ✓ | ✓ | ✓ | – | – | ✓ | ⚠️ Limited |
| Trading 212 | Official API | ✓ | ✓ | ✓ | ✓ | – | – | – | 🧪 Testing wanted [#1784](https://github.com/GiroCrab/GiroCrab/issues/1784) |
| [Uberspace](uberspace-connector.md) | Direct API (unofficial) | ✓ | ✓ | – | – | – | – | – | ✅ Verified |
| [Union Investment](unioninvestment-connector.md) | Browser portal (unofficial) | – | ✓ | ✓ | – | – | – | ✓ | 🧪 Testing wanted |
| Volksbank Kassel Göttingen | FinTS 3.0 | ✓ | ✓ | ✓ | – | ✓ | ✓ | ✓ | ✅ Verified |
| [Volkswagen Bank](volkswagen-bank-connector.md) | Direct API (unofficial) | ✓ | ✓ | – | – | – | – | ✓ | ⚠️ Limited |

Further German banks with FinTS 3.0 (PIN/TAN) can be connected via bank code and FinTS URL (2,410 institutions in the [FinTS directory](../girocrab-core/data/fints_directory.tsv), e.g. Sparkassen, Volksbanken, DKB, Deutsche Bank, Postbank); European PSD2 banks via Enable Banking with your own free application.

✅ tested with real accounts · 🧪 implemented, feedback from real accounts welcome (issue linked) · ⚠️ known limitations · ✓ implemented · – not implemented. For FinTS, securities, transfers, standing orders and PDF statements depend on what the individual bank offers. Securities: positions; securities activity: buys, sells and distributions as entries of their own. GiroCrab works out asset class and instrument for every depot itself; some connectors take them over from the bank.
<!-- sync:connector-details:end -->
