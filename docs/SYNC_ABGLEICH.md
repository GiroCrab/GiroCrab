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

## Zwei Orte, ein Weg

| Ort | Was ihn ausmacht |
| --- | --- |
| iCloud Drive | Der Container der App oder der Ordner „GiroCrab“ in iCloud Drive. Der Tresorschlüssel kann über den iCloud-Schlüsselbund mitgehen. |
| Eigener Ordner | Ein Ordner der Wahl über „Ordner wählen …“, etwa in einem Syncthing-Ordner, im Nextcloud-Bereich oder hinter einem WebDAV-Mount. |

Beide Wege sind gleichwertig: gesucht ist nur ein Ordner, in dem alle Geräte dasselbe sehen. Wer ihn über
Syncthing, den Nextcloud-Desktop oder einen WebDAV-Mount verteilt, braucht dafür kein Apple-Konto. „Wieder über
iCloud synchronisieren“ führt zurück in den Container der App.

## Tresorschlüssel bei eigenem Ordner

Liegt der Ordner außerhalb von iCloud, greift der iCloud-Schlüsselbund nicht. Dann wird der Schlüssel einmalig von
Hand übertragen: **Tresor-Schlüssel kopieren** legt ihn für 60 Sekunden in die Zwischenablage (nicht als Text),
**Schlüssel einfügen …** nimmt ihn auf dem anderen Gerät auf. Ohne den Schlüssel lässt sich ein fremdes Abbild nicht
öffnen; passt er nicht, meldet GiroCrab das und öffnet das Eingabefeld.

## Was es bewusst nicht gibt

- **Kein Netzwerk-Client im Kern:** GiroCrab spricht den Ordner über das Dateisystem an. WebDAV, S3 oder ein eigenes
  Sync-Protokoll gibt es nicht; den Transport übernimmt das Programm, das den Ordner verteilt (Abgrenzung in
  [#2024](https://github.com/GiroCrab/GiroCrab/issues/2024), entschieden in
  [#1990](https://github.com/GiroCrab/GiroCrab/discussions/1990)).
- **Keine andere Zusammenführung:** Merge und Abbild-Aufbau sind für beide Orte dieselben.
- **Kein Abgleich in den anderen Apps:** Linux, Windows und Android tauschen den Tresor weiterhin als Datei.

Wird auf zwei Geräten ein unterschiedlicher Ordner gewählt, sieht jedes Gerät seinen eigenen Tresor; GiroCrab führt
sie nicht von selbst zusammen, sondern meldet den fremden Schlüssel (`keyMismatch`) und bietet das Einfügen an.
