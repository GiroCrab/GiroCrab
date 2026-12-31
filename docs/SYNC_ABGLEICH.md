# Tresor zwischen Geräten abgleichen (iCloud Drive oder eigener Ordner)

Diese Seite beschreibt den Abschnitt **Einstellungen › Sicherheit › Abgleich zwischen Geräten**
(`SettingsView.swift`, `SyncFolderSection`). Er gilt für macOS, iPhone und iPad; die Apps für Linux, Windows und
Android haben diesen Abgleich nicht.

## Was abgeglichen wird

Je Gerät liegt **eine Datei** in einem gemeinsamen Ordner: ein Abbild (Snapshot) des verschlüsselten Tresors. Jedes
Gerät liest die Abbilder der anderen und führt sie im Kern zusammen (`sync_merge`): die neuere Bearbeitung gewinnt,
Löschungen bleiben Löschungen, ein Zeitstempel je Wert entscheidet. Es gibt keinen GiroCrab-Server – der Ordner ist
der einzige Transportweg. Die Abbilder sind mit dem Tresorschlüssel verschlüsselt und enthalten den ganzen Tresor,
also auch gespeicherte PINs.

Gespeicherte Dokumente (Kontoauszüge, Postfach-Dokumente, angehängte Belege) kommen mit Konto, Buchung und
Gelesen-Status auf alle Geräte (`documents::merge`), verlinkte Belege ebenso. Gelöschte bleiben gelöscht. Dasselbe
Bankdokument, auf zwei Geräten getrennt abgerufen, wird zu einem. Dokumente, die vor der Einführung des Löschvermerks
gelöscht wurden, können von einem anderen Gerät zurückkommen. Das gilt auch für einen Beleg ohne Quelle, den zwei Geräte
unabhängig voneinander an dieselbe Buchung gehängt haben: Der Löschvermerk kennt Buchung und Inhalt nicht, die Kopie des
anderen Geräts bleibt, bis sie dort gelöscht wird (lieber ein Beleg zu viel als einer zu wenig). Der erste Abgleich eines großen Archivs dauert länger.

Schlägt ein Abgleich fehl, hält das App-Protokoll (`app_log`, [ADR 0007](adr/0007-app-log.md)) Schritt und Ursache fest,
ohne Geräte-, Ordner- oder Dateinamen. Lässt sich das Protokoll selbst nicht schreiben, fehlt der Eintrag ohne Meldung.
Dort stehen auf macOS und iOS auch gescheiterte Versuche, den Tresor zu öffnen oder eine Sicherung wiederherzustellen, und
Fehler beim Abgleich des Enable-Banking-Schlüssels.
„Problem melden“ (macOS, iOS) hängt es abwählbar an, ohne geöffneten Tresor nur auf Wunsch. Im Demo-Modus wird es nie
gelesen, der Bericht enthält dort erfundene, mit „Demo“ gekennzeichnete Einträge. Der Abgleich überträgt es nicht; ein
Geräte-Backup von iOS kann es enthalten. „App zurücksetzen“ und „Tresor wiederherstellen“ löschen es. Gelingt das nicht,
gilt der Vorgang trotzdem als erledigt, und die App weist darauf hin, dass das Protokoll noch da ist.

## Zwei Orte, ein Weg

| Ort | Was ihn ausmacht |
| --- | --- |
| iCloud Drive | Der Container der App oder der Ordner „GiroCrab“ in iCloud Drive. Der Tresorschlüssel kann über den iCloud-Schlüsselbund mitgehen. |
| Eigener Ordner | Ein Ordner der Wahl über „Ordner wählen …“, etwa in einem Syncthing-Ordner, im Nextcloud-Bereich oder hinter einem WebDAV-Mount. |

Beide Wege sind gleichwertig: gesucht ist nur ein Ordner, in dem alle Geräte dasselbe sehen. Wer ihn über
Syncthing, den Nextcloud-Desktop oder einen WebDAV-Mount verteilt, braucht dafür kein Apple-Konto. „Wieder über
iCloud synchronisieren“ führt zurück in den Container der App.

## Tresorschlüssel und der Ordner

Der Ordner ändert nichts am Schlüsselbund: **Tresor-Schlüssel über iCloud-Schlüsselbund teilen** legt den Schlüssel als
synchronisierbaren Eintrag ab, unabhängig davon, wo der Ordner liegt. Beim Einschalten des Abgleichs wird der Schalter
mit aktiviert, wo er verfügbar ist (unsignierte Builds können ihn nicht nutzen). Ein zweites Gerät im selben Apple
Account hat den Schlüssel damit ohne Zutun.

