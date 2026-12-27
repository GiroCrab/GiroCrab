# FinTS-Produktregistrierung

GiroCrab hat eine eigene Produktregistrierung bei der Deutschen Kreditwirtschaft (DK).
Die ID geht nur im Segment HKVVB an die Bank. Sie steht **nie** im Quellcode.

## Woher die ID kommt (Rangfolge)

| Einstellung `fints.product_id_mode` | Verhalten |
|---|---|
| `builtin` | GiroCrabs eingebaute ID; fehlt sie im Build, die eigene |
| `own` | nur die eigene ID (Einstellung `fints.product_id`) |
| leer (noch nicht entschieden) | die eigene, falls vorhanden, sonst die eingebaute |

Die eigene ID bleibt beim Wechsel immer im Tresor. Lehnt eine Bank die benutzte ID ab,
bietet die App die jeweils andere an. Es gibt keinen stillen Rückfall.

## Release-Builds (Maintainer)

### macOS und iOS (lokal)

Der Schlüssel liegt im Schlüsselbund des Release-Macs (Service „GiroCrab FinTS Product ID“):

```bash
scripts/fints-registrierung.sh set      # einmalig, Eingabe verdeckt
scripts/fints-registrierung.sh status   # "available" oder "missing", nie der Wert
```

`scripts/notarize.sh` liest ihn und kompiliert ihn über `girocrab-core/build.rs` ein
(maskiert, damit er nicht per `strings` auffindbar ist; das ist Verschleierung, kein
Schutz gegen Auslesen). Danach prüft `fints-registrierung.sh check-app`, dass die ID im
Binary steckt und nicht als Klartext lesbar ist.

- **Alle Kanäle (Stable, Beta, Nightly/Alpha):** brechen ohne ID ab (nur für Testläufe: `ALLOW_NO_PRODUCT_ID=1`;
  dann Warnung, und die App weist darauf hin).

### Linux (`.deb` und `.flatpak`, Release-Workflow)

Die offiziellen Linux-Pakete werden in `.github/workflows/release.yml` gebaut und nutzen
denselben Einbettungsmechanismus in `girocrab-core/build.rs`:

1. Der Maintainer hinterlegt die 25-stellige Produkt-ID einmalig als GitHub-Actions-Secret
   `GIROCRAB_FINTS_PRODUCT_ID` im Repository.
2. Bei Tag-Pushes und manuellen Releases in `GiroCrab/GiroCrab` prüft
   `linux-release-preflight`, ob das Flatpak-Manifest des gewählten Tags die ID
   weiterreicht und ob `scripts/fints-registrierung.sh require` eine 25-stellige ID findet.
   Erst danach starten die beiden Paket-Builds. Für einen manuellen Neubau muss der Tag
   die Linux-Registrierung bereits unterstützen.
3. `linux-debian-package` übergibt die ID an `GiroCrabLinux/packaging/build-deb.sh`
   und prüft das fertige Paket mit `check-deb`. Das Cargo-Target-Verzeichnis bleibt
   vom Cache ausgeschlossen, da Cargo den Wert im Build-Fingerprint speichert.
4. `linux-flatpak-package` reicht die ID über `build-options.secret-env` des
   `girocrab`-Moduls an die Build-Sandbox weiter und prüft das Bundle mit
   `check-flatpak`. Der Job verwendet einen separaten Release-Cache.

Normale CI- und Pull-Request-Builds laufen ohne Produkt-ID. Auch Tag-Pushes und manuelle
Releases in Forks bauen beide Pakete ohne eingebettete ID. Die Prüfung auf die
GiroCrab-Registrierung läuft ausschließlich bei Releases im Hauptrepository.

Die ID in Logs ausgeben (`set -x`, `echo`) ist tabu. `fints-registrierung.sh scan` (Hook
`pre-push` und CI) schlägt an, wenn eine ID-förmige Zuweisung eingecheckt wird.

### Windows

`windows-package` (`release.yml`, Secret `GIROCRAB_FINTS_PRODUCT_ID`) und der Windows-Job der
Nightly-Builds (`nightly.yml`, Secret `FINTS_PRODUCT_ID`) übergeben die ID als Umgebungsvariable
`GIROCRAB_FINTS_PRODUCT_ID` an `cargo build` von `GiroCrabWindows`. Forks bauen ohne ID. Anders als
bei Linux gibt es noch keine Prüfung: Fehlt das Secret, entsteht das Paket ohne eingebettete ID.

## Entwickler und Forks

Ohne die Variable baut alles wie bisher; die App fragt dann nach der eigenen Registrierung.
Eigene ID: kostenlos über fints.org › Hersteller › Produktregistrierung (10–15 Werktage),
in den Einstellungen eintragen. Für Debug-Builds gibt es zusätzlich einen Override zur
Laufzeit:

```bash
GIROCRAB_FINTS_PRODUCT_ID_OVERRIDE=<eigene ID> swift run
```

Der Override wirkt nur in Debug-Builds und ersetzt die Einstellung, ohne sie zu ändern.

## Schlüsselwechsel

Die DK kann eine neue ID ausstellen. Auf dem Release-Mac `fints-registrierung.sh set`
ausführen, die GitHub-Actions-Secrets `GIROCRAB_FINTS_PRODUCT_ID` (Release) und
`FINTS_PRODUCT_ID` (Nightly, Android) aktualisieren, neu bauen und releasen: Nutzer im Modus „builtin“ erhalten sie mit dem Update. Dafür braucht es eine neue,
höhere Version: Ein unter demselben Tag ersetztes Paket bietet der Updater nicht an. Bei einem Leak vorher
die DK informieren.
