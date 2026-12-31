# Eigener macOS-Runner

Ein zusätzlicher Platz für den CI-Job `swift`: pro Job eine frische Tart-VM, danach gelöscht.
`pick.sh` schickt den Job dorthin, solange der Runner frei ist, sonst zu GitHub. Läuft der einzige Job dort seit
mindestens 8 Minuten, darf ein weiterer auf den Mac warten; mehr als einer wartet nie.

**Risiko:** Das Repository ist öffentlich. Wer ohne Freigabe einen Workflow starten darf, kann
Code in der VM ausführen, auch mit eigenem `runs-on`. Den Mac deshalb in ein eigenes Netz stellen.

Nach einem Merge läuft `swift` auf `main` nicht noch einmal, wenn die Merge-Queue ihn für genau
diesen Commit schon grün hatte (`swift-tested.sh`). Im Zweifel läuft er; von Hand gestartet immer.

## Einrichten

1. Auf dem Mac: `tart`, `softnet` (Kopie in `/opt/softnet-root`, sudo-Regel nur dafür), Image
   `runner-base` (`tart clone ghcr.io/cirruslabs/macos-tahoe-xcode:latest runner-base`).
2. `sudo ./pf-install.sh` sperrt den VMs den Zugriff auf den Mac außer DNS und DHCP.
3. GitHub-App in der Organisation anlegen: nur Organisationsrecht *Self-hosted runners: Read and
   write*, ohne Webhook. Installieren, privaten Schlüssel als `~/.config/ci-mac-runner/app.pem`
   ablegen (`chmod 600`), `APP_ID=…` in `~/.config/ci-mac-runner/env`.
4. Organisation › Actions › Runner groups › Default: dieses öffentliche Repository zulassen.
5. `./run.sh prepare`, dann `./install-agent.sh` (Autostart bei der Anmeldung; `remove` entfernt ihn).
6. Die Verteilung ist aktiv. Abschalten: im Repository ein Label `mac-runner-aus` anlegen (löschen
   schaltet wieder ein). Keine Repository-Variable: Läufe von Fork-PRs bekommen keine.

Wartet ein Job über 10 Minuten, obwohl der Mac an nichts arbeitet (ausgeschaltet, ohne Netz),
bricht `mac-runner-watch.yml` den Lauf ab und startet ihn neu; der zweite Versuch läuft bei
GitHub. Die Wache läuft alle 10 Minuten (GitHub startet Zeitpläne auch verspätet).

Das Image monatlich neu bauen (`run.sh prepare`), damit die Runner-Version aktuell bleibt.
