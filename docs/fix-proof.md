# Fix-Proof: Ein Regressionstest muss ohne den Fix fehlschlagen

Ändert ein `fix:`-PR Rust-Produktionscode des Root-Workspaces (`girocrab-core`, `girocrab-mcp`, …),
lässt der CI-Job `fix-proof` jeden neuen oder geänderten Rust-Test zweimal laufen: auf der Base
**ohne** den Fix muss er **fehlschlagen**, auf dem PR **mit** dem Fix muss er **bestehen**. Besteht
kein Test diese Probe, ist der Check rot.

English summary: [below](#english-summary).

## Warum

Ein Regressionstest schützt nur, wenn er den behobenen Fehler erkennt. Ein Test, der schon vor dem
Fix grün war, prüft etwas anderes, und das sieht man ihm weder im Diff noch im Review an. Fix-Proof
lässt ihn deshalb gegen den Code vor dem Fix laufen. „Regressionstest hinzugefügt“ wird damit zu
einem nachprüfbaren Ergebnis, gleich ob ein Mensch oder ein KI-Agent den Test geschrieben hat.

## So besteht ein Fix die Probe

1. **Den Test zuerst schreiben** und ohne den Fix laufen lassen: Er muss rot sein, und zwar an der
   Assertion, die den Fehler beschreibt. Scheitert er schon vorher, etwa an einer Spalte oder Datei,
   die erst der Fix anlegt, beweist das nichts über den Fehler.
2. **Über eine Schnittstelle testen, die es vor dem Fix schon gab** (die aufrufende Funktion, einen
   Integrationstest). Ein Test, der eine erst mit dem Fix eingeführte Funktion aufruft, kompiliert
   auf der Base nicht. Er gilt nur als schwacher Beleg und reicht allein nicht.
3. **Vor dem Push lokal prüfen:** `python3 -I tools/fix_proof.py check --base upstream/main`.
4. **Nicht automatisch testbar** (Log-Text, Verhalten nur gegen ein echtes Bankportal): im PR-Body
   `Fix-Proof: skip – <Grund>` schreiben; der Check läuft beim Bearbeiten des PRs neu. Ohne Grund gilt
   die Ausnahme nicht.

## Ablauf

1. **Plan** (ohne Build): Aus dem Diff kommen die neuen und geänderten `#[test]`- und
   `#[tokio::test]`-Funktionen der Pakete des Root-Workspaces, aus Inline-Testmodulen, Testdateien
   (`tests.rs`, `*_tests.rs`, `tests/`, `#[cfg(test)] mod x;`) und Integrationstests
   (`<crate>/tests/*.rs`). Außerdem prüft der Plan, ob der PR Produktionscode ändert: Quellen und
   Daten eines Pakets (`src/`, `data/`, `Cargo.toml`), ohne Tests, Doku, `examples/` und `benches/`;
   in gemischten Dateien zählt nur Code außerhalb der `#[cfg(test)]`-Einträge, Kommentare zählen
   nicht. Ein PR ist ein Fix, wenn sein Titel mit `fix:` oder `fix(<scope>):` beginnt.
   Ein neuer, geänderter oder umbenannter Bankdaten-Fall (`girocrab-core/tests/bankdata/`) zählt als
   Änderung des Tests, der alle Fälle abspielt; ein gelöschter nicht.
2. **PR:** Genau diese Tests laufen auf dem PR-Stand (`cargo test --exact …`).
3. **Base:** Ein `git worktree` des Base-Commits erhält nur den Testcode des PRs. Testdateien werden
   übernommen, in gemischten Dateien nur die `#[cfg(test)]`-Einträge. Kompiliert die Base nicht, weil
   ein Test eine erst mit dem Fix eingeführte API braucht, werden genau die vom Compiler genannten
   Dateien zurückgesetzt und die Base neu gebaut. Nur deren Tests gelten dann als schwacher Beleg.
4. **Urteil** in der Job-Summary, mit der Fehlermeldung jedes Tests ohne den Fix. Logs und JSON
   liegen im Artefakt `fix-proof`.

| Ergebnis pro Test | Bedeutung |
|---|---|
| rot → grün | schlägt ohne den Fix fehl, besteht mit ihm: Beweis |
| rot (ohne Fix nicht baubar) → grün | lässt sich ohne den Fix nicht bauen, meist weil er eine API braucht, die erst der Fix einführt: schwacher Beleg |
| grün → grün | besteht auch ohne den Fix: beweist den Fix nicht |
| ohne den Fix rot, aber nicht am Ergebnis einer geänderten Fixture | der Bankdaten-Test scheitert ohne den Fix, aber nicht an einer Abweichung von `expected.json` in einem geänderten Fall (z. B. unbekannter Konnektor, unlesbare Datei): kein Beweis |
| auf dem PR rot | schlägt mit dem Fix fehl (fällt auch im Job `rust` auf) |
| nicht gelaufen | z. B. `#[ignore]`, nur unter macOS übersetzt, Zeitlimit |

| Urteil für den `fix:`-PR | Bedingung | Check |
|---|---|---|
| Fix bewiesen | mindestens ein Test rot → grün | grün |
| nur schwach belegt | nur „ohne Fix nicht baubar“ | rot |
| nicht bewiesen | Tests vorhanden, keiner ohne den Fix rot | rot |
| ohne Test | Produktionscode geändert, kein neuer oder geänderter Test | rot |
| nicht bewiesen (anderer Grund) | der Bankdaten-Test scheitert ohne den Fix, aber nicht an einer Abweichung in einem geänderten Fall | rot |
| nicht gelaufen | Tests geplant, aber kein Ergebnis | rot |
| Ausnahme | `Fix-Proof: skip – <Grund>` im PR-Body | grün |
| nicht anwendbar | kein Rust-Produktionscode des Root-Workspaces geändert | grün |

PRs, die keine Fixes sind, durchlaufen nur den Plan; es wird nichts gebaut. Der Check läuft auch
neu, wenn Titel oder Beschreibung bearbeitet werden (eigener Workflow `fix-proof.yml`, damit das
nicht die ganze CI neu startet).

## Lokal ausführen

```sh
# Base = merge-base mit upstream/main, PR-Stand = Arbeitsverzeichnis (auch nicht committete Änderungen)
python3 -I tools/fix_proof.py check --base upstream/main --title "fix: …"

# Die Schritte der CI einzeln (PR-Stand = ausgecheckter Commit)
python3 -I tools/fix_proof.py plan --base HEAD^1 --head HEAD --title "fix: …" --out plan.json
python3 -I tools/fix_proof.py run --plan plan.json --out rust.json --keep    # --keep: Worktree behalten
python3 -I tools/fix_proof.py verdict --plan plan.json --results rust.json --enforce
```

Ohne `--title` nimmt `check` den Betreff des letzten Commits. Tests des Werkzeugs:
`python3 -m unittest tools/test_fix_proof.py`, darunter echte Läufe rot → grün an einem temporären
Cargo-Workspace.

## Grenzen

- Erfasst ist nur Rust im Root-Workspace. Fixes an der App für macOS und iOS (Swift) und an den
  Ports für Linux, Windows und Android sind „nicht anwendbar“; ihr Beleg steht im Abschnitt
  „Nachweis“ des PRs.
- Ausgewählt werden Tests, deren eigener Text sich ändert. Eine geänderte Hilfsfunktion allein wählt
  keinen Test aus.
- Testcode in Inline-Modulen und `impl`-Blöcken wird an seiner Stelle übertragen; der
  Produktionscode daneben bleibt auf dem Stand der Base. Nicht einzeln übertragen werden Tests in
  Modulen oder `impl`-Blöcken, die es auf der Base noch nicht gibt, und Hilfsmodule von
  Integrationstests. Solche Tests können ohne den Fix nur fehlen oder in ihrer alten Fassung laufen.
  Das ergibt „nicht gelaufen“ oder „grün → grün“: Der Check wird rot, statt einen Beweis vorzutäuschen.
- Bei Bankdaten-Fällen zählt nur eine Abweichung von `expected.json`. Bricht der Abruf ohne den Fix ganz
  ab, braucht der Fix einen eigenen Rust-Test. `BANKDATA_UPDATE` wirkt in Fix-Proof nicht.
- Auch eine geänderte `expected.json` eines bestehenden Falls kann den Fix beweisen, etwa wenn sie ein falsches
  Ergebnis korrigiert. Sie kann aber auch eine ungewollte Nebenwirkung auf eine andere Bank verdecken. Die
  Job-Summary nennt solche Fälle deshalb unter „Bestehendes Ergebnis geändert“; ob das neue Ergebnis fachlich
  stimmt, prüft das Review. Benennt ein PR einen Fall um oder löscht er einen, steht dort auch ein neuer Fall mit
  anderem Ergebnis: Er könnte der alte sein, verschoben und zugleich geändert.
- Der Bankdaten-Test bricht beim ersten unlesbaren Fall ab. Ist einer der geänderten Fälle ohne den Fix nicht
  lesbar, zählt auch die Abweichung in den anderen nicht: solche Fälle auf getrennte PRs verteilen oder einen
  Rust-Test ergänzen.
- Sonst zählt Rot, gleich woran der Test ohne den Fix scheitert. Ob er an der Assertion scheitert oder
  vorher, etwa an einer Spalte, die erst der Fix anlegt, zeigt die Spalte „ohne den Fix“ der
  Job-Summary. Im Review dort hinsehen.
- Fix-Proof zeigt, dass ein Test den Fehler erkennt, nicht, dass der Fix vollständig ist.
- Ändert ein PR `tools/fix_proof.py` oder `.github/workflows/fix-proof.yml`, prüft er sich mit dem eigenen
  Code; die Job-Summary weist darauf hin.
- Der Check blockiert Merges erst, wenn er in den Branch-Regeln als erforderlich eingetragen ist.

## English summary

For a `fix:` PR that changes Rust production code of the root workspace, the `fix-proof` CI job runs
every new or changed Rust test twice: on the base commit without the fix, where it must fail, and on
the PR, where it must pass. The base is a `git worktree` that receives only the PR's test code. If a
test needs an API that only the fix adds, the files rustc names are reset and the base is rebuilt,
so the other tests still get a real result. The job summary shows how each test failed without the
fix. A new or changed bank data case (`girocrab-core/tests/bankdata/`) counts as a change of the test that
replays all cases; only a difference from `expected.json` in such a case is a proof, and the summary names existing cases
whose `expected.json` changed, for review. The check fails
unless at least one test goes from red to green (a test that only compiles with the fix is not enough), or the PR body states `Fix-Proof: skip – <reason>`. Editing the PR
title or description re-runs the check. Fixes to the Swift app, the Linux, Windows or Android ports, CI or docs
are not judged. Run it locally with `python3 -I tools/fix_proof.py check --base upstream/main`.
