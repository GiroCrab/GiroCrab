GiroCrab für Windows
====================

Start: girocrab.exe doppelt anklicken (keine Installation nötig).

Optionaler MCP-Zugriff: Lass girocrab-mcp.exe neben girocrab.exe. Der MCP-Client startet
den Adapter. Wähle unter Einstellungen > Analyse die Konten und Felder aus, erzeuge
einen Schlüssel und kopiere die MCP-Konfiguration in den Client. Sie enthält den Schlüssel
im Klartext. Teile sie nicht. Anleitung: https://github.com/GiroCrab/GiroCrab/blob/main/docs/local-api.md#windows

Beim ersten Start legt GiroCrab einen verschlüsselten Tresor an. Der Schlüssel liegt in der
Windows-Anmeldeinformationsverwaltung (Credential Manager) deines Benutzerkontos, der Tresor
selbst unter %LOCALAPPDATA%\GiroCrab\vault.sqlite. PIN und TAN werden nie gespeichert.

Windows-SmartScreen: Diese Version ist nicht mit einem Code-Signing-Zertifikat signiert.
Beim ersten Start kann "Der Computer wurde durch Windows geschützt" erscheinen:
"Weitere Informationen" > "Trotzdem ausführen". Prüfe vorher die SHA-256-Summe der
Download-Datei gegen die Angabe in den Release-Notes.

Tastenkürzel: Strg+F Suche, Strg+L Sperren, Strg+R oder F5 Abrufen, Strg+I Importieren,
Strg+N Überweisung, Esc Dialog schließen.

Wenn etwas nicht klappt
-----------------------
Neben dem Tresor liegt ein Protokoll: %LOCALAPPDATA%\GiroCrab\girocrab.log
Die erste Zeile nennt Version und den Ort des Tresors mit Platzhalter statt des Benutzernamens
("app: start v0.9.0 tresor=%LOCALAPPDATA%\GiroCrab\vault.sqlite"), danach steht jeder
Vorgang mit Zeitstempel darin. Sobald der Tresor entsperrt ist, werden Kontonamen, Inhaber,
IBANs und bekannte Gegenparteien vor dem Schreiben durch Platzhalter ersetzt, auch für Konten,
die während der Sitzung dazukommen. Ist das Protokoll beim Start größer als 5 MB, wird es nach
girocrab.log.1 verschoben. Mehr Ausführlichkeit für eine Sitzung:

    set GIROCRAB_LOG=debug
    girocrab.exe 2>&1 | more

Bitte an einen Fehlerbericht hängen: girocrab.log und die VERSION.txt aus diesem Ordner.

Ausführliche Anleitung: docs/windows.md im Quellcode-Repository
https://github.com/GiroCrab/GiroCrab
Lizenz: GPL-3.0-or-later. Lizenzen der verwendeten Bibliotheken: THIRD_PARTY_NOTICES.md

---

GiroCrab for Windows: run girocrab.exe, no installation needed. The encrypted vault is kept in
%LOCALAPPDATA%\GiroCrab, its key in the Windows Credential Manager. This build is unsigned:
SmartScreen may warn on first start ("More info" > "Run anyway"); verify the SHA-256 checksum
from the release notes first.
Optional MCP access: keep girocrab-mcp.exe next to girocrab.exe. Configure access under
Settings > Analysis. Keep the copied configuration private, as it contains your access key.
Troubleshooting: the log sits next to the vault (%LOCALAPPDATA%\GiroCrab\girocrab.log); attach it
and VERSION.txt to a report. Set GIROCRAB_LOG=debug for more detail (girocrab.exe 2>&1 | more).
