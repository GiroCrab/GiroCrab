# README- und Website-Sync

`scripts/sync-docs-and-website.sh` hält `README.md` (dieses Repo) und `GiroCrab/girocrab.de` mit dem
neuesten **stabilen** Release und `girocrab-core/src/connectors/catalog.rs` synchron. Die Transformationen
stehen in `scripts/sync_docs.py` (Tests: `python3 -m unittest scripts/test_sync_docs.py`).

## Was synchronisiert wird
- Versionsangaben: Download-Button (`docs/assets/download-macos.svg` bzw. `img/download-macos.svg` + Alt-Text),
  „✓ Version vX“, „Aktuelle Version / Current version“, Meta-Description der Website.
- Der Block zwischen `<!-- sync:connectors:start -->` und `<!-- sync:connectors:end -->` (README DE + EN):
  eine kurze Übersicht der Banken je Schnittstelle (Namen alphabetisch, ohne Unterscheidung zwischen Groß- und
  Kleinschreibung, verlinkt auf `docs/<key>-connector.md`, wo es eine Konnektor-Doku gibt), der FinTS/PSD2-Hinweis
  mit der Anzahl der Institute in `girocrab-core/data/fints_directory.tsv` und ein Link auf `docs/connectors.md`.
- Der Block zwischen `<!-- sync:connector-details:start -->` und `<!-- sync:connector-details:end -->` in
  `docs/connectors.md` (DE + EN): die vollständige Banken- und Funktionsmatrix aus `BANK_MATRIX` in `catalog.rs`
  (Schnittstelle, Funktionsumfang, Teststatus ✅ verifiziert / 🧪 Test gesucht / ⚠️ mit Einschränkungen,
  Issue-Links, Legende), Banknamen verlinkt auf `<key>-connector.md`. Fehlt die Datei, legt der Generator sie an.
- Dieselbe Matrix als Tabelle auf der Website (`#banken`, eigene Markierungen): die Website-Tabelle braucht kein JS
  und keine Inline-Styles (CSP), ihre Banknamen verlinken auf die Konnektor-Dokus auf GitHub.
  Neue oder geänderte Banken also in `BANK_MATRIX` pflegen (ein Test
  erzwingt eine Zeile pro `ConnectorKind`, ein weiterer, dass die Blöcke in README und `docs/connectors.md` dem
  Generator entsprechen). In der README-Übersicht bleiben die Zugangsarten gruppiert; in
  `docs/connectors.md` und auf der Website ist die Tabelle bankzentriert (FinTS- und PSD2-Sammelzeilen
  oben, alle einzelnen Banken alphabetisch nach angezeigtem Namen).
- Der Hinweis zwischen `<!-- sync:connector-note:start -->` und `<!-- sync:connector-note:end -->` oben in jedem
  `docs/<key>-connector.md` (Liste `CONNECTOR_DOCS` in `sync_docs.py`, alphabetisch): keine Verbindung zum Anbieter,
  Schnittstelle offiziell oder inoffiziell laut Feld `official` in `BANK_MATRIX`, danach eine Zeile mit den Funktionen
  der Matrixzeile (`capabilities`, dieselben Spalten wie in der [Funktionsmatrix](connectors.md)). Für Consorsbank
  kombiniert der Generator die FinTS-Zeile mit der Online-Archiv-Zeile aus `EXTRA_CAPABILITY_ROWS`, sodass der Hinweis
  auch den PDF-Abruf des Online-Archivs aufführt. `CAPABILITY_NOTES` ergänzt Hinweise zu separaten Abrufwegen für
  einzelne Konnektoren. Nur diese Blöcke neu erzeugen:
  `python3 scripts/sync_docs.py notes .`. Die Tests verlangen für jede Konnektor-Doku einen Eintrag und den aktuellen
  Hinweis, er gehört also schon in den PR des Konnektors.
- Website: der Block zwischen `<!-- sync:news:start -->` und `<!-- sync:news:end -->` (Abschnitt „Neu in vX“) aus
  dem README-Abschnitt `### ✨ Neu in vX` der synchronisierten Version: je Aufzählungspunkt eine Karte, der fette Teil
  vor dem Doppelpunkt wird Überschrift, Issue-Verweise wie `(#1662)` entfallen. Fehlt der README-Abschnitt, bleibt der
  Block unverändert (Warnung).
- Alles andere (übrige Prosa, Screenshots, Icon) bleibt Handarbeit. Die Screenshots entstehen aber per Skript:
  `python3 -I scripts/ui-shots.py site [--ios]` nimmt die Bilder aus `docs/screenshots/site-shots.tsv` mit Demo-Daten neu auf
  (Vergleich bisher | neu in `build/ui-shots/site/index.html`), `python3 -I scripts/site_shots.py apply build/ui-shots/site`
  übernimmt sie in README und Website.

## Aufruf
```bash
scripts/sync-docs-and-website.sh --dry-run            # Standard: nur Diffs anzeigen
scripts/sync-docs-and-website.sh --push               # Website: Commit auf main; README: Branch chore/sync-docs + PR
scripts/sync-docs-and-website.sh --push --version v0.6.2 [--readme-only|--site-only]
```
Das README wird in einem temporären Worktree von `origin/main` bearbeitet (Arbeitsverzeichnis bleibt unberührt,
`BASE_REF=<ref>` überschreibt das). Ohne Diff passiert nichts.

## Automatik
- `release.yml`, Job `sync-docs-website`: bei `release: published` (nur stabile Releases). `notarize.sh --upload`
  veröffentlicht lokal mit dem eigenen `gh`-Login, das löst den Workflow aus.
- `nightly.yml`, Job `sync-docs-website`: täglich und per `workflow_dispatch` (Input `sync_docs_and_website`,
  Standard `true`).

## Einmalige Einrichtung: `WEBSITE_DEPLOY_TOKEN`
1. Fine-grained PAT erstellen (Resource owner `GiroCrab`), Repository-Zugriff auf `girocrab.de`
   (**Contents: Read and write**) und – damit der README-PR Checks auslöst – auf `GiroCrab`
   (**Contents** + **Pull requests: Read and write**).
2. Als Actions-Secret `WEBSITE_DEPLOY_TOKEN` im Repo `GiroCrab/GiroCrab` hinterlegen.
3. Ohne Secret: README-PR läuft mit `GITHUB_TOKEN` (Repo-Einstellung „Allow GitHub Actions to create pull
   requests“ nötig; Checks starten dort nicht automatisch), die Website wird mit Warnung übersprungen. Dann
   lokal: `./scripts/sync-docs-and-website.sh --push`.