Der geteilte Schlüssel ist eine zweite Kopie: Sobald ein Gerät den Tresor einmal geöffnet hat, behält es den Schlüssel auch
selbst. Beim Entsperren probiert es zuerst diese eigene Kopie, dann den geteilten Schlüssel. Ausnahme: Liegt auf dem Gerät noch
eine alte Kopie, die nicht zum Tresor passt, bleibt sie unverändert, und der passende Schlüssel liegt weiter nur in iCloud. Die
App weist darauf hin; erst „Schlüssel einfügen …“ ersetzt die alte Kopie, vorher lässt sich das Teilen nicht ausschalten.
Ist das Teilen an, in iCloud liegt aber kein oder ein anderer Schlüssel, steht das nach dem Öffnen unter dem Schalter. Liegt im iCloud-Schlüsselbund
schon ein anderer Schlüssel, ersetzt GiroCrab ihn nicht: Beim Einschalten bricht es mit einer Meldung ab. „Schlüssel
einfügen …“ ändert nur dieses Gerät; liegt der eingefügte Schlüssel nicht auch in iCloud, ist das Teilen hier danach aus,
und die App sagt es. Aus iCloud verschwindet der Schlüssel nur beim Ausschalten des Teilens und bei „App zurücksetzen“, dann
für alle Geräte. Das Ausschalten lässt ihn liegen, wenn der Tresor seit dem Start noch nicht geöffnet war, wenn dort ein
anderer Schlüssel liegt als der dieses Tresors oder wenn die App-Version den iCloud-Schlüsselbund nicht erreicht. Kann der
Schlüssel verschwinden, fragt die App vorher nach; ohne diese Zustimmung entfernt sie ihn beim Ausschalten nie. Ein Gerät, das den Tresor seit dem Update noch nicht geöffnet hat, braucht ihn danach wieder.

Demo- und Entwicklerläufe (`--demo-seed`, `--fresh-vault`, `GIROCRAB_DEMO_SEED`) öffnen nie den eigenen Tresor, gleichen nichts
ab und ändern weder den Tresor-Schlüssel noch den geteilten Enable-Banking-Zugang, auch nicht beim Zurücksetzen. Dasselbe bewirkt
`GIROCRAB_NO_KEYCHAIN` in Entwickler-Versionen; die fertige App beachtet es nicht und arbeitet mit dem eigenen Tresor.

Passt kein gespeicherter Schlüssel, bietet der Sperrbildschirm „Schlüssel einfügen …“ an. Bekannte Grenze: Stammt der
Schlüssel in iCloud von einem Gerät, das es nicht mehr gibt, lässt sich das Teilen nicht einschalten.

Von Hand übertragen wird nur, wenn der Schalter aus ist, nicht verfügbar ist oder das andere Gerät einen **anderen
Apple Account** nutzt: **Tresor-Schlüssel kopieren** legt den Schlüssel für 60 Sekunden in die Zwischenablage (nicht als
Text), **Schlüssel einfügen …** nimmt ihn auf dem anderen Gerät auf. Dieser Weg führt über die geteilte Zwischenablage
(Handoff) und setzt deshalb denselben Apple Account voraus. Ohne den Schlüssel lässt sich ein fremdes Abbild nicht
öffnen; passt er nicht, meldet GiroCrab das und öffnet das Eingabefeld.

Auf dem Mac entfernt GiroCrab den Schlüssel nach 60 Sekunden selbst aus der Zwischenablage, beim Beenden sofort. Was
inzwischen kopiert wurde, bleibt erhalten, außer eine andere App kopiert genau in diesem Moment. Im Ruhezustand
geschieht das erst beim Aufwachen. Stürzt die App ab oder wird sie zwangsweise beendet, kann sie nicht aufräumen: Der
Schlüssel bleibt dann liegen, bis etwas anderes kopiert wird. Auf iPhone und iPad gibt GiroCrab dem System das
Ablaufdatum mit, dort muss die App dafür nicht laufen.

**Hinweis zur Sicherung:** Unter Einstellungen › Sicherheit › Sicherung erinnert GiroCrab daran, den Tresor zu sichern, bis
auf diesem Gerät einmal eine Sicherung mit Konten gespeichert wurde. Den Schlüssel zu kopieren genügt nicht: Die Kopie liegt
nur kurz in der Zwischenablage. **Tresor sichern …** schreibt eine Datei, die mit ihrem Passwort auch dann öffnet, wenn der
Schlüssel fehlt oder gewechselt hat. Bekommt dieses Gerät einen neuen Schlüssel, erscheint der Hinweis wieder. Ob die Datei
noch vorhanden oder aktuell ist, weiß GiroCrab nicht.

**Altlast aus v0.4.0:** Damals lag der Schlüssel als Datei `tresor.key` im iCloud-Ordner. GiroCrab löscht sie beim
nächsten Abgleich. In iCloud-Versionen oder im Papierkorb kann sie noch liegen; einen Schlüsselwechsel gibt es bisher nicht.

## Was es bewusst nicht gibt

- **Kein Netzwerk-Client im Kern:** GiroCrab spricht den Ordner über das Dateisystem an. WebDAV, S3 oder ein eigenes
  Sync-Protokoll gibt es nicht; den Transport übernimmt das Programm, das den Ordner verteilt (Abgrenzung in
  [#2024](https://github.com/GiroCrab/GiroCrab/issues/2024), entschieden in
  [#1990](https://github.com/GiroCrab/GiroCrab/discussions/1990)).
- **Keine andere Zusammenführung:** Merge und Abbild-Aufbau sind für beide Orte dieselben.
- **Kein Abgleich in den anderen Apps:** Linux, Windows und Android tauschen den Tresor weiterhin als Datei.

Wird auf zwei Geräten ein unterschiedlicher Ordner gewählt, sieht jedes Gerät nur seinen eigenen Tresor: GiroCrab
führt sie nicht zusammen und meldet auch nichts, weil es das fremde Abbild gar nicht sieht. Ein fremder Schlüssel wird
nur gemeldet (`keyMismatch`), wenn ein gefundenes Abbild sich mit den vorhandenen Schlüsseln nicht öffnen lässt.
Deshalb auf allen Geräten denselben verteilten Ordner wählen.
