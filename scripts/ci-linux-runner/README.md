# Linux-Jobs auf eigenen Servern

Einzelne Linux-Prüfungen von Pull Requests können auf eigenen Servern laufen statt auf GitHubs Rechnern. Sie belegen dann keinen der
gleichzeitigen Plätze, die GitHub dem Projekt gibt. Jeder Job bekommt eine neue virtuelle Maschine, die danach gelöscht wird. Auf den
Servern liegen keine Zugangsdaten des Projekts.

| Datei | Aufgabe |
|---|---|
| `pick.sh` | entscheidet je Job: eigener Server oder GitHub. Die Liste darin sagt, welche Jobs überhaupt umziehen dürfen (`yes`). |
| `watch.sh` | startet Läufe neu, deren Job auf keinen eigenen Server kommt; alle 10 Minuten über `mac-runner-watch.yml` |
| `test-pick.sh` | Test für `pick.sh` |

**Im Zweifel GitHub:** Das gilt, wenn die Server keinen freien Platz melden, ihre Statusdatei fehlt oder älter als 3 Minuten ist, beim
zweiten Versuch und bei allem außer Pull Requests, also auch in der Merge-Queue, auf `main` und bei Releases.

**Sofort ausschalten:** im Repository das Label `linux-runner-aus` anlegen. Löschen schaltet wieder ein. Es wirkt für neue Läufe; einen
wartenden Lauf holt `/rerun` oder `watch.sh` zu GitHub zurück.

**Einen Job umziehen:** in `pick.sh` beim Job `no` durch `yes` ersetzen. `android-apk` zieht nur bei Pull Requests aus Forks um, weil er
sonst Zugangsdaten bekommt.
