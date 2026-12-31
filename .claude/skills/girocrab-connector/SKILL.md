---
name: girocrab-connector
description: End-to-end checklist for adding or modifying bank, broker, or card connectors in girocrab-core and client UIs. Use whenever touching girocrab-core/src/connectors/ or bank presets.
---

# GiroCrab Bank Connector Checklist

1. **Read ADR 0001 First:**
   - Follow `docs/adr/0001-connector-architecture.md` and start from `girocrab-core/src/connectors/template.rs`. Existing connectors are examples of a protocol (FinTS, PSD2, web API), not templates.

2. **Four Mandatory Layers (No Core-Only Connector PRs):**
   - Core connector implementation (`girocrab-core/src/connectors/`) with strict HTTPS host validation and per-account/postbox error isolation.
   - Catalog & preset registration (`catalog.rs`, `bank_directory.rs`).
   - FFI & serde wiring (`#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]` on exported UniFFI records/enums).
   - Client setup UI & tests (`GiroCrabApp`, plus platform mappings in Windows/Linux if applicable).

3. **Offline Deterministic Tests & Lints:**
   - Write unit tests in `girocrab-core/src/connectors/tests/` using synthetic fixtures (never real IBANs, names, or live network calls; use `#[tokio::test(start_paused = true)]` instead of sleeps).
   - Run `bash scripts/lint-connectors.sh` and `bash scripts/lint-brand-names.sh` before committing.

4. **Dokumente (`Capability::Documents`, #4110):**
   Jeder Connector, der PDFs abruft, hält diese Regeln ein. Der Contract-Test `girocrab-core/src/connectors/tests/document_contract.rs` prüft den gemeinsamen Speicherweg. Ein neuer Dokument-Connector bekommt dort eine Zeile in `CONNECTORS`.
   1. **Abrufumfang:** ab dem letzten erfolgreichen Abruf, mit Überlappung, höchstens N Monate zurück. Nie „nur ungelesene“: Der Gelesen-Status der Bank sagt nichts darüber, was in GiroCrab liegt.
   2. **Erstabruf:** ab dem neuesten Dokument je Konto, importierte eingeschlossen. Ältere Lücken werden später manuell per „ab Datum“ nachgeladen.
   3. **Stabiler Schlüssel:** `source_url` = eigenes Präfix des Connectors + eine ID, die über Sitzungen gleich bleibt (keine Sitzungs- oder Download-Links, keine Zeitstempel des Abrufs). Das Präfix steht als `const` im Connector.
   4. **Bekanntes nicht herunterladen:** Was über den Schlüssel schon im Tresor liegt (`documents::source_known`), wird vor dem Download übersprungen. Das spart Zeit und vermeidet das Gelesen-Markieren.
   5. **Dubletten:** Gespeichert wird nur über `store_fetch` (`FetchResult.documents`), nicht über ein eigenes `insert_doc`. Dort wird geprüft, ob Herkunft oder Inhalt schon bekannt sind (Inhalt: #4111).
   6. **Zuordnung:** Ein Konto bekommt das Dokument nur, wenn genau ein Konto über IBAN oder Kontonummer passt. Sonst bleibt `account_ref` leer und das Dokument ohne Konto. Kein Ersatz wie „einziges Girokonto“, „einziges Depot“ oder „erstes Konto“.
   7. **Gelöschte Dokumente (#3020):** Ein in GiroCrab gelöschtes Dokument wird beim nächsten Abruf wieder geladen, genau einmal und ohne Dublette, wenn es im Abrufumfang aus Regel 1 liegt und die Bank es anbietet. Ältere kommen wie andere Lücken über „ab Datum“ (Regel 2). Ein Merkzettel des Connectors (`KnownDocuments`, Login-State) darf das nicht verhindern: Beim Löschen wird der Schlüssel vergessen (Muster: `volkswagen_bank::forget_missing`). „Nicht mehr laden“ gehört zum Archiv nach 1.0.
   8. **Fehler:** Ein fehlgeschlagener Download bricht den Abruf nicht ab. Das Dokument kommt ohne Bytes oder gar nicht, und es gibt eine Warnung. „Abgebrochen“ meldet das Protokoll nur bei einem echten Abbruch.
   9. **Zähler im Protokoll:** angeboten, geladen, übersprungen (bekannt / Dublette), fehlgeschlagen. Nur Zahlen, keine Titel, Dateinamen, Kontonummern oder anderen personenbezogenen Daten.
   10. **Gelesen-Markieren:** Wenn die Bank ein Dokument beim Download als gelesen markiert, steht das im Hinweistext des Connectors (Katalog/Einrichtung). Nach einem Abbruch (`ctx.cancelled`) startet kein weiterer Download.
   11. **`Capability::Documents`** steht im Katalog nur, wenn der Connector den Contract-Test besteht.
   Regeln, die noch nicht überall gelten, stehen als `#[ignore]`-Tests mit Issue-Verweis im Contract-Test. Ein Fix entfernt das `#[ignore]`.
